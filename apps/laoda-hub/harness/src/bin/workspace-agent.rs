use anyhow::{Context, Result, ensure};
use clap::{Parser, Subcommand};
use laoda_hub_harness::agent::{
    self, Directory, DirectoryListing, DirectoryQuery, DirectoryReply, Outcome, Poll, Reply,
    Snapshot,
};
use reqwest::header::{HeaderMap, HeaderValue};
use serde::{Deserialize, Serialize};
use std::{
    fs::{self, File},
    io::Read,
    path::{Path, PathBuf},
    sync::{Arc, Mutex},
    time::{Duration, Instant},
};

#[derive(Parser)]
#[command(about = "连接中枢并在本机运行工作区任务")]
struct Args {
    #[arg(long, global = true)]
    config: Option<PathBuf>,
    #[command(subcommand)]
    command: Option<Command>,
}

#[derive(Subcommand)]
enum Command {
    /// 申请接入中枢，不登记工作区
    Init {
        hub: String,
        /// 中枢私有 CA 或自签证书的公开 PEM 文件
        #[arg(long)]
        ca: Option<PathBuf>,
    },
}

#[derive(Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
struct Config {
    hub: String,
    device: String,
    token: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    ca: Option<PathBuf>,
    #[serde(skip_serializing_if = "Option::is_none")]
    browse_root: Option<PathBuf>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    writable_roots: Vec<PathBuf>,
}
struct Running {
    run: u64,
    task: tokio::task::JoinHandle<()>,
    snapshot: Arc<Mutex<Snapshot>>,
}

#[tokio::main(flavor = "current_thread")]
async fn main() -> Result<()> {
    let args = Args::parse();
    if let Some(Command::Init { hub, ca }) = args.command {
        ensure!(
            args.config.is_none(),
            "init 自动写入默认配置路径，不接受 --config"
        );
        return init(hub, ca).await;
    }
    let path = match args.config {
        Some(path) => path,
        None => laoda_paths::file("workspace-agent.json")?,
    }
    .canonicalize()
    .context("无法打开 Agent 配置文件；请先运行 workspace-agent init <Hub 地址>")?;
    let config = load_config(&path)?;
    let hub = hub_url(&config.hub)?;
    let browser = Arc::new(Browser::new(
        path,
        config.browse_root,
        config.writable_roots,
    )?);
    let instance = agent::random_hex::<16>()?;
    let hostname = local_hostname();
    let mut headers = HeaderMap::new();
    headers.insert("x-laoda-agent", HeaderValue::from_str(&config.device)?);
    headers.insert("x-laoda-agent-instance", HeaderValue::from_str(&instance)?);
    let http = client(config.ca.as_deref())?
        .default_headers(headers)
        .build()?;
    let poll_url = hub.join(agent::POLL_PATH)?;
    let mut running: Option<Running> = None;
    let mut last_seen = Instant::now();
    let mut status = "";
    let mut browsing: Option<tokio::task::JoinHandle<DirectoryReply>> = None;
    loop {
        let directory = if browsing.as_ref().is_some_and(|task| task.is_finished()) {
            browsing.take().unwrap().await.ok()
        } else {
            None
        };
        let response = async {
            http.post(poll_url.clone())
                .bearer_auth(&config.token)
                .timeout(Duration::from_secs(4))
                .json(&Poll {
                    instance: instance.clone(),
                    hostname: hostname.clone(),
                    directory,
                    run: running.as_ref().map(|r| r.run),
                    snapshot: running.as_ref().map(|r| r.snapshot.lock().unwrap().clone()),
                })
                .send()
                .await?
                .error_for_status()?
                .json::<Reply>()
                .await
        }
        .await;
        let detail = match &response {
            Ok(_) => "已连接中枢",
            Err(e) if e.status().is_some_and(|s| s.as_u16() == 401) => "中枢未接受设备凭据",
            Err(e) if e.status().is_some_and(|s| s.as_u16() == 409) => "同一设备已有另一个在线实例",
            Err(_) => "无法连接中枢，正在重试",
        };
        if detail != status {
            eprintln!("{detail}");
            status = detail;
        }
        if let Ok(reply) = response {
            last_seen = Instant::now();
            if let Some(query) = reply.directory.filter(|_| browsing.is_none()) {
                let browser = browser.clone();
                browsing = Some(tokio::task::spawn_blocking(move || {
                    let listing = browser.list(&query).ok();
                    DirectoryReply {
                        id: query.id,
                        listing,
                    }
                }));
            }
            if reply.stop || reply.accepted {
                if let Some(r) = running.as_ref().filter(|r| !r.task.is_finished()) {
                    r.task.abort();
                    r.snapshot
                        .lock()
                        .unwrap()
                        .outcome
                        .get_or_insert(Outcome::Stopped);
                }
                if reply.accepted {
                    running = None;
                }
            }
            if let Some(job) = reply.job.filter(|_| running.is_none()) {
                let run = job.run;
                let snapshot = Arc::new(Mutex::new(Snapshot::default()));
                let report = snapshot.clone();
                let endpoint = hub.join(&format!("/api/agent/v1/{run}"))?.to_string();
                let browser = browser.clone();
                let model_http = http.clone();
                let token = config.token.clone();
                let task = tokio::spawn(async move {
                    let ws = browser.workspace(Path::new(&job.root));
                    let outcome = match ws {
                        Ok((root, write)) => match agent::execute(
                            job,
                            &root,
                            write,
                            model_http,
                            &endpoint,
                            token,
                            report.clone(),
                        )
                        .await
                        {
                            Ok(answer) if answer.len() <= 512 * 1024 => Outcome::Answer(answer),
                            Ok(_) => Outcome::Failed("模型回复超过 512 KiB".into()),
                            Err(_) => Outcome::Failed(
                                "终端任务失败：请检查工作区、模型服务和连接状态。".into(),
                            ),
                        },
                        Err(_) => {
                            Outcome::Failed("工作区目录已变化、不可访问或未获终端授权".into())
                        }
                    };
                    report.lock().unwrap().outcome = Some(outcome);
                });
                running = Some(Running {
                    run,
                    task,
                    snapshot,
                });
            }
        } else if last_seen.elapsed() >= agent::CONTACT_TIMEOUT {
            if let Some(r) = running.as_ref().filter(|r| !r.task.is_finished()) {
                r.task.abort();
                r.snapshot.lock().unwrap().outcome = Some(Outcome::Failed(
                    "Agent 与中枢失联；已请求停止，已执行操作不会撤销。".into(),
                ));
            }
        }
        tokio::time::sleep(Duration::from_millis(if running.is_some() {
            350
        } else {
            1000
        }))
        .await;
    }
}

fn load_config(path: &Path) -> Result<Config> {
    let file = File::open(path).context("无法打开 Agent 配置文件")?;
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        ensure!(
            file.metadata()?.permissions().mode() & 0o077 == 0,
            "配置文件必须为私有（0600）"
        );
    }
    let config: Config = serde_json::from_reader(file.take(128 * 1024))
        .map_err(|_| anyhow::anyhow!("Agent 配置格式无效"))?;
    ensure!(
        config.token.len() == 64 && config.token.bytes().all(|b| b.is_ascii_hexdigit()),
        "无效的设备密钥"
    );
    Ok(config)
}

struct Browser {
    root: PathBuf,
    config: PathBuf,
    data: PathBuf,
    writable: Vec<PathBuf>,
}

impl Browser {
    fn new(config: PathBuf, browse_root: Option<PathBuf>, writable: Vec<PathBuf>) -> Result<Self> {
        let root = browse_root.map_or_else(laoda_paths::home, Ok)?;
        ensure!(root.is_absolute(), "browse_root 必须是绝对目录");
        let root = root.canonicalize().context("无法打开 Agent 浏览根目录")?;
        ensure!(root.is_dir(), "Agent 浏览根目录不可用");
        let data = laoda_paths::file("workspace-agent.json")?;
        let data = data.parent().context("无效的 Agent 数据目录")?;
        let data = data.canonicalize().unwrap_or_else(|_| data.to_owned());
        let mut browser = Self {
            root,
            config,
            data,
            writable: vec![],
        };
        for path in writable {
            let path = browser.directory(&path)?;
            ensure!(browser.selectable(&path), "不能授权此目录写入或执行 Shell");
            browser.writable.push(path);
        }
        Ok(browser)
    }

    fn visible(&self, path: &Path) -> bool {
        !path.starts_with(&self.data)
            && path.strip_prefix(&self.root).is_ok_and(|relative| {
                relative.iter().all(|part| {
                    part.to_str()
                        .is_some_and(|s| !s.starts_with('.') && !s.chars().any(char::is_control))
                })
            })
    }

    fn selectable(&self, path: &Path) -> bool {
        self.visible(path) && !self.config.starts_with(path) && !self.data.starts_with(path)
    }

    fn directory(&self, path: &Path) -> Result<PathBuf> {
        ensure!(path.is_absolute(), "必须使用终端绝对路径");
        let path = path.canonicalize()?;
        ensure!(
            path.is_dir() && self.visible(&path) && wire_path(&path).is_some(),
            "目录不在浏览范围内"
        );
        Ok(path)
    }

    fn workspace(&self, path: &Path) -> Result<(PathBuf, bool)> {
        let root = self.directory(path)?;
        ensure!(
            root == path && self.selectable(&root),
            "工作区目录已变化或不可选用"
        );
        let write = self.writable.contains(&root);
        Ok((root, write))
    }

    fn list(&self, query: &DirectoryQuery) -> Result<DirectoryListing> {
        let path = self.directory(query.path.as_deref().map_or(self.root.as_path(), Path::new))?;
        let selectable = self.selectable(&path);
        let mut directories = vec![];
        if query.validate {
            ensure!(selectable, "此目录不能用作工作区");
            fs::read_dir(&path)?;
        } else {
            for entry in fs::read_dir(&path)?.flatten().take(4096) {
                let child = entry.path();
                if entry.file_type().is_ok_and(|kind| kind.is_dir())
                    && self.visible(&child)
                    && let (Some(path), Ok(name)) =
                        (wire_path(&child), entry.file_name().into_string())
                {
                    directories.push(Directory { path, name });
                    if directories.len() >= 128 {
                        break;
                    }
                }
            }
            directories.sort_unstable_by(|a, b| a.name.cmp(&b.name));
        }
        Ok(DirectoryListing {
            path: wire_path(&path).context("无效的目录路径")?,
            parent: path
                .parent()
                .filter(|p| self.visible(p))
                .and_then(wire_path),
            selectable,
            directories,
        })
    }
}

fn wire_path(path: &Path) -> Option<String> {
    path.to_str()
        .filter(|s| s.len() <= 4096 && !s.chars().any(char::is_control))
        .map(str::to_owned)
}

fn hub_url(address: &str) -> Result<reqwest::Url> {
    let hub = reqwest::Url::parse(address).context("无效的 Hub 地址")?;
    ensure!(
        hub.scheme() == "https"
            && hub.host().is_some()
            && hub.path() == "/"
            && hub.username().is_empty()
            && hub.password().is_none()
            && hub.fragment().is_none()
            && hub.query().is_none(),
        "hub 必须是 HTTPS 源地址，不能携带路径、参数或凭据"
    );
    Ok(hub)
}

fn client(ca: Option<&std::path::Path>) -> Result<reqwest::ClientBuilder> {
    let mut http = reqwest::Client::builder()
        .https_only(true)
        .redirect(reqwest::redirect::Policy::none())
        .connect_timeout(Duration::from_secs(5))
        .timeout(Duration::from_secs(120));
    if let Some(ca) = ca {
        let pem = std::fs::read(ca).context("无法读取 Hub CA 文件")?;
        http = http.add_root_certificate(reqwest::Certificate::from_pem(&pem)?);
    }
    Ok(http)
}

#[cfg(unix)]
fn system_hostname() -> Option<String> {
    let mut buf = [0u8; 256];
    // `buf` is writable for the full length passed to gethostname.
    if unsafe { libc::gethostname(buf.as_mut_ptr().cast(), buf.len()) } != 0 {
        return None;
    }
    let end = buf.iter().position(|&b| b == 0)?;
    String::from_utf8(buf[..end].to_vec()).ok()
}

#[cfg(windows)]
fn system_hostname() -> Option<String> {
    std::env::var("COMPUTERNAME").ok()
}

fn local_hostname() -> Option<String> {
    system_hostname().filter(|name| agent::valid_hostname(name))
}

async fn init(address: String, ca: Option<PathBuf>) -> Result<()> {
    let hub = hub_url(&address)?;
    let hostname = local_hostname().context("无法读取此终端的主机名")?;
    let ca = ca
        .map(|path| path.canonicalize())
        .transpose()
        .context("无法打开 Hub CA 文件")?;
    let directory = laoda_paths::data_dir()?;
    laoda_paths::ensure_private_dir(&directory)?;
    let directory = directory.canonicalize()?;
    let path = directory.join("workspace-agent.json");
    match path.symlink_metadata() {
        Ok(_) => anyhow::bail!("配置已存在，不会覆盖：{}", path.display()),
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => (),
        Err(error) => return Err(error).context("无法检查 Agent 配置文件"),
    }
    let mut file =
        tempfile::NamedTempFile::new_in(directory).context("无法创建私有 Agent 配置文件")?;
    let http = client(ca.as_deref())?
        .timeout(Duration::from_secs(8))
        .build()?;
    let response = http
        .post(hub.join(agent::PAIR_REQUEST_PATH)?)
        .json(&agent::PairRequest { hostname })
        .send()
        .await
        .context("无法连接中枢，请检查 HTTPS 地址和证书")?;
    ensure!(
        response.status() == reqwest::StatusCode::OK,
        "中枢未接受配对申请（{}）",
        response.status()
    );
    let ticket: agent::PairTicket = response.json().await.context("中枢返回的配对申请无效")?;
    ensure!(
        ticket.code.len() == 12 && ticket.code.bytes().all(|c| c.is_ascii_hexdigit()),
        "无效的配对码"
    );
    eprintln!("配对码：{}", ticket.code);
    eprintln!("在中枢「模块设置 → 工作区设备」输入配对码（5 分钟内有效）。");
    let claim = hub.join(agent::PAIR_CLAIM_PATH)?;
    let credential = tokio::time::timeout(agent::PAIR_TTL, async {
        loop {
            if let Ok(response) = http.post(claim.clone()).json(&ticket).send().await {
                match response.status() {
                    reqwest::StatusCode::OK => {
                        break Ok::<agent::PairCredential, anyhow::Error>(response.json().await?);
                    }
                    reqwest::StatusCode::NOT_FOUND => {
                        anyhow::bail!("配对申请已过期或中枢已重启，请重新运行 init")
                    }
                    reqwest::StatusCode::ACCEPTED => (),
                    status if status.is_server_error() => (),
                    status => anyhow::bail!("无法领取中枢凭证（{status}）"),
                }
            }
            tokio::time::sleep(Duration::from_secs(1)).await;
        }
    })
    .await
    .context("等待中枢批准超时，请重新运行 init")??;
    ensure!(
        credential.token.len() == 64 && credential.token.bytes().all(|c| c.is_ascii_hexdigit()),
        "中枢返回的设备凭证无效"
    );
    serde_json::to_writer_pretty(
        file.as_file_mut(),
        &Config {
            hub: hub.to_string(),
            device: credential.device,
            token: credential.token,
            ca,
            browse_root: None,
            writable_roots: vec![],
        },
    )?;
    file.as_file().sync_all()?;
    file.persist_noclobber(&path)
        .map_err(|error| error.error)
        .context("无法保存 Agent 配置文件")?;
    eprintln!(
        "配对成功，配置已写入 {}。运行 workspace-agent 启动。",
        path.display()
    );
    Ok(())
}
