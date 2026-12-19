use axum::{
    Json, Router,
    body::{Body, to_bytes},
    extract::Request,
    http::{StatusCode, header},
    routing::{get, post},
};
use laoda_hub_proxy::{Options, Proxy};
use serde_json::{Value, json};
use std::sync::{Arc, Mutex};
use tower::ServiceExt;

const KEY: &str = "independent-client-secret";

#[tokio::test]
async fn invalid_config_diagnostic_does_not_expose_credentials() {
    let dir = tempfile::tempdir().unwrap();
    std::fs::write(
        dir.path().join("config.toml"),
        "experimental_bearer_token = 'very-private-token' !\n",
    )
    .unwrap();
    let result = Proxy::new(
        Options {
            codex_home: dir.path().into(),
            ..Options::default()
        },
        KEY.into(),
    )
    .await;
    let error = format!("{:#}", result.err().expect("invalid TOML must fail"));
    assert!(error.contains("Codex 配置格式无效"));
    assert!(error.contains("config.toml"));
    assert!(!error.contains("very-private-token"));
}

async fn fixture(router: Router) -> (tempfile::TempDir, Arc<Proxy>, tokio::task::JoinHandle<()>) {
    let dir = tempfile::tempdir().unwrap();
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let address = listener.local_addr().unwrap();
    std::fs::write(dir.path().join("config.toml"), format!("model_provider = 'mock'\nmodel = 'm1'\n[model_providers.mock]\nbase_url = 'http://{address}/v1'\nexperimental_bearer_token = 'host-secret'\n")).unwrap();
    let task = tokio::spawn(async move {
        axum::serve(listener, router).await.unwrap();
    });
    let proxy = Proxy::new(
        Options {
            codex_home: dir.path().into(),
            ..Options::default()
        },
        KEY.into(),
    )
    .await
    .unwrap();
    (dir, proxy, task)
}
fn request(path: &str, body: Option<&str>, key: &str) -> Request {
    let mut builder = Request::builder()
        .uri(path)
        .header("authorization", format!("Bearer {key}"));
    if body.is_some() {
        builder = builder
            .method("POST")
            .header("content-type", "application/json");
    }
    builder
        .body(Body::from(body.unwrap_or_default().to_owned()))
        .unwrap()
}
async fn bytes(response: axum::response::Response) -> Vec<u8> {
    to_bytes(response.into_body(), 1024 * 1024)
        .await
        .unwrap()
        .to_vec()
}

#[tokio::test]
async fn authenticates_clients_strips_private_headers_and_preserves_compaction() {
    let received = Arc::new(Mutex::new(None));
    let target = received.clone();
    let upstream = Router::new().route(
        "/v1/responses/compact",
        post(move |req: Request| {
            let target = target.clone();
            async move {
                let (parts, body) = req.into_parts();
                *target.lock().unwrap() =
                    Some((parts.headers, to_bytes(body, 1024).await.unwrap()));
                (
                    [
                        ("set-cookie", "host=session"),
                        ("x-request-id", "mock-request"),
                    ],
                    Json(json!({"output":[]})),
                )
            }
        }),
    );
    let (_dir, proxy, task) = fixture(upstream).await;
    assert_eq!(
        proxy
            .clone()
            .router()
            .oneshot(request("/v1/responses/compact", Some("{}"), "wrong"))
            .await
            .unwrap()
            .status(),
        401
    );
    let mut req = request("/v1/responses/compact", Some("{\"input\":[]}"), KEY);
    for (k, v) in [
        ("cookie", "client-secret"),
        ("x-api-key", "client-key"),
        ("chatgpt-account-id", "client-account"),
        ("connection", "x-private"),
        ("x-private", "do-not-forward"),
        ("session_id", "client-session"),
    ] {
        req.headers_mut()
            .insert(header::HeaderName::from_static(k), v.parse().unwrap());
    }
    let response = proxy.router().oneshot(req).await.unwrap();
    assert_eq!(response.status(), 200);
    assert!(!response.headers().contains_key("set-cookie"));
    assert_eq!(response.headers()["x-request-id"], "mock-request");
    let (headers, body) = received.lock().unwrap().take().unwrap();
    assert_eq!(headers["authorization"], "Bearer host-secret");
    assert_eq!(headers["session_id"], "client-session");
    for name in ["cookie", "x-api-key", "chatgpt-account-id", "x-private"] {
        assert!(!headers.contains_key(name));
    }
    assert_eq!(body, "{\"input\":[]}");
    task.abort();
}

#[tokio::test]
async fn streams_deltas_and_marks_truncated_or_generic_error_streams_as_failed() {
    for (payload, success) in [
        (
            "data: {\"type\":\"response.output_text.delta\",\"delta\":\"hello\"}\n\ndata: {\"type\":\"response.completed\"}\n\n",
            true,
        ),
        (
            "data: {\"type\":\"response.output_text.delta\",\"delta\":\"hello\"}\n\n",
            false,
        ),
        (
            "event: error\ndata: {\"type\":\"error\",\"error\":{\"code\":\"quota\"}}\n\n",
            false,
        ),
    ] {
        // Missing Content-Type is repaired by bounded SSE prefix detection.
        let router = Router::new().route("/v1/responses", post(move || async move { payload }));
        let (_dir, proxy, task) = fixture(router).await;
        let response = proxy
            .router()
            .oneshot(request("/v1/responses", Some("{\"stream\":true}"), KEY))
            .await
            .unwrap();
        assert_eq!(response.headers()["content-type"], "text/event-stream");
        let text = String::from_utf8(bytes(response).await).unwrap();
        assert!(text.contains(payload));
        assert_eq!(text.contains("response.failed"), !success);
        task.abort();
    }
}

#[tokio::test]
async fn rejects_non_stream_success_and_preserves_upstream_error_status() {
    let upstream = Router::new()
        .route(
            "/v1/responses",
            post(|| async { Json(json!({"unexpected":true})) }),
        )
        .route(
            "/v1/models",
            get(|| async {
                (
                    StatusCode::TOO_MANY_REQUESTS,
                    [("retry-after", "60")],
                    Json(json!({"error":"limited"})),
                )
            }),
        );
    let (_dir, proxy, task) = fixture(upstream).await;
    assert_eq!(
        proxy
            .clone()
            .router()
            .oneshot(request("/v1/responses", Some("{\"stream\":true}"), KEY))
            .await
            .unwrap()
            .status(),
        502
    );
    let response = proxy
        .router()
        .oneshot(request("/v1/models", None, KEY))
        .await
        .unwrap();
    assert_eq!(response.status(), 429);
    assert_eq!(response.headers()["retry-after"], "60");
    task.abort();
}

#[tokio::test]
async fn native_catalog_strips_identity_and_filters_models_for_ui() {
    let (_dir, proxy, task) = fixture(Router::new().route("/v1/models",get(||async { Json(json!({"account_id":"private","models":[{"slug":"m1","context_window":12345,"supported_reasoning_levels":[{"effort":"high"}]},{"slug":"hidden","visibility":"hide"}]})) }))).await;
    let response = proxy
        .clone()
        .router()
        .oneshot(request("/v1/codex-models?client_version=test", None, KEY))
        .await
        .unwrap();
    let catalog: Value = serde_json::from_slice(&bytes(response).await).unwrap();
    assert!(catalog.get("account_id").is_none());
    assert_eq!(catalog["models"].as_array().unwrap().len(), 2);
    let models = laoda_hub_proxy::models(&catalog);
    assert_eq!(models.len(), 1);
    assert_eq!(models[0]["contextWindow"], 12345);
    assert_eq!(models[0]["thinkingLevelMap"]["high"], "high");
    task.abort();
}

#[tokio::test]
async fn honors_profile_overlays_and_reloads_file_credentials_per_request() {
    let dir = tempfile::tempdir().unwrap();
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let address = listener.local_addr().unwrap();
    let router = Router::new().route("/v1/models",get(|req: Request|async move { Json(json!({"authorization":req.headers().get("authorization").unwrap().to_str().unwrap()})) }));
    let task = tokio::spawn(async move {
        axum::serve(listener, router).await.unwrap();
    });
    std::fs::write(
        dir.path().join("config.toml"),
        format!("profile = 'work'\n[profiles.work.model_providers.openai]\nbase_url = 'http://{address}/v1'\n"),
    )
    .unwrap();
    let proxy = Proxy::new(
        Options {
            codex_home: dir.path().into(),
            ..Options::default()
        },
        KEY.into(),
    )
    .await
    .unwrap();
    for token in ["first", "rotated"] {
        std::fs::write(
            dir.path().join("auth.json"),
            json!({"auth_mode":"chatgpt","tokens":{"access_token":token}}).to_string(),
        )
        .unwrap();
        let response = proxy
            .clone()
            .router()
            .oneshot(request("/v1/models", None, KEY))
            .await
            .unwrap();
        let value: Value = serde_json::from_slice(&bytes(response).await).unwrap();
        assert_eq!(value["authorization"], format!("Bearer {token}"));
    }
    task.abort();
}

#[cfg(unix)]
#[tokio::test]
async fn unauthorized_chatgpt_request_refreshes_via_codex_then_retries_once() {
    use std::{
        os::unix::fs::PermissionsExt,
        sync::atomic::{AtomicUsize, Ordering},
    };
    let dir = tempfile::tempdir().unwrap();
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let address = listener.local_addr().unwrap();
    let calls = Arc::new(AtomicUsize::new(0));
    let count = calls.clone();
    let router = Router::new().route(
        "/codex/models",
        get(move |request: Request| {
            let count = count.clone();
            async move {
                count.fetch_add(1, Ordering::SeqCst);
                if request.headers()["authorization"] == "Bearer renewed-test-token" {
                    assert_eq!(request.headers()["chatgpt-account-id"], "host-account");
                    (StatusCode::OK, Json(json!({"data":[]})))
                } else {
                    (StatusCode::UNAUTHORIZED, Json(json!({"error":"expired"})))
                }
            }
        }),
    );
    let task = tokio::spawn(async move {
        axum::serve(listener, router).await.unwrap();
    });
    std::fs::write(
        dir.path().join("config.toml"),
        format!("chatgpt_base_url = 'http://{address}'\n"),
    )
    .unwrap();
    std::fs::write(
        dir.path().join("auth.json"),
        json!({"auth_mode":"chatgpt","tokens":{"access_token":"old-test-token"}}).to_string(),
    )
    .unwrap();
    std::fs::write(dir.path().join("next.json"), json!({"auth_mode":"chatgpt","tokens":{"access_token":"renewed-test-token","account_id":"host-account"}}).to_string()).unwrap();
    let executable = dir.path().join("mock-codex");
    std::fs::write(&executable, "#!/bin/sh\nIFS= read -r message\nprintf '%s\\n' '{\"id\":1,\"result\":{}}'\nIFS= read -r message\nIFS= read -r message\ncp \"$CODEX_HOME/next.json\" \"$CODEX_HOME/auth.json\"\nprintf '%s\\n' '{\"id\":2,\"result\":{}}'\n").unwrap();
    std::fs::set_permissions(&executable, std::fs::Permissions::from_mode(0o700)).unwrap();
    let proxy = Proxy::new(
        Options {
            codex_home: dir.path().into(),
            codex_bin: executable.to_string_lossy().into(),
            ..Options::default()
        },
        KEY.into(),
    )
    .await
    .unwrap();
    let response = proxy
        .router()
        .oneshot(request("/v1/models", None, KEY))
        .await
        .unwrap();
    assert_eq!(response.status(), 200);
    assert_eq!(calls.load(Ordering::SeqCst), 2);
    task.abort();
}

#[tokio::test]
async fn decodes_gzip_event_stream_without_forwarding_stale_encoding_headers() {
    let compressed: Vec<u8> = vec![
        31, 139, 8, 0, 0, 0, 0, 0, 2, 255, 75, 73, 44, 73, 180, 82, 168, 86, 42, 169, 44, 72, 85,
        178, 82, 42, 74, 45, 46, 200, 207, 43, 78, 213, 75, 206, 207, 45, 200, 73, 45, 73, 77, 81,
        170, 229, 226, 2, 0, 209, 239, 78, 95, 37, 0, 0, 0,
    ];
    let router = Router::new().route(
        "/v1/responses",
        post(move || {
            let compressed = compressed.clone();
            async move {
                (
                    [
                        ("content-type", "text/event-stream"),
                        ("content-encoding", "gzip"),
                    ],
                    compressed,
                )
            }
        }),
    );
    let (_dir, proxy, task) = fixture(router).await;
    let response = proxy
        .router()
        .oneshot(request("/v1/responses", Some("{\"stream\":true}"), KEY))
        .await
        .unwrap();
    assert_eq!(response.status(), 200);
    assert!(!response.headers().contains_key("content-encoding"));
    let text = String::from_utf8(bytes(response).await).unwrap();
    assert!(text.contains("response.completed"));
    assert!(!text.contains("response.failed"));
    task.abort();
}
