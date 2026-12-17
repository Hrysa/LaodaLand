use super::{Gateway, port_range};
use laoda_gateway_client::{Client, Kind, Tunnel};
use rustls::{ClientConfig, RootCertStore};
use std::{net::SocketAddr, sync::Arc, time::Duration};
use tokio::{
    io::{AsyncRead, AsyncReadExt, AsyncWriteExt},
    net::{TcpListener, TcpStream, lookup_host},
    task::JoinHandle,
    time::timeout,
};
use tokio_rustls::{TlsConnector, client::TlsStream};

const TOKEN: &str = "a-test-token-with-at-least-32-characters";
const WAIT: Duration = Duration::from_secs(8);

struct TestServer {
    addr: SocketAddr,
    port: u16,
    ca: String,
    certificates: Arc<crate::certificate::Certificates>,
    tls: TlsConnector,
    task: JoinHandle<anyhow::Result<()>>,
}

impl TestServer {
    async fn start() -> Self {
        Self::with_auth(None).await
    }
    async fn with_auth(auth: Option<crate::auth::Auth>) -> Self {
        let cert =
            rcgen::generate_simple_self_signed(vec!["*.tunnel.test".into(), "localhost".into()])
                .unwrap();
        let ca = cert.cert.pem();
        let mut roots = RootCertStore::empty();
        roots.add(cert.cert.der().clone()).unwrap();
        let tls = ClientConfig::builder_with_provider(laoda_gateway_protocol::provider())
            .with_safe_default_protocol_versions()
            .unwrap()
            .with_root_certificates(roots)
            .with_no_client_auth();
        let listen = lookup_host(("localhost", 0)).await.unwrap().next().unwrap();
        let reserve = TcpListener::bind(listen).await.unwrap();
        let port = reserve.local_addr().unwrap().port();
        let certificates = crate::certificate::Certificates::new(
            crate::certificate::parse(ca.as_bytes(), cert.signing_key.serialize_pem().as_bytes())
                .unwrap(),
        );
        let server = Gateway::bind(
            listen,
            "tunnel.test".into(),
            port..=port,
            TOKEN.into(),
            certificates.clone(),
            auth,
        )
        .await
        .unwrap();
        let addr = server.addr();
        let task = tokio::spawn(server.run());
        Self {
            addr,
            port,
            ca,
            certificates,
            tls: TlsConnector::from(Arc::new(tls)),
            task,
        }
    }

    fn client(&self, token: &str) -> Client {
        Client::new(&format!("localhost:{}", self.addr.port()), token)
            .unwrap()
            .with_ca_pem(self.ca.as_bytes())
            .unwrap()
    }

    async fn https(&self, name: &str) -> TlsStream<TcpStream> {
        let stream = TcpStream::connect(self.addr).await.unwrap();
        self.tls
            .connect(name.to_owned().try_into().unwrap(), stream)
            .await
            .unwrap()
    }

    async fn request(&self, name: &str, host: &str) -> String {
        let mut conn = self.https(name).await;
        let request = format!(
            "POST /chat?q=1 HTTP/1.1\r\nHost: {host}:{}\r\nConnection: close, x-remove\r\nX-Remove: yes\r\nX-Forwarded-For: bogus\r\nContent-Length: 4\r\n\r\nping",
            self.addr.port()
        );
        conn.write_all(request.as_bytes()).await.unwrap();
        let mut response = String::new();
        conn.read_to_string(&mut response).await.unwrap();
        response
    }
}

impl Drop for TestServer {
    fn drop(&mut self) {
        self.task.abort();
    }
}

async fn headers(stream: &mut (impl AsyncRead + Unpin)) -> String {
    let mut buf = vec![];
    while !buf.ends_with(b"\r\n\r\n") {
        buf.push(stream.read_u8().await.unwrap());
        assert!(buf.len() < 16384);
    }
    String::from_utf8(buf).unwrap().to_lowercase()
}

fn hostname(tunnel: &Tunnel) -> &str {
    let url = tunnel.public_addr().strip_prefix("https://").unwrap();
    let (name, _) = url.split_once(':').unwrap();
    assert!(name.ends_with(".tunnel.test"));
    name
}

async fn origin(body: &'static str) -> (String, JoinHandle<()>) {
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let target = listener.local_addr().unwrap().to_string();
    let task = tokio::spawn(async move {
        let (mut socket, _) = listener.accept().await.unwrap();
        let head = headers(&mut socket).await;
        assert!(head.starts_with("post /chat?q=1 http/1.1"));
        assert!(head.contains("x-forwarded-proto: https"));
        assert!(!head.contains("bogus") && !head.contains("x-remove"));
        let mut data = [0; 4];
        socket.read_exact(&mut data).await.unwrap();
        assert_eq!(&data, b"ping");
        let response = format!(
            "HTTP/1.1 200 OK\r\nContent-Length: {}\r\n\r\n{body}",
            body.len()
        );
        socket.write_all(response.as_bytes()).await.unwrap();
    });
    (target, task)
}

#[tokio::test]
async fn https_routes_are_independent_and_disappear_on_close() {
    timeout(WAIT, async {
        let server = TestServer::start().await;
        let client = server.client(TOKEN);
        let (first, a) = origin("one").await;
        let (second, b) = origin("two").await;
        let x = client.open(Kind::Http, &first).await.unwrap();
        let y = client.open(Kind::Http, &second).await.unwrap();
        let name = hostname(&x).to_owned();
        let other = hostname(&y);
        assert_ne!(name, other);
        assert!(
            server
                .request(&name, other)
                .await
                .starts_with("HTTP/1.1 421")
        );
        let (one, two) = tokio::join!(server.request(&name, &name), server.request(other, other));
        a.await.unwrap();
        b.await.unwrap();
        assert!(one.ends_with("\r\n\r\none"), "{one}");
        assert!(two.ends_with("\r\n\r\ntwo"), "{two}");
        assert!(
            server
                .request(&name, &name)
                .await
                .starts_with("HTTP/1.1 502")
        );
        x.close().await;
        assert!(
            server
                .request(&name, &name)
                .await
                .starts_with("HTTP/1.1 404")
        );
    })
    .await
    .unwrap();
}

#[tokio::test]
async fn named_http_domain_is_exclusive_and_reusable() {
    timeout(WAIT, async {
        let server = TestServer::start().await;
        let client = server.client(TOKEN);
        let (first, a) = origin("first").await;
        let (second, b) = origin("second").await;
        let host = "my-app.tunnel.test";
        let tunnel = client
            .open_http_with_domain(&first, "My-App", false)
            .await
            .unwrap();
        assert_eq!(hostname(&tunnel), host);
        let err = client
            .open_http_with_domain(&second, "MY-APP.Tunnel.Test", false)
            .await
            .err()
            .unwrap();
        assert!(err.to_string().contains("already in use"), "{err}");
        assert!(server.request(host, host).await.ends_with("first"));
        a.await.unwrap();
        tunnel.close().await;
        let next = client
            .open_http_with_domain(&second, host, false)
            .await
            .unwrap();
        assert_eq!(hostname(&next), host);
        assert!(server.request(host, host).await.ends_with("second"));
        b.await.unwrap();
    })
    .await
    .unwrap();
}

#[tokio::test]
async fn rejects_invalid_or_reserved_domain_without_random_fallback() {
    let server = TestServer::start().await;
    let client = server.client(TOKEN);
    for name in [
        "",
        "Gateway",
        "GATEWAY.TUNNEL.TEST",
        "tunnel.test",
        "other.test",
        "a.b.tunnel.test",
        "app.tunnel.test.example",
        "-bad",
        "bad-",
        "bad_label",
        "*.tunnel.test",
        "https://app.tunnel.test",
        "app:443",
        "app.",
        &"a".repeat(64),
    ] {
        let err = client
            .open_http_with_domain("127.0.0.1:8080", name, false)
            .await
            .err()
            .unwrap();
        assert!(
            err.to_string().contains("invalid HTTP domain"),
            "{name}: {err}"
        );
    }
    let label = "a".repeat(63);
    let tunnel = client
        .open_http_with_domain("127.0.0.1:8080", &label, false)
        .await
        .unwrap();
    assert_eq!(hostname(&tunnel), format!("{label}.tunnel.test"));
}

#[tokio::test]
async fn streaming_body_arrives_before_origin_finishes() {
    timeout(WAIT, async {
        let server = TestServer::start().await;
        let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let addr = listener.local_addr().unwrap().to_string();
        let tunnel = server.client(TOKEN).open(Kind::Http, &addr).await.unwrap();
        let name = hostname(&tunnel);
        let mut https = server.https(name).await;
        https
            .write_all(format!("GET /sse HTTP/1.1\r\nHost: {name}\r\n\r\n").as_bytes())
            .await
            .unwrap();
        let (mut local, _) = listener.accept().await.unwrap();
        headers(&mut local).await;
        let first = concat!(
            "HTTP/1.1 200 OK\r\nContent-Type: text/event-stream\r\n",
            "Content-Length: 18\r\n\r\ndata: 1\n\n",
        );
        local.write_all(first.as_bytes()).await.unwrap();
        assert!(headers(&mut https).await.contains("text/event-stream"));
        let mut buf = [0; 9];
        https.read_exact(&mut buf).await.unwrap();
        assert_eq!(&buf, b"data: 1\n\n");
        local.write_all(b"data: 2\n\n").await.unwrap();
        https.read_exact(&mut buf).await.unwrap();
        assert_eq!(&buf, b"data: 2\n\n");
    })
    .await
    .unwrap();
}

#[tokio::test]
async fn http_upgrade_is_bidirectional() {
    timeout(WAIT, async {
        let server = TestServer::start().await;
        let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let addr = listener.local_addr().unwrap().to_string();
        let tunnel = server.client(TOKEN).open(Kind::Http, &addr).await.unwrap();
        let name = hostname(&tunnel);
        let mut https = server.https(name).await;
        let upgrade = "Connection: Upgrade\r\nUpgrade: websocket\r\n\r\n";
        let request = format!("GET /ws HTTP/1.1\r\nHost: {name}\r\n{upgrade}");
        https.write_all(request.as_bytes()).await.unwrap();
        let (mut local, _) = listener.accept().await.unwrap();
        assert!(headers(&mut local).await.contains("upgrade: websocket"));
        let response = format!("HTTP/1.1 101 Switching Protocols\r\n{upgrade}abc");
        local.write_all(response.as_bytes()).await.unwrap();
        assert!(headers(&mut https).await.starts_with("http/1.1 101"));
        let mut buf = [0; 3];
        https.read_exact(&mut buf).await.unwrap();
        assert_eq!(&buf, b"abc");
        https.write_all(b"xyz").await.unwrap();
        local.read_exact(&mut buf).await.unwrap();
        assert_eq!(&buf, b"xyz");
    })
    .await
    .unwrap();
}

#[tokio::test]
async fn tcp_auth_concurrency_server_first_half_close_and_port_reuse() {
    timeout(WAIT, async {
        let server = TestServer::start().await;
        let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let target = listener.local_addr().unwrap().to_string();
        let denied = server
            .client("wrong-token-with-at-least-32-characters")
            .open(Kind::Tcp, &target)
            .await;
        assert!(denied.err().unwrap().to_string().contains("rejected"));
        let client = server.client(TOKEN);
        let tunnel = client.open(Kind::Tcp, &target).await.unwrap();
        assert_eq!(
            tunnel.public_addr(),
            format!("gateway.tunnel.test:{}", server.port)
        );
        let exhausted = client.open(Kind::Tcp, &target).await;
        assert!(
            exhausted
                .err()
                .unwrap()
                .to_string()
                .contains("no available")
        );
        // The order in which streams reach the origin can differ from accept order.
        let echo = async || {
            let (mut origin, _) = listener.accept().await.unwrap();
            origin.write_all(b"hello").await.unwrap();
            let mut data = Vec::new();
            origin.read_to_end(&mut data).await.unwrap();
            origin.write_all(&data).await.unwrap();
            origin.shutdown().await.unwrap();
        };
        let visit = async |value| {
            let mut guest = TcpStream::connect((server.addr.ip(), server.port))
                .await
                .unwrap();
            let mut greeting = [0; 5];
            guest.read_exact(&mut greeting).await.unwrap();
            assert_eq!(&greeting, b"hello");
            let data = vec![value; 65536];
            guest.write_all(&data).await.unwrap();
            guest.shutdown().await.unwrap();
            let mut got = Vec::new();
            guest.read_to_end(&mut got).await.unwrap();
            assert_eq!(got, data);
        };
        tokio::join!(visit(1), visit(2), echo(), echo());
        tunnel.close().await;
        let next = client.open(Kind::Tcp, &target).await.unwrap();
        drop(next);
        loop {
            if TcpListener::bind((server.addr.ip(), server.port))
                .await
                .is_ok()
            {
                break;
            }
            tokio::time::sleep(Duration::from_millis(20)).await;
        }
    })
    .await
    .unwrap();
}

#[test]
fn disabled_wire_format_is_rejected_by_legacy_gateways() {
    use laoda_gateway_protocol::{Register, Registration};
    for kind in [Kind::Http, Kind::AuthenticatedHttp, Kind::Tcp] {
        let register = |kind| {
            serde_json::to_value(Register {
                kind,
                token: TOKEN.into(),
                domain: None,
            })
            .unwrap()
        };
        let normal = register(Registration::Enabled(kind));
        assert_eq!(normal, serde_json::json!({"kind":kind,"token":TOKEN}));
        let closed = register(Registration::Disabled { disabled: kind });
        assert!(serde_json::from_value::<Kind>(closed["kind"].clone()).is_err());
    }
}

#[tokio::test]
async fn disabled_requires_dashboard() {
    let server = TestServer::start().await;
    let client = server.client(TOKEN).with_start_disabled(true);
    for kind in [Kind::Tcp, Kind::Http, Kind::AuthenticatedHttp] {
        let err = client.open(kind, "127.0.0.1:8080").await.err().unwrap();
        assert!(err.to_string().contains("dashboard"), "{err}");
    }
}

#[tokio::test]
async fn dashboard_switch_controls_tcp_and_http_without_reconnecting() {
    use crate::auth::{Action, Auth};
    use serde_json::{Value, json};

    let temp = tempfile::tempdir().unwrap();
    let ip = "127.0.0.1".parse().unwrap();
    let password = "example admin password";
    let auth = Auth::open(&temp.path().join("accounts.db"), Some(password.into()))
        .unwrap()
        .unwrap();
    let admin = auth
        .login(ip, "admin".into(), password.into())
        .await
        .unwrap();
    auth.update(
        &admin,
        ip,
        Action::Create {
            name: "visitor".into(),
            password: "example visitor password".into(),
        },
    )
    .await
    .unwrap();
    let user = auth
        .login(ip, "visitor".into(), "example visitor password".into())
        .await
        .unwrap();
    let server = TestServer::with_auth(Some(auth)).await;
    let client = server.client(TOKEN).with_start_disabled(true);
    let local = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let target = local.local_addr().unwrap().to_string();
    let public = (server.addr.ip(), server.port);
    let tcp = client.open(Kind::Tcp, &target).await.unwrap();
    let web = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let origin_addr = web.local_addr().unwrap().to_string();
    let http = client
        .open_http_with_domain(&origin_addr, "paused", false)
        .await
        .unwrap();
    let host = hostname(&http);
    let portal = format!("https://gateway.tunnel.test:{}", server.addr.port());
    let api = reqwest::Client::builder()
        .no_proxy()
        .resolve("gateway.tunnel.test", server.addr)
        .add_root_certificate(reqwest::Certificate::from_pem(server.ca.as_bytes()).unwrap())
        .timeout(WAIT)
        .build()
        .unwrap();
    let state = async || {
        api.get(format!("{portal}/api/state"))
            .header("cookie", format!("__Host-laoda-session={admin}"))
            .send()
            .await
            .unwrap()
            .json::<Value>()
            .await
            .unwrap()
    };
    let toggle = async |id: &str, enabled: bool, sid: &str| {
        api.post(format!("{portal}/api/tunnels/enabled"))
            .header("origin", &portal)
            .header("cookie", format!("__Host-laoda-session={sid}"))
            .json(&json!({"id":id,"enabled":enabled}))
            .send()
            .await
            .unwrap()
            .status()
    };
    let initial = state().await;
    let routes = initial["routes"].as_array().unwrap();
    assert_eq!(routes.len(), 2);
    assert!(routes.iter().all(|r| r["enabled"] == false));
    let id_for = |kind: &str| {
        routes.iter().find(|r| r["kind"] == kind).unwrap()["id"]
            .as_str()
            .unwrap()
    };
    let id = id_for("tcp");
    assert_eq!(toggle(id, true, "").await, 401);
    assert_eq!(toggle(id, true, &user).await, 403);
    assert_eq!(toggle("gone", true, &admin).await, 404);
    assert!(TcpStream::connect(public).await.is_err());
    assert!(server.client(TOKEN).open(Kind::Tcp, &target).await.is_err());
    let occupied = TcpListener::bind(public).await.unwrap();
    assert_eq!(toggle(id, true, &admin).await, 409);
    drop(occupied);
    assert_eq!(toggle(id, true, &admin).await, 200);
    assert_eq!(toggle(id, true, &admin).await, 200);
    timeout(WAIT, async {
        let mut guest = TcpStream::connect(public).await.unwrap();
        let (mut backend, _) = local.accept().await.unwrap();
        backend.write_all(b"SSH").await.unwrap();
        let mut greeting = [0; 3];
        guest.read_exact(&mut greeting).await.unwrap();
        assert_eq!(&greeting, b"SSH");
        assert_eq!(toggle(id, false, &admin).await, 200);
        assert!(!matches!(guest.read(&mut greeting).await,Ok(n) if n>0));
        assert!(!matches!(backend.read(&mut greeting).await,Ok(n) if n>0));
    })
    .await
    .unwrap();
    assert!(TcpStream::connect(public).await.is_err());
    assert_eq!(toggle(id, true, &admin).await, 200);
    assert!(TcpStream::connect(public).await.is_ok());
    assert_eq!(toggle(id, false, &admin).await, 200);
    assert_eq!(toggle(id, false, &admin).await, 200);
    assert!(TcpStream::connect(public).await.is_err());

    let web_id = id_for("http");
    assert!(server.request(host, host).await.starts_with("HTTP/1.1 404"));
    assert_eq!(toggle(web_id, true, &admin).await, 200);
    timeout(WAIT, async {
        let mut https = server.https(host).await;
        let request = format!("GET /events HTTP/1.1\r\nHost: {host}\r\n\r\n");
        https.write_all(request.as_bytes()).await.unwrap();
        let (mut backend, _) = web.accept().await.unwrap();
        assert!(headers(&mut backend).await.starts_with("get /events"));
        backend
            .write_all(b"HTTP/1.1 200 OK\r\nContent-Length: 1000\r\n\r\nhello")
            .await
            .unwrap();
        assert!(headers(&mut https).await.starts_with("http/1.1 200"));
        let mut data = [0; 5];
        https.read_exact(&mut data).await.unwrap();
        assert_eq!(&data, b"hello");
        assert_eq!(toggle(web_id, false, &admin).await, 200);
        assert!(!matches!(https.read(&mut data).await, Ok(n) if n > 0));
    })
    .await
    .unwrap();
    assert!(server.request(host, host).await.starts_with("HTTP/1.1 404"));
    assert!(
        state().await["routes"]
            .as_array()
            .unwrap()
            .iter()
            .all(|r| r["enabled"] == false)
    );
    tcp.close().await;
    let next = client.open(Kind::Tcp, &target).await.unwrap();
    assert!(TcpStream::connect(public).await.is_err());
    assert_eq!(toggle(id, true, &admin).await, 404);
    next.close().await;
}

#[test]
fn validates_setup() {
    assert_eq!(port_range("2000-3000").unwrap(), 2000..=3000);
    for invalid in ["0-1", "1-65536", "22", "200-100"] {
        assert!(port_range(invalid).is_err());
    }
    assert!(Client::new("localhost", "short").is_err());
    assert!(Client::new("https://localhost", TOKEN).is_err());
    assert!(
        Client::new("localhost", TOKEN)
            .unwrap()
            .with_ca_pem(b"")
            .is_err()
    );
}

#[tokio::test]
async fn server_shutdown_notifies_embedded_client() {
    timeout(WAIT, async {
        let server = TestServer::start().await;
        let tunnel = server
            .client(TOKEN)
            .open(Kind::Http, "127.0.0.1:12345")
            .await
            .unwrap();
        drop(server);
        tunnel.closed().await;
    })
    .await
    .unwrap();
}

#[test]
fn server_parses_default_ports() {
    use clap::Parser;
    let args = super::Args::try_parse_from([
        "server",
        "--domain",
        "tunnel.test",
        "--cert",
        "a",
        "--key",
        "b",
    ])
    .unwrap();
    assert_eq!(args.listen.port(), 443);
    assert_eq!(args.tcp_ports, 20000..=29999);
}

#[tokio::test]
async fn certificate_swap_keeps_tunnel_and_updates_https_and_quic() {
    timeout(WAIT, async {
        let mut server = TestServer::start().await;
        let (target, origin_task) = origin("after").await;
        let first = server
            .client(TOKEN)
            .open(Kind::Http, &target)
            .await
            .unwrap();
        let name = hostname(&first);
        let before = server.https(name).await;

        let cert =
            rcgen::generate_simple_self_signed(vec!["*.tunnel.test".into(), "localhost".into()])
                .unwrap();
        let next = crate::certificate::parse(
            cert.cert.pem().as_bytes(),
            cert.signing_key.serialize_pem().as_bytes(),
        )
        .unwrap();
        server.certificates.replace(next);
        server.ca = cert.cert.pem();
        let mut roots = RootCertStore::empty();
        roots.add(cert.cert.der().clone()).unwrap();
        let tls = ClientConfig::builder_with_provider(laoda_gateway_protocol::provider())
            .with_safe_default_protocol_versions()
            .unwrap()
            .with_root_certificates(roots)
            .with_no_client_auth();
        server.tls = TlsConnector::from(Arc::new(tls));

        let second = server
            .client(TOKEN)
            .open(Kind::Http, &target)
            .await
            .unwrap();
        assert_ne!(name, hostname(&second));
        let after = server.https(name).await;
        assert_ne!(
            before.get_ref().1.peer_certificates(),
            after.get_ref().1.peer_certificates()
        );
        assert!(server.request(name, name).await.ends_with("after"));
        origin_task.await.unwrap();
    })
    .await
    .unwrap();
}

#[test]
fn certificate_modes_are_exclusive() {
    use clap::Parser;
    let base = ["server", "--domain", "tunnel.test"];
    let automatic = ["--acme-email", "admin@example.com", "--agree-tos"];
    let manual = ["--cert", "cert.pem", "--key", "key.pem"];
    assert!(super::Args::try_parse_from(base.into_iter().chain(automatic)).is_ok());
    assert!(super::Args::try_parse_from(base.into_iter().chain(automatic).chain(manual)).is_err());
    assert!(
        super::Args::try_parse_from(
            base.into_iter()
                .chain(["--acme-email", "admin@example.com"])
        )
        .is_err()
    );
    assert!(super::Args::try_parse_from(base.into_iter().chain(["--cert", "cert.pem"])).is_err());
}

#[tokio::test]
async fn protected_registration_never_falls_back_to_public() {
    let server = TestServer::start().await;
    let client = server.client(TOKEN);
    let error = client
        .open_http("127.0.0.1:8080", true)
        .await
        .err()
        .unwrap();
    assert!(
        error
            .to_string()
            .contains("authentication is not configured")
    );
    let public = client.open_http("127.0.0.1:8080", false).await.unwrap();
    assert!(public.public_addr().starts_with("https://"));
}

#[tokio::test]
async fn account_storage_and_session_lifecycle() {
    use crate::auth::{Access, Action, Auth};
    let temp = tempfile::tempdir().unwrap();
    let path = temp.path().join("accounts.db");
    let ip = "127.0.0.1".parse().unwrap();
    let admin_pw = "example admin password";
    let user_pw = "example user password";
    let auth = Auth::open(&path, Some(admin_pw.into())).unwrap().unwrap();
    let admin = auth
        .login(ip, "admin".into(), admin_pw.into())
        .await
        .unwrap();
    auth.update(
        &admin,
        ip,
        Action::Create {
            name: "alice".into(),
            password: user_pw.into(),
        },
    )
    .await
    .unwrap();
    drop(auth);
    let auth = Auth::open(&path, None).unwrap().unwrap();
    assert!(auth.user(&admin).is_none());
    let admin = auth
        .login(ip, "admin".into(), admin_pw.into())
        .await
        .unwrap();
    let alice = auth
        .login(ip, "alice".into(), user_pw.into())
        .await
        .unwrap();
    assert!(
        auth.update(
            &alice,
            ip,
            Action::Delete {
                name: "admin".into()
            }
        )
        .await
        .is_err()
    );
    assert!(
        auth.update(
            &admin,
            ip,
            Action::Delete {
                name: "admin".into()
            }
        )
        .await
        .is_err()
    );
    let (flow, nonce) = auth.start("a.tunnel.test", "/chat?room=42").unwrap();
    let (_, code) = auth.authorize(&flow, &alice).unwrap();
    assert!(auth.authorize(&flow, &alice).is_none());
    assert!(auth.accept("b.tunnel.test", &code, &nonce).is_none());
    assert!(auth.accept("a.tunnel.test", &code, "wrong").is_none());
    let (grant, path) = auth.accept("a.tunnel.test", &code, &nonce).unwrap();
    assert_eq!(path, "/chat?room=42");
    assert!(auth.accept("a.tunnel.test", &code, &nonce).is_none());
    assert!(auth.access("b.tunnel.test", &grant).is_none());
    let access = auth.access("a.tunnel.test", &grant).unwrap();
    auth.update(
        &admin,
        ip,
        Action::Enable {
            name: "alice".into(),
            enabled: false,
        },
    )
    .await
    .unwrap();
    timeout(WAIT, Access::run(Some(access), std::future::pending()))
        .await
        .unwrap();
    assert!(auth.user(&alice).is_none() && auth.access("a.tunnel.test", &grant).is_none());
    assert!(
        auth.login(ip, "alice".into(), user_pw.into())
            .await
            .is_err()
    );
    auth.update(
        &admin,
        ip,
        Action::Enable {
            name: "alice".into(),
            enabled: true,
        },
    )
    .await
    .unwrap();
    auth.update(
        &admin,
        ip,
        Action::Reset {
            name: "alice".into(),
            password: "new example password".into(),
        },
    )
    .await
    .unwrap();
    assert!(
        auth.login(ip, "alice".into(), user_pw.into())
            .await
            .is_err()
    );
    let sid = auth
        .login(ip, "alice".into(), "new example password".into())
        .await
        .unwrap();
    auth.update(
        &admin,
        ip,
        Action::Delete {
            name: "alice".into(),
        },
    )
    .await
    .unwrap();
    assert!(auth.user(&sid).is_none());
}

fn cookie(response: &reqwest::Response) -> String {
    response.headers()["set-cookie"]
        .to_str()
        .unwrap()
        .split(';')
        .next()
        .unwrap()
        .to_owned()
}

#[tokio::test]
async fn portal_guards_http_and_streams_without_disclosing_gateway_cookies() {
    use serde_json::json;
    let temp = tempfile::tempdir().unwrap();
    let auth = crate::auth::Auth::open(
        &temp.path().join("accounts.db"),
        Some("example admin password".into()),
    )
    .unwrap();
    let server = TestServer::with_auth(auth).await;
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let tunnel = server
        .client(TOKEN)
        .open_http_with_domain(&listener.local_addr().unwrap().to_string(), "private", true)
        .await
        .unwrap();
    assert_eq!(hostname(&tunnel), "private.tunnel.test");
    let portal = format!("https://gateway.tunnel.test:{}", server.addr.port());
    let url = format!("{}/sse?id=7", tunnel.public_addr());
    let http = reqwest::Client::builder()
        .no_proxy()
        .redirect(reqwest::redirect::Policy::none())
        .resolve(hostname(&tunnel), server.addr)
        .resolve("gateway.tunnel.test", server.addr)
        .add_root_certificate(reqwest::Certificate::from_pem(server.ca.as_bytes()).unwrap())
        .timeout(Duration::from_secs(20))
        .build()
        .unwrap();
    assert_eq!(http.get(&url).send().await.unwrap().status(), 401);
    assert_eq!(
        http.get(&url)
            .header("connection", "upgrade")
            .header("upgrade", "websocket")
            .header("accept", "text/html")
            .send()
            .await
            .unwrap()
            .status(),
        401
    );
    let start = http
        .get(&url)
        .header("accept", "text/html")
        .send()
        .await
        .unwrap();
    assert_eq!(start.status(), 303);
    assert!(
        timeout(Duration::from_millis(100), listener.accept())
            .await
            .is_err()
    );
    let login = http
        .post(format!("{portal}/api/login"))
        .json(&json!({"name":"admin","password":"example admin password"}));
    assert_eq!(
        login
            .try_clone()
            .unwrap()
            .header("origin", "https://elsewhere.test")
            .send()
            .await
            .unwrap()
            .status(),
        403
    );
    let login = login.header("origin", &portal).send().await.unwrap();
    assert_eq!(login.status(), 200);
    let session = cookie(&login);
    let bounce = http
        .get(start.headers()["location"].to_str().unwrap())
        .header("cookie", &session)
        .send()
        .await
        .unwrap();
    let accepted = http
        .get(bounce.headers()["location"].to_str().unwrap())
        .header("cookie", cookie(&start))
        .send()
        .await
        .unwrap();
    assert_eq!(accepted.headers()["location"], url);
    let grant = cookie(&accepted);
    let client = http
        .get(&url)
        .header("cookie", format!("{grant}; app=kept"))
        .header("authorization", "Bearer application-token")
        .send();
    let origin = async {
        let (mut socket, _) = listener.accept().await.unwrap();
        let head = headers(&mut socket).await;
        assert!(!head.contains("laoda"));
        assert!(head.contains("cookie: app=kept"));
        assert!(head.contains("authorization: bearer application-token"));
        socket.write_all(b"HTTP/1.1 200 OK\r\nContent-Length: 1000\r\nSet-Cookie: __Host-laoda-access=x\r\nSet-Cookie: app=ok\r\n\r\nhello").await.unwrap();
        socket
    };
    let (response, _socket) = timeout(WAIT, async { tokio::join!(client, origin) })
        .await
        .unwrap();
    let mut response = response.unwrap();
    assert_eq!(response.headers().get_all("set-cookie").iter().count(), 1);
    assert_eq!(response.headers()["set-cookie"], "app=ok");
    assert_eq!(response.chunk().await.unwrap().unwrap(), "hello");
    let logout = http
        .post(format!("{portal}/api/logout"))
        .header("cookie", &session)
        .header("origin", &portal)
        .json(&json!({}))
        .send()
        .await
        .unwrap();
    assert_eq!(logout.status(), 200);
    assert!(!matches!(
        timeout(WAIT, response.chunk()).await.unwrap(),
        Ok(Some(_))
    ));
    assert_eq!(
        http.get(&url)
            .header("cookie", grant)
            .send()
            .await
            .unwrap()
            .status(),
        401
    );
}
