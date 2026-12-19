//! One outbound h2 connection: one CONNECT control stream, one CONNECT per visitor.
use crate::{
    gateway::{SETUP_TIMEOUT, State},
    http,
    status::{Monitor, report},
};
use anyhow::{Context, Result, bail, ensure};
use http_body_util::Empty;
use hyper::{
    Request,
    body::Bytes,
    client::conn::http2::{Builder, SendRequest},
    http::uri::Authority,
    upgrade::Upgraded,
};
use hyper_util::rt::{TokioExecutor, TokioIo, TokioTimer};
use rustls::{
    ClientConfig, RootCertStore,
    pki_types::{CertificateDer, ServerName},
};
use std::{net::SocketAddr, sync::Arc, time::Duration};
use tokio::{
    io::{self, AsyncBufReadExt, AsyncReadExt, BufReader},
    net::TcpStream,
    task::JoinSet,
    time::{Instant, sleep, timeout},
};
use tokio_rustls::{TlsAcceptor, TlsConnector};

type Sender = SendRequest<Empty<Bytes>>;
pub struct Config {
    pub(crate) status: Option<Monitor>,
    endpoint: Authority,
    name: ServerName<'static>,
    connector: TlsConnector,
    token: String,
}
impl Config {
    pub fn new(addr: String, token: String, pin: &str) -> Result<Self> {
        ensure!(
            (32..=256).contains(&token.len()) && token.bytes().all(|b| b.is_ascii_graphic()),
            "Expose 密钥须为 32–256 位无空格可打印 ASCII 字符"
        );
        let endpoint: Authority = addr.parse()?;
        ensure!(
            !addr.contains('@') && endpoint.port_u16().unwrap_or_default() != 0,
            "expected --expose host:port"
        );
        let name = ServerName::try_from(endpoint.host().trim_matches(['[', ']']).to_owned())?;
        let hash = pin
            .strip_prefix("SHA256:")
            .context("expected SHA256: Expose pin")?;
        ensure!(
            hash.len() == 64 && hash.bytes().all(|c| c.is_ascii_hexdigit()),
            "invalid Expose SPKI fingerprint"
        );
        let mut bytes = [0; 32];
        for (i, byte) in bytes.iter_mut().enumerate() {
            *byte = u8::from_str_radix(&hash[i * 2..i * 2 + 2], 16)?;
        }
        let mut tls = ClientConfig::builder_with_provider(crate::provider())
            .with_safe_default_protocol_versions()?
            .dangerous()
            .with_custom_certificate_verifier(Arc::new(PinnedRelay(bytes)))
            .with_no_client_auth();
        tls.alpn_protocols = vec![b"h2".to_vec()];
        Ok(Self {
            status: None,
            endpoint,
            name,
            connector: Arc::new(tls).into(),
            token,
        })
    }
    pub async fn run(self, state: Arc<State>, tls: TlsAcceptor) {
        let mut delay = 1;
        loop {
            report(
                self.status.as_ref(),
                "expose",
                "connecting",
                "working",
                "正在连接 Expose",
            );
            let start = Instant::now();
            let result = self.session(state.clone(), tls.clone()).await;
            if start.elapsed().as_secs() >= 30 {
                delay = 1;
            }
            let reason = match &result {
                Ok(()) => "连接已关闭",
                Err(error) if error.chain().any(|e| e.is::<tokio::time::error::Elapsed>()) => {
                    "连接或认证超时"
                }
                Err(error)
                    if error
                        .chain()
                        .any(|e| e.to_string().contains("Expose public key mismatch")) =>
                {
                    "Expose 公钥不匹配，请核对配对密钥"
                }
                Err(error)
                    if error
                        .chain()
                        .any(|e| e.to_string().starts_with("Expose refused stream: 403")) =>
                {
                    "认证被拒绝，请核对配对密钥或确认 Expose 未被其他中枢占用（HTTP 403）"
                }
                Err(error) => match error.to_string().as_str() {
                    "Expose TCP connection failed" => "无法连接 Expose，请检查地址、端口和网络",
                    "Expose TLS handshake failed" | "Expose requires h2" => {
                        "Expose TLS 或 HTTP/2 握手失败"
                    }
                    _ => "Expose 控制连接断开或建立失败",
                },
            };
            report(
                self.status.as_ref(),
                "expose",
                "retry",
                "error",
                format!("{reason}。{delay} 秒后重试"),
            );
            sleep(Duration::from_secs(delay)).await;
            delay = (delay * 2).min(30);
        }
    }
    async fn session(&self, state: Arc<State>, tls: TlsAcceptor) -> Result<()> {
        let (sender, driver) = timeout(SETUP_TIMEOUT, async {
            let socket = TcpStream::connect(self.endpoint.as_str())
                .await
                .context("Expose TCP connection failed")?;
            socket.set_nodelay(true)?;
            let stream = self
                .connector
                .connect(self.name.clone(), socket)
                .await
                .context("Expose TLS handshake failed")?;
            ensure!(
                stream.get_ref().1.alpn_protocol() == Some(b"h2"),
                "Expose requires h2"
            );
            Ok::<_, anyhow::Error>(
                Builder::new(TokioExecutor::new())
                    .timer(TokioTimer::new())
                    .keep_alive_interval(Duration::from_secs(15))
                    .keep_alive_timeout(Duration::from_secs(10))
                    .handshake(TokioIo::new(stream))
                    .await?,
            )
        })
        .await??;
        tokio::select! {
            result = driver => Ok(result?),
            result = self.control(sender, state, tls) => result,
        }
    }
    async fn control(&self, sender: Sender, state: Arc<State>, tls: TlsAcceptor) -> Result<()> {
        let channel = connect(
            sender.clone(),
            self.endpoint.clone(),
            "control",
            Some(&self.token),
        )
        .await?;
        report(
            self.status.as_ref(),
            "expose",
            "connected",
            "success",
            "Expose 已连接并通过认证",
        );
        let (rx, _tx) = io::split(channel);
        let mut rx = BufReader::new(rx);
        let mut tasks = JoinSet::new();
        let mut line = Vec::new();
        loop {
            let mut limited = (&mut rx).take(512 - line.len() as u64);
            let n = tokio::select! {
                n = limited.read_until(b'\n', &mut line) => n,
                Some(_) = tasks.join_next(), if !tasks.is_empty() => continue,
            };
            ensure!(
                n? > 0 && line.last() == Some(&b'\n'),
                "control stream closed or oversized message"
            );
            let fields = std::str::from_utf8(&line)?
                .split_ascii_whitespace()
                .collect::<Vec<_>>();
            match fields.as_slice() {
                ["IN", visitor, "0", "-", peer] if tasks.len() < 1024 => {
                    let visitor = visitor.parse::<u64>()?.to_string();
                    let peer = peer.parse::<SocketAddr>()?;
                    let sender = sender.clone();
                    let endpoint = self.endpoint.clone();
                    let state = state.clone();
                    let tls = tls.clone();
                    tasks.spawn(async move {
                        let socket = connect(sender, endpoint, &visitor, None).await?;
                        http::serve(tls, socket, peer, state).await
                    });
                }
                ["IN", _, "0", "-", _] => {}
                _ => bail!("invalid control message"),
            }
            line.clear();
        }
    }
}
async fn connect(
    mut sender: Sender,
    endpoint: Authority,
    id: &str,
    secret: Option<&str>,
) -> Result<TokioIo<Upgraded>> {
    timeout(SETUP_TIMEOUT, async {
        let mut req = Request::connect(endpoint).header("x-visitor", id);
        if let Some(secret) = secret {
            let mut value = hyper::header::HeaderValue::from_str(secret)?;
            value.set_sensitive(true);
            req = req.header("authorization", value);
        }
        sender.ready().await?;
        let response = sender.send_request(req.body(Empty::new())?).await?;
        ensure!(
            response.status() == 200,
            "Expose refused stream: {}",
            response.status()
        );
        Ok(TokioIo::new(hyper::upgrade::on(response).await?))
    })
    .await?
}

// The out-of-band SPKI identifies the relay instead of a DNS name.
// Authenticate the self-signed leaf, its validity and its TLS proof of possession.
#[derive(Debug)]
struct PinnedRelay([u8; 32]);
impl rustls::client::danger::ServerCertVerifier for PinnedRelay {
    fn verify_server_cert(
        &self,
        leaf: &CertificateDer<'_>,
        _chain: &[CertificateDer<'_>],
        _name: &ServerName<'_>,
        _ocsp: &[u8],
        now: rustls::pki_types::UnixTime,
    ) -> Result<rustls::client::danger::ServerCertVerified, rustls::Error> {
        let parsed = rustls::server::ParsedCertificate::try_from(leaf)?;
        let hash = ring::digest::digest(
            &ring::digest::SHA256,
            parsed.subject_public_key_info().as_ref(),
        );
        if hash.as_ref() != self.0 {
            return Err(rustls::Error::General("Expose public key mismatch".into()));
        }
        let mut roots = RootCertStore::empty();
        roots.add(leaf.clone())?;
        rustls::client::verify_server_cert_signed_by_trust_anchor(
            &parsed,
            &roots,
            &[],
            now,
            crate::provider().signature_verification_algorithms.all,
        )?;
        Ok(rustls::client::danger::ServerCertVerified::assertion())
    }
    fn verify_tls12_signature(
        &self,
        message: &[u8],
        cert: &CertificateDer<'_>,
        dss: &rustls::DigitallySignedStruct,
    ) -> Result<rustls::client::danger::HandshakeSignatureValid, rustls::Error> {
        rustls::crypto::verify_tls12_signature(
            message,
            cert,
            dss,
            &crate::provider().signature_verification_algorithms,
        )
    }
    fn verify_tls13_signature(
        &self,
        message: &[u8],
        cert: &CertificateDer<'_>,
        dss: &rustls::DigitallySignedStruct,
    ) -> Result<rustls::client::danger::HandshakeSignatureValid, rustls::Error> {
        rustls::crypto::verify_tls13_signature(
            message,
            cert,
            dss,
            &crate::provider().signature_verification_algorithms,
        )
    }
    fn supported_verify_schemes(&self) -> Vec<rustls::SignatureScheme> {
        crate::provider()
            .signature_verification_algorithms
            .supported_schemes()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::{
        fs,
        io::{BufRead, BufReader},
        process::{Child, Command, Stdio},
    };
    struct Relay(Child);
    impl Drop for Relay {
        fn drop(&mut self) {
            let _ = self.0.kill();
            let _ = self.0.wait();
        }
    }
    #[tokio::test]
    #[ignore = "requires node and openssl"]
    async fn automatic_identity() -> Result<()> {
        let temp = tempfile::tempdir()?;
        let state = temp.path().join("identity");
        let listen = tokio::net::TcpListener::bind("127.0.0.1:0").await?;
        let endpoint = listen.local_addr()?;
        let https = tokio::net::TcpListener::bind("127.0.0.1:0")
            .await?
            .local_addr()?;
        drop(listen);
        let mut previous = None;
        for _ in 0..2 {
            let mut relay = Relay(
                Command::new("node")
                    .arg(concat!(
                        env!("CARGO_MANIFEST_DIR"),
                        "/../gateway-expose.mjs"
                    ))
                    .args([
                        "--bind",
                        "127.0.0.1",
                        "--listen",
                        &endpoint.port().to_string(),
                        "--https",
                        &https.port().to_string(),
                        "--state-dir",
                    ])
                    .arg(&state)
                    .stdout(Stdio::piped())
                    .spawn()?,
            );
            let mut lines = BufReader::new(relay.0.stdout.take().unwrap()).lines();
            let mut line = || lines.next().transpose()?.context("relay exited");
            let pin = line()?
                .strip_prefix("Expose SPKI ")
                .context("missing fingerprint")?
                .to_owned();
            ensure!(
                line()?.starts_with("Hub pairing file:"),
                "missing pairing file"
            );
            ensure!(line()?.starts_with("Expose h2"), "not listening");
            assert!(!state.join("token").exists());
            let pairing = fs::read_to_string(state.join("pairing"))?;
            let prefix = format!("laoda1:{}:", pin.trim_start_matches("SHA256:"));
            let secret = pairing
                .trim_end()
                .strip_prefix(&prefix)
                .context("incorrect pairing")?
                .to_owned();
            ensure!(secret.len() == 64, "invalid pairing secret");
            if let Some(old_pairing) = &previous {
                assert!(old_pairing == &pairing, "pairing changed after restart");
            }
            for correct in [false, true] {
                let expected = if correct {
                    pin.clone()
                } else {
                    format!("SHA256:{}", "00".repeat(32))
                };
                let config = Config::new(endpoint.to_string(), secret.clone(), &expected)?;
                let stream = TcpStream::connect(endpoint).await?;
                let result =
                    timeout(SETUP_TIMEOUT, config.connector.connect(config.name, stream)).await?;
                if correct {
                    ensure!(
                        result?.get_ref().1.alpn_protocol() == Some(b"h2"),
                        "missing h2"
                    );
                } else {
                    assert!(
                        result
                            .err()
                            .context("wrong pin accepted")?
                            .to_string()
                            .contains("public key mismatch")
                    );
                }
            }
            let config = Config::new(endpoint.to_string(), secret.clone(), &pin)?;
            timeout(SETUP_TIMEOUT, async {
                let stream = TcpStream::connect(endpoint).await?;
                let stream = config.connector.connect(config.name, stream).await?;
                let (sender, driver) = Builder::new(TokioExecutor::new())
                    .handshake(TokioIo::new(stream))
                    .await?;
                tokio::select! {
                    result = driver => result.context("relay driver")?,
                    result = async {
                        let rejected = connect(sender.clone(), config.endpoint.clone(), "control", Some(&"00".repeat(32))).await;
                        ensure!(rejected.err().context("wrong secret accepted")?.to_string().contains("403"), "expected 403");
                        connect(sender, config.endpoint, "control", Some(&secret)).await?;
                        Ok::<_, anyhow::Error>(())
                    } => return result,
                }
                bail!("relay driver exited before authentication")
            }).await??;
            previous = Some(pairing);
            drop(relay);
            fs::remove_file(state.join("cert.pem"))?;
        }
        Ok(())
    }
}
