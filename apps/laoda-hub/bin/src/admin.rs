//! One management surface for all Hub modules, with same-origin browser requests.
use anyhow::{Context, Result, ensure};
use axum::{
    Json, Router,
    extract::{DefaultBodyLimit, Path, Request, State},
    http::{Method, StatusCode, header},
    middleware::{self, Next},
    response::{Html, IntoResponse, Response},
    routing::{get, post},
};
use laoda_hub_harness::{OpenAI, Shell, ToolRegistry, server::Service as Harness};
use laoda_hub_proxy::{Options, Proxy};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use std::{net::SocketAddr, path::PathBuf, sync::Arc};
use tokio::sync::Mutex;

include!(concat!(env!("OUT_DIR"), "/preview_assets.rs"));

fn serve_preview(name: &str) -> Response {
    match preview_asset(name) {
        Some((mime, bytes)) => (
            [
                (header::CONTENT_TYPE, mime),
                (header::CACHE_CONTROL, "no-store"),
            ],
            bytes,
        )
            .into_response(),
        None => StatusCode::NOT_FOUND.into_response(),
    }
}

fn home_page() -> Response {
    serve_preview("app.html")
}

fn legacy_page() -> Response {
    Html(include_str!("../ui/index.html")).into_response()
}

async fn preview_file(Path(path): Path<String>) -> Response {
    serve_preview(&format!("assets/{path}"))
}

#[derive(Clone, Serialize, Deserialize)]
#[serde(default)]
struct ProxySettings {
    enabled: bool,
    bind: SocketAddr,
    key: String,
    options: Options,
}
impl Default for ProxySettings {
    fn default() -> Self {
        Self {
            enabled: false,
            bind: "127.0.0.1:8789".parse().unwrap(),
            key: String::new(),
            options: Options::default(),
        }
    }
}
#[derive(Clone, Serialize, Deserialize)]
#[serde(default)]
struct HarnessSettings {
    enabled: bool,
    source: String,
    provider: Option<String>,
    model: Option<String>,
    tools: bool,
    max_steps: usize,
}
impl Default for HarnessSettings {
    fn default() -> Self {
        Self {
            enabled: false,
            source: "proxy".into(),
            provider: None,
            model: None,
            tools: false,
            max_steps: 64,
        }
    }
}
#[derive(Clone, Serialize, Deserialize)]
#[serde(default)]
struct Settings {
    proxy: ProxySettings,
    harness: HarnessSettings,
    theme: String,
}
impl Default for Settings {
    fn default() -> Self {
        Self {
            proxy: ProxySettings::default(),
            harness: HarnessSettings::default(),
            theme: "system".into(),
        }
    }
}

struct RunningProxy {
    proxy: Arc<Proxy>,
    address: SocketAddr,
    task: tokio::task::JoinHandle<()>,
}
impl Drop for RunningProxy {
    fn drop(&mut self) {
        self.task.abort();
    }
}
struct Modules {
    settings: Settings,
    path: PathBuf,
    proxy: Option<RunningProxy>,
    harness: Option<Arc<Harness>>,
    proxy_error: Option<String>,
    harness_error: Option<String>,
}
struct Admin {
    modules: Mutex<Modules>,
    mode: String,
    miot: bool,
}

impl Modules {
    async fn proxy(settings: &ProxySettings) -> Result<RunningProxy> {
        let proxy = Proxy::new(settings.options.clone(), settings.key.clone()).await?;
        let listener = tokio::net::TcpListener::bind(settings.bind)
            .await
            .context("代理监听地址不可用")?;
        let address = listener.local_addr()?;
        let router = proxy.clone().router();
        let task = tokio::spawn(async move {
            if axum::serve(listener, router).await.is_err() {
                tracing::error!("代理监听服务已停止");
            }
        });
        Ok(RunningProxy {
            proxy,
            address,
            task,
        })
    }

    async fn harness(&self, settings: &HarnessSettings) -> Result<Arc<Harness>> {
        let client = match settings.source.as_str() {
            "proxy" => {
                let running = self
                    .proxy
                    .as_ref()
                    .context("请先启用模型代理，或改用 models.json")?;
                let catalog = running.proxy.catalog().await?;
                let models = laoda_hub_proxy::models(&catalog);
                ensure!(!models.is_empty(), "代理没有可用于对话的模型");
                let config = json!({"providers":{"hub-proxy":{"baseUrl":format!("http://{}/v1", local_target(running.address)),"api":"openai-responses","apiKey":self.settings.proxy.key,"models":models}}});
                OpenAI::from_value(&config, Some("hub-proxy"), settings.model.as_deref())?
            }
            "file" => OpenAI::from_config(
                &laoda_paths::file("models.json")?,
                settings.provider.as_deref(),
                settings.model.as_deref(),
            )?,
            _ => anyhow::bail!("Harness 来源只能为 proxy 或 file"),
        };
        let steps =
            std::num::NonZeroUsize::new(settings.max_steps).context("请求步数必须大于 0")?;
        ensure!(settings.max_steps <= 1024, "请求步数不能超过 1024");
        let base_dir = laoda_paths::files_dir()?;
        let mut registry = ToolRegistry::default();
        if settings.tools {
            registry.register_files(&base_dir)?;
            registry.register_shell(
                &base_dir,
                if cfg!(windows) {
                    Shell::Pwsh
                } else {
                    Shell::Bash
                },
            )?;
        }
        Harness::open(
            client.with_max_steps(steps),
            registry,
            base_dir,
            Some(self.path.parent().unwrap().join("harness/sessions.json")),
        )
    }

    async fn apply(&mut self, settings: Settings) -> Result<()> {
        ensure!(
            settings.proxy.enabled
                || !settings.harness.enabled
                || settings.harness.source != "proxy",
            "Harness 正在使用模型代理，请先停用 Harness 或切换模型来源"
        );
        ensure!(
            !self.harness.as_ref().is_some_and(|h| h.is_busy()),
            "请先停止正在生成的回复和后台程序，再修改模块配置"
        );
        ensure!(
            matches!(settings.theme.as_str(), "system" | "light" | "dark"),
            "无效的外观设置"
        );
        let old = self.settings.clone();
        self.deactivate().await; // Release listeners and session locks before reopening.
        self.settings = settings;
        let result = self.activate().await;
        if let Err(error) = result {
            tracing::warn!(error = %format_args!("{error:#}"), "模块配置应用失败");
            return Err(self.restore(old, error).await);
        }
        if let Err(error) = self.save().await {
            tracing::error!(error = %format_args!("{error:#}"), "模块配置保存失败");
            return Err(self.restore(old, error).await);
        }
        Ok(())
    }

    async fn restore(&mut self, settings: Settings, original: anyhow::Error) -> anyhow::Error {
        self.deactivate().await;
        self.settings = settings;
        if let Err(error) = self.activate().await {
            tracing::error!(error = %format_args!("{error:#}"), "模块配置回滚失败");
            return original.context(format!("旧模块配置恢复失败：{error:#}"));
        }
        original
    }

    async fn deactivate(&mut self) {
        self.harness = None;
        if let Some(mut proxy) = self.proxy.take() {
            proxy.task.abort();
            let _ = (&mut proxy.task).await;
        }
    }

    async fn activate(&mut self) -> Result<()> {
        self.proxy_error = None;
        self.harness_error = None;
        if self.settings.proxy.enabled {
            match Self::proxy(&self.settings.proxy).await {
                Ok(proxy) => self.proxy = Some(proxy),
                Err(error) => {
                    self.proxy_error = Some(error.to_string());
                    return Err(error.context("模型代理启动失败"));
                }
            }
        }
        if self.settings.harness.enabled {
            match self.harness(&self.settings.harness).await {
                Ok(harness) => self.harness = Some(harness),
                Err(error) => {
                    self.harness_error = Some(error.to_string());
                    return Err(error.context("Harness 启动失败"));
                }
            }
        }
        Ok(())
    }

    async fn save(&self) -> Result<()> {
        let path = self.path.with_extension("tmp");
        tokio::fs::write(&path, serde_json::to_vec_pretty(&self.settings)?).await?;
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            tokio::fs::set_permissions(&path, std::fs::Permissions::from_mode(0o600)).await?;
        }
        tokio::fs::rename(path, &self.path)
            .await
            .context("设置保存失败")?;
        Ok(())
    }

    fn snapshot(&self) -> Value {
        json!({"settings":self.settings,
            "proxy":{"running":self.proxy.as_ref().is_some_and(|p| !p.task.is_finished()), "address":self.proxy.as_ref().map(|p|p.address),"error":self.proxy_error},
            "harness":{"running":self.harness.is_some(),"error":self.harness_error}})
    }
}

fn local_target(address: SocketAddr) -> SocketAddr {
    if address.ip().is_unspecified() {
        SocketAddr::new(
            if address.is_ipv4() {
                std::net::Ipv4Addr::LOCALHOST.into()
            } else {
                std::net::Ipv6Addr::LOCALHOST.into()
            },
            address.port(),
        )
    } else {
        address
    }
}

pub async fn start(
    home: Option<Arc<crate::runs::Service>>,
    mode: &str,
    miot: Option<Arc<laoda_miot::MiotClient>>,
) -> Result<(), Box<dyn std::error::Error>> {
    let directory = laoda_paths::data_dir()?;
    laoda_paths::ensure_private_dir(&directory)?;
    let path = directory.join("settings.json");
    let mut initial_settings: Settings = match tokio::fs::read(&path).await {
        Ok(bytes) => serde_json::from_slice(&bytes).context("Hub 设置文件损坏")?,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Settings::default(),
        Err(e) => return Err(e.into()),
    };
    if initial_settings.proxy.key.is_empty() {
        let mut bytes = [0u8; 24];
        getrandom::fill(&mut bytes)?;
        initial_settings.proxy.key = bytes.iter().map(|b| format!("{b:02x}")).collect();
    }
    let mut modules = Modules {
        settings: initial_settings,
        path,
        proxy: None,
        harness: None,
        proxy_error: None,
        harness_error: None,
    };
    modules.save().await?;
    // A failed optional module leaves the management UI available for recovery.
    if modules.settings.proxy.enabled {
        match Modules::proxy(&modules.settings.proxy).await {
            Ok(proxy) => modules.proxy = Some(proxy),
            Err(e) => {
                tracing::error!(error = %format_args!("{e:#}"), "代理启动失败");
                modules.proxy_error = Some(e.to_string());
            }
        }
    }
    if modules.settings.harness.enabled {
        match modules.harness(&modules.settings.harness).await {
            Ok(harness) => modules.harness = Some(harness),
            Err(e) => {
                tracing::error!(error = %format_args!("{e:#}"), "Harness 启动失败");
                modules.harness_error = Some(e.to_string());
            }
        }
    }
    let admin = Arc::new(Admin {
        modules: Mutex::new(modules),
        mode: mode.into(),
        miot: miot.is_some(),
    });
    let port: u16 = std::env::var("LAODA_ADMIN_PORT")
        .unwrap_or_else(|_| "8790".into())
        .parse()?;
    let address: SocketAddr = std::env::var("LAODA_ADMIN_BIND")
        .unwrap_or_else(|_| format!("0.0.0.0:{port}"))
        .parse()?;
    let listener = tokio::net::TcpListener::bind(address).await?;
    let address = listener.local_addr()?;
    let port = address.port();
    let mut router = Router::new()
        .route("/app.html", get(|| async { serve_preview("app.html") }))
        .route("/legacy.html", get(|| async { legacy_page() }))
        .route("/assets/{*path}", get(preview_file))
        .route("/", get(|| async { home_page() }))
        .route(
            "/hub.css",
            get(|| async {
                (
                    [(header::CONTENT_TYPE, "text/css; charset=utf-8")],
                    include_str!("../ui/hub.css"),
                )
            }),
        )
        .route(
            "/hub.js",
            get(|| async {
                (
                    [(header::CONTENT_TYPE, "text/javascript; charset=utf-8")],
                    include_str!("../ui/hub.js"),
                )
            }),
        )
        .route(
            "/harness.js",
            get(|| async {
                (
                    [(header::CONTENT_TYPE, "text/javascript; charset=utf-8")],
                    concat!(
                        include_str!("../ui/vendor/markdown-it-15.1.0.min.js"),
                        "\n;",
                        include_str!("../ui/harness.js"),
                    ),
                )
            }),
        )
        .route(
            "/configuration.js",
            get(|| async {
                (
                    [(header::CONTENT_TYPE, "text/javascript; charset=utf-8")],
                    include_str!("../ui/configuration.js"),
                )
            }),
        )
        .route(
            "/universal.css",
            get(|| async {
                (
                    [(header::CONTENT_TYPE, "text/css; charset=utf-8")],
                    include_str!("../../../../docs/design/universal-language-v2-ios/universal.css"),
                )
            }),
        )
        .route("/brand.png", get(|| async { ([(header::CONTENT_TYPE, "image/png")], include_bytes!("../../frontend/src/assets/brand.png").as_slice()) }))
        .route("/api/state", get(state))
        .route("/api/settings", post(settings))
        .route("/api/appearance", post(appearance))
        .route("/api/proxy/catalog", get(catalog))
        .route("/api/harness", post(harness))
        .with_state(admin);
    if let Some(home) = home {
        router = router.nest("/api/home", home.console_router());
    }
    if let Some(miot) = miot {
        router = router.nest(
            "/api/family",
            crate::app_with_state(crate::AppState { miot: Some(miot) }),
        );
    }
    router = router
        .layer(DefaultBodyLimit::max(128 * 1024))
        .layer(middleware::from_fn(move |req, next| guard(req, next, port)));
    tracing::info!(listen = %address, "牢大中枢管理 http://{}/", local_target(address));
    tokio::spawn(async move {
        if axum::serve(listener, router).await.is_err() {
            tracing::error!("中枢管理服务已停止");
        }
    });
    Ok(())
}

async fn state(State(admin): State<Arc<Admin>>) -> Json<Value> {
    let mut state = admin.modules.lock().await.snapshot();
    state["paths"] = json!({"data":laoda_paths::data_dir().ok(), "models":laoda_paths::file("models.json").ok(), "files":laoda_paths::file("files").ok()});
    state["home"] = json!({"mode":admin.mode,"miot":admin.miot});
    Json(state)
}
async fn settings(State(admin): State<Arc<Admin>>, Json(settings): Json<Settings>) -> Response {
    let mut modules = admin.modules.lock().await;
    match modules.apply(settings).await {
        Ok(()) => Json(modules.snapshot()).into_response(),
        Err(e) => (StatusCode::CONFLICT, Json(json!({"error":format!("{e:#}")}))).into_response(),
    }
}
async fn appearance(State(admin): State<Arc<Admin>>, Json(value): Json<Value>) -> Response {
    let Some(theme) = value["theme"]
        .as_str()
        .filter(|s| matches!(*s, "system" | "light" | "dark"))
    else {
        return (
            StatusCode::BAD_REQUEST,
            Json(json!({"error":"无效的外观设置"})),
        )
            .into_response();
    };
    let mut modules = admin.modules.lock().await;
    let old = std::mem::replace(&mut modules.settings.theme, theme.to_owned());
    if modules.save().await.is_err() {
        modules.settings.theme = old;
        return (
            StatusCode::INTERNAL_SERVER_ERROR,
            Json(json!({"error":"外观设置保存失败"})),
        )
            .into_response();
    }
    Json(json!({"theme":theme})).into_response()
}

async fn catalog(State(admin): State<Arc<Admin>>) -> Response {
    let proxy = admin
        .modules
        .lock()
        .await
        .proxy
        .as_ref()
        .map(|p| p.proxy.clone());
    match proxy { Some(proxy) => match proxy.catalog().await { Ok(catalog) => Json(json!({"models":laoda_hub_proxy::models(&catalog),"default_model":proxy.default_model()})).into_response(), Err(e) => (StatusCode::BAD_GATEWAY,Json(json!({"error":e.to_string()}))).into_response() }, None => (StatusCode::CONFLICT,Json(json!({"error":"请先启用模型代理"}))).into_response() }
}
async fn harness(State(admin): State<Arc<Admin>>, Json(action): Json<Value>) -> Response {
    let modules = admin.modules.lock().await;
    let Some(harness) = modules.harness.as_ref() else {
        return (
            StatusCode::CONFLICT,
            Json(json!({"error":"请在模块设置中启用 Harness"})),
        )
            .into_response();
    };
    match harness.dispatch(action) {
        Ok(value) => Json(value).into_response(),
        Err(e) => (StatusCode::CONFLICT, Json(json!({"error":e}))).into_response(),
    }
}

async fn guard(req: Request, next: Next, port: u16) -> Response {
    let headers = req.headers();
    let host = headers
        .get(header::HOST)
        .and_then(|v| v.to_str().ok())
        .unwrap_or_default();
    // Literal addresses support LAN access without allowing attacker-controlled
    // DNS names to rebind to this service. Browser writes must match this origin.
    let trusted = !host.contains('@')
        && host
            .parse::<axum::http::uri::Authority>()
            .is_ok_and(|authority| {
                authority.port_u16().unwrap_or(80) == port
                    && (authority.host().eq_ignore_ascii_case("localhost")
                        || authority
                            .host()
                            .trim_matches(['[', ']'])
                            .parse::<std::net::IpAddr>()
                            .is_ok_and(|ip| !ip.is_unspecified() && !ip.is_multicast()))
            });
    let origin = format!("http://{host}");
    if !trusted
        || headers
            .get(header::ORIGIN)
            .is_some_and(|h| h.as_bytes() != origin.as_bytes())
        || headers
            .get("sec-fetch-site")
            .and_then(|h| h.to_str().ok())
            .is_some_and(|s| !matches!(s, "same-origin" | "none"))
        || req.method() == Method::POST
            && (!headers.contains_key(header::ORIGIN)
                || headers.get("x-laoda-console").is_none_or(|v| v != "1"))
    {
        return StatusCode::FORBIDDEN.into_response();
    }
    let mut response = next.run(req).await;
    for (name, value) in [
        ("cache-control", "no-store"),
        ("referrer-policy", "no-referrer"),
        ("x-content-type-options", "nosniff"),
        (
            "content-security-policy",
            "default-src 'self'; script-src 'self'; style-src 'self'; img-src 'self' data:; connect-src 'self'; frame-ancestors 'none'; form-action 'self'; base-uri 'none'",
        ),
    ] {
        response.headers_mut().insert(
            header::HeaderName::from_static(name),
            header::HeaderValue::from_static(value),
        );
    }
    response
}

#[cfg(test)]
mod tests {
    use super::*;
    use tower::ServiceExt;

    #[tokio::test]
    async fn management_home_serves_built_frontend_and_embedded_assets() {
        let response = home_page();
        assert_eq!(response.status(), StatusCode::OK);
        assert_eq!(response.headers()[header::CACHE_CONTROL], "no-store");
        let html = axum::body::to_bytes(response.into_body(), usize::MAX)
            .await
            .unwrap();
        let html = std::str::from_utf8(&html).unwrap();
        assert!(html.contains("/assets/app-"));
        let mut assets = html
            .split('"')
            .filter_map(|value| value.strip_prefix("/assets/"));
        assert!(assets.clone().any(|name| name.ends_with(".js")));
        assert!(assets.clone().any(|name| name.ends_with(".css")));
        assert!(assets.all(|name| serve_preview(&format!("assets/{name}")).status() == StatusCode::OK));
        assert_eq!(serve_preview("assets/nonexistent.js").status(), StatusCode::NOT_FOUND);
        let legacy = axum::body::to_bytes(legacy_page().into_body(), usize::MAX)
            .await
            .unwrap();
        assert!(std::str::from_utf8(&legacy).unwrap().contains("home-view"));
    }

    #[tokio::test]
    async fn failed_apply_restores_listener_and_persisted_settings() {
        let directory = tempfile::tempdir().unwrap();
        let mut settings = Settings::default();
        settings.proxy.enabled = true;
        settings.proxy.bind = "127.0.0.1:0".parse().unwrap();
        settings.proxy.key = "test-client-key-12345".into();
        settings.proxy.options.codex_home = directory.path().into();
        let mut modules = Modules {
            settings,
            path: directory.path().join("settings.json"),
            proxy: None,
            harness: None,
            proxy_error: None,
            harness_error: None,
        };
        modules.activate().await.unwrap();
        modules.save().await.unwrap();
        let persisted = tokio::fs::read(&modules.path).await.unwrap();
        let address = modules.proxy.as_ref().unwrap().address;
        let mut invalid_dependency = modules.settings.clone();
        invalid_dependency.proxy.enabled = false;
        invalid_dependency.harness.enabled = true;
        assert!(modules.apply(invalid_dependency).await.is_err());
        assert_eq!(modules.proxy.as_ref().unwrap().address, address);
        let mut changed = modules.settings.clone();
        changed.harness.enabled = true;
        changed.harness.source = "invalid".into();
        let error = modules.apply(changed).await.unwrap_err();
        assert_eq!(error.to_string(), "Harness 启动失败");
        assert!(format!("{error:#}").contains("Harness 来源只能为 proxy 或 file"));
        assert!(!modules.settings.harness.enabled);
        assert!(
            modules
                .proxy
                .as_ref()
                .is_some_and(|p| !p.task.is_finished())
        );
        assert_eq!(tokio::fs::read(&modules.path).await.unwrap(), persisted);
        let proxy = modules.proxy.as_ref().unwrap();
        assert!(
            reqwest::get(format!("http://{}/healthz", proxy.address))
                .await
                .unwrap()
                .status()
                .is_success()
        );
        modules.deactivate().await;
    }

    #[tokio::test]
    async fn failed_restore_preserves_original_error_and_reports_module_state() {
        let directory = tempfile::tempdir().unwrap();
        let mut old = Settings::default();
        old.proxy.enabled = true;
        old.proxy.key = "short".into();
        let mut modules = Modules {
            settings: old,
            path: directory.path().join("settings.json"),
            proxy: None,
            harness: None,
            proxy_error: None,
            harness_error: None,
        };
        modules.save().await.unwrap();
        let persisted = tokio::fs::read(&modules.path).await.unwrap();
        let mut changed = Settings::default();
        changed.harness.enabled = true;
        changed.harness.source = "invalid".into();
        let error = format!("{:#}", modules.apply(changed).await.unwrap_err());
        assert!(error.contains("旧模块配置恢复失败"));
        assert!(error.contains("模型代理启动失败"));
        assert!(error.contains("至少 16 位"));
        assert!(error.contains("Harness 来源只能为 proxy 或 file"));
        assert!(modules.proxy_error.as_deref().unwrap().contains("至少 16 位"));
        assert!(modules.harness_error.is_none());
        assert_eq!(tokio::fs::read(&modules.path).await.unwrap(), persisted);
    }

    #[tokio::test]
    async fn management_rejects_foreign_hosts_and_cross_origin_writes() {
        let router = Router::new()
            .route("/", post(|| async { "ok" }))
            .layer(middleware::from_fn(|request, next| {
                guard(request, next, 8790)
            }));
        for (host, origin, marker, expected) in [
            ("attacker.example", "http://attacker.example", true, 403),
            ("127.0.0.1:8790", "http://attacker.example", true, 403),
            ("127.0.0.1:8790", "http://127.0.0.1:8790", false, 403),
            ("127.0.0.1:8790", "http://127.0.0.1:8790", true, 200),
            ("192.168.1.20:8790", "http://192.168.1.20:8790", true, 200),
            ("localhost:8790", "http://localhost:8790", true, 200),
            ("[fd00::20]:8790", "http://[fd00::20]:8790", true, 200),
            ("192.168.1.20:8790", "http://127.0.0.1:8790", true, 403),
            ("192.168.1.20:8791", "http://192.168.1.20:8791", true, 403),
            ("192.168.1.20:8790", "http://192.168.1.20:8790", false, 403),
            (
                "user@192.168.1.20:8790",
                "http://user@192.168.1.20:8790",
                true,
                403,
            ),
        ] {
            let mut request = Request::builder()
                .method("POST")
                .uri("/")
                .header("host", host)
                .header("origin", origin);
            if marker {
                request = request.header("x-laoda-console", "1");
            }
            let response = router
                .clone()
                .oneshot(request.body(axum::body::Body::empty()).unwrap())
                .await
                .unwrap();
            assert_eq!(response.status().as_u16(), expected);
        }
    }
}
