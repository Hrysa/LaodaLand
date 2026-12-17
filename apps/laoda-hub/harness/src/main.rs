use anyhow::{Context, Result, ensure};
use clap::Parser;
use laoda_hub_harness::{Conversation, OpenAI, ToolRegistry};
use std::{
    env,
    io::{self, IsTerminal, Write},
    path::PathBuf,
};

#[derive(Parser)]
#[command(about = "Harness 单次任务；Web 界面由 laoda-hub 提供")]
struct Args {
    /// 配置文件路径，默认读取 ~/.laoda/models.json
    #[arg(long)]
    config: Option<PathBuf>,
    /// providers 中的名称，只有一个时可省略
    #[arg(long)]
    provider: Option<String>,
    /// models 中的模型 ID，默认使用第一项
    #[arg(long)]
    model: Option<String>,
    /// 纯聊天模式，不注册任何本地工具
    #[arg(long)]
    no_tools: bool,
    /// 每条消息的模型请求上限，最后一次用于回答
    #[arg(long, default_value_t = laoda_hub_harness::DEFAULT_MAX_STEPS)]
    max_steps: std::num::NonZeroUsize,
    /// 单次任务的指令
    #[arg(num_args = 0..)]
    prompt: Vec<String>,
}

impl Args {
    fn client(&self) -> Result<OpenAI> {
        let default_path = laoda_paths::file("models.json")?;
        let path = self.config.as_deref().unwrap_or(&default_path);
        if self.config.is_some() || self.provider.is_some() || path.try_exists()? {
            return OpenAI::from_config(path, self.provider.as_deref(), self.model.as_deref());
        }
        OpenAI::new(
            &env::var("OPENAI_BASE_URL").unwrap_or_else(|_| "https://api.openai.com/v1".into()),
            env::var("OPENAI_API_KEY").context("请配置 models.json 或设置 OPENAI_API_KEY")?,
            self.model
                .clone()
                .or_else(|| env::var("OPENAI_MODEL").ok())
                .unwrap_or_else(|| "gpt-5-mini".into()),
        )
    }
}

#[tokio::main(flavor = "current_thread")]
async fn main() -> Result<()> {
    let args = Args::parse();
    let client = args.client()?.with_max_steps(args.max_steps);
    let mut tools = ToolRegistry::default();
    if !args.no_tools {
        let base_dir = laoda_paths::files_dir()?;
        tools.register_files(&base_dir)?;
        let shell = if cfg!(windows) {
            laoda_hub_harness::Shell::Pwsh
        } else {
            laoda_hub_harness::Shell::Bash
        };
        tools.register_shell(&base_dir, shell)?;
        eprintln!(
            "已启用 {}：模型可直接执行本机命令，使用实际文件路径。",
            shell.name()
        );
    }
    let prompt = args.prompt.join(" ");
    ensure!(!prompt.trim().is_empty(), "用法：harness \"你的问题\"");
    let mut streamed = String::new();
    let interactive = io::stdout().is_terminal();
    let answer = client
        .chat_with_tools(
            &mut Conversation::default(),
            &prompt,
            &tools,
            |delta| {
                if interactive {
                    print!("{delta}");
                    let _ = io::stdout().flush();
                    streamed.push_str(delta);
                }
            },
            |name, path, output| {
                eprintln!(
                    "[{name}] {path:?} {}",
                    output["error"].as_str().unwrap_or("OK")
                );
            },
        )
        .await?;
    if streamed.ends_with(&answer) {
        println!();
    } else {
        println!("{answer}");
    }
    Ok(())
}
