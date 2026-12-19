use crate::{auth::Auth, certificate::Certificates, http};
use anyhow::{Context, Result, bail, ensure};
use std::{collections::HashMap, net::SocketAddr, sync::Arc};
use tokio::{net::TcpListener, task::JoinSet};
use tokio_rustls::TlsAcceptor;

pub const SETUP_TIMEOUT: std::time::Duration = std::time::Duration::from_secs(10);

pub struct Gateway {
    https: TcpListener,
    tls: TlsAcceptor,
    state: Arc<State>,
}

pub struct State {
    pub local_host: Option<String>,
    pub hub: Option<(String, std::sync::Weak<axum::Router>)>,
    domain: String,
    addr: SocketAddr,
    routes: HashMap<String, SocketAddr>,
    pub auth: Option<Auth>,
    pub dashboard: String,
}

impl Gateway {
    pub async fn bind(
        addr: SocketAddr,
        domain: String,
        certificates: Arc<Certificates>,
        auth: Option<Auth>,
        routes: HashMap<String, SocketAddr>,
    ) -> Result<Self> {
        ensure!(
            routes.is_empty() || auth.is_some(),
            "反向代理需要先初始化管理员账号"
        );
        let mut https_tls = rustls::ServerConfig::builder_with_provider(crate::provider())
            .with_safe_default_protocol_versions()?
            .with_no_client_auth()
            .with_cert_resolver(certificates);
        https_tls.alpn_protocols = vec![b"http/1.1".to_vec()];
        let https = TcpListener::bind(addr).await.context("binding HTTPS")?;
        let addr = https.local_addr()?;
        Ok(Self {
            https,
            tls: TlsAcceptor::from(Arc::new(https_tls)),
            state: Arc::new(State {
                local_host: None,
                hub: None,
                addr,
                dashboard: https_url(&format!("gateway.{domain}"), addr.port()),
                auth,
                domain,
                routes,
            }),
        })
    }

    pub fn attach(
        &mut self,
        label: &str,
        router: std::sync::Weak<axum::Router>,
        local_host: Option<String>,
    ) {
        let state = Arc::get_mut(&mut self.state).expect("attach before serving");
        let host = format!("{label}.{}", state.domain);
        state.dashboard = state.origin(&host);
        state.local_host = local_host;
        state.hub = Some((host, router));
    }
    pub fn addr(&self) -> SocketAddr {
        self.state.addr
    }

    pub async fn run_with_expose(self, expose: Option<crate::expose::Config>) -> Result<()> {
        let relay = async {
            if let Some(config) = expose {
                config.run(self.state.clone(), self.tls.clone()).await;
            }
            std::future::pending::<()>().await
        };
        tokio::pin!(relay);
        let mut visitors = JoinSet::new();
        loop {
            tokio::select! {
                _ = &mut relay => unreachable!(),
                result = self.https.accept(), if visitors.len() < 4096 => {
                    let (socket, peer) = result?;
                    if socket.set_nodelay(true).is_err() { continue; }
                    visitors.spawn(http::serve(self.tls.clone(), socket, peer, self.state.clone()));
                }
                Some(_) = visitors.join_next(), if !visitors.is_empty() => {}
            }
        }
    }
}

pub fn https_url(host: &str, port: u16) -> String {
    if port == 443 {
        format!("https://{host}")
    } else {
        format!("https://{host}:{port}")
    }
}

pub(super) fn http_domain(requested: &str, suffix: &str) -> Result<String> {
    let name = requested.to_ascii_lowercase();
    let label = match name.split_once('.') {
        Some((label, domain)) if domain == suffix => label,
        Some(_) => bail!("无效或保留的子域名"),
        None => name.as_str(),
    };
    if !(1..=63).contains(&label.len())
        || label.len() + 1 + suffix.len() > 253
        || label == "gateway"
        || label.starts_with('-')
        || label.ends_with('-')
        || !label
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || b == b'-')
    {
        bail!("无效或保留的子域名");
    }
    Ok(format!("{label}.{suffix}"))
}

impl State {
    pub fn route(&self, host: &str) -> Option<SocketAddr> {
        self.routes.get(host).copied()
    }
    pub fn origin(&self, host: &str) -> String {
        https_url(host, self.addr.port())
    }
    pub fn is_dashboard(&self, host: &str) -> bool {
        self.hub.is_none() && host.strip_prefix("gateway.") == Some(&self.domain)
    }
}

pub fn proxy_routes(
    input: &str,
    suffix: &str,
    hub_label: Option<&str>,
) -> Result<HashMap<String, SocketAddr>> {
    ensure!(input.len() <= 16 * 1024, "反向代理配置过长");
    let mut routes = HashMap::new();
    for (index, line) in input.lines().enumerate() {
        let line = line.trim();
        if line.is_empty() {
            continue;
        }
        let n = index + 1;
        let (name, target) = line
            .split_once('=')
            .with_context(|| format!("代理规则第 {n} 行应为 子域名=IP:端口"))?;
        let name = http_domain(name.trim(), suffix)
            .with_context(|| format!("代理规则第 {n} 行的子域名无效"))?;
        ensure!(
            hub_label.is_none_or(|label| name != format!("{label}.{suffix}")),
            "代理规则第 {n} 行不能使用中枢域名"
        );
        let target: SocketAddr = target
            .trim()
            .parse()
            .with_context(|| format!("代理规则第 {n} 行的目标必须是 IP:端口"))?;
        let ip = match target.ip() {
            std::net::IpAddr::V6(ip) => ip.to_ipv4_mapped().map_or(ip.into(), Into::into),
            ip => ip,
        };
        ensure!(
            target.port() > 0
                && !ip.is_unspecified()
                && !ip.is_multicast()
                && ip != std::net::Ipv4Addr::BROADCAST,
            "代理规则第 {n} 行的目标无效"
        );
        ensure!(
            routes.insert(name, target).is_none(),
            "代理规则第 {n} 行的子域名重复"
        );
        ensure!(routes.len() <= 128, "最多支持 128 条代理规则");
    }
    Ok(routes)
}
