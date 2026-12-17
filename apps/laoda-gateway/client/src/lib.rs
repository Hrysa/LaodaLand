//! Tokio client for a self-hosted Laoda Gateway. Keep the returned Tunnel alive
//! for as long as the public address should be reachable.
use std::{net::SocketAddr, sync::Arc, time::Duration};

use anyhow::{Context, Result, bail, ensure};
pub use laoda_gateway_protocol::Kind;
use laoda_gateway_protocol::{self as wire, Register, Reply, SETUP_TIMEOUT};
use quinn::{Connection, Endpoint, RecvStream, SendStream, crypto::rustls::QuicClientConfig};
use rustls::{
    RootCertStore,
    pki_types::{CertificateDer, ServerName, pem::PemObject},
};
use tokio::{
    io,
    net::{TcpStream, lookup_host},
    task::{JoinHandle, JoinSet},
    time::timeout,
};

#[derive(Clone)]
pub struct Client {
    host: String,
    port: u16,
    token: String,
    roots: RootCertStore,
    start_disabled: bool,
}

impl Client {
    /// Supply the gateway DNS name (optionally followed by :port) and shared secret.
    pub fn new(server: &str, token: impl Into<String>) -> Result<Self> {
        let token = token.into();
        wire::validate_token(&token)?;
        let (host, port) = match server.rsplit_once(':') {
            Some((host, port)) => (host, port.parse().context("invalid gateway port")?),
            None => (server, 443),
        };
        ensure!(
            port > 0 && matches!(ServerName::try_from(host), Ok(ServerName::DnsName(_))),
            "expected gateway DNS name with optional :port"
        );
        Ok(Self {
            host: host.to_owned(),
            port,
            token,
            start_disabled: false,
            roots: RootCertStore::from_iter(webpki_roots::TLS_SERVER_ROOTS.iter().cloned()),
        })
    }

    /// Start each new tunnel closed until the dashboard administrator enables it.
    pub fn with_start_disabled(mut self, disabled: bool) -> Self {
        self.start_disabled = disabled;
        self
    }

    /// Trust a private CA in addition to the built-in public roots.
    pub fn with_ca_pem(mut self, pem: &[u8]) -> Result<Self> {
        let mut certs = CertificateDer::pem_slice_iter(pem).peekable();
        ensure!(certs.peek().is_some(), "no PEM certificates in CA file");
        for cert in certs {
            self.roots.add(cert?)?;
        }
        Ok(self)
    }

    /// Require a Gateway account when auth is true. Credentials stay at the gateway.
    pub async fn open_http(&self, target: &str, auth: bool) -> Result<Tunnel> {
        self.open(Kind::http(auth), target).await
    }

    /// Request a specific HTTP subdomain, e.g. "app" or "app.tunnel.example.com".
    /// Fails if the name is unavailable. The lease lasts until disconnect.
    pub async fn open_http_with_domain(
        &self,
        target: &str,
        domain: &str,
        auth: bool,
    ) -> Result<Tunnel> {
        ensure!(
            (1..=253).contains(&domain.len()) && domain.is_ascii(),
            "invalid HTTP domain"
        );
        self.open_tunnel(Kind::http(auth), target, Some(domain))
            .await
    }

    /// Open one independent tunnel. The local origin is dialed on demand.
    pub async fn open(&self, kind: Kind, target: &str) -> Result<Tunnel> {
        self.open_tunnel(kind, target, None).await
    }

    async fn open_tunnel(&self, kind: Kind, target: &str, domain: Option<&str>) -> Result<Tunnel> {
        let target = timeout(SETUP_TIMEOUT, lookup_host(target))
            .await??
            .collect::<Vec<_>>();
        ensure!(
            !target.is_empty() && target.iter().all(|addr| addr.port() != 0),
            "expected a local host:port"
        );
        let mut tls = rustls::ClientConfig::builder_with_provider(wire::provider())
            .with_protocol_versions(&[&rustls::version::TLS13])?
            .with_root_certificates(self.roots.clone())
            .with_no_client_auth();
        tls.alpn_protocols = vec![wire::ALPN.to_vec()];
        let mut config = quinn::ClientConfig::new(Arc::new(QuicClientConfig::try_from(tls)?));
        config.transport_config(Arc::new(wire::transport(wire::MAX_STREAMS)));

        let addresses =
            timeout(SETUP_TIMEOUT, lookup_host((self.host.as_str(), self.port))).await??;
        let mut last_error = anyhow::anyhow!("gateway name resolved to no addresses");
        for address in addresses {
            match self.connect(address, config.clone()).await {
                Ok((endpoint, connection)) => {
                    let public_addr =
                        timeout(SETUP_TIMEOUT, self.register(&connection, kind, domain))
                            .await
                            .context("gateway registration timed out")??;
                    let task = tokio::spawn(forward(connection.clone(), target.into()));
                    return Ok(Tunnel {
                        public_addr,
                        endpoint,
                        connection,
                        task,
                    });
                }
                Err(err) => last_error = err,
            }
        }
        Err(last_error).context("could not connect to gateway over QUIC")
    }

    async fn connect(
        &self,
        addr: SocketAddr,
        config: quinn::ClientConfig,
    ) -> Result<(Endpoint, Connection)> {
        let bind = if addr.is_ipv4() {
            "0.0.0.0:0"
        } else {
            "[::]:0"
        };
        let endpoint = Endpoint::client(bind.parse()?)?;
        let connecting = endpoint.connect_with(config, addr, &self.host)?;
        let connection = timeout(SETUP_TIMEOUT, connecting).await??;
        Ok((endpoint, connection))
    }

    async fn register(
        &self,
        connection: &Connection,
        kind: Kind,
        domain: Option<&str>,
    ) -> Result<String> {
        let (mut tx, mut rx) = connection.open_bi().await?;
        wire::send(
            &mut tx,
            &Register {
                kind: if self.start_disabled {
                    wire::Registration::Disabled { disabled: kind }
                } else {
                    wire::Registration::Enabled(kind)
                },
                token: self.token.clone(),
                domain: domain.map(str::to_owned),
            },
        )
        .await?;
        match wire::receive(&mut rx).await? {
            Reply::Bound(addr) => {
                // Old servers ignore unknown registration fields. Never forward on a random URL.
                if let Some(requested) = domain {
                    let host = addr
                        .strip_prefix("https://")
                        .and_then(|s| s.split(':').next())
                        .unwrap_or_default();
                    ensure!(
                        host.eq_ignore_ascii_case(requested)
                            || host
                                .split_once('.')
                                .is_some_and(|(label, _)| label.eq_ignore_ascii_case(requested)),
                        "gateway did not honor the requested domain {requested}, check the server version"
                    );
                }
                Ok(addr)
            }
            Reply::InvalidDomain => bail!(
                "invalid HTTP domain: use one DNS label under the gateway suffix, 'gateway' is reserved"
            ),
            Reply::DomainInUse => bail!("requested HTTP domain is already in use"),
            Reply::DashboardUnavailable => {
                bail!("starting disabled requires an enabled gateway dashboard")
            }
            Reply::AuthUnavailable => bail!("gateway account authentication is not configured"),
            Reply::Denied => bail!("gateway rejected the token"),
            Reply::Unavailable => bail!("gateway has no available public endpoint"),
        }
    }
}

/// Dropping this handle closes the tunnel and stops the local forwarding tasks.
#[must_use]
pub struct Tunnel {
    public_addr: String,
    endpoint: Endpoint,
    connection: Connection,
    task: JoinHandle<()>,
}

impl Tunnel {
    /// HTTPS URL for HTTP, or host:port for TCP.
    pub fn public_addr(&self) -> &str {
        &self.public_addr
    }

    /// Wait for a disconnect. Reopen explicitly to obtain a new address.
    pub async fn closed(&self) -> quinn::ConnectionError {
        self.connection.closed().await
    }

    /// Notify the server and allow the QUIC endpoint to drain.
    pub async fn close(self) {
        self.connection.close(0u32.into(), b"closed");
        self.endpoint.wait_idle().await;
    }
}

impl Drop for Tunnel {
    fn drop(&mut self) {
        self.connection.close(0u32.into(), b"closed");
        self.task.abort();
    }
}

async fn forward(connection: Connection, target: Arc<[SocketAddr]>) {
    let mut tasks = JoinSet::new();
    loop {
        tokio::select! {
            stream = connection.accept_bi() => {
                let Ok((tx, rx)) = stream else { break };
                tasks.spawn(bridge(tx, rx, target.clone()));
            }
            Some(_) = tasks.join_next(), if !tasks.is_empty() => {}
        }
    }
}

async fn bridge(mut tx: SendStream, mut rx: RecvStream, target: Arc<[SocketAddr]>) -> Result<()> {
    // A byte on the new QUIC stream wakes accept_bi even for server-first TCP
    // protocols, where the visitor waits for the origin's greeting.
    let mut socket = timeout(Duration::from_secs(8), async {
        let mut op = [0];
        rx.read_exact(&mut op).await?;
        ensure!(op[0] == wire::OPEN, "unexpected stream type");
        let socket = TcpStream::connect(&target[..]).await?;
        socket.set_nodelay(true)?;
        tx.write_all(&[wire::READY]).await?;
        Ok::<_, anyhow::Error>(socket)
    })
    .await??;
    io::copy_bidirectional(&mut io::join(rx, tx), &mut socket).await?;
    Ok(())
}
