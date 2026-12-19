use super::Gateway;
use rustls::{ClientConfig, RootCertStore};
use std::collections::HashMap;
use std::{net::SocketAddr, sync::Arc, time::Duration};
use tokio::{
    io::{AsyncRead, AsyncReadExt, AsyncWriteExt},
    net::{TcpListener, TcpStream, lookup_host},
    task::JoinHandle,
    time::timeout,
};
use tokio_rustls::TlsConnector;

const WAIT: Duration = Duration::from_secs(8);

struct TestServer {
    addr: SocketAddr,
    ca: String,
    task: JoinHandle<anyhow::Result<()>>,
}

impl TestServer {
    async fn with_router(
        auth: Option<crate::auth::Auth>,
        router: Option<&Arc<axum::Router>>,
        routes: HashMap<String, SocketAddr>,
    ) -> Self {
        let cert = rcgen::generate_simple_self_signed(vec![
            "*.tunnel.test".into(),
            "localhost".into(),
            "desk.local".into(),
        ])
        .unwrap();
        let ca = cert.cert.pem();
        let listen = "127.0.0.1:0".parse().unwrap();
        let certificates = crate::certificate::Certificates::new(
            crate::certificate::parse(ca.as_bytes(), cert.signing_key.serialize_pem().as_bytes())
                .unwrap(),
        );
        let mut server = Gateway::bind(
            listen,
            "tunnel.test".into(),
            certificates.clone(),
            auth,
            routes,
        )
        .await
        .unwrap();
        if let Some(router) = router {
            server.attach("console", Arc::downgrade(router), Some("desk.local".into()));
        }
        let addr = server.addr();
        let task = tokio::spawn(server.run_with_expose(None));
        Self { addr, ca, task }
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
    timeout(WAIT, Access::run(access, std::future::pending()))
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
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let host = "private.tunnel.test";
    let server = TestServer::with_router(
        auth,
        None,
        HashMap::from([(host.into(), listener.local_addr().unwrap())]),
    )
    .await;
    let portal = format!("https://gateway.tunnel.test:{}", server.addr.port());
    let url = format!("https://{host}:{}/sse?id=7", server.addr.port());
    let http = reqwest::Client::builder()
        .no_proxy()
        .redirect(reqwest::redirect::Policy::none())
        .resolve(host, server.addr)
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
        .header("x-laoda-username", "forged")
        .header("x-laoda-roles", "forged")
        .header("authorization", "Bearer application-token")
        .send();
    let origin = async {
        let (mut socket, _) = listener.accept().await.unwrap();
        let head = headers(&mut socket).await;
        assert!(head.starts_with("get /sse?id=7 http/1.1"));
        assert!(head.contains("x-forwarded-proto: https"));
        assert!(!head.contains("__host-laoda"));
        assert!(head.contains("x-laoda-username: admin") && head.contains("x-laoda-roles: admin"));
        assert!(!head.contains("forged"));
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

#[tokio::test]
async fn expose_multiplex() -> anyhow::Result<()> {
    if std::process::Command::new("node")
        .arg("--version")
        .output()
        .is_err()
    {
        return Ok(());
    }
    use std::{
        fs,
        process::{Child, Command},
    };
    struct Relay(Child);
    impl Drop for Relay {
        fn drop(&mut self) {
            let _ = self.0.kill();
            let _ = self.0.wait();
        }
    }
    let local = lookup_host(("localhost", 0)).await?.next().unwrap();
    let public = if local.is_ipv4() { "::1" } else { "127.0.0.1" };
    let relay_cert = rcgen::generate_simple_self_signed(vec![public.to_owned()])?;
    let temp = tempfile::tempdir()?;
    let cert = temp.path().join("cert");
    let key = temp.path().join("key");
    fs::write(&cert, relay_cert.cert.pem())?;
    fs::write(&key, relay_cert.signing_key.serialize_pem())?;
    let endpoint = TcpListener::bind((public, 0)).await?.local_addr()?;
    let business =
        rcgen::generate_simple_self_signed(vec!["localhost".into(), "*.tunnel.test".into()])?;
    let ca = business.cert.pem();
    let certs = crate::certificate::Certificates::new(crate::certificate::parse(
        ca.as_bytes(),
        business.signing_key.serialize_pem().as_bytes(),
    )?);
    let server = Gateway::bind(local, "tunnel.test".into(), certs, None, HashMap::new()).await?;
    let https = server.addr().port();
    let state = temp.path().join("expose");
    let launch = || -> anyhow::Result<Relay> {
        Ok(Relay(
            Command::new("node")
                .arg(concat!(
                    env!("CARGO_MANIFEST_DIR"),
                    "/../gateway-expose.mjs"
                ))
                .args([
                    "--bind",
                    public,
                    "--listen",
                    &endpoint.port().to_string(),
                    "--https",
                    &https.to_string(),
                ])
                .arg("--cert")
                .arg(&cert)
                .arg("--key")
                .arg(&key)
                .arg("--state-dir")
                .arg(&state)
                .spawn()?,
        ))
    };
    let relay = launch()?;
    let pairing = timeout(WAIT, async {
        loop {
            match tokio::fs::read_to_string(state.join("pairing")).await {
                Ok(value) => break Ok(value),
                Err(e) if e.kind() == std::io::ErrorKind::NotFound => {
                    tokio::time::sleep(Duration::from_millis(50)).await;
                }
                Err(e) => break Err(e),
            }
        }
    })
    .await??;
    let relay_config = crate::Relay::from_pairing(endpoint.to_string(), &pairing)?;
    let mut config = crate::expose::Config::new(
        relay_config.endpoint,
        relay_config.secret,
        &relay_config.pin,
    )?;
    let (monitor, mut status) = tokio::sync::watch::channel(crate::Status::default());
    config.status = Some(monitor);
    let task = tokio::spawn(server.run_with_expose(Some(config)));
    let mut roots = RootCertStore::empty();
    roots.add(business.cert.der().clone())?;
    let tls = TlsConnector::from(Arc::new(
        ClientConfig::builder_with_provider(crate::provider())
            .with_safe_default_protocol_versions()?
            .with_root_certificates(roots)
            .with_no_client_auth(),
    ));
    let visit = async || -> anyhow::Result<()> {
        let https_stream = loop {
            if let Ok(socket) = TcpStream::connect((public, https)).await {
                if let Ok(visitor) = tls.connect("gateway.tunnel.test".try_into()?, socket).await {
                    break visitor;
                }
            }
            tokio::time::sleep(Duration::from_millis(50)).await;
        };
        let mut visitor = https_stream;
        visitor.write_all(format!("GET / HTTP/1.1\r\nHost: gateway.tunnel.test:{https}\r\nConnection: close\r\n\r\n").as_bytes()).await?;
        let mut response = [0; 8];
        visitor.read_exact(&mut response).await?;
        assert_eq!(&response, b"HTTP/1.1");
        Ok(())
    };
    timeout(WAIT, async { tokio::try_join!(visit(), visit()) }).await??;
    assert!(status.borrow().expose.message.contains("已连接"));
    drop(relay);
    let failed = timeout(WAIT, status.wait_for(|s| s.expose.message.contains("重试"))).await??;
    drop(failed);
    let _restart = launch()?;
    timeout(WAIT, async { tokio::try_join!(visit(), visit()) }).await??;
    assert!(status.borrow().expose.message.contains("已连接"));
    task.abort();
    Ok(())
}

#[tokio::test]
async fn dashboard_restore_respects_logout_and_password_change() {
    use crate::auth::{Action, Auth};
    let d = tempfile::tempdir().unwrap();
    let file = d.path().join("users.db");
    let pw = "temporary test password";
    let ip = "127.0.0.1".parse().unwrap();
    let open = || Auth::open(&file, Some(pw.into())).unwrap().unwrap();
    let auth = open();
    let sid = auth.login(ip, "admin".into(), pw.into()).await.unwrap();
    drop(auth);
    let auth = open();
    auth.restore(&sid);
    assert_eq!(auth.user(&sid).as_deref(), Some("admin"));
    auth.logout(&sid).unwrap();
    auth.restore(&sid);
    assert!(auth.user(&sid).is_none());
    let sid = auth.login(ip, "admin".into(), pw.into()).await.unwrap();
    auth.update(
        &sid,
        ip,
        Action::Change {
            current: pw.into(),
            password: "different password".into(),
        },
    )
    .await
    .unwrap();
    auth.restore(&sid);
    assert!(auth.user(&sid).is_none());
}

#[tokio::test]
async fn reserved_hub_requires_verified_admin_and_rejects_spoofed_headers() {
    use crate::auth::{Action, Auth};
    let temp = tempfile::tempdir().unwrap();
    let password = "temporary test password";
    let auth = Auth::open(&temp.path().join("accounts.db"), Some(password.into()))
        .unwrap()
        .unwrap();
    let ip = "127.0.0.1".parse().unwrap();
    let admin = auth
        .login(ip, "admin".into(), password.into())
        .await
        .unwrap();
    auth.update(
        &admin,
        ip,
        Action::Create {
            name: "tester".into(),
            password: password.into(),
        },
    )
    .await
    .unwrap();
    let other = auth
        .login(ip, "tester".into(), password.into())
        .await
        .unwrap();
    let host = "console.tunnel.test";
    let router = Arc::new(axum::Router::new().route(
        "/api/private",
        axum::routing::get(
            |axum::Extension(user): axum::Extension<crate::Identity>| async move { user.username },
        ),
    ));
    let server = TestServer::with_router(Some(auth), Some(&router), HashMap::new()).await;
    let http = reqwest::Client::builder()
        .no_proxy()
        .resolve(host, server.addr)
        .resolve("gateway.tunnel.test", server.addr)
        .resolve("desk.local", server.addr)
        .add_root_certificate(reqwest::Certificate::from_pem(server.ca.as_bytes()).unwrap())
        .build()
        .unwrap();
    let local = format!("https://desk.local:{}/api/private", server.addr.port());
    assert_eq!(http.get(&local).send().await.unwrap().status(), 401);
    assert_eq!(
        http.get(&local)
            .header("host", "other.local")
            .send()
            .await
            .unwrap()
            .status(),
        421
    );
    let old = http
        .get(format!(
            "https://gateway.tunnel.test:{}/",
            server.addr.port()
        ))
        .send()
        .await
        .unwrap();
    assert_eq!(old.status(), 404);
    for (cookie, expected) in [("", 401), (&other, 403), (&admin, 200)] {
        let r = http
            .get(format!("https://{host}:{}/api/private", server.addr.port()))
            .header("x-laoda-username", "admin")
            .header("cookie", format!("__Host-laoda-session={cookie}"))
            .send()
            .await
            .unwrap();
        assert_eq!(r.status(), expected);
        if expected == 200 {
            assert_eq!(r.text().await.unwrap(), "admin");
        }
    }
}

#[test]
fn validates_proxy_rules() {
    use crate::gateway::proxy_routes;
    let parse = |rules| proxy_routes(rules, "tunnel.test", Some("hub"));
    let routes = parse(" NAS = 192.168.0.2:8080\nmedia.tunnel.test=[::1]:8081\n").unwrap();
    assert_eq!(routes["nas.tunnel.test"].port(), 8080);
    assert_eq!(routes["media.tunnel.test"].port(), 8081);
    for invalid in [
        "nas=not-an-ip:8080",
        "nas=127.0.0.1:0",
        "nas=0.0.0.0:8080",
        "hub=127.0.0.1:8080",
        "gateway=127.0.0.1:8080",
        "foo.other.test=127.0.0.1:8080",
        "NAS=127.0.0.1:80\nnas.tunnel.test=127.0.0.1:81",
    ] {
        assert!(parse(invalid).is_err(), "accepted {invalid}");
    }
}
