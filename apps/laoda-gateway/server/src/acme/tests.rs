use super::*;
use base64::{Engine, engine::general_purpose::URL_SAFE_NO_PAD};
use http_body_util::{BodyExt, Full};
use hyper::{
    Request, Response,
    body::{Bytes, Incoming},
    service::service_fn,
};
use hyper_util::rt::TokioIo;
use rcgen::{CertificateParams, CertificateSigningRequestParams, Issuer, KeyPair};
use serde_json::{Value, json};
use std::{convert::Infallible, sync::Mutex};
use tokio::net::TcpListener;
use tokio_rustls::TlsAcceptor;

#[derive(Default)]
struct Mock {
    ip: String,
    records: Vec<Value>,
    writes: usize,
    accounts: usize,
    orders: usize,
    deleted: usize,
    txt_present: bool,
    reject: bool,
    pem: Option<String>,
}

fn payload(body: &[u8]) -> Value {
    let signed: Value = serde_json::from_slice(body).unwrap();
    let bytes = URL_SAFE_NO_PAD
        .decode(signed["payload"].as_str().unwrap())
        .unwrap();
    serde_json::from_slice(&bytes).unwrap()
}

impl Mock {
    fn respond(
        &mut self,
        base: &str,
        req: hyper::http::request::Parts,
        body: &[u8],
    ) -> Response<Full<Bytes>> {
        let mut response = Response::builder().header("replay-nonce", "bm9uY2U");
        let order = |status: &str| {
            json!({
                "status":status,"authorizations":[format!("{base}/auth")],
                "finalize":format!("{base}/finalize"),"certificate":format!("{base}/cert")
            })
        };
        let challenge = json!({"type":"dns-01","status":"pending","url":format!("{base}/verify"),"token":"testchallenge"});
        if req.uri.path().starts_with("/zones/") {
            assert_eq!(req.headers["authorization"], "Bearer test-token");
        }
        let value = match req.uri.path() {
            "/ip" => {
                assert_eq!(req.method, "GET");
                assert!(!req.headers.contains_key("authorization"));
                assert!(
                    req.headers["user-agent"]
                        .to_str()
                        .unwrap()
                        .starts_with("laoda-gateway/")
                );
                return response
                    .body(Full::new(Bytes::from(self.ip.clone())))
                    .unwrap();
            }
            "/zones/test/dns_records" if req.method == "GET" => {
                let url = reqwest::Url::parse(&format!("{base}{}", req.uri)).unwrap();
                let name = url.query_pairs().find(|(k, _)| k == "name").unwrap().1;
                assert!(matches!(
                    name.as_ref(),
                    "*.tunnel.test" | "gateway.tunnel.test"
                ));
                let records: Vec<_> = self
                    .records
                    .iter()
                    .filter(|r| r["name"] == name.as_ref())
                    .collect();
                json!({"success":true,"result": records,"result_info":{"total_count":records.len()}})
            }
            path if path.starts_with("/zones/test/dns_records/") && req.method == "PATCH" => {
                let id = path.rsplit('/').next().unwrap();
                let patch: Value = serde_json::from_slice(body).unwrap();
                assert_eq!(patch.as_object().unwrap().len(), 2);
                assert_eq!(patch["proxied"], false);
                let record = self.records.iter_mut().find(|r| r["id"] == id).unwrap();
                record["content"] = patch["content"].clone();
                record["proxied"] = json!(false);
                self.writes += 1;
                json!({"success":true,"result":record})
            }
            "/directory" => {
                json!({"newNonce":format!("{base}/nonce"),"newAccount":format!("{base}/account"),"newOrder":format!("{base}/new")})
            }
            "/nonce" => return response.status(200).body(Full::default()).unwrap(),
            "/account" => {
                self.accounts += 1;
                response = response
                    .status(201)
                    .header("location", format!("{base}/acct/1"));
                json!({"status":"valid"})
            }
            "/new" => {
                assert_eq!(
                    payload(body)["identifiers"],
                    json!([{"type":"dns","value":"*.tunnel.test"}])
                );
                self.orders += 1;
                self.pem = None;
                response = response
                    .status(201)
                    .header("location", format!("{base}/order"));
                order("pending")
            }
            "/auth" => {
                json!({"identifier":{"type":"dns","value":"tunnel.test"},"status":"pending","wildcard":true,"challenges":[challenge]})
            }
            "/zones/test/dns_records" => {
                assert_eq!(req.method, "POST");
                let mut record: Value = serde_json::from_slice(body).unwrap();
                if record["type"] == "A" || record["type"] == "AAAA" {
                    assert_eq!(record["proxied"], false);
                    self.writes += 1;
                    record["id"] = json!(format!("{:x}", self.writes));
                    self.records.push(record.clone());
                    return response
                        .body(Full::new(Bytes::from(
                            json!({"success":true,"result":record}).to_string(),
                        )))
                        .unwrap();
                }
                assert_eq!(record["name"], "_acme-challenge.tunnel.test");
                assert_eq!(record["type"], "TXT");
                assert_eq!(record["content"].as_str().unwrap().len(), 43);
                assert!(!self.txt_present);
                self.txt_present = true;
                json!({"success":true,"result":{"id":"abcdef01"}})
            }
            "/verify" => {
                assert!(self.txt_present);
                if self.reject {
                    response = response.status(400);
                    json!({"type":"urn:ietf:params:acme:error:dns","detail":"test failure"})
                } else {
                    challenge
                }
            }
            "/order" if self.pem.is_none() => order("ready"),
            "/order" => order("valid"),
            "/finalize" => {
                let der = URL_SAFE_NO_PAD
                    .decode(payload(body)["csr"].as_str().unwrap())
                    .unwrap();
                let request =
                    CertificateSigningRequestParams::from_der(&der.as_slice().into()).unwrap();
                let issuer =
                    Issuer::new(CertificateParams::default(), KeyPair::generate().unwrap());
                self.pem = Some(request.signed_by(&issuer).unwrap().pem());
                order("valid")
            }
            "/cert" => {
                return response
                    .body(Full::new(Bytes::from(self.pem.clone().unwrap())))
                    .unwrap();
            }
            "/zones/test/dns_records/abcdef01" => {
                assert_eq!(req.method, "DELETE");
                assert!(self.txt_present);
                self.txt_present = false;
                self.deleted += 1;
                json!({"success":true,"result":{"id":"abcdef01"}})
            }
            path => panic!("unknown endpoint {path}"),
        };
        response
            .header("content-type", "application/json")
            .body(Full::new(Bytes::from(value.to_string())))
            .unwrap()
    }
}

struct TestApi {
    client: reqwest::Client,
    base: String,
    mock: Arc<Mutex<Mock>>,
    server: tokio::task::JoinHandle<()>,
}

impl Drop for TestApi {
    fn drop(&mut self) {
        self.server.abort();
    }
}

async fn mock_api(root: &Path) -> Result<TestApi> {
    let _ = (*crate::provider()).clone().install_default();
    let identity = rcgen::generate_simple_self_signed(vec!["127.0.0.1".into()])?;
    fs::write(root, identity.cert.pem())?;
    let client = reqwest::Client::builder()
        .no_proxy()
        .add_root_certificate(reqwest::Certificate::from_der(identity.cert.der())?)
        .build()?;
    let tls = rustls::ServerConfig::builder_with_provider(crate::provider())
        .with_safe_default_protocol_versions()?
        .with_no_client_auth()
        .with_single_cert(
            vec![identity.cert.der().clone()],
            rustls::pki_types::PrivatePkcs8KeyDer::from(identity.signing_key.serialize_der())
                .into(),
        )?;
    let acceptor = TlsAcceptor::from(Arc::new(tls));
    let listener = TcpListener::bind("127.0.0.1:0").await?;
    let base = format!("https://{}", listener.local_addr()?);
    let mock = Arc::new(Mutex::new(Mock::default()));
    let handler = mock.clone();
    let url = base.clone();
    let server = tokio::spawn(async move {
        loop {
            let (socket, _) = listener.accept().await.unwrap();
            let tls = acceptor.clone();
            let handler = handler.clone();
            let url = url.clone();
            tokio::spawn(async move {
                let stream = tls.accept(socket).await.unwrap();
                let service = service_fn(move |req: Request<Incoming>| {
                    let handler = handler.clone();
                    let url = url.clone();
                    async move {
                        let (parts, body) = req.into_parts();
                        let body = body.collect().await.unwrap().to_bytes();
                        Ok::<_, Infallible>(handler.lock().unwrap().respond(&url, parts, &body))
                    }
                });
                let _ = hyper::server::conn::http1::Builder::new()
                    .serve_connection(TokioIo::new(stream), service)
                    .await;
            });
        }
    });

    Ok(TestApi {
        client,
        base,
        mock,
        server,
    })
}

#[tokio::test]
async fn wildcard_issue_cache_and_failed_renewal() -> Result<()> {
    let dir = tempfile::tempdir()?;
    let root = dir.path().join("test.pem");
    let TestApi {
        client, base, mock, ..
    } = &mock_api(&root).await?;
    let open = || -> Result<Manager> {
        let mut manager = Manager::open(
            "tunnel.test",
            "test@example.com".into(),
            dir.path().into(),
            true,
            Cloudflare::test(client.clone(), base),
        )?;
        manager.test_root = Some(root.clone());
        manager.directory = format!("{base}/directory");
        manager.propagation = Duration::ZERO;
        Ok(manager)
    };
    let manager = open()?;
    assert!(open().is_err());
    let (first, renewal) = timeout(Duration::from_secs(12), manager.issue()).await??;
    assert!(renewal > now());
    assert!(certificate::renewal_time(&first, "wrong.test", now()).is_err());
    assert!(certificate::renewal_time(&first, "tunnel.test", i64::MAX).is_err());
    drop(manager);
    let manager = open()?;
    let (cached, _) = timeout(Duration::from_secs(2), manager.initial()).await??;
    assert_eq!(first.cert, cached.cert);
    mock.lock().unwrap().reject = true;
    assert!(
        timeout(Duration::from_secs(5), manager.issue())
            .await?
            .is_err()
    );
    assert_eq!(manager.initial().await?.0.cert, first.cert);
    assert!(!manager.state.join("pending-txt").exists());
    mock.lock().unwrap().reject = false;
    let (renewed, _) = timeout(Duration::from_secs(12), manager.issue()).await??;
    assert_ne!(first.cert, renewed.cert);
    assert_eq!(manager.initial().await?.0.cert, renewed.cert);
    let state = mock.lock().unwrap();
    assert_eq!((state.accounts, state.orders, state.deleted), (1, 3, 3));
    assert!(!state.txt_present);

    Ok(())
}

#[tokio::test]
async fn issuance_reports_success_and_sanitized_retry() -> Result<()> {
    let dir = tempfile::tempdir()?;
    let root = dir.path().join("test.pem");
    let api = mock_api(&root).await?;
    let mut manager = Manager::open(
        "tunnel.test",
        "test@example.com".into(),
        dir.path().into(),
        true,
        Cloudflare::test(api.client.clone(), &api.base),
    )?;
    manager.test_root = Some(root);
    manager.directory = format!("{}/directory", api.base);
    manager.propagation = Duration::ZERO;
    let (monitor, mut status) = tokio::sync::watch::channel(crate::Status::default());
    manager.monitor = Some(monitor);
    let (_, renewal) = timeout(Duration::from_secs(10), manager.initial()).await??;
    assert!(renewal > now());
    assert!(status.borrow().certificate.message.contains("已获取并保存"));
    api.mock.lock().unwrap().reject = true;
    tokio::select! {
        _ = manager.obtain(true) => panic!("unexpected issuance success"),
        result = timeout(Duration::from_secs(10), status.wait_for(|s| s.certificate.message.contains("重试"))) => {
            let current = result??;
            let msg = &current.certificate.message;
            assert!(msg.contains("续期失败") && msg.contains("DNS 验证") && !msg.contains("test failure"));
        }
    }
    Ok(())
}

#[tokio::test]
async fn dns_startup_repairs_only_the_selected_addresses() -> Result<()> {
    let dir = tempfile::tempdir()?;
    let api = mock_api(&dir.path().join("test.pem")).await?;
    let dns = Cloudflare::test(api.client.clone(), &api.base);
    let public_ip = |ipv4| public_ip::fetch(api.client.get(format!("{}/ip", api.base)), ipv4);
    api.mock.lock().unwrap().ip = " 8.8.8.8\n".into();
    let v4 = public_ip(true).await?;
    dns.sync("tunnel.test", v4).await?;
    dns.sync("tunnel.test", v4).await?;
    {
        let mut state = api.mock.lock().unwrap();
        assert_eq!(state.writes, 2);
        assert_eq!(state.records[0]["name"], "*.tunnel.test");
        assert_eq!(state.records[1]["name"], "gateway.tunnel.test");
        state.records[0]["content"] = json!("1.1.1.1");
        state.records[0]["ttl"] = json!(600);
        state.records[1]["proxied"] = json!(true);
        state.ip = "2606:4700:4700::1111".into();
    }
    dns.sync("tunnel.test", v4).await?;
    let v6 = public_ip(false).await?;
    dns.sync("tunnel.test", v6).await?;
    dns.sync("tunnel.test", v4).await?;
    let state = api.mock.lock().unwrap();
    assert_eq!(state.writes, 6);
    assert_eq!(state.records[0]["ttl"], 600);
    assert_eq!(state.records[0]["content"], "8.8.8.8");
    assert_eq!(state.records[1]["proxied"], false);
    assert_eq!(state.records.len(), 4);
    assert_eq!(state.records[2]["type"], "AAAA");
    assert_eq!(state.records[3]["content"], "2606:4700:4700::1111");
    Ok(())
}

#[tokio::test]
async fn dns_conflicts_and_unusable_ip_are_rejected() -> Result<()> {
    let dir = tempfile::tempdir()?;
    let api = mock_api(&dir.path().join("test.pem")).await?;
    let dns = Cloudflare::test(api.client.clone(), &api.base);
    for text in [
        "",
        "10.0.0.1",
        "127.0.0.1",
        "100.64.0.1",
        "<html>error",
        "1.1.1.1 8.8.8.8",
        "2606:4700:4700::1111",
    ] {
        api.mock.lock().unwrap().ip = text.into();
        assert!(
            public_ip::fetch(api.client.get(format!("{}/ip", api.base)), true)
                .await
                .is_err()
        );
    }
    let ip = "8.8.8.8".parse()?;
    for kind in ["CNAME", "NS", "A"] {
        let mut records = vec![
            json!({"id":"a","type":kind,"name":"gateway.tunnel.test","content":"target.test"}),
        ];
        if kind == "A" {
            records.push(
                json!({"id":"b","type":"A","name":"gateway.tunnel.test","content":"1.1.1.1"}),
            );
        }
        api.mock.lock().unwrap().records = records;
        assert!(dns.sync("tunnel.test", ip).await.is_err());
        assert_eq!(api.mock.lock().unwrap().writes, 0);
    }
    Ok(())
}
