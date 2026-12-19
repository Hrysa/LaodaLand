//! Versioned wire types for workspace agents. Browsers never use device credentials.
use crate::{Conversation, OpenAI, ToolRegistry};
use anyhow::{Context, Result, ensure};
use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::{
    num::NonZeroUsize,
    path::Path,
    sync::{Arc, Mutex},
};

pub const POLL_PATH: &str = "/api/agent/v1/poll";
// Keep directory requests separate from model execution and scoped to the polling device.
#[derive(Clone, Serialize, Deserialize)]
pub struct DirectoryQuery {
    pub id: String,
    pub path: Option<String>,
    pub validate: bool,
}

#[derive(Serialize, Deserialize)]
pub struct DirectoryReply {
    pub id: String,
    pub listing: Option<DirectoryListing>,
}

#[derive(Serialize, Deserialize)]
pub struct DirectoryListing {
    pub path: String,
    pub parent: Option<String>,
    pub selectable: bool,
    pub directories: Vec<Directory>,
}

#[derive(Serialize, Deserialize)]
pub struct Directory {
    pub name: String,
    pub path: String,
}

pub fn valid_workspace_name(name: &str) -> bool {
    !name.trim().is_empty() && name.chars().count() <= 64 && !name.chars().any(char::is_control)
}
pub fn valid_hostname(name: &str) -> bool {
    name.len() <= 255
        && !name.is_empty()
        && !name.chars().any(|c| c.is_control() || c.is_whitespace())
}

#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct PairRequest {
    pub hostname: String,
}

pub const PAIR_REQUEST_PATH: &str = "/api/agent/v1/pair/request";
pub const PAIR_CLAIM_PATH: &str = "/api/agent/v1/pair/claim";
pub const PAIR_TTL: std::time::Duration = std::time::Duration::from_secs(300);

#[derive(Serialize, Deserialize)]
pub struct PairTicket {
    pub code: String,
    pub secret: String,
}

#[derive(Clone, Serialize, Deserialize)]
pub struct PairCredential {
    pub device: String,
    pub token: String,
}

pub fn random_hex<const N: usize>() -> Result<String> {
    let mut bytes = [0; N];
    getrandom::fill(&mut bytes).map_err(|_| anyhow::anyhow!("无法获取系统随机数"))?;
    Ok(bytes.iter().map(|b| format!("{b:02x}")).collect())
}

pub const CONTACT_TIMEOUT: std::time::Duration = std::time::Duration::from_secs(20);

#[derive(Serialize, Deserialize)]
pub struct Job {
    pub run: u64,
    pub root: String,
    pub prompt: String,
    pub history: Vec<Value>,
    pub model: String,
    pub effort: Option<String>,
    pub reasoning: bool,
    pub priority: bool,
    pub window: Option<u64>,
    pub steps: NonZeroUsize,
}

#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Poll {
    pub instance: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub hostname: Option<String>,
    pub directory: Option<DirectoryReply>,
    pub run: Option<u64>,
    pub snapshot: Option<Snapshot>,
}

#[derive(Default, Clone, Serialize, Deserialize)]
pub struct Snapshot {
    pub step: usize,
    pub preview: String,
    pub tools: Vec<ToolEvent>,
    pub outcome: Option<Outcome>,
}

#[derive(Clone, Serialize, Deserialize)]
pub struct ToolEvent {
    pub name: String,
    pub path: String,
    pub error: Option<String>,
}

#[derive(Clone, Serialize, Deserialize)]
#[serde(tag = "status", content = "text", rename_all = "snake_case")]
pub enum Outcome {
    Answer(String),
    Failed(String),
    Stopped,
}

#[derive(Serialize, Deserialize)]
pub struct Reply {
    pub directory: Option<DirectoryQuery>,
    pub job: Option<Job>,
    pub stop: bool,
    pub accepted: bool,
}

#[derive(Deserialize, schemars::JsonSchema)]
#[serde(deny_unknown_fields)]
struct Read {
    path: String,
}

pub async fn execute(
    job: Job,
    root: &Path,
    write_and_shell: bool,
    http: reqwest::Client,
    endpoint: &str,
    token: String,
    snapshot: Arc<Mutex<Snapshot>>,
) -> Result<String> {
    use serde_json::json;
    use std::io::Read as _;
    ensure!(
        root.is_dir() && root.canonicalize()? == root,
        "工作区目录不可用"
    );
    let mut client = OpenAI::new(endpoint, token, job.model)?.with_max_steps(job.steps);
    client.http = http;
    client.effort = job.effort;
    client.reasoning = job.reasoning;
    client.priority = job.priority;
    if let Some(window) = job.window {
        client.context_windows.insert(client.model.clone(), window);
    }
    let progress = snapshot.clone();
    let client = client.on_request(move |step| {
        let mut s = progress.lock().unwrap();
        s.step = step;
        s.preview.clear();
    });
    let mut tools = ToolRegistry::default();
    if write_and_shell {
        tools.register_files(root)?;
        tools.register_shell(
            root,
            if cfg!(windows) {
                crate::Shell::Pwsh
            } else {
                crate::Shell::Bash
            },
        )?;
    } else {
        let root = root.to_owned();
        tools.register(
            "read_file",
            "读取工作区内不超过 64 KiB 的 UTF-8 文本文件，必须使用相对路径。",
            move |args: Read| {
                let path = Path::new(&args.path);
                ensure!(
                    path.components().all(|p| matches!(
                        p,
                        std::path::Component::Normal(_) | std::path::Component::CurDir
                    )),
                    "必须使用工作区内的相对路径"
                );
                let path = root.join(path).canonicalize().context("文件不可用")?;
                ensure!(
                    path.starts_with(&root) && path.is_file(),
                    "只能访问工作区内的文件"
                );
                let mut text = String::new();
                std::fs::File::open(path)?
                    .take(65537)
                    .read_to_string(&mut text)?;
                ensure!(text.len() <= 65536, "文件超过 64 KiB");
                Ok(json!({"content":text}))
            },
        )?;
    }
    let mut history = Conversation {
        transcript: job.history,
        ..Conversation::default()
    };
    let mut instructions = format!(
        "本轮在终端 Agent 的工作区执行。当前目录：{}。",
        root.display()
    );
    let rules = root.join("AGENTS.md");
    if rules
        .canonicalize()
        .is_ok_and(|path| path.starts_with(root) && path.is_file())
    {
        let mut text = String::new();
        if std::fs::File::open(rules)?
            .take(65537)
            .read_to_string(&mut text)
            .is_ok()
            && text.len() <= 65536
        {
            instructions.push_str("\n项目 AGENTS.md：\n");
            instructions.push_str(&text);
        }
    }
    let instructions = crate::server::agent_instructions(&instructions);
    client
        .chat_with_instructions(
            &mut history,
            &instructions,
            &job.prompt,
            &tools,
            |delta| {
                let mut s = snapshot.lock().unwrap();
                if s.preview.len() + delta.len() <= 64 * 1024 {
                    s.preview.push_str(delta);
                }
            },
            |name, path, output| {
                let mut s = snapshot.lock().unwrap();
                s.preview.clear();
                if s.tools.len() < 128 {
                    fn clipped(s: &str) -> String {
                        s.chars().take(256).collect()
                    }
                    s.tools.push(ToolEvent {
                        name: clipped(name),
                        path: clipped(path),
                        error: output["error"].as_str().map(clipped),
                    });
                }
            },
        )
        .await
}
