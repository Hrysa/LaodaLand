mod agents;
pub use agents::{Agents, Device};
mod sessions;
mod workspaces;
#[derive(Clone, Copy, PartialEq, Default, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
enum Kind {
    Chat,
    #[default]
    Harness,
}

use crate::{
    Conversation, OpenAI, ToolRegistry,
    agent::{Job, Outcome},
};
use anyhow::Result;
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use std::sync::{
    Arc, Mutex,
    atomic::{AtomicU64, Ordering},
};
use tokio::sync::watch;

type Shared = Arc<Mutex<Chat>>;

pub struct Service {
    pub agents: Arc<Agents>,
    processes: Arc<crate::tools::Processes>,
    registry: Arc<ToolRegistry>,
    client: OpenAI,
    store: sessions::Store,
    chats: Mutex<Vec<Shared>>,
    workspaces: Mutex<Vec<workspaces::Workspace>>,
}

#[derive(Default, Serialize, Deserialize)]
struct Chat {
    #[serde(default)]
    kind: Kind,
    workspace_id: Option<u64>,
    #[serde(default)]
    agent_device: Option<String>,
    id: u64,
    model: String,
    #[serde(default)]
    level: Option<String>,
    #[serde(default)]
    priority: bool,
    title: String,
    #[serde(skip)]
    history: Conversation,
    #[serde(skip)]
    resume: Option<String>,
    messages: Vec<Value>,
    #[serde(default)]
    order: u64,
    #[serde(skip)]
    saved_messages: usize,
    #[serde(skip)]
    saved_bytes: u64,
    #[serde(skip)]
    base: u64,
    #[serde(default)]
    estimated: Option<u64>,
    #[serde(skip)]
    compacting: bool,
    #[serde(skip)]
    unsaved: bool,
    #[serde(skip)]
    preview: String,
    #[serde(default)]
    requests: usize,
    #[serde(default)]
    last_usage: Option<(String, u64)>,
    #[serde(skip)]
    running: Option<(u64, watch::Sender<()>)>,
}

fn next_id() -> u64 {
    static SEQ: std::sync::LazyLock<AtomicU64> = std::sync::LazyLock::new(|| {
        AtomicU64::new(
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap_or_default()
                .as_micros() as u64,
        )
    });
    SEQ.fetch_add(1, Ordering::Relaxed)
}

#[derive(Deserialize)]
#[serde(tag = "action", rename_all = "snake_case")]
enum Action {
    ProcessInfo {
        session: u64,
        execution_id: u64,
        #[serde(default)]
        logs: bool,
    },
    ProcessStop {
        session: u64,
        execution_id: u64,
    },
    State {
        id: Option<u64>,
    },
    Older {
        id: u64,
        before: u64,
        #[serde(default)]
        offset: usize,
    },
    Workspace {
        id: Option<u64>,
        #[serde(flatten)]
        edit: workspaces::Edit,
    },
    Send {
        kind: Option<Kind>,
        workspace_id: Option<u64>,
        id: Option<u64>,
        text: String,
        model: Option<String>,
        level: Option<String>,
        priority: Option<bool>,
    },
    SetModel {
        id: u64,
        model: String,
    },
    SetGeneration {
        id: u64,
        level: Option<String>,
        priority: bool,
    },
    Stop {
        id: u64,
        run: u64,
    },
    Delete {
        id: u64,
    },
}

impl Service {
    fn storage_error(error: anyhow::Error) -> &'static str {
        tracing::error!("保存会话失败");
        eprintln!("保存会话失败：{error:#}");
        "保存会话失败，请检查磁盘空间和文件权限"
    }

    // Keep irreversible results in memory. The next append retries the entire
    // unsaved suffix, even when the next action is only a model change.
    fn checkpoint(&self, chat: &mut Chat) {
        chat.unsaved = self.store.save(chat).map_err(Self::storage_error).is_err();
    }

    fn handle(self: &Arc<Self>, action: Action) -> Result<Value, &'static str> {
        let mut chats = self.chats.lock().unwrap();
        let find = |id| {
            chats
                .iter()
                .find(|c| c.lock().unwrap().id == id)
                .cloned()
                .ok_or("对话不存在，请刷新会话列表")
        };
        let mut edited = None;
        let selected = match action {
            Action::Workspace { id, edit } => {
                edited = Some(self.edit_workspace(&chats, edit)?);
                id.and_then(|id| find(id).ok())
            }
            Action::ProcessInfo {
                session,
                execution_id,
                logs,
            } => {
                find(session)?;
                drop(chats);
                let mut info = self
                    .processes
                    .info(session, execution_id)
                    .map_err(|_| "执行记录不存在")?;
                if !logs && let Some(obj) = info.as_object_mut() {
                    obj.remove("stdout");
                    obj.remove("stderr");
                }
                return Ok(info);
            }
            Action::ProcessStop {
                session,
                execution_id,
            } => {
                self.processes
                    .stop(session, execution_id)
                    .map_err(|_| "任务已结束或不属于该会话")?;
                return Ok(json!({"requested":true}));
            }
            Action::Older { id, before, offset } => {
                let chat = find(id)?;
                drop(chats);
                let c = chat.lock().unwrap();
                if offset != 0 {
                    if c.base != before || offset > c.messages.len() {
                        return Err("会话已更新，请重新加载");
                    }
                    let start = offset.saturating_sub(50);
                    return Ok(
                        json!({"messages":&c.messages[start..offset],"offset":start,"before":before}),
                    );
                }
                return self
                    .store
                    .older(&c, before)
                    .map_err(|_| "历史记录损坏或分页位置无效");
            }
            Action::State { id } => id.and_then(|id| find(id).ok()),
            Action::SetModel { id, model } => {
                let chat = find(id)?;
                if !self.client.models().contains(&model.as_str()) {
                    return Err("模型未配置或不支持文本输入");
                }
                let mut c = chat.lock().unwrap();
                if c.running.is_some() {
                    return Err("请等当前回复结束后再切换模型");
                }
                if c.model != model || c.unsaved {
                    let estimated = c.estimated.take();
                    let previous = std::mem::replace(&mut c.model, model);
                    let old_level = c.level.clone();
                    if self
                        .client
                        .for_model(&c.model)
                        .and_then(|client| client.with_generation(c.level.as_deref(), c.priority))
                        .is_none()
                    {
                        c.level = None;
                    }
                    if let Err(error) = self.store.save(&mut c) {
                        c.model = previous;
                        c.level = old_level;
                        c.estimated = estimated;
                        return Err(Self::storage_error(error));
                    }
                }
                drop(c);
                Some(chat)
            }
            Action::SetGeneration {
                id,
                level,
                priority,
            } => {
                let chat = find(id)?;
                let mut c = chat.lock().unwrap();
                if c.running.is_some() {
                    return Err("请等当前回复结束后再修改生成设置");
                }
                if self
                    .client
                    .for_model(&c.model)
                    .and_then(|client| client.with_generation(level.as_deref(), priority))
                    .is_none()
                {
                    return Err("该模型不支持此推理深度");
                }
                let old = (c.level.clone(), c.priority);
                c.level = level;
                c.priority = priority;
                if (c.level.clone(), c.priority) != old || c.unsaved {
                    if let Err(error) = self.store.save(&mut c) {
                        c.level = old.0;
                        c.priority = old.1;
                        return Err(Self::storage_error(error));
                    }
                }
                drop(c);
                Some(chat)
            }
            Action::Send {
                kind,
                workspace_id,
                id,
                text,
                model,
                level,
                priority,
            } => {
                let text = text.trim().to_owned();
                if text.is_empty() || text.len() > 32768 {
                    return Err("请输入 1 到 32768 字节的内容");
                }
                let manual = compact_focus(&text).is_some();
                if manual && id.is_none() {
                    return Err("请先打开已有会话");
                }
                let chat = match id {
                    Some(id) => find(id)?,
                    None => {
                        if chats.len() >= 50 {
                            return Err("最多保留 50 个对话，请先删除旧对话");
                        }
                        let mut id = next_id();
                        while find(id).is_ok() {
                            id = next_id();
                        }
                        Arc::new(Mutex::new(Chat {
                            id,
                            kind: kind.unwrap_or_default(),
                            workspace_id,
                            agent_device: workspace_id
                                .and_then(|id| self.workspace_record(id)?.device),
                            model: self.client.model().to_owned(),
                            title: text.chars().take(36).collect(),
                            ..Chat::default()
                        }))
                    }
                };
                let (tx, rx) = watch::channel(());
                let order = chats
                    .first()
                    .map_or(0, |c| c.lock().unwrap().order)
                    .checked_add(1)
                    .ok_or("会话排序编号已耗尽")?;
                let (history, client, remote, run) = {
                    let mut c = chat.lock().unwrap();
                    if c.running.is_some() {
                        return Err("当前对话正在生成回复");
                    }
                    if (c.kind == Kind::Chat && c.workspace_id.is_some())
                        || kind.is_some_and(|k| k != c.kind)
                        || workspace_id.is_some() && workspace_id != c.workspace_id
                    {
                        return Err("不能更改对话类型或工作区");
                    }
                    let remote = c.agent_device.clone();
                    if remote.is_some() && manual {
                        return Err("远程工作区暂不支持手动压缩");
                    }
                    if remote.is_none() {
                        self.workspace(&c)?;
                    }
                    let requested_level = level.or_else(|| c.level.clone());
                    let requested_priority = priority.unwrap_or(c.priority);
                    let client = self
                        .client
                        .for_model(model.as_deref().unwrap_or(&c.model))
                        .ok_or("模型未配置或不支持文本输入")?
                        .with_generation(requested_level.as_deref(), requested_priority)
                        .ok_or("该模型不支持此推理深度")?;
                    let run = next_id();
                    if let Some(device) = remote.as_deref() {
                        let workspace = c
                            .workspace_id
                            .and_then(|id| self.workspace_record(id))
                            .filter(|w| !w.removed && w.device.as_deref() == Some(device))
                            .ok_or("远程工作区已移除或设备绑定已变更")?;
                        self.agents.enqueue(
                            device,
                            Job {
                                run,
                                root: workspace.root.to_str().ok_or("工作区路径无效")?.to_owned(),
                                prompt: text.clone(),
                                history: agent_history(&c.history),
                                model: client.model().to_owned(),
                                effort: client.effort.clone(),
                                reasoning: client.reasoning,
                                priority: client.priority,
                                window: client.context_windows().get(client.model()).copied(),
                                steps: client.max_steps,
                            },
                        )?;
                    }
                    let previous = std::mem::replace(&mut c.model, client.model().to_owned());
                    let old_level = std::mem::replace(&mut c.level, requested_level);
                    let old_priority = std::mem::replace(&mut c.priority, requested_priority);
                    if !manual {
                        c.messages.push(json!({"role":"user","text":text}));
                    }
                    let old_order = std::mem::replace(&mut c.order, order);
                    let old_requests = std::mem::take(&mut c.requests);
                    if let Err(error) = self.store.save(&mut c) {
                        if remote.is_some() {
                            self.agents.abandon(run);
                        }
                        c.model = previous;
                        c.level = old_level;
                        c.priority = old_priority;
                        c.order = old_order;
                        c.requests = old_requests;
                        if !manual {
                            c.messages.pop();
                        }
                        return Err(Self::storage_error(error));
                    }
                    c.compacting = manual;
                    c.running = Some((run, tx));
                    (std::mem::take(&mut c.history), client, remote, run)
                };
                chats.retain(|item| !Arc::ptr_eq(item, &chat));
                chats.insert(0, chat.clone());
                if remote.is_some() {
                    tokio::spawn(remote_turn(
                        self.clone(),
                        chat.clone(),
                        run,
                        history,
                        text,
                        rx,
                    ));
                } else {
                    tokio::spawn(turn(
                        client,
                        self.clone(),
                        chat.clone(),
                        history,
                        text,
                        rx,
                        String::new(),
                    ));
                }
                Some(chat)
            }
            Action::Stop { id, run } => {
                let chat = find(id)?;
                let c = chat.lock().unwrap();
                let Some((_, cancel)) = c.running.as_ref().filter(|(id, _)| *id == run) else {
                    return Err("请求已结束");
                };
                let _ = cancel.send(());
                drop(c);
                Some(chat)
            }
            Action::Delete { id } => {
                let chat = find(id)?;
                if chat.lock().unwrap().running.is_some() {
                    return Err("请先停止生成");
                }
                self.processes
                    .delete(id)
                    .map_err(|_| "请先停止此会话中的程序，或检查执行记录目录权限")?;
                self.store.delete(id).map_err(Self::storage_error)?;
                chats.retain(|item| !Arc::ptr_eq(item, &chat));
                None
            }
        };
        let mut unsaved = false;
        let list: Vec<_> = chats
            .iter()
            .map(|chat| {
                let c = chat.lock().unwrap();
                unsaved |= c.unsaved;
                json!({"id":c.id,"kind":c.kind,"workspace_id":c.workspace_id,"device":c.agent_device,"title":c.title,"busy":c.running.is_some()})
            })
            .collect();
        let current = selected.map(|chat| {
            let c = chat.lock().unwrap();
            let offset=c.messages.len().saturating_sub(50);
            json!({"id":c.id,"kind":c.kind,"workspace_id":c.workspace_id,"device":c.agent_device,"title":c.title,"model":c.model,"level":c.level,"priority":c.priority,"messages":&c.messages[offset..],"offset":offset,"before":c.base,"compacting":c.compacting,"estimate":c.estimated,"preview":c.preview,
                "context_tokens":c.last_usage.as_ref().filter(|(model,_)| model == &c.model).map(|(_,tokens)| *tokens),"requests":c.requests,"max_steps":self.client.max_steps(),
                "run":c.running.as_ref().map(|r| r.0)})
        });
        let devices = self.agents.device_list();
        let workspaces = self.workspace_list(&devices);
        Ok(
            json!({"edited":edited,"devices":devices,"workspaces":workspaces,"files":!self.registry.definitions().is_empty(),
                "processes":self.processes.list(),"shell":self.registry.shell().map(crate::Shell::name),
                "unsaved":unsaved,"model":self.client.model(),"models":self.client.models(),"levels":self.client.levels(),"context_windows":self.client.context_windows(),"provider":self.client.provider(),"chats":list,"current":current}),
        )
    }
}

fn compact_focus(text: &str) -> Option<&str> {
    let rest = text.strip_prefix("/compact")?;
    (rest.is_empty() || rest.starts_with(char::is_whitespace)).then(|| rest.trim())
}

const GENERAL_INSTRUCTIONS: &str = "回答直接清晰，先给结论，再补充影响判断的依据、限制或下一步。解释深度与问题复杂度相匹配，不机械展开流程。
准确理解用户意图。用户只要求讨论、评估或检查时，不擅自执行或修改。目标明确、授权充分且风险可控时，主动完成能完成的工作，不反复确认，也不把可自行完成的步骤留给用户。
一般细节采用合理默认值；仅在歧义实质影响结果、授权不明或操作有重大风险时，针对关键点提问。
优先解决实际问题，不无故扩大范围。区分事实、推测与未验证内容，不声称完成未实际完成的操作。";

const HARNESS_INSTRUCTIONS: &str = "【目标与推进】
以用户的整体目标和可验证的交付结果为中心，而不是追求每个局部问题的最优解。
执行前明确本次交付目标、必要验收条件和范围边界。简单任务直接执行；复杂任务按少量可验证的阶段推进，识别关键路径，优先打通端到端核心流程，再完善必要细节。计划服务于执行，不为规划和汇报增加无必要的流程。
【方案与投入】
优先采用满足当前需求的最简单方案，复用已有结构和能力。理解与任务相关的架构和依赖，谨慎处理影响广泛或难以撤销的决策；局部、可逆的细节采用合理默认值。不为假想需求预建抽象、配置、兜底或兼容层，不顺手扩大重构范围。
按问题对整体交付的影响分配投入。非关键细节不得长期阻塞主任务；连续探索没有实质进展时，重新判断问题的重要性、已有证据和可替代路径，不因已经投入时间而继续消耗。关键阻塞应换方法或明确说明，非关键问题可以记录后暂缓；没有新证据时，不重复同类尝试。
【工具与上下文】
遵守工具、权限和安全边界。处理项目任务前，查阅项目根目录及目标目录路径上适用的 AGENTS.md，遵循其中的项目约定。根据实际结果决定下一步，不假定工具调用成功。
长任务维护简短的状态摘要：目标、已完成及关键证据、当前阻塞、下一步。阶段切换或恢复上下文时核对摘要，避免偏离主线或重复探索，不必每一步都向用户汇报。
【验证与停止】
主动检查并同步更新受变更影响的调用、配置、测试、示例和文档，清理过时与重复内容，避免新增缺乏长期价值的文档。保持相关内容与实际实现一致是交付要求，不属于附带整理。
保留必要的安全边界和错误处理。按改动范围与实际风险选择验证，优先检查核心路径、变更行为和高风险边界，复用仍然有效的证据，避免重复检查。
达到验收条件且不存在影响交付的重要未解决问题后，停止扩展。不为局部完美、附带整理或穷尽所有可能性延迟交付，也不通过忽略关键要求来宣称完成。
【进展与交付】
在重要进展、明显阻塞或方案实质变化时简短同步，不用过程叙述代替实际推进。
交付时先说结果，说明实际完成与验证范围，以及尚未解决的重要限制。不把推测或未经验证的内容表述为已确认结果。";

fn turn_instructions(kind: Kind, context: &str) -> String {
    let specific = match kind {
        Kind::Chat => "普通 Chat 对话，无法使用本机工具。",
        Kind::Harness => HARNESS_INSTRUCTIONS,
    };
    format!("{GENERAL_INSTRUCTIONS}\n{specific}\n{context}")
}

async fn turn(
    client: OpenAI,
    app: Arc<Service>,
    chat: Shared,
    mut history: Conversation,
    text: String,
    mut stop: watch::Receiver<()>,
    instructions: String,
) {
    let focus = compact_focus(&text);
    let pending = focus.is_none().then(|| text.clone());
    let target = chat.clone();
    let storage = app.clone();
    let client = client.on_compact(move |event| {
        let mut c = target.lock().unwrap();
        match event {
            crate::CompactEvent::Started => {
                c.compacting = true;
                Ok(())
            }
            crate::CompactEvent::Commit(cp) => {
                storage.store.compact(&mut c, cp, pending.as_deref())
            }
        }
    });
    let usage = chat.clone();
    let client = client.on_usage(move |tokens| {
        let mut c = usage.lock().unwrap();
        c.estimated = None;
        c.last_usage = tokens.map(|n| (c.model.clone(), n));
    });
    let progress = chat.clone();
    let client = client.on_request(move |step| {
        let mut c = progress.lock().unwrap();
        c.compacting = false;
        c.requests = step;
        c.preview.clear();
    });
    let (session, kind, workspace_id, workspace) = {
        let c = chat.lock().unwrap();
        (c.id, c.kind, c.workspace_id, app.workspace(&c))
    };
    let target = chat.clone();
    let storage = app.clone();
    let mut instructions = instructions;
    let scoped = (|| -> Result<ToolRegistry> {
        if kind == Kind::Chat {
            return Ok(ToolRegistry::default());
        }
        let (processes, registry) = match workspace.map_err(anyhow::Error::msg)? {
            None => (app.processes.clone(), app.registry.clone()),
            Some(w) => {
                instructions.push_str(&format!(
                    "\n工作区：{}，当前工作目录：{}。",
                    w.name,
                    w.root.display()
                ));
                let tools = app.registry.workspace_tools(&w.root)?;
                if !tools.definitions().is_empty() {
                    let rules = w.root.join("AGENTS.md");
                    if rules.is_file() && rules.metadata()?.len() <= 65536 {
                        instructions.push_str(&format!(
                            "\n项目 AGENTS.md：\n{}",
                            std::fs::read_to_string(rules)?
                        ));
                    }
                }
                (app.processes.at(w.root), Arc::new(tools))
            }
        };
        processes.scoped(&registry, session, move |task| {
            let mut c = target.lock().unwrap();
            c.preview.clear();
            let name = if task["background"] == true {
                "process_start"
            } else {
                "shell"
            };
            c.messages
                .push(json!({"role":"tool","name":name,"task":task}));
            storage.checkpoint(&mut c);
        })
    })();
    let result = if let Some(focus) = focus {
        tokio::select! {
            biased;
            _=stop.changed()=>json!({"role":"notice","text":"已停止压缩"}),
            result=client.compact(&mut history,focus)=>match result{
                Ok(())=>Value::Null,
                Err(e)=>json!({"role":"error","text":format!("压缩失败：{e:#}")}),
            }
        }
    } else if let Ok(registry) = scoped {
        let instructions = turn_instructions(kind, &instructions);
        tokio::select! {
            biased;
            _ = stop.changed() => json!({"role":"notice","text":"已停止生成"}),
            result = client.chat_with_instructions(&mut history, &instructions, &text, &registry,
                |delta| chat.lock().unwrap().preview.push_str(delta),
                |name,path,output| {
                    if matches!(name,"shell"|"process_start") && output["result"]["execution_id"].is_number(){return}
                    let mut c=chat.lock().unwrap();
                    c.preview.clear();
                    c.messages.push(json!({"role":"tool","name":name,"path":path,"error":output["error"],"bytes":output["result"]["bytes"]}));
                    app.checkpoint(&mut c);
                }
            ) => match result {
                Ok(answer) => json!({"role":"assistant","text":answer,"model":client.model()}),
                Err(e) => json!({"role":"error","text":format!("{e:#}")}),
            }
        }
    } else {
        json!({"role":"error","text":"工作区目录、项目规则或工具初始化失败，请检查工作区设置"})
    };
    let mut c = chat.lock().unwrap();
    if result["role"] == "error" {
        let message = result["text"].as_str().unwrap_or_default();
        if message.contains("error decoding response body") {
            tracing::error!(
                session,
                workspace_id,
                "响应体解码失败：error decoding response body"
            );
        } else if c.compacting {
            tracing::error!(session, workspace_id, "对话压缩失败");
        } else {
            tracing::error!(session, workspace_id, "对话生成失败");
        }
    }
    c.compacting = false;
    c.history = history;
    c.preview.clear();
    c.running = None;
    if !result.is_null() {
        c.messages.push(result);
        app.checkpoint(&mut c);
    }
}

pub(crate) fn agent_instructions(context: &str) -> String {
    turn_instructions(Kind::Harness, context)
}

fn agent_history(history: &Conversation) -> Vec<Value> {
    let mut bytes = 0;
    let mut recent = Vec::new();
    for item in history.transcript.iter().rev() {
        bytes += item.to_string().len();
        if bytes > 512 * 1024 {
            break;
        }
        recent.push(item.clone());
    }
    recent.reverse();
    if recent
        .first()
        .is_some_and(|item| item["role"] == "assistant")
    {
        recent.remove(0);
    }
    recent
}

async fn remote_turn(
    app: Arc<Service>,
    chat: Shared,
    run: u64,
    mut history: Conversation,
    prompt: String,
    mut stop: watch::Receiver<()>,
) {
    let mut reported = 0;
    let mut stopping = false;
    loop {
        if let Some(snapshot) = app.agents.progress(run, stopping) {
            let mut c = chat.lock().unwrap();
            c.requests = snapshot.step;
            c.preview = snapshot.preview;
            for tool in snapshot.tools.iter().skip(reported) {
                c.messages.push(
                    json!({"role":"tool","name":tool.name,"path":tool.path,"error":tool.error}),
                );
            }
            let recorded_tools = snapshot.tools.len() > reported;
            reported = reported.max(snapshot.tools.len());
            if let Some(outcome) = snapshot.outcome {
                let result = match outcome {
                    Outcome::Answer(text) => {
                        history
                            .transcript
                            .push(json!({"role":"user","content":prompt}));
                        history
                            .transcript
                            .push(json!({"role":"assistant","content":text}));
                        json!({"role":"assistant","text":text,"model":c.model})
                    }
                    Outcome::Failed(text) => json!({"role":"error","text":text}),
                    Outcome::Stopped => json!({"role":"notice","text":"终端已停止生成"}),
                };
                c.messages.push(result);
                c.running = None;
                c.preview.clear();
                c.history = history;
                app.checkpoint(&mut c);
                return;
            }
            if recorded_tools {
                app.checkpoint(&mut c);
            }
        }
        tokio::select! {
            _ = stop.changed(), if !stopping => stopping = true,
            _ = tokio::time::sleep(std::time::Duration::from_millis(200)) => {}
        }
    }
}

impl Service {
    pub fn open(
        client: OpenAI,
        registry: ToolRegistry,
        base_dir: std::path::PathBuf,
        sessions_path: Option<std::path::PathBuf>,
    ) -> Result<Arc<Self>> {
        Self::open_with_agents(
            client,
            registry,
            base_dir,
            sessions_path,
            Arc::new(Agents::default()),
        )
    }

    pub fn open_with_agents(
        client: OpenAI,
        registry: ToolRegistry,
        base_dir: std::path::PathBuf,
        sessions_path: Option<std::path::PathBuf>,
        agents: Arc<Agents>,
    ) -> Result<Arc<Self>> {
        let (store, chats) = sessions::Store::open(sessions_path, &client)?;
        let app = Arc::new(Self {
            agents,
            processes: Arc::new(crate::tools::Processes::new(
                base_dir.clone(),
                store.directory.join("executions"),
            )),
            workspaces: Mutex::new(workspaces::Workspace::load(&store.directory)?),
            store,
            registry: Arc::new(registry),
            client,
            chats: Mutex::new(chats),
        });
        app.resume_interrupted();
        Ok(app)
    }

    fn resume_interrupted(self: &Arc<Self>) {
        for chat in self.chats.lock().unwrap().iter() {
            let mut c = chat.lock().unwrap();
            let Some(text) = c.resume.take() else {
                continue;
            };
            if c.agent_device.is_some() {
                c.messages.push(
                    json!({"role":"error","text":"中枢重启，终端任务结果未知；中枢不会自动重发。"}),
                );
                self.checkpoint(&mut c);
                continue;
            }
            let Some(client) = self
                .client
                .for_model(&c.model)
                .and_then(|client| client.with_generation(c.level.as_deref(), c.priority))
            else {
                continue;
            };
            // The original user message is already durable. Do not send it via Action::Send again.
            let mut instructions = String::from(
                "服务重启中断了本轮任务。请继续完成原请求，先核实已有结果，不要盲目重复有副作用的操作（包括更新和重启）。",
            );
            let mut tools = Vec::new();
            for m in c.messages.iter().rev().take(16) {
                if m["role"] != "tool" {
                    break;
                }
                if let Some(name) = m["name"].as_str().filter(|n| {
                    n.len() <= 48 && self.registry.definitions().iter().any(|d| d["name"] == **n)
                }) {
                    let id = m["task"]["execution_id"].as_u64();
                    tools.push(id.map_or_else(
                        || name.to_owned(),
                        |id| format!("{name}(execution_id={id})"),
                    ));
                }
            }
            if !tools.is_empty() {
                tools.reverse();
                instructions.push_str(&format!(
                    "最近的工具调用（不代表成功）：{}。",
                    tools.join(", ")
                ));
            }
            let (tx, rx) = watch::channel(());
            c.requests = 0;
            c.running = Some((next_id(), tx));
            let history = std::mem::take(&mut c.history);
            tokio::spawn(turn(
                client,
                self.clone(),
                chat.clone(),
                history,
                text,
                rx,
                instructions,
            ));
        }
    }

    pub async fn dispatch(self: &Arc<Self>, action: Value) -> Result<Value, String> {
        let mut action =
            serde_json::from_value(action).map_err(|_| "无效的 Harness 请求".to_owned())?;
        if let Action::Workspace { edit, .. } = &mut action {
            self.validate_workspace(edit).await.map_err(str::to_owned)?;
        }
        self.handle(action).map_err(str::to_owned)
    }

    pub fn is_busy(&self) -> bool {
        self.chats
            .lock()
            .unwrap()
            .iter()
            .any(|c| c.lock().unwrap().running.is_some())
            || !self.processes.list().is_empty()
    }
}

#[cfg(test)]
mod instruction_tests {
    use super::*;

    #[test]
    fn chat_uses_general_rules_without_execution_rules() {
        let instructions = turn_instructions(Kind::Chat, "");
        assert!(instructions.starts_with(GENERAL_INSTRUCTIONS));
        assert!(instructions.contains("普通 Chat 对话，无法使用本机工具。"));
        assert!(!instructions.contains(HARNESS_INSTRUCTIONS));
    }

    #[test]
    fn harness_adds_execution_rules_once() {
        let instructions = turn_instructions(Kind::Harness, "恢复任务上下文");
        assert!(instructions.starts_with(GENERAL_INSTRUCTIONS));
        assert_eq!(instructions.matches(HARNESS_INSTRUCTIONS).count(), 1);
        assert!(instructions.ends_with("恢复任务上下文"));
        assert!(!instructions.contains("普通 Chat 对话"));
    }

    #[test]
    fn workspace_context_is_preserved_after_shared_rules() {
        let context = "服务重启续跑。\n工作区：示例。\n项目 AGENTS.md：\n保留项目设计规范。";
        let instructions = turn_instructions(Kind::Harness, context);
        assert_eq!(
            instructions,
            format!("{GENERAL_INSTRUCTIONS}\n{HARNESS_INSTRUCTIONS}\n{context}")
        );
    }
}
