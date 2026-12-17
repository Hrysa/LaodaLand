mod sessions;

use crate::{Conversation, OpenAI, ToolRegistry};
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
    processes: Arc<crate::tools::Processes>,
    registry: Arc<ToolRegistry>,
    client: OpenAI,
    store: sessions::Store,
    chats: Mutex<Vec<Shared>>,
}

#[derive(Default, Serialize, Deserialize)]
struct Chat {
    id: u64,
    model: String,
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
    Send {
        id: Option<u64>,
        text: String,
        model: Option<String>,
        level: Option<String>,
        #[serde(default)]
        priority: bool,
    },
    SetModel {
        id: u64,
        model: String,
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
        let selected = match action {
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
                    if let Err(error) = self.store.save(&mut c) {
                        c.model = previous;
                        c.estimated = estimated;
                        return Err(Self::storage_error(error));
                    }
                }
                drop(c);
                Some(chat)
            }
            Action::Send {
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
                let (history, client) = {
                    let mut c = chat.lock().unwrap();
                    if c.running.is_some() {
                        return Err("当前对话正在生成回复");
                    }
                    let client = self
                        .client
                        .for_model(model.as_deref().unwrap_or(&c.model))
                        .ok_or("模型未配置或不支持文本输入")?
                        .with_generation(level.as_deref(), priority)
                        .ok_or("该模型不支持此推理深度")?;
                    let previous = std::mem::replace(&mut c.model, client.model().to_owned());
                    if !manual {
                        c.messages.push(json!({"role":"user","text":text}));
                    }
                    let old_order = std::mem::replace(&mut c.order, order);
                    let old_requests = std::mem::take(&mut c.requests);
                    if let Err(error) = self.store.save(&mut c) {
                        c.model = previous;
                        c.order = old_order;
                        c.requests = old_requests;
                        if !manual {
                            c.messages.pop();
                        }
                        return Err(Self::storage_error(error));
                    }
                    c.compacting = manual;
                    c.running = Some((next_id(), tx));
                    (std::mem::take(&mut c.history), client)
                };
                chats.retain(|item| !Arc::ptr_eq(item, &chat));
                chats.insert(0, chat.clone());
                tokio::spawn(turn(
                    client,
                    self.clone(),
                    chat.clone(),
                    history,
                    text,
                    rx,
                    String::new(),
                ));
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
                json!({"id":c.id,"title":c.title,"busy":c.running.is_some()})
            })
            .collect();
        let current = selected.map(|chat| {
            let c = chat.lock().unwrap();
            let offset=c.messages.len().saturating_sub(50);
            json!({"id":c.id,"title":c.title,"model":c.model,"messages":&c.messages[offset..],"offset":offset,"before":c.base,"compacting":c.compacting,"estimate":c.estimated,"preview":c.preview,
                "context_tokens":c.last_usage.as_ref().filter(|(model,_)| model == &c.model).map(|(_,tokens)| *tokens),"requests":c.requests,"max_steps":self.client.max_steps(),
                "run":c.running.as_ref().map(|r| r.0)})
        });
        Ok(json!({"files":!self.registry.definitions().is_empty(),
                "processes":self.processes.list(),"shell":self.registry.shell().map(crate::Shell::name),
                "unsaved":unsaved,"model":self.client.model(),"models":self.client.models(),"levels":self.client.levels(),"context_windows":self.client.context_windows(),"provider":self.client.provider(),"chats":list,"current":current}))
    }
}

fn compact_focus(text: &str) -> Option<&str> {
    let rest = text.strip_prefix("/compact")?;
    (rest.is_empty() || rest.starts_with(char::is_whitespace)).then(|| rest.trim())
}

const GENERAL_INSTRUCTIONS: &str = "目标明确、已获授权且风险低的任务，直接做到可验证的结果，不反复确认，也不把能完成的步骤留给用户。细节有合理默认值就自行选择；仅当歧义会实质影响结果、授权不明或操作有重大风险时，针对关键点提问。用户只要求讨论或检查时，不擅自修改。
优先用满足当前需求的最简单方案。不要为假想需求预建抽象、配置、兜底或兼容层。保留必要的安全边界和错误处理，按改动范围和实际风险选择验证，复用已有证据，避免重复检查。回复先说结果，只补充影响用户判断的依据、限制或下一步。
处理项目任务时，先查阅项目根目录及目标目录路径上适用的 AGENTS.md，遵循其中的项目约定。";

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
    let session = chat.lock().unwrap().id;
    let target = chat.clone();
    let storage = app.clone();
    let scoped = app.processes.scoped(&app.registry, session, move |task| {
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
    });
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
        let instructions = format!("{GENERAL_INSTRUCTIONS}\n{instructions}");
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
        json!({"role":"error","text":"无法初始化进程管理工具"})
    };
    let mut c = chat.lock().unwrap();
    c.compacting = false;
    c.history = history;
    c.preview.clear();
    c.running = None;
    if !result.is_null() {
        c.messages.push(result);
        app.checkpoint(&mut c);
    }
}

impl Service {
    pub fn open(
        client: OpenAI,
        registry: ToolRegistry,
        base_dir: std::path::PathBuf,
        sessions_path: Option<std::path::PathBuf>,
    ) -> Result<Arc<Self>> {
        let (store, chats) = sessions::Store::open(sessions_path, &client)?;
        let app = Arc::new(Self {
            processes: Arc::new(crate::tools::Processes::new(
                base_dir.clone(),
                store.directory.join("executions"),
            )),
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
            let Some(client) = self.client.for_model(&c.model) else {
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

    pub fn dispatch(self: &Arc<Self>, action: Value) -> Result<Value, String> {
        let action =
            serde_json::from_value(action).map_err(|_| "无效的 Harness 请求".to_owned())?;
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
