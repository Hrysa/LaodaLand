use crate::certificate::Certificates;
use anyhow::{Context, Result, ensure};
use laoda_gateway_protocol::{self as wire, Kind, Register, Reply, SETUP_TIMEOUT};
use quinn::{Connection, Endpoint, RecvStream, SendStream, crypto::rustls::QuicServerConfig};
use rand::seq::SliceRandom;
use std::{
    collections::HashMap,
    net::SocketAddr,
    ops::RangeInclusive,
    sync::{Arc, Mutex},
};
use subtle::ConstantTimeEq;
use tokio::{
    io,
    net::{TcpListener, TcpSocket, TcpStream},
    sync::{mpsc, oneshot, watch},
    task::JoinSet,
    time::timeout,
};
use tokio_rustls::TlsAcceptor;

use crate::{auth::Auth, http};
use std::time::Instant;

#[derive(Clone)]
pub struct Route {
    pub id: String,
    pub address: String,
    pub kind: Kind,
    pub connection: Connection,
    pub since: Instant,
    // Each opening gets a new lifetime. Closing it also revokes existing HTTP streams.
    pub active: Option<watch::Receiver<()>>,
    control: mpsc::Sender<Toggle>,
}

pub enum ToggleError {
    Gone,
    PortBusy,
}

struct Toggle {
    enabled: bool,
    done: oneshot::Sender<Result<(), ToggleError>>,
}

pub struct Gateway {
    https: TcpListener,
    quic: Endpoint,
    tls: TlsAcceptor,
    state: Arc<State>,
}

pub struct State {
    domain: String,
    addr: SocketAddr,
    ports: RangeInclusive<u16>,
    token: String,
    routes: Mutex<HashMap<String, Route>>,
    pub auth: Option<Auth>,
    pub dashboard: String,
}

impl Gateway {
    pub async fn bind(
        addr: SocketAddr,
        domain: String,
        ports: RangeInclusive<u16>,
        token: String,
        certificates: Arc<Certificates>,
        auth: Option<Auth>,
    ) -> Result<Self> {
        let mut https_tls = rustls::ServerConfig::builder_with_provider(wire::provider())
            .with_safe_default_protocol_versions()?
            .with_no_client_auth()
            .with_cert_resolver(certificates.clone());
        https_tls.alpn_protocols = vec![b"http/1.1".to_vec()];
        let mut tunnel_tls = rustls::ServerConfig::builder_with_provider(wire::provider())
            .with_protocol_versions(&[&rustls::version::TLS13])?
            .with_no_client_auth()
            .with_cert_resolver(certificates);
        tunnel_tls.alpn_protocols = vec![wire::ALPN.to_vec()];
        let mut config =
            quinn::ServerConfig::with_crypto(Arc::new(QuicServerConfig::try_from(tunnel_tls)?));
        config.transport_config(Arc::new(wire::transport(1)));
        let https = TcpListener::bind(addr).await.context("binding HTTPS")?;
        let addr = https.local_addr()?;
        let quic = Endpoint::server(config, addr).context("binding QUIC")?;
        Ok(Self {
            https,
            quic,
            tls: TlsAcceptor::from(Arc::new(https_tls)),
            state: Arc::new(State {
                addr,
                dashboard: https_url(&format!("gateway.{domain}"), addr.port()),
                auth,
                domain,
                ports,
                token,
                routes: Mutex::default(),
            }),
        })
    }

    pub fn addr(&self) -> SocketAddr {
        self.state.addr
    }

    pub async fn run(self) -> Result<()> {
        let mut sessions = JoinSet::new();
        let mut visitors = JoinSet::new();
        loop {
            tokio::select! {
                Some(incoming) = self.quic.accept() => {
                    if sessions.len() >= 1024 {
                        incoming.refuse();
                    } else {
                        sessions.spawn(session(incoming, self.state.clone()));
                    }
                }
                result = self.https.accept(), if visitors.len() < 4096 => {
                    let (socket, peer) = result?;
                    visitors.spawn(http::serve(self.tls.clone(), socket, peer, self.state.clone()));
                }
                Some(_) = sessions.join_next(), if !sessions.is_empty() => {}
                Some(_) = visitors.join_next(), if !visitors.is_empty() => {}
            }
        }
    }
}

impl Drop for Gateway {
    fn drop(&mut self) {
        self.quic.close(0u32.into(), b"server shutdown");
    }
}

pub fn https_url(host: &str, port: u16) -> String {
    if port == 443 {
        format!("https://{host}")
    } else {
        format!("https://{host}:{port}")
    }
}

fn http_domain(requested: &str, suffix: &str) -> Result<String, Reply> {
    let name = requested.to_ascii_lowercase();
    let label = match name.split_once('.') {
        Some((label, domain)) if domain == suffix => label,
        Some(_) => return Err(Reply::InvalidDomain),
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
        return Err(Reply::InvalidDomain);
    }
    Ok(format!("{label}.{suffix}"))
}

impl State {
    pub fn route(&self, host: &str) -> Option<Route> {
        self.routes.lock().unwrap().get(host).cloned()
    }

    pub fn routes(&self) -> Vec<Route> {
        let mut routes: Vec<_> = self.routes.lock().unwrap().values().cloned().collect();
        routes.sort_by_key(|r| std::cmp::Reverse(r.since));
        routes
    }

    pub async fn set_enabled(&self, id: &str, enabled: bool) -> Result<(), ToggleError> {
        let control = self
            .routes
            .lock()
            .unwrap()
            .values()
            .find(|route| route.id == id)
            .map(|route| route.control.clone())
            .ok_or(ToggleError::Gone)?;
        let (done, result) = oneshot::channel();
        control
            .send(Toggle { enabled, done })
            .await
            .map_err(|_| ToggleError::Gone)?;
        result.await.map_err(|_| ToggleError::Gone)?
    }

    pub fn disconnect(&self, id: &str) -> bool {
        let routes = self.routes.lock().unwrap();
        let Some(route) = routes.values().find(|r| r.id == id) else {
            return false;
        };
        route.connection.close(
            wire::ADMIN_DISCONNECT.into(),
            b"disconnected by administrator",
        );
        true
    }

    pub fn origin(&self, host: &str) -> String {
        https_url(host, self.addr.port())
    }
    pub fn is_dashboard(&self, host: &str) -> bool {
        host.strip_prefix("gateway.") == Some(&self.domain)
    }

    fn allocate(
        self: &Arc<Self>,
        connection: &Connection,
        kind: Kind,
        domain: Option<&str>,
        enabled: bool,
    ) -> Result<Lease, Reply> {
        let (mut routes, key, address, tcp_addr, listener) = if kind == Kind::Tcp {
            if domain.is_some() {
                return Err(Reply::InvalidDomain);
            }
            let mut ports: Vec<_> = self.ports.clone().collect();
            ports.shuffle(&mut rand::rng());
            ports
                .into_iter()
                .find_map(|port| {
                    let key = format!("tcp:{port}");
                    // Keep the reservation check, listen and insertion atomic. A disabled
                    // registration must never share its port with a pending listener.
                    let routes = self.routes.lock().unwrap();
                    if routes.contains_key(&key) {
                        return None;
                    }
                    let addr = SocketAddr::new(self.addr.ip(), port);
                    let listener = tcp_endpoint(addr, enabled).ok()?;
                    Some((
                        routes,
                        key,
                        format!("gateway.{}:{port}", self.domain),
                        Some(addr),
                        listener,
                    ))
                })
                .ok_or(Reply::Unavailable)?
        } else {
            let name = match domain {
                Some(requested) => http_domain(requested, &self.domain)?,
                None => format!("{:024x}.{}", rand::random::<u128>() >> 32, self.domain),
            };
            let address = self.origin(&name);
            let routes = self.routes.lock().unwrap();
            if routes.contains_key(&name) {
                return Err(if domain.is_some() {
                    Reply::DomainInUse
                } else {
                    Reply::Unavailable
                });
            }
            (routes, name, address, None, None)
        };
        let (control, commands) = mpsc::channel(8);
        let lifetime = enabled.then(|| watch::Sender::new(()));
        routes.insert(
            key.clone(),
            Route {
                id: format!("{:032x}", rand::random::<u128>()),
                address: address.clone(),
                kind,
                connection: connection.clone(),
                since: Instant::now(),
                active: lifetime.as_ref().map(watch::Sender::subscribe),
                control,
            },
        );
        Ok(Lease {
            state: self.clone(),
            key,
            address,
            tcp_addr,
            listener,
            lifetime,
            commands,
        })
    }
}

// Probe availability without ever calling listen() for a closed tunnel.
// The routes map reserves the port across switches within this gateway.
fn tcp_endpoint(addr: SocketAddr, enabled: bool) -> io::Result<Option<TcpListener>> {
    let socket = if addr.is_ipv4() {
        TcpSocket::new_v4()?
    } else {
        TcpSocket::new_v6()?
    };
    #[cfg(unix)]
    socket.set_reuseaddr(true)?;
    socket.bind(addr)?;
    enabled.then(|| socket.listen(1024)).transpose()
}

struct Lease {
    state: Arc<State>,
    key: String,
    address: String,
    tcp_addr: Option<SocketAddr>,
    listener: Option<TcpListener>,
    lifetime: Option<watch::Sender<()>>,
    commands: mpsc::Receiver<Toggle>,
}

impl Lease {
    async fn set_enabled(
        &mut self,
        enabled: bool,
        visitors: &mut JoinSet<Result<()>>,
    ) -> Result<(), ToggleError> {
        if enabled == self.lifetime.is_some() {
            return Ok(());
        }
        if enabled {
            if let Some(addr) = self.tcp_addr {
                self.listener = tcp_endpoint(addr, true).map_err(|_| ToggleError::PortBusy)?;
            }
            self.lifetime = Some(watch::Sender::new(()));
        } else {
            self.listener = None;
            self.lifetime = None;
        }
        {
            let mut routes = self.state.routes.lock().unwrap();
            let route = routes.get_mut(&self.key).ok_or(ToggleError::Gone)?;
            route.active = self.lifetime.as_ref().map(watch::Sender::subscribe);
        }
        if !enabled {
            visitors.shutdown().await;
        }
        Ok(())
    }

    async fn run(&mut self, connection: &Connection) -> Result<()> {
        let mut visitors = JoinSet::new();
        loop {
            tokio::select! {
                biased;
                _ = connection.closed() => return Ok(()),
                Some(cmd) = self.commands.recv() => {
                    let result = self.set_enabled(cmd.enabled, &mut visitors).await;
                    let _ = cmd.done.send(result);
                }
                Some(_) = visitors.join_next(), if !visitors.is_empty() => {}
                result = async { self.listener.as_ref().unwrap().accept().await },
                    if self.listener.is_some() && visitors.len() < wire::MAX_STREAMS as usize => {
                    let (socket, _) = result?;
                    visitors.spawn(tcp_visit(socket, connection.clone()));
                }
            }
        }
    }
}

impl Drop for Lease {
    fn drop(&mut self) {
        // Finish clearing host grants before another client can claim this name.
        let mut routes = self.state.routes.lock().unwrap();
        routes.remove(&self.key);
        if let Some(auth) = &self.state.auth {
            auth.forget_host(&self.key);
        }
    }
}
async fn session(incoming: quinn::Incoming, state: Arc<State>) -> Result<()> {
    let (connection, mut tx, request) = timeout(SETUP_TIMEOUT, async {
        let connection = incoming.await?;
        let (tx, mut rx) = connection.accept_bi().await?;
        let request: Register = wire::receive(&mut rx).await?;
        Ok::<_, anyhow::Error>((connection, tx, request))
    })
    .await??;
    if !bool::from(state.token.as_bytes().ct_eq(request.token.as_bytes())) {
        reject(&mut tx, Reply::Denied).await?;
        return Ok(());
    }

    let (kind, enabled) = match request.kind {
        wire::Registration::Enabled(kind) => (kind, true),
        wire::Registration::Disabled { disabled } => (disabled, false),
    };
    if !enabled && state.auth.is_none() {
        reject(&mut tx, Reply::DashboardUnavailable).await?;
        return Ok(());
    }
    if kind == Kind::AuthenticatedHttp && state.auth.is_none() {
        reject(&mut tx, Reply::AuthUnavailable).await?;
        return Ok(());
    }
    let mut lease = match state.allocate(&connection, kind, request.domain.as_deref(), enabled) {
        Ok(lease) => lease,
        Err(reply) => {
            reject(&mut tx, reply).await?;
            return Ok(());
        }
    };
    wire::send(&mut tx, &Reply::Bound(lease.address.clone())).await?;
    eprintln!("Tunnel registered: {} (enabled={enabled})", lease.address);
    lease.run(&connection).await?;
    eprintln!("Tunnel disconnected: {}", lease.address);
    Ok(())
}

async fn reject(tx: &mut SendStream, reply: Reply) -> Result<()> {
    wire::send(tx, &reply).await?;
    // QUIC close can overtake a final stream write, so wait for the ACK.
    timeout(SETUP_TIMEOUT, tx.stopped()).await??;
    Ok(())
}

pub async fn open_stream(connection: &Connection) -> Result<io::Join<RecvStream, SendStream>> {
    timeout(SETUP_TIMEOUT, async {
        let (mut tx, mut rx) = connection.open_bi().await?;
        tx.write_all(&[wire::OPEN]).await?;
        let mut ready = [0];
        rx.read_exact(&mut ready).await?;
        ensure!(ready[0] == wire::READY, "local service unavailable");
        Ok(io::join(rx, tx))
    })
    .await?
}

async fn tcp_visit(mut socket: TcpStream, connection: Connection) -> Result<()> {
    socket.set_nodelay(true)?;
    let mut stream = open_stream(&connection).await?;
    io::copy_bidirectional(&mut socket, &mut stream).await?;
    Ok(())
}
