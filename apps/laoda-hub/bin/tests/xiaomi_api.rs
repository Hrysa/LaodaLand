use std::{
    path::PathBuf,
    sync::Arc,
    time::{SystemTime, UNIX_EPOCH},
};

use axum::{
    Json, Router,
    body::{Body, to_bytes},
    extract::State,
    http::{Request, StatusCode},
    response::IntoResponse,
};
use laoda_hub::{AppState, app_with_state};
use laoda_miot::{Config, MiotClient};
use serde_json::{Value, json};
use tokio::{net::TcpListener, sync::Mutex, task::JoinHandle};
use tower::ServiceExt;

struct Fixture {
    app: Router,
    directory: PathBuf,
    calls: Arc<Mutex<Vec<String>>>,
    server: JoinHandle<()>,
}

impl Drop for Fixture {
    fn drop(&mut self) {
        self.server.abort();
        let _ = std::fs::remove_dir_all(&self.directory);
    }
}

impl Fixture {
    async fn new(logged_in: bool) -> Self {
        let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let url = format!("http://{}", listener.local_addr().unwrap());
        let calls = Arc::new(Mutex::new(vec![]));
        let upstream = Router::new().fallback(mock).with_state(calls.clone());
        let server = tokio::spawn(async move {
            axum::serve(listener, upstream).await.unwrap();
        });
        let timestamp = SystemTime::now().duration_since(UNIX_EPOCH).unwrap();
        let directory = std::env::temp_dir().join(format!(
            "laoda-miot-api-{}-{}",
            timestamp.as_nanos(),
            url.rsplit(':').next().unwrap()
        ));
        let mut config = Config::new(
            123456,
            "laoda-test".into(),
            &format!("{url}/token"),
            &format!("{url}/callback"),
            directory.join("session.json"),
        )
        .unwrap();
        config.api_url = url.parse().unwrap();
        if logged_in {
            tokio::fs::create_dir_all(&directory).await.unwrap();
            tokio::fs::write(&config.session_path, json!({
                "version": 1, "client_id": config.client_id, "api_url": config.api_url.as_str(),
                "token_url": config.token_url.as_str(), "device_id": config.device_id,
                "tokens": {"access_token": "api-test-access", "refresh_token": "api-test-refresh",
                    "expires_at": timestamp.as_secs() + 3600, "refresh_at": timestamp.as_secs() + 3000},
            }).to_string()).await.unwrap();
        }
        let client = Arc::new(MiotClient::new(config).await.unwrap());
        let app = app_with_state(AppState { miot: Some(client) });
        Self {
            app,
            directory,
            calls,
            server,
        }
    }

    async fn request(&self, method: &str, path: &str, body: Value) -> (StatusCode, Value) {
        let response = self
            .app
            .clone()
            .oneshot(
                Request::builder()
                    .method(method)
                    .uri(path)
                    .header("content-type", "application/json")
                    .body(Body::from(body.to_string()))
                    .unwrap(),
            )
            .await
            .unwrap();
        let status = response.status();
        let bytes = to_bytes(response.into_body(), 65536).await.unwrap();
        (status, serde_json::from_slice(&bytes).unwrap())
    }
}

async fn mock(
    State(calls): State<Arc<Mutex<Vec<String>>>>,
    request: Request<Body>,
) -> axum::response::Response {
    let path = request.uri().path().to_owned();
    calls.lock().await.push(path.clone());
    assert_eq!(request.headers()["Authorization"], "Bearerapi-test-access");
    let body: Value =
        serde_json::from_slice(&to_bytes(request.into_body(), 65536).await.unwrap()).unwrap();
    let result = match path.as_str() {
        "/app/v2/homeroom/gethome" => json!({"homelist": [{"id": "home", "name": "家",
            "dids": ["lamp"], "roomlist": [{"id": "living", "name": "客厅", "dids": ["lamp"]}]}]}),
        "/app/v2/homeroom/get_dev_room_page" => json!({"info": [], "has_more": false}),
        "/app/v2/home/device_list_page" => json!({"list": [{"did": "lamp", "name": "客厅灯", "model": "test.light",
            "spec_type": "urn:miot-spec-v2:device:light:0000A001:test-light:1", "isOnline": false}], "has_more": false}),
        "/app/v2/miotspec/prop/get" | "/app/v2/miotspec/prop/set" => json!(body["params"].as_array().unwrap().iter().map(|param| {
            json!({"did": param["did"], "siid": param["siid"], "piid": param["piid"],
                "code": if param["piid"] == 2 { -704030013 } else { 0 }, "value": param.get("value").cloned().unwrap_or(json!(true))})
        }).collect::<Vec<_>>()),
        "/app/v2/miotspec/action" => json!({"did": body["params"]["did"], "siid": body["params"]["siid"],
            "aiid": body["params"]["aiid"], "code": -704030013, "out": []}),
        _ => panic!("unexpected upstream path: {path}"),
    };
    Json(json!({"code": 0, "result": result})).into_response()
}

#[tokio::test]
async fn configured_integration_requires_login_before_discovery() {
    let fixture = Fixture::new(false).await;
    let (_, health) = fixture.request("GET", "/health", Value::Null).await;
    assert_eq!(health["capabilities"]["device_control"], false);
    let (_, status) = fixture
        .request("GET", "/v1/integrations/xiaomi", Value::Null)
        .await;
    assert_eq!(status["configured"], true);
    assert_eq!(status["authenticated"], false);
    assert_eq!(status["push_supported"], false);
    let (status, body) = fixture.request("GET", "/v1/devices", Value::Null).await;
    assert_eq!(status, StatusCode::UNAUTHORIZED);
    assert_eq!(body["code"], "xiaomi_login_required");
    assert!(fixture.calls.lock().await.is_empty());
}

#[tokio::test]
async fn discovered_devices_preserve_the_iphone_contract_and_explicit_sync() {
    let fixture = Fixture::new(true).await;
    let (_, health) = fixture.request("GET", "/health", Value::Null).await;
    assert_eq!(health["capabilities"]["device_control"], true);
    let (status, body) = fixture.request("GET", "/v1/devices", Value::Null).await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(
        body,
        json!({"devices": [{"id": "lamp", "name": "客厅灯", "room": "客厅", "state": "offline"}]})
    );
    let count = fixture.calls.lock().await.len();
    fixture.request("GET", "/v1/devices", Value::Null).await;
    assert_eq!(fixture.calls.lock().await.len(), count);
    let (status, inventory) = fixture
        .request("POST", "/v1/integrations/xiaomi/sync", Value::Null)
        .await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(inventory["devices"][0]["model"], "test.light");
    assert!(inventory["synced_at"].is_u64());
    assert!(fixture.calls.lock().await.len() > count);
}

#[tokio::test]
async fn commands_attempt_offline_devices_and_report_partial_failure() {
    let fixture = Fixture::new(true).await;
    let (status, body) = fixture
        .request(
            "POST",
            "/v1/devices/lamp/commands",
            json!({"action": "set_property", "siid": 2, "piid": 1, "value": false}),
        )
        .await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(body["success"], true);
    assert_eq!(body["results"][0]["value"], false);
    let (status, body) = fixture
        .request(
            "POST",
            "/v1/devices/lamp/properties/write",
            json!({"properties": [
                {"siid": 2, "piid": 1, "value": true}, {"siid": 2, "piid": 2, "value": 50},
            ]}),
        )
        .await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(body["success"], false);
    assert_eq!(body["results"][1]["code"], -704030013_i64);
    let (status, body) = fixture
        .request(
            "POST",
            "/v1/devices/lamp/actions",
            json!({"siid": 3, "aiid": 1, "in": []}),
        )
        .await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(body["success"], false);
}

#[tokio::test]
async fn unknown_devices_and_invalid_properties_never_reach_control_endpoints() {
    let fixture = Fixture::new(true).await;
    let (status, body) = fixture
        .request(
            "POST",
            "/v1/devices/unknown/properties/read",
            json!({"properties": [{"siid": 2, "piid": 1}]}),
        )
        .await;
    assert_eq!(status, StatusCode::NOT_FOUND);
    assert_eq!(body["code"], "device_not_found");
    let (status, _) = fixture
        .request(
            "POST",
            "/v1/devices/lamp/properties/read",
            json!({"properties": [
                {"siid": 2, "piid": 1}, {"siid": 2, "piid": 1},
            ]}),
        )
        .await;
    assert_eq!(status, StatusCode::BAD_REQUEST);
    assert!(
        !fixture
            .calls
            .lock()
            .await
            .iter()
            .any(|path| path.contains("miotspec"))
    );
}

#[tokio::test]
async fn logout_disables_device_control_and_clears_cached_inventory() {
    let fixture = Fixture::new(true).await;
    fixture.request("GET", "/v1/devices", Value::Null).await;
    let (status, body) = fixture
        .request("POST", "/v1/integrations/xiaomi/logout", Value::Null)
        .await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(body["authenticated"], false);
    let (_, status) = fixture
        .request("GET", "/v1/integrations/xiaomi", Value::Null)
        .await;
    assert_eq!(status["device_count"], 0);
    let (_, health) = fixture.request("GET", "/health", Value::Null).await;
    assert_eq!(health["capabilities"]["device_control"], false);
    let (status, _) = fixture.request("GET", "/v1/devices", Value::Null).await;
    assert_eq!(status, StatusCode::UNAUTHORIZED);
}
