use crate::{MAX_BODY, Options};
use anyhow::{Context, Result, bail, ensure};
use base64::{Engine, engine::general_purpose::URL_SAFE_NO_PAD};
use reqwest::{
    Client, Method, Response, Url,
    header::{HeaderMap, HeaderName, HeaderValue},
};
use serde_json::{Value, json};
use std::{
    path::{Path, PathBuf},
    sync::Arc,
    time::{Duration, Instant, SystemTime, UNIX_EPOCH},
};
use tokio::{
    io::{AsyncBufReadExt, AsyncWriteExt, BufReader},
    process::Command,
    sync::Mutex,
};

pub struct Host {
    pub options: Options,
    pub config: Value,
    provider: Value,
    name: String,
    client: Client,
    refresh: Mutex<Option<Instant>>,
    command_token: Mutex<Option<(Instant, String)>>,
}

struct Credentials {
    base: Url,
    headers: HeaderMap,
    chatgpt: bool,
}

impl Host {
    pub async fn load(mut options: Options) -> Result<Arc<Self>> {
        ensure!(
            (1..=3600).contains(&options.timeout_seconds),
            "上游超时应在 1–3600 秒之间"
        );
        // Resolve only the running proxy's copy. Keep an empty setting portable.
        if options.codex_home.as_os_str().is_empty() {
            options.codex_home = user_home()?.join(".codex");
        }
        let mut config = read_config(&options.codex_home.join("config.toml")).await?;
        if let Some(profile) = options
            .profile
            .as_deref()
            .or_else(|| config["profile"].as_str())
        {
            ensure!(
                !profile.is_empty()
                    && !profile.contains(['/', '\\'])
                    && profile != "."
                    && profile != "..",
                "无效的 profile"
            );
            let file = options.codex_home.join(format!("{profile}.config.toml"));
            let overlay = if file.try_exists()? {
                read_config(&file).await?
            } else {
                config["profiles"][profile]
                    .as_object()
                    .context("找不到指定的 profile")?;
                config["profiles"][profile].clone()
            };
            merge(&mut config, overlay);
        }
        let name = config["model_provider"]
            .as_str()
            .unwrap_or("openai")
            .to_owned();
        let provider = config["model_providers"][&name].clone();
        ensure!(
            name == "openai" || provider.is_object(),
            "找不到配置的模型提供商"
        );
        ensure!(
            provider["wire_api"].as_str().unwrap_or("responses") == "responses",
            "仅支持 Responses 提供商"
        );
        let mut builder = Client::builder()
            .connect_timeout(Duration::from_secs(10))
            .read_timeout(Duration::from_secs(options.timeout_seconds))
            .redirect(reqwest::redirect::Policy::none())
            .retry(reqwest::retry::never());
        if let Some(path) = std::env::var_os("CODEX_CA_CERTIFICATE") {
            let pem = tokio::fs::read(path).await.context("无法读取自定义 CA")?;
            for cert in reqwest::Certificate::from_pem_bundle(&pem)? {
                builder = builder.add_root_certificate(cert);
            }
        }
        Ok(Arc::new(Self {
            options,
            config,
            provider,
            name,
            client: builder.build()?,
            refresh: Mutex::new(None),
            command_token: Mutex::new(None),
        }))
    }

    async fn credentials(&self) -> Result<Credentials> {
        let p = &self.provider;
        let mut headers = HeaderMap::new();
        if let Some(values) = p["http_headers"].as_object() {
            for (name, value) in values {
                insert(
                    &mut headers,
                    name,
                    value.as_str().context("无效的上游请求头")?,
                )?;
            }
        }
        if let Some(values) = p["env_http_headers"].as_object() {
            for (name, env) in values {
                if let Some(value) = env.as_str().and_then(|s| std::env::var(s).ok()) {
                    insert(&mut headers, name, &value)?;
                }
            }
        }
        let mut chatgpt = false;
        let token = if let Some(env) = p["env_key"].as_str() {
            Some(std::env::var(env).context("请设置提供商所需的密钥环境变量")?)
        } else if let Some(token) = p["experimental_bearer_token"].as_str() {
            Some(token.to_owned())
        } else if let Some(auth) = p.get("auth") {
            let mut cached = self.command_token.lock().await;
            let interval = auth["refresh_interval_ms"].as_u64().unwrap_or(300000);
            if cached.as_ref().is_none_or(|(time, _)| {
                interval > 0 && time.elapsed().as_millis() >= interval as u128
            }) {
                let mut cmd = Command::new(auth["command"].as_str().context("缺少凭据命令")?);
                if let Some(args) = auth["args"].as_array() {
                    for arg in args {
                        cmd.arg(arg.as_str().context("无效的凭据命令参数")?);
                    }
                }
                cmd.kill_on_drop(true).stdin(std::process::Stdio::null());
                let output = tokio::time::timeout(
                    Duration::from_millis(auth["timeout_ms"].as_u64().unwrap_or(5000)),
                    cmd.output(),
                )
                .await
                .context("凭据命令超时")??;
                ensure!(
                    output.status.success() && output.stdout.len() <= 65536,
                    "凭据命令失败"
                );
                let token = String::from_utf8(output.stdout)?.trim().to_owned();
                ensure!(!token.is_empty(), "凭据命令未返回令牌");
                *cached = Some((Instant::now(), token));
            }
            cached.as_ref().map(|(_, s)| s.clone())
        } else if self.name == "openai" || p["requires_openai_auth"] == true {
            let auth: Value = match tokio::fs::read(self.options.codex_home.join("auth.json")).await
            {
                Ok(raw) => serde_json::from_slice(&raw).context("无法读取 Codex 登录")?,
                Err(e) if e.kind() == std::io::ErrorKind::NotFound => json!({}),
                Err(_) => bail!("无法读取 Codex 登录文件"),
            };
            let mode = auth["auth_mode"].as_str();
            chatgpt = matches!(mode, Some("chatgpt" | "chatgptAuthTokens"))
                || mode.is_none() && auth["tokens"]["access_token"].is_string();
            Some(if chatgpt {
                if let Some(id) = auth["tokens"]["account_id"].as_str() {
                    insert(&mut headers, "chatgpt-account-id", id)?;
                }
                auth["tokens"]["access_token"]
                    .as_str()
                    .context("Codex 登录缺少令牌")?
                    .to_owned()
            } else {
                std::env::var("OPENAI_API_KEY")
                    .ok()
                    .or_else(|| auth["OPENAI_API_KEY"].as_str().map(str::to_owned))
                    .context("Codex 登录缺少 API Key")?
            })
        } else {
            None
        };
        if let Some(token) = token {
            ensure!(!token.is_empty(), "上游密钥为空");
            insert(&mut headers, "authorization", &format!("Bearer {token}"))?;
        }
        let base = if let Some(base) = p["base_url"].as_str() {
            base.to_owned()
        } else if chatgpt {
            let base = self.config["chatgpt_base_url"]
                .as_str()
                .unwrap_or("https://chatgpt.com/backend-api")
                .trim_end_matches('/');
            if base.ends_with("/codex") {
                base.to_owned()
            } else {
                format!("{base}/codex")
            }
        } else {
            self.config["openai_base_url"]
                .as_str()
                .map(str::to_owned)
                .or_else(|| std::env::var("OPENAI_BASE_URL").ok())
                .unwrap_or_else(|| "https://api.openai.com/v1".into())
        };
        let base = Url::parse(&base).context("无效的上游地址")?;
        ensure!(
            matches!(base.scheme(), "http" | "https")
                && base.host().is_some()
                && base.username().is_empty()
                && base.password().is_none()
                && base.fragment().is_none(),
            "上游地址必须为不含凭据的 HTTP(S) URL"
        );
        Ok(Credentials {
            base,
            headers,
            chatgpt,
        })
    }

    pub async fn request(
        &self,
        method: Method,
        path: &str,
        query: Option<&str>,
        headers: &HeaderMap,
        body: &[u8],
    ) -> Result<Response> {
        let mut credentials = self.credentials().await?;
        if credentials.chatgpt && expired(&credentials.headers) {
            self.refresh_login(&credentials.headers).await?;
            credentials = self.credentials().await?;
        }
        for attempt in 0..2 {
            let mut url = credentials.base.clone();
            url.set_path(&format!(
                "{}/{}",
                credentials.base.path().trim_end_matches('/'),
                path.trim_start_matches('/')
            ));
            if let Some(query) = query {
                let parsed = Url::parse(&format!("http://localhost/?{query}"))?;
                let mut pairs = url.query_pairs_mut();
                for (k, v) in parsed.query_pairs() {
                    if self.provider["query_params"].get(k.as_ref()).is_none() {
                        pairs.append_pair(&k, &v);
                    }
                }
            }
            if let Some(params) = self.provider["query_params"].as_object() {
                for (k, v) in params {
                    url.query_pairs_mut()
                        .append_pair(k, v.as_str().context("上游查询参数必须为字符串")?);
                }
            }
            let mut outgoing = crate::safe_headers(headers);
            for (name, value) in &credentials.headers {
                outgoing.insert(name.clone(), value.clone());
            }
            outgoing.insert("accept-encoding", HeaderValue::from_static("gzip, deflate"));
            let authorization = credentials.headers.clone();
            let response = self
                .client
                .request(method.clone(), url)
                .headers(outgoing)
                .body(body.to_vec())
                .send()
                .await
                .map_err(|_| anyhow::anyhow!("上游连接失败，请检查地址、网络和 CA 配置"))?;
            if response.status() == 401 && attempt == 0 {
                if credentials.chatgpt {
                    self.refresh_login(&authorization).await?;
                } else if self.provider.get("auth").is_some() {
                    *self.command_token.lock().await = None;
                } else {
                    return Ok(response);
                }
                credentials = self.credentials().await?;
            } else {
                return Ok(response);
            }
        }
        bail!("上游认证失败")
    }

    async fn refresh_login(&self, previous: &HeaderMap) -> Result<()> {
        let mut last = self.refresh.lock().await;
        let current = self.credentials().await?;
        if !current.chatgpt || current.headers.get("authorization") != previous.get("authorization")
        {
            return Ok(());
        }
        ensure!(
            last.is_none_or(|time| time.elapsed() >= Duration::from_secs(30)),
            "登录续期未恢复访问，请在本机重新登录 Codex"
        );
        *last = Some(Instant::now());
        let mut process = Command::new(&self.options.codex_bin)
            .args(["app-server", "-c", "cli_auth_credentials_store=\"file\""])
            .env("CODEX_HOME", &self.options.codex_home)
            .stdin(std::process::Stdio::piped())
            .stdout(std::process::Stdio::piped())
            .stderr(std::process::Stdio::null())
            .kill_on_drop(true)
            .spawn()
            .context("无法启动 Codex 登录续期")?;
        let mut stdin = process.stdin.take().unwrap();
        let mut lines = BufReader::new(process.stdout.take().unwrap()).lines();
        let result = tokio::time::timeout(Duration::from_secs(30), async {
            for message in [json!({"id":1,"method":"initialize","params":{"clientInfo":{"name":"laoda_hub_proxy","version":"0.1.0"}}}), json!({"id":2,"method":"account/read","params":{"refreshToken":true}})] {
                let id = message["id"].clone();
                stdin.write_all(format!("{message}\n").as_bytes()).await?;
                stdin.flush().await?;
                loop {
                    let line = lines.next_line().await?.context("Codex 登录续期已断开")?;
                    ensure!(line.len() <= MAX_BODY, "Codex 登录响应过大");
                    if let Ok(value) = serde_json::from_str::<Value>(&line) && value["id"] == id {
                        ensure!(value.get("error").is_none(), "Codex 登录续期失败"); break;
                    }
                }
                if id == 1 { stdin.write_all(b"{\"method\":\"initialized\",\"params\":{}}\n").await?; }
            }
            Ok::<_, anyhow::Error>(())
        }).await;
        let _ = process.kill().await;
        result.context("Codex 登录续期超时")?
    }

    pub async fn catalog(&self, query: Option<&str>) -> Result<Value> {
        let configured = self.config["model_catalog_json"].as_str();
        let path = configured
            .map(|s| expand_path(s, &self.options.codex_home))
            .transpose()?
            .unwrap_or_else(|| self.options.codex_home.join("models_cache.json"));
        if let Ok(bytes) = tokio::fs::read(&path).await
            && bytes.len() <= MAX_BODY
            && let Ok(value) = serde_json::from_slice::<Value>(&bytes)
            && let Ok(catalog) = native_catalog(value)
        {
            return Ok(catalog);
        }
        ensure!(configured.is_none(), "配置的模型目录不可用或格式无效");
        let mut filtered = Url::parse("http://localhost/")?;
        if let Some(query) = query {
            let source = Url::parse(&format!("http://localhost/?{query}"))?;
            for (k, v) in source.query_pairs() {
                if k == "client_version" {
                    filtered.query_pairs_mut().append_pair(&k, &v);
                }
            }
        }
        let response = self
            .request(
                Method::GET,
                "models",
                filtered.query(),
                &HeaderMap::new(),
                &[],
            )
            .await?;
        ensure!(response.status().is_success(), "上游模型目录不可用");
        native_catalog(serde_json::from_slice(
            &crate::read_bounded(response).await?,
        )?)
    }
}

pub fn native_catalog(value: Value) -> Result<Value> {
    let models = value["models"]
        .as_array()
        .context("需要原生 Codex 模型目录")?;
    ensure!(
        !models.is_empty() && models.iter().all(|m| m["slug"].is_string()),
        "模型目录格式无效"
    );
    Ok(json!({"models":models}))
}

async fn read_config(path: &Path) -> Result<Value> {
    match tokio::fs::read_to_string(path).await {
        Ok(text) => {
            // TOML diagnostics can include the original line containing a credential.
            let value: toml::Value = toml::from_str(&text).map_err(|error: toml::de::Error| {
                match error.span() {
                    Some(span) => anyhow::anyhow!("Codex 配置格式无效（{}，字节位置 {}）", path.display(), span.start),
                    None => anyhow::anyhow!("Codex 配置格式无效（{}）", path.display()),
                }
            })?;
            Ok(serde_json::to_value(value)?)
        }
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(json!({})),
        Err(_) => bail!("无法读取 Codex 配置"),
    }
}
fn merge(base: &mut Value, overlay: Value) {
    if let (Some(a), Some(b)) = (base.as_object_mut(), overlay.as_object()) {
        for (k, v) in b {
            merge(a.entry(k).or_insert(Value::Null), v.clone());
        }
    } else {
        *base = overlay;
    }
}
fn insert(headers: &mut HeaderMap, name: &str, value: &str) -> Result<()> {
    headers.insert(
        HeaderName::from_bytes(name.as_bytes()).context("无效的上游请求头名称")?,
        HeaderValue::from_str(value).context("无效的上游请求头内容")?,
    );
    Ok(())
}
fn user_home() -> Result<PathBuf> {
    std::env::home_dir()
        .filter(|path| path.is_absolute())
        .context("无法确定用户主目录，请填写 Codex 配置目录")
}
fn expand_path(path: &str, home: &Path) -> Result<PathBuf> {
    if let Some(rest) = path.strip_prefix("~/") {
        Ok(user_home()?.join(rest))
    } else {
        Ok(home.join(path))
    }
}
fn expired(headers: &HeaderMap) -> bool {
    let Some(claims) = headers
        .get("authorization")
        .and_then(|s| s.to_str().ok())
        .and_then(|s| s.split('.').nth(1))
        .and_then(|s| URL_SAFE_NO_PAD.decode(s).ok())
        .and_then(|b| serde_json::from_slice::<Value>(&b).ok())
    else {
        return false;
    };
    claims["exp"].as_u64().is_some_and(|exp| {
        exp < SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .unwrap_or_default()
            .as_secs()
            + 60
    })
}
