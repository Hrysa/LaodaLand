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
    model: Option<String>,
    max_steps: usize,
}
impl Default for HarnessSettings {
    fn default() -> Self {
        Self {
            enabled: false,
            model: None,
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

#[derive(Clone, Default, Serialize, Deserialize)]
#[serde(default)]
struct Config {
    #[serde(flatten)]
    modules: Settings,
    gateway: gateway_server::Config,
    home: std::collections::BTreeMap<String, HomePreferences>,
}
#[derive(Clone, Default, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
struct HomePreferences {
    model: Option<String>,
}

#[derive(Clone)]
pub struct ConfigStore {
    path: PathBuf,
    value: Arc<std::sync::Mutex<Config>>,
}
impl ConfigStore {
    pub fn open(directory: &std::path::Path) -> Result<Self> {
        laoda_paths::ensure_private_dir(directory)?;
        let path = directory.join("config.json");
        let value = match std::fs::read(&path) {
            Ok(bytes) => serde_json::from_slice(&bytes).context("config.json 无法解析")?,
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => Config::default(),
            Err(e) => return Err(e).context("无法读取 config.json"),
        };
        Ok(Self {
            path,
            value: Arc::new(std::sync::Mutex::new(value)),
        })
    }

    fn read(&self) -> Result<Config> {
        Ok(self
            .value
            .lock()
            .map_err(|_| anyhow::anyhow!("配置锁不可用"))?
            .clone())
    }

    fn update(&self, apply: impl FnOnce(&mut Config)) -> Result<()> {
        let mut value = self
            .value
            .lock()
            .map_err(|_| anyhow::anyhow!("配置锁不可用"))?;
        let mut next = value.clone();
        apply(&mut next);
        private_write(&self.path, &serde_json::to_vec_pretty(&next)?)?;
        *value = next;
        Ok(())
    }

    pub(crate) fn home_model(&self, mode: &str) -> Result<Option<String>> {
        Ok(self
            .read()?
            .home
            .get(mode)
            .and_then(|prefs| prefs.model.clone()))
    }

    pub(crate) fn set_home_model(&self, mode: &str, model: String) -> Result<()> {
        self.update(|config| config.home.entry(mode.into()).or_default().model = Some(model))
    }
}

pub(crate) fn private_write(path: &std::path::Path, data: &[u8]) -> Result<()> {
    use std::io::Write;
    let mut file = tempfile::NamedTempFile::new_in(path.parent().context("缺少目录")?)?;
    file.write_all(data)?;
    file.as_file().sync_all()?;
    file.persist(path).context("无法原子保存文件")?;
    Ok(())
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
    store: ConfigStore,
    proxy: Option<RunningProxy>,
    harness: Option<Arc<Harness>>,
    agents: Arc<laoda_hub_harness::server::Agents>,
    proxy_error: Option<String>,
    harness_error: Option<String>,
}
mod explorer;
mod gateway_server;
mod workspace_agents;

struct Admin {
    agents: workspace_agents::Registry,
    gateway_server: Mutex<gateway_server::Module>,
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
        let steps =
            std::num::NonZeroUsize::new(settings.max_steps).context("请求步数必须大于 0")?;
        ensure!(settings.max_steps <= 1024, "请求步数不能超过 1024");
        let running = self.proxy.as_ref().context("请先启用模型代理")?;
        let catalog = running.proxy.catalog().await?;
        let models = laoda_hub_proxy::models(&catalog);
        ensure!(!models.is_empty(), "代理没有可用于对话的模型");
        let config = json!({"providers":{"hub-proxy":{"baseUrl":format!("http://{}/v1", local_target(running.address)),"api":"openai-responses","apiKey":self.settings.proxy.key,"models":models}}});
        let client = OpenAI::from_value(&config, Some("hub-proxy"), settings.model.as_deref())?;
        let base_dir = laoda_paths::files_dir()?;
        let mut registry = ToolRegistry::default();
        registry.register_files(&base_dir)?;
        registry.register_shell(
            &base_dir,
            if cfg!(windows) {
                Shell::Pwsh
            } else {
                Shell::Bash
            },
        )?;
        Harness::open_with_agents(
            client.with_max_steps(steps),
            registry,
            base_dir,
            Some(
                self.store
                    .path
                    .with_file_name("data")
                    .join("harness/sessions.json"),
            ),
            self.agents.clone(),
        )
    }

    async fn apply(&mut self, settings: Settings) -> Result<()> {
        ensure!(
            settings.proxy.enabled || !settings.harness.enabled,
            "对话服务依赖模型代理，请启用模型代理或停用对话服务"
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
        let store = self.store.clone();
        let settings = self.settings.clone();
        tokio::task::spawn_blocking(move || store.update(|c| c.modules = settings)).await?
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
    store: ConfigStore,
) -> Result<Arc<Router>, Box<dyn std::error::Error>> {
    let directory = laoda_paths::data_dir()?;
    let config = store.read()?;
    let mut initial_settings = config.modules;
    if initial_settings.proxy.key.is_empty() {
        let mut bytes = [0u8; 24];
        getrandom::fill(&mut bytes)?;
        initial_settings.proxy.key = bytes.iter().map(|b| format!("{b:02x}")).collect();
    }
    let agents = match workspace_agents::Registry::load(&directory) {
        Ok(agents) => agents,
        Err(error) => {
            tracing::error!(%error, "Agent 配置无效，终端入口已停用");
            workspace_agents::Registry::default()
        }
    };
    let mut modules = Modules {
        agents: agents.agents.clone(),
        settings: initial_settings,
        store: store.clone(),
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
        agents,
        gateway_server: Mutex::new(gateway_server::Module::new(
            directory.clone(),
            store,
            config.gateway,
        )),
        modules: Mutex::new(modules),
        mode: mode.into(),
        miot: miot.is_some(),
    });
    let mut router = Router::new()
        .route(
            "/api/gateway-server",
            get(gateway_server::read).post(gateway_server::save),
        )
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
        .route(
            "/brand.png",
            get(|| async {
                (
                    [(header::CONTENT_TYPE, "image/png")],
                    include_bytes!("../../frontend/src/assets/brand.png").as_slice(),
                )
            }),
        )
        .route("/api/state", get(state))
        .route("/api/settings", post(settings))
        .route("/api/workspace-agents", get(workspace_agents::list))
        .route(
            "/api/workspace-agents/revoke",
            post(workspace_agents::revoke).layer(DefaultBodyLimit::max(1024)),
        )
        .route(
            "/api/workspace-agents/approve",
            post(workspace_agents::pair_approve).layer(DefaultBodyLimit::max(1024)),
        )
        .route("/api/appearance", post(appearance))
        .route("/api/proxy/catalog", get(catalog))
        .route("/api/harness", post(harness))
        .route("/api/explorer", post(explorer::browse))
        .with_state(admin.clone());
    if let Some(home) = home {
        router = router.nest("/api/home", home.console_router());
    }
    if let Some(miot) = miot {
        router = router.nest(
            "/api/family",
            crate::app_with_state(crate::AppState { miot: Some(miot) }),
        );
    }
    let router = router
        .layer(DefaultBodyLimit::max(128 * 1024))
        .layer(middleware::from_fn(|req: Request, next| async move {
            if let Some(login) = req.extensions().get::<laoda_gateway_server::SignIn>() {
                // Never dispatch a sign-in request to the admin API, even on loopback.
                let response = match req.uri().path() {
                    "/" | "/app.html" => {
                        let Some((_, bytes)) = preview_asset("app.html") else {
                            return StatusCode::NOT_FOUND.into_response();
                        };
                        let mode = if login.member { "member" } else { "login" };
                        Html(String::from_utf8_lossy(bytes).replacen(
                            "<html ",
                            &format!("<html data-session=\"{mode}\" "),
                            1,
                        ))
                        .into_response()
                    }
                    path if path.starts_with("/assets/") => serve_preview(&path[1..]),
                    _ => return StatusCode::FORBIDDEN.into_response(),
                };
                return secure_response(response);
            }
            let authenticated = req
                .extensions()
                .get::<laoda_gateway_server::Identity>()
                .is_some_and(|i| i.username == "admin");
            if !authenticated {
                return StatusCode::FORBIDDEN.into_response();
            }
            guard(req, next).await
        }));
    let agent_router = Router::new()
        .route(
            laoda_hub_harness::agent::POLL_PATH,
            post(workspace_agents::poll).layer(DefaultBodyLimit::max(2 * 1024 * 1024)),
        )
        .route(
            "/api/agent/v1/{run}/responses",
            post(workspace_agents::responses),
        )
        .route(
            "/api/agent/v1/{run}/responses/compact",
            post(workspace_agents::compact),
        )
        .layer(DefaultBodyLimit::max(64 * 1024 * 1024))
        .layer(middleware::from_fn_with_state(
            admin.clone(),
            workspace_agents::auth,
        ))
        .with_state(admin.clone());
    let pairing_router = Router::new()
        .route(
            laoda_hub_harness::agent::PAIR_REQUEST_PATH,
            post(workspace_agents::pair_request),
        )
        .route(
            laoda_hub_harness::agent::PAIR_CLAIM_PATH,
            post(workspace_agents::pair_claim),
        )
        .layer(DefaultBodyLimit::max(1024))
        .with_state(admin.clone());
    let router = Arc::new(router.merge(agent_router).merge(pairing_router));
    admin
        .gateway_server
        .lock()
        .await
        .attach(Arc::downgrade(&router))
        .await?;
    if let Some(marker) = std::env::var_os("LAODA_SUPERVISOR_READY") {
        let path = directory.join("supervisor").join("ready");
        std::fs::write(path, marker.to_string_lossy().as_bytes())?;
    } else if std::env::var_os("LAODA_SUPERVISOR_PID").is_some() {
        // One upgrade from an already-running HTTP-era supervisor. No admin routes.
        let probe = tokio::net::TcpListener::bind("127.0.0.1:8790").await?;
        tokio::spawn(async move {
            let (done, mut received) = tokio::sync::mpsc::channel(1);
            let app = Router::new().route(
                "/",
                get(move || async move {
                    let _ = done.try_send(());
                    StatusCode::NO_CONTENT
                }),
            );
            let _ = axum::serve(probe, app)
                .with_graceful_shutdown(async move {
                    let _ =
                        tokio::time::timeout(std::time::Duration::from_secs(15), received.recv())
                            .await;
                })
                .await;
        });
    }
    Ok(router)
}

async fn state(State(admin): State<Arc<Admin>>) -> Json<Value> {
    let mut state = admin.modules.lock().await.snapshot();
    state["paths"] =
        json!({"data":laoda_paths::data_dir().ok(), "files":laoda_paths::file("files").ok()});
    state["home"] = json!({"mode":admin.mode,"miot":admin.miot});
    Json(state)
}
async fn settings(State(admin): State<Arc<Admin>>, Json(settings): Json<Settings>) -> Response {
    let mut modules = admin.modules.lock().await;
    match modules.apply(settings).await {
        Ok(()) => Json(modules.snapshot()).into_response(),
        Err(e) => (
            StatusCode::CONFLICT,
            Json(json!({"error":format!("{e:#}")})),
        )
            .into_response(),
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
    let Some(harness) = admin.modules.lock().await.harness.clone() else {
        return (
            StatusCode::CONFLICT,
            Json(json!({"error":"请在模块设置中启用 Harness"})),
        )
            .into_response();
    };
    match harness.dispatch(action).await {
        Ok(value) => Json(value).into_response(),
        Err(e) => (StatusCode::CONFLICT, Json(json!({"error":e}))).into_response(),
    }
}

async fn guard(req: Request, next: Next) -> Response {
    let headers = req.headers();
    let host = headers
        .get(header::HOST)
        .and_then(|v| v.to_str().ok())
        .unwrap_or_default();
    // The gateway already checked Host against SNI and its configured listener.
    let origin = format!("https://{host}");
    // Allow navigation from authenticated sibling applications.
    let login_redirect = req.method() == Method::GET
        && headers
            .get("sec-fetch-mode")
            .is_some_and(|v| v == "navigate");
    if headers
        .get(header::ORIGIN)
        .is_some_and(|h| h.as_bytes() != origin.as_bytes())
        || headers
            .get("sec-fetch-site")
            .and_then(|h| h.to_str().ok())
            .is_some_and(|s| {
                !matches!(s, "same-origin" | "none") && !(login_redirect && s == "same-site")
            })
        || req.method() == Method::POST
            && (!headers.contains_key(header::ORIGIN)
                || headers.get("x-laoda-console").is_none_or(|v| v != "1"))
    {
        return StatusCode::FORBIDDEN.into_response();
    }
    secure_response(next.run(req).await)
}
fn secure_response(mut response: Response) -> Response {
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
        assert!(
            assets.all(|name| serve_preview(&format!("assets/{name}")).status() == StatusCode::OK)
        );
        assert_eq!(
            serve_preview("assets/nonexistent.js").status(),
            StatusCode::NOT_FOUND
        );
        let legacy = axum::body::to_bytes(legacy_page().into_body(), usize::MAX)
            .await
            .unwrap();
        assert!(std::str::from_utf8(&legacy).unwrap().contains("home-view"));
    }

    #[test]
    fn invalid_config_is_not_overwritten() {
        let directory = tempfile::tempdir().unwrap();
        let config = directory.path().join("config.json");
        std::fs::write(&config, b"{broken").unwrap();
        assert!(ConfigStore::open(directory.path()).is_err());
        assert_eq!(std::fs::read(config).unwrap(), b"{broken");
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
            agents: Default::default(),
            settings,
            store: ConfigStore::open(directory.path()).unwrap(),
            proxy: None,
            harness: None,
            proxy_error: None,
            harness_error: None,
        };
        modules.activate().await.unwrap();
        modules.save().await.unwrap();
        let persisted = tokio::fs::read(&modules.store.path).await.unwrap();
        let address = modules.proxy.as_ref().unwrap().address;
        let mut invalid_dependency = modules.settings.clone();
        invalid_dependency.proxy.enabled = false;
        invalid_dependency.harness.enabled = true;
        assert!(modules.apply(invalid_dependency).await.is_err());
        assert_eq!(modules.proxy.as_ref().unwrap().address, address);
        let mut changed = modules.settings.clone();
        changed.harness.enabled = true;
        changed.harness.max_steps = 0;
        let error = modules.apply(changed).await.unwrap_err();
        assert_eq!(error.to_string(), "Harness 启动失败");
        assert!(format!("{error:#}").contains("请求步数必须大于 0"));
        assert!(!modules.settings.harness.enabled);
        assert!(
            modules
                .proxy
                .as_ref()
                .is_some_and(|p| !p.task.is_finished())
        );
        assert_eq!(
            tokio::fs::read(&modules.store.path).await.unwrap(),
            persisted
        );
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
            agents: Default::default(),
            settings: old,
            store: ConfigStore::open(directory.path()).unwrap(),
            proxy: None,
            harness: None,
            proxy_error: None,
            harness_error: None,
        };
        modules.save().await.unwrap();
        let persisted = tokio::fs::read(&modules.store.path).await.unwrap();
        let mut changed = Settings::default();
        changed.proxy.enabled = true;
        changed.proxy.bind = "127.0.0.1:0".parse().unwrap();
        changed.proxy.key = "test-client-key-12345".into();
        changed.proxy.options.codex_home = directory.path().into();
        changed.harness.enabled = true;
        changed.harness.max_steps = 0;
        let error = format!("{:#}", modules.apply(changed).await.unwrap_err());
        assert!(error.contains("旧模块配置恢复失败"));
        assert!(error.contains("模型代理启动失败"));
        assert!(error.contains("至少 16 位"));
        assert!(error.contains("请求步数必须大于 0"));
        assert!(
            modules
                .proxy_error
                .as_deref()
                .unwrap()
                .contains("至少 16 位")
        );
        assert!(modules.harness_error.is_none());
        assert_eq!(
            tokio::fs::read(&modules.store.path).await.unwrap(),
            persisted
        );
    }

    #[tokio::test]
    async fn management_rejects_foreign_hosts_and_cross_origin_writes() {
        let router = Router::new()
            .route("/", post(|| async { "ok" }))
            .layer(middleware::from_fn(|request, next| guard(request, next)));
        for (host, origin, marker, expected) in [
            ("localhost", "https://localhost", true, 200),
            ("localhost", "http://localhost", true, 403),
            ("localhost", "https://other.local", true, 403),
            ("localhost", "https://localhost", false, 403),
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
