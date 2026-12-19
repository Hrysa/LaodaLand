use super::*;
use laoda_gateway_server::{Relay, Server, Status};
use tokio::{sync::watch, task::JoinHandle};

#[derive(Serialize, Deserialize, Clone)]
#[serde(default, deny_unknown_fields)]
pub(super) struct Config {
    enabled: bool,
    domain: String,
    hub_label: Option<String>,
    listen: String,
    proxies: String,
    expose: String,
    secret: String,
    email: String,
    zone: String,
    cf_token: String,
    agree: bool,
}
impl Default for Config {
    fn default() -> Self {
        Self {
            enabled: false,
            domain: String::new(),
            hub_label: None,
            listen: "0.0.0.0:443".into(),
            proxies: String::new(),
            expose: String::new(),
            secret: String::new(),
            email: String::new(),
            zone: String::new(),
            cf_token: String::new(),
            agree: false,
        }
    }
}
impl Config {
    fn label(&self) -> &str {
        self.hub_label.as_deref().unwrap_or("hub")
    }
    fn prepare(&mut self, dir: PathBuf) -> Result<Server> {
        self.domain = self.domain.trim().to_ascii_lowercase();
        self.listen = self.listen.trim().to_string();
        self.expose = self.expose.trim().to_ascii_lowercase();
        self.secret = self.secret.trim().to_string();
        let relay = if self.expose.is_empty() {
            ensure!(self.secret.is_empty(), "请填写 Expose 地址，或清空配对密钥");
            None
        } else {
            Some(Relay::from_pairing(self.expose.clone(), &self.secret)?)
        };
        let mut server = Server::embedded(
            dir.join("data/tls"),
            dir.join("data/identity/accounts.db"),
            self.domain.clone(),
            self.listen.parse().context("监听地址需为 IP:端口")?,
            relay,
        )?;
        let label = self.label().trim().to_ascii_lowercase();
        server.set_hub_label(&label)?;
        self.hub_label = Some(label);
        server.configure_proxies(&self.proxies)?;
        if !self.email.is_empty()
            || !self.zone.is_empty()
            || !self.cf_token.is_empty()
            || self.agree
        {
            ensure!(self.agree, "需同意 Let's Encrypt 服务条款");
            ensure!(
                self.email.contains('@')
                    && self.zone.len() == 32
                    && self.zone.bytes().all(|b| b.is_ascii_hexdigit()),
                "请检查邮箱和 Cloudflare Zone ID"
            );
            ensure!(
                !self.cf_token.is_empty() && self.cf_token.bytes().all(|b| b.is_ascii_graphic()),
                "请输入 Cloudflare DNS Token"
            );
            server.configure_dns(self.email.clone(), self.zone.clone(), self.cf_token.clone());
        }
        Ok(server)
    }
}

fn mdns_name(raw: &str) -> Option<String> {
    let name = raw.trim().trim_end_matches('.').to_ascii_lowercase();
    let label = name.strip_suffix(".local").unwrap_or(&name);
    ((1..=63).contains(&label.len())
        && !label.starts_with('-')
        && !label.ends_with('-')
        && label
            .bytes()
            .all(|c| c.is_ascii_alphanumeric() || c == b'-'))
    .then(|| format!("{label}.local"))
}

fn local_hostname() -> Option<String> {
    #[cfg(target_os = "macos")]
    let result = std::process::Command::new("/usr/sbin/scutil")
        .args(["--get", "LocalHostName"])
        .output();
    #[cfg(not(target_os = "macos"))]
    let result = std::process::Command::new("hostname").output();
    let output = result.ok()?;
    if !output.status.success() {
        return None;
    }
    mdns_name(std::str::from_utf8(&output.stdout).ok()?)
}

fn random_secret() -> Result<String> {
    let mut bytes = [0u8; 32];
    getrandom::fill(&mut bytes)?;
    Ok(bytes.iter().map(|b| format!("{b:02x}")).collect())
}
pub(super) struct Module {
    pending: bool,
    directory: PathBuf,
    config: Config,
    task: Option<JoinHandle<()>>,
    status: watch::Receiver<Status>,
    store: ConfigStore,
}
impl Drop for Module {
    fn drop(&mut self) {
        if let Some(task) = self.task.take() {
            task.abort();
        }
    }
}
impl Module {
    pub(super) fn new(directory: PathBuf, store: ConfigStore, config: Config) -> Self {
        Self {
            directory,
            store,
            config,
            pending: false,
            task: None,
            status: watch::channel(Status::default()).1,
        }
    }

    pub(super) async fn attach(&mut self, router: std::sync::Weak<Router>) -> Result<()> {
        let identity = self.directory.join("data/identity");
        let tls = self.directory.join("data/tls");
        laoda_paths::ensure_private_dir(&identity)?;
        laoda_paths::ensure_private_dir(&tls)?;
        let mut config = if self.config.enabled {
            self.config.clone()
        } else {
            Config {
                domain: "localhost".into(),
                listen: "0.0.0.0:443".into(),
                ..Default::default()
            }
        };
        if let Ok(bind) = std::env::var("LAODA_HTTPS_BIND") {
            config.listen = bind;
        }
        let mut server = config.prepare(self.directory.clone())?;
        if !identity.join("accounts.db").try_exists()? {
            let file = identity.join("initial-password");
            if !file.try_exists()? {
                private_write(&file, random_secret()?.as_bytes())?;
            }
            server.bootstrap(std::fs::read_to_string(&file)?.trim().to_owned());
            tracing::info!(path=%file.display(),"首次登录请使用 admin 和本机初始密码");
        }
        if !config.enabled {
            server.console_only();
        }
        let local_host = local_hostname();
        if !config.enabled
            || config.agree
            || (!tls.join("cert.pem").try_exists()? && !tls.join("key.pem").try_exists()?)
        {
            let local = tls.join("self-signed").join(&config.domain);
            laoda_paths::ensure_private_dir(&local)?;
            let cert = local.join("cert.pem");
            let key = local.join("key.pem");
            let marker = local.join("local-host");
            let alias = local_host.as_deref().unwrap_or_default();
            if !cert.try_exists()?
                || !key.try_exists()?
                || std::fs::read_to_string(&marker).unwrap_or_default() != alias
            {
                let mut names = vec![
                    format!("*.{}", config.domain),
                    "localhost".into(),
                    "127.0.0.1".into(),
                    "::1".into(),
                ];
                if !alias.is_empty() {
                    names.push(alias.to_owned());
                }
                for iface in if_addrs::get_if_addrs().unwrap_or_default() {
                    if !iface.is_loopback()
                        && matches!(iface.ip(),std::net::IpAddr::V4(ip) if ip.is_private())
                    {
                        names.push(iface.ip().to_string());
                    }
                }
                // Keep the existing private key when adding or changing a local name.
                let signing_key = if key.try_exists()? {
                    rcgen::KeyPair::from_pem(&std::fs::read_to_string(&key)?)?
                } else {
                    let generated = rcgen::KeyPair::generate()?;
                    private_write(&key, generated.serialize_pem().as_bytes())?;
                    generated
                };
                let leaf = rcgen::CertificateParams::new(names)?.self_signed(&signing_key)?;
                private_write(&cert, leaf.pem().as_bytes())?;
                private_write(&marker, alias.as_bytes())?;
            }
            server.local_certificate(cert, key);
        }
        server.attach(router, local_host);
        let (tx, rx) = watch::channel(Status::default());
        self.status = rx;
        self.task = Some(tokio::spawn(async move {
            if let Err(e) = server.run(tx).await {
                tracing::error!(error=%format_args!("{e:#}"),"中枢 HTTPS 启动或运行失败");
            }
        }));
        self.status
            .wait_for(|status| status.listening)
            .await
            .context("HTTPS 未启动，请检查证书、账号和端口")?;
        tracing::info!(listen=%config.listen,"中枢管理入口 HTTPS");
        Ok(())
    }
    fn running(&self) -> bool {
        self.task.as_ref().is_some_and(|t| !t.is_finished())
    }
    async fn apply(&mut self, mut next: Config) -> Result<()> {
        if next.enabled {
            next.prepare(self.directory.clone())?;
        } else {
            next = self.config.clone();
            next.enabled = false;
        }
        let store = self.store.clone();
        let saved = next.clone();
        tokio::task::spawn_blocking(move || store.update(|c| c.gateway = saved)).await??;
        self.config = next;
        self.pending = true;
        Ok(())
    }
    fn snapshot(&self) -> Json<Value> {
        let c = &self.config;
        let status = if self.pending {
            "已保存，重启中枢后生效"
        } else if !c.enabled {
            "HTTPS 运行中 · 未启用应用映射"
        } else if !self.running() {
            "启动失败，请检查管理员、业务证书和端口，详见中枢日志"
        } else {
            "HTTPS 运行中"
        };
        let runtime = self.running().then(|| self.status.borrow().clone());
        Json(json!({
            "runtime":runtime,
            "email":c.email,"zone":c.zone,"cf_token":c.cf_token,"secret":c.secret,
            "enabled":c.enabled,"running":self.running(),"status":status,"listen":c.listen,
            "domain":c.domain,"hub_label":c.label(),"expose":c.expose,"proxies":c.proxies
        }))
    }
}
pub(super) async fn read(
    State(admin): State<Arc<Admin>>,
    identity: Option<axum::Extension<laoda_gateway_server::Identity>>,
) -> Response {
    let Some(identity) = identity.filter(|id| id.username == "admin") else {
        return StatusCode::FORBIDDEN.into_response();
    };
    let mut snapshot = admin.gateway_server.lock().await.snapshot();
    snapshot.0["user"] = json!(identity.username);
    snapshot.into_response()
}
pub(super) async fn save(
    State(admin): State<Arc<Admin>>,
    identity: Option<axum::Extension<laoda_gateway_server::Identity>>,
    Json(config): Json<Config>,
) -> Response {
    if !identity.is_some_and(|id| id.username == "admin") {
        return (
            StatusCode::FORBIDDEN,
            Json(json!({"error":"需要管理员权限"})),
        )
            .into_response();
    }
    let mut module = admin.gateway_server.lock().await;
    match module.apply(config).await {
        Ok(()) => module.snapshot().into_response(),
        Err(e) => (
            StatusCode::BAD_REQUEST,
            Json(json!({"error":e.to_string()})),
        )
            .into_response(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn exact_mdns_label_only() {
        for raw in ["Desk", "desk.local", "DESK.local.\n"] {
            assert_eq!(mdns_name(raw).as_deref(), Some("desk.local"));
        }
        for raw in [
            "",
            "*.local",
            "desk.example.com",
            "-abc",
            "a b",
            "foo.local.local",
        ] {
            assert!(mdns_name(raw).is_none());
        }
    }
    #[test]
    fn bundled_pairing_never_disables_pin_validation() {
        let mut c = Config {
            domain: "example.test".into(),
            listen: "127.0.0.1:443".into(),

            expose: "127.0.0.1:7443".into(),
            secret: format!("laoda1:{}:{}", "aa".repeat(32), "y".repeat(40)),
            ..Default::default()
        };
        let pairing = c.secret.clone();
        c.prepare(PathBuf::new()).unwrap();
        assert_eq!(c.secret, pairing);
        c.secret = format!("laoda1:bad:{}", "z".repeat(40));
        assert!(c.prepare(PathBuf::new()).is_err());
    }
    #[test]
    fn hub_label_defaults_normalizes_and_validates() {
        let mut c: Config =
            serde_json::from_str(r#"{"domain":"home.test","listen":"127.0.0.1:8443"}"#).unwrap();

        assert_eq!(c.label(), "hub");
        c.hub_label = Some(" My-Home ".into());
        c.prepare(PathBuf::new()).unwrap();
        let saved: Config = serde_json::from_value(serde_json::to_value(&c).unwrap()).unwrap();
        assert_eq!(saved.label(), "my-home");
        for bad in [
            "",
            "x.home.test",
            "-home",
            "x-",
            "a/b",
            "gateway",
            &"a".repeat(64),
        ] {
            c.hub_label = Some(bad.into());
            assert!(c.prepare(PathBuf::new()).is_err());
        }
    }
    fn load(dir: &std::path::Path) -> Module {
        let store = ConfigStore::open(dir).unwrap();
        let config = store.read().unwrap().gateway;
        Module::new(dir.into(), store, config)
    }
    #[tokio::test]
    async fn proxy_rules_persist_in_shared_config() {
        let temp = tempfile::tempdir().unwrap();
        let mut module = load(temp.path());
        module
            .store
            .update(|c| c.modules.theme = "dark".into())
            .unwrap();
        let mut draft = Config {
            enabled: true,
            domain: "home.test".into(),
            proxies: "hub=127.0.0.1:8080".into(),
            ..Default::default()
        };
        assert!(module.apply(draft.clone()).await.is_err());
        draft.proxies = "nas=192.168.1.20:8080".into();
        module.apply(draft).await.unwrap();
        let restored = load(temp.path());
        assert_eq!(restored.snapshot().0["proxies"], "nas=192.168.1.20:8080");
        assert_eq!(restored.store.read().unwrap().modules.theme, "dark");
    }
    #[tokio::test]
    async fn dns_requires_consent_and_returns_saved_token() {
        let temp = tempfile::tempdir().unwrap();
        let mut m = load(temp.path());
        let mut c = Config {
            domain: "home.test".into(),
            listen: "127.0.0.1:8443".into(),

            email: "ops@example.com".into(),
            zone: "a".repeat(32),
            cf_token: "dns-secret".into(),
            ..Default::default()
        };
        assert!(c.prepare(temp.path().into()).is_err());
        c.agree = true;
        c.enabled = true;
        m.apply(c.clone()).await.unwrap();
        for module in [&m, &load(temp.path())] {
            let response = module.snapshot().0;
            assert_eq!(response["cf_token"], "dns-secret");
            assert!(response.get("password").is_none());
        }
        c.cf_token.clear();
        assert!(m.apply(c).await.is_err());
        let restored = load(temp.path());
        assert_eq!(restored.snapshot().0["cf_token"], "dns-secret");
    }
    #[tokio::test]
    async fn relay_settings_return_complete_pairing_after_save_and_reload() {
        let temp = tempfile::tempdir().unwrap();
        let mut module = load(temp.path());
        assert_eq!(module.snapshot().0["secret"], "");
        let pairing = format!("laoda1:{}:{}", "11".repeat(32), "s".repeat(40));
        let mut draft = Config {
            domain: "home.test".into(),
            listen: "127.0.0.1:8443".into(),
            expose: "127.0.0.1:7443".into(),
            secret: pairing.clone(),
            enabled: true,
            ..Config::default()
        };
        module.apply(draft.clone()).await.unwrap();
        assert_eq!(module.snapshot().0["secret"], pairing);
        let mut restored = load(temp.path());
        draft.secret = restored.snapshot().0["secret"].as_str().unwrap().into();
        assert_eq!(draft.secret, pairing);
        restored.apply(draft.clone()).await.unwrap();
        draft.secret.clear();
        assert!(restored.apply(draft).await.is_err());
    }
}
