use std::{
    collections::HashMap,
    path::PathBuf,
    sync::{
        Arc,
        atomic::{AtomicBool, AtomicU64, AtomicUsize, Ordering},
    },
    time::Duration,
};

use axum::{
    Json, Router,
    body::{Body, to_bytes},
    extract::State,
    http::{Request, StatusCode},
    response::IntoResponse,
};
use laoda_miot::{Config, Error, MiotClient, PropertyId, PropertyWrite};
use serde_json::{Value, json};
use tokio::{net::TcpListener, sync::Mutex, task::JoinHandle};

#[derive(Default)]
struct Mock {
    calls: Mutex<Vec<(String, Value)>>,
    token_calls: AtomicUsize,
    expires_in: AtomicU64,
    reject_refresh: AtomicBool,
    reject_write: AtomicBool,
    wrong_property: AtomicBool,
    partial_failure: AtomicBool,
    repeat_cursor: AtomicBool,
    empty_homes: AtomicBool,
    property_delay_ms: AtomicU64,
}

struct Fixture {
    mock: Arc<Mock>,
    config: Config,
    directory: PathBuf,
    server: JoinHandle<()>,
}

impl Drop for Fixture {
    fn drop(&mut self) {
        self.server.abort();
        let _ = std::fs::remove_dir_all(&self.directory);
    }
}

impl Fixture {
    async fn new() -> Self {
        let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let address = format!("http://{}", listener.local_addr().unwrap());
        let mock = Arc::new(Mock::default());
        mock.expires_in.store(3600, Ordering::SeqCst);
        let mut bytes = [0u8; 12];
        getrandom::fill(&mut bytes).unwrap();
        let directory = std::env::temp_dir().join(format!("laoda-miot-{:x?}", bytes));
        let mut config = Config::new(
            123456,
            "laoda-test".into(),
            &format!("{address}/token"),
            &format!("{address}/callback"),
            directory.join("session.json"),
        )
        .unwrap();
        config.api_url = address.parse().unwrap();
        config.authorize_url = format!("{address}/authorize").parse().unwrap();
        config.spec_url = format!("{address}/spec").parse().unwrap();
        let app = Router::new().fallback(handle).with_state(mock.clone());
        let server = tokio::spawn(async move {
            axum::serve(listener, app).await.unwrap();
        });
        Self {
            mock,
            config,
            directory,
            server,
        }
    }

    async fn client(&self) -> MiotClient {
        MiotClient::new(self.config.clone()).await.unwrap()
    }

    async fn login(&self, client: &MiotClient) -> String {
        let authorization = client.authorize().await.unwrap();
        let url: reqwest::Url = authorization.url.parse().unwrap();
        let query: HashMap<_, _> = url.query_pairs().into_owned().collect();
        assert_eq!(query["response_type"], "code");
        assert_eq!(query["client_id"], "123456");
        let state = query["state"].clone();
        client
            .complete_authorization(&state, "test-code")
            .await
            .unwrap();
        state
    }

    async fn expired_session(&self) {
        tokio::fs::create_dir_all(&self.directory).await.unwrap();
        let contents = json!({
            "version": 1, "client_id": self.config.client_id,
            "api_url": self.config.api_url.as_str(), "token_url": self.config.token_url.as_str(),
            "device_id": self.config.device_id,
            "tokens": {"access_token": "old-access", "refresh_token": "old-refresh", "expires_at": 1, "refresh_at": 0},
        });
        tokio::fs::write(&self.config.session_path, contents.to_string())
            .await
            .unwrap();
    }

    async fn calls(&self, path: &str) -> Vec<Value> {
        self.mock
            .calls
            .lock()
            .await
            .iter()
            .filter(|(url, _)| url == path)
            .map(|(_, body)| body.clone())
            .collect()
    }
}

async fn handle(State(mock): State<Arc<Mock>>, request: Request<Body>) -> axum::response::Response {
    let path = request.uri().path().to_string();
    let query: HashMap<String, String> = request
        .uri()
        .query()
        .map(|query| {
            reqwest::Url::parse(&format!("http://localhost/?{query}"))
                .unwrap()
                .query_pairs()
                .into_owned()
                .collect()
        })
        .unwrap_or_default();
    if path == "/token" {
        assert_eq!(
            request.headers()["Content-Type"],
            "application/x-www-form-urlencoded"
        );
        let data: Value = serde_json::from_str(&query["data"]).unwrap();
        mock.calls.lock().await.push((path, data.clone()));
        let count = mock.token_calls.fetch_add(1, Ordering::SeqCst) + 1;
        if data.get("refresh_token").is_some() {
            assert!(data["refresh_token"].as_str().unwrap().contains("refresh"));
            tokio::time::sleep(Duration::from_millis(20)).await;
            if mock.reject_refresh.load(Ordering::SeqCst) {
                return StatusCode::UNAUTHORIZED.into_response();
            }
        } else {
            assert_eq!(data["code"], "test-code");
        }
        return Json(json!({"code": 0, "result": {
            "access_token": format!("access-{count}"), "refresh_token": format!("refresh-{count}"),
            "expires_in": mock.expires_in.load(Ordering::SeqCst),
        }}))
        .into_response();
    }
    if path == "/spec" {
        assert!(request.headers().get("Authorization").is_none());
        mock.calls.lock().await.push((path, Value::Null));
        return Json(json!({"type": query["type"], "services": [
            {"iid": 2, "type": "urn:miot-spec-v2:service:light:00007802:test:1", "properties": [
                {"iid": 1, "format": "bool", "access": ["read", "write", "notify"]}
            ]}
        ]}))
        .into_response();
    }
    assert_eq!(request.headers()["X-Client-AppId"], "123456");
    assert_eq!(request.headers()["X-Client-BizId"], "laoda-test");
    assert!(
        request.headers()["Authorization"]
            .to_str()
            .unwrap()
            .starts_with("Beareraccess-")
    );
    let body: Value =
        serde_json::from_slice(&to_bytes(request.into_body(), 65536).await.unwrap()).unwrap();
    mock.calls.lock().await.push((path.clone(), body.clone()));
    let result = match path.as_str() {
        "/app/v2/homeroom/gethome" => {
            if mock.empty_homes.load(Ordering::SeqCst) {
                json!({"homelist": [], "share_home_list": []})
            } else {
                json!({"homelist": [{"id": 1, "name": "家", "dids": ["d1"],
                "roomlist": [{"id": "r1", "name": "客厅", "dids": ["d1"]}]}],
                "share_home_list": [{"id": "2", "name": "共享家庭", "dids": ["d3"], "roomlist": []}]})
            }
        }
        "/app/v2/homeroom/get_dev_room_page" => {
            if body["start_id"].is_null() || mock.repeat_cursor.load(Ordering::SeqCst) {
                json!({"info": [{"id": "1", "dids": ["d2"], "roomlist": [{"id": "r1", "dids": ["d2"]}]}],
                    "has_more": true, "max_id": "next-room-page"})
            } else {
                assert_eq!(body["start_id"], "next-room-page");
                json!({"info": [], "has_more": false})
            }
        }
        "/app/v2/home/device_list_page" => {
            let requested = body["dids"].as_array().unwrap();
            assert!(!requested.is_empty());
            let page = body.get("start_did").is_some();
            let list: Vec<_> = requested.iter().enumerate().filter(|(index, _)| if page { *index > 0 } else { *index == 0 })
                .map(|(_, did)| json!({"did": did, "name": format!("设备-{}", did.as_str().unwrap()), "model": "test.light.v1",
                    "spec_type": "urn:miot-spec-v2:device:light:0000A001:test-light:1", "isOnline": true,
                    "token": "do-not-publish", "ssid": "do-not-publish", "owner": {"userid": "private"}})).collect();
            json!({"list": list, "has_more": !page && requested.len() > 1, "next_start_did": "next-device-page"})
        }
        "/app/v2/miotspec/prop/get" | "/app/v2/miotspec/prop/set" => {
            if path.ends_with("/set") && mock.reject_write.load(Ordering::SeqCst) {
                return StatusCode::UNAUTHORIZED.into_response();
            }
            tokio::time::sleep(Duration::from_millis(
                mock.property_delay_ms.load(Ordering::SeqCst),
            ))
            .await;
            if path.ends_with("/get") {
                assert_eq!(body["datasource"], 1);
            }
            let results: Vec<_> = body["params"].as_array().unwrap().iter().enumerate().map(|(index, param)| {
                json!({"did": if mock.wrong_property.load(Ordering::SeqCst) { json!("wrong-device") } else { param["did"].clone() },
                    "siid": param["siid"], "piid": param["piid"],
                    "code": if index == 1 && mock.partial_failure.load(Ordering::SeqCst) { -704030013 } else { 0 },
                    "value": param.get("value").cloned().unwrap_or(json!(true))})
            }).collect();
            json!(results)
        }
        "/app/v2/miotspec/action" => {
            assert_eq!(body["params"]["in"], json!([42, false]));
            let mut result = body["params"].clone();
            result["code"] = json!(0);
            result["out"] = json!(["ok"]);
            result
        }
        _ => panic!("unexpected test endpoint: {path}"),
    };
    Json(json!({"code": 0, "result": result})).into_response()
}

const POWER: PropertyId = PropertyId { siid: 2, piid: 1 };

#[tokio::test]
async fn login_rejects_wrong_state_consumes_code_and_restores_session() {
    let fixture = Fixture::new().await;
    let client = fixture.client().await;
    assert!(!client.status().await.authenticated);
    assert!(matches!(
        client
            .complete_authorization("wrong-state", "test-code")
            .await,
        Err(Error::InvalidState)
    ));
    assert_eq!(fixture.mock.token_calls.load(Ordering::SeqCst), 0);
    let state = fixture.login(&client).await;
    assert!(client.status().await.authenticated);
    assert!(matches!(
        client.complete_authorization(&state, "test-code").await,
        Err(Error::InvalidState)
    ));
    assert_eq!(fixture.mock.token_calls.load(Ordering::SeqCst), 1);
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        let mode = std::fs::metadata(&fixture.config.session_path)
            .unwrap()
            .permissions()
            .mode();
        assert_eq!(mode & 0o777, 0o600);
    }
    let restored = fixture.client().await;
    assert!(restored.status().await.authenticated);
    restored.get_properties("d1", &[POWER]).await.unwrap();
    assert_eq!(fixture.mock.token_calls.load(Ordering::SeqCst), 1);
    restored.logout().await.unwrap();
    assert!(!fixture.config.session_path.exists());
    assert!(!fixture.client().await.status().await.authenticated);
}

#[tokio::test]
async fn newer_authorization_invalidates_the_previous_link() {
    let fixture = Fixture::new().await;
    let client = fixture.client().await;
    let first = client.authorize().await.unwrap();
    let first: reqwest::Url = first.url.parse().unwrap();
    let state = first
        .query_pairs()
        .find(|(key, _)| key == "state")
        .unwrap()
        .1
        .into_owned();
    client.authorize().await.unwrap();
    assert!(matches!(
        client.complete_authorization(&state, "test-code").await,
        Err(Error::InvalidState)
    ));
}

#[tokio::test]
async fn discovery_merges_pages_and_maps_rooms_without_leaking_credentials() {
    let fixture = Fixture::new().await;
    let client = fixture.client().await;
    fixture.login(&client).await;
    let inventory = client.sync_devices().await.unwrap();
    assert_eq!(inventory.devices.len(), 3);
    assert_eq!(inventory.devices[0].room_name.as_deref(), Some("客厅"));
    assert_eq!(inventory.devices[1].room_name.as_deref(), Some("客厅"));
    assert_eq!(inventory.devices[2].home_id.as_deref(), Some("2"));
    assert!(
        inventory
            .homes
            .iter()
            .find(|home| home.id == "2")
            .unwrap()
            .shared
    );
    assert!(inventory.synced_at.is_some());
    let public = serde_json::to_string(&inventory).unwrap();
    assert!(!public.contains("do-not-publish"));
    assert!(!public.contains("private"));
    assert_eq!(
        fixture.calls("/app/v2/home/device_list_page").await.len(),
        2
    );
}

#[tokio::test]
async fn selected_home_filter_also_restricts_metadata_requests() {
    let mut fixture = Fixture::new().await;
    fixture.config.home_ids = vec!["1".into()];
    let client = fixture.client().await;
    fixture.login(&client).await;
    let inventory = client.sync_devices().await.unwrap();
    assert_eq!(inventory.homes.len(), 1);
    assert_eq!(inventory.devices.len(), 2);
    for request in fixture.calls("/app/v2/home/device_list_page").await {
        assert!(!request["dids"].as_array().unwrap().contains(&json!("d3")));
    }
}

#[tokio::test]
async fn empty_homes_do_not_trigger_unfiltered_device_query() {
    let fixture = Fixture::new().await;
    fixture.mock.empty_homes.store(true, Ordering::SeqCst);
    let client = fixture.client().await;
    fixture.login(&client).await;
    assert!(client.sync_devices().await.unwrap().devices.is_empty());
    assert!(
        fixture
            .calls("/app/v2/home/device_list_page")
            .await
            .is_empty()
    );
}

#[tokio::test]
async fn repeated_pagination_cursor_fails_without_publishing_partial_inventory() {
    let fixture = Fixture::new().await;
    let client = fixture.client().await;
    fixture.login(&client).await;
    client.sync_devices().await.unwrap();
    fixture.mock.repeat_cursor.store(true, Ordering::SeqCst);
    assert!(matches!(
        client.sync_devices().await,
        Err(Error::Protocol(_))
    ));
    assert_eq!(client.inventory().await.devices.len(), 3);
}

#[tokio::test]
async fn concurrent_requests_refresh_the_session_once() {
    let fixture = Fixture::new().await;
    fixture.expired_session().await;
    let client = Arc::new(fixture.client().await);
    let mut tasks = vec![];
    for _ in 0..12 {
        let client = client.clone();
        tasks.push(tokio::spawn(async move {
            client.get_properties("d1", &[POWER]).await
        }));
    }
    for task in tasks {
        assert_eq!(task.await.unwrap().unwrap()[0].value, Some(json!(true)));
    }
    assert_eq!(fixture.mock.token_calls.load(Ordering::SeqCst), 1);
    let persisted = tokio::fs::read_to_string(&fixture.config.session_path)
        .await
        .unwrap();
    assert!(persisted.contains("refresh-1"));
}

#[tokio::test]
async fn rejected_refresh_clears_credentials_and_requires_login() {
    let fixture = Fixture::new().await;
    fixture.expired_session().await;
    fixture.mock.reject_refresh.store(true, Ordering::SeqCst);
    let client = fixture.client().await;
    assert!(matches!(
        client.get_properties("d1", &[POWER]).await,
        Err(Error::Unauthorized)
    ));
    assert!(!client.status().await.authenticated);
    assert!(!fixture.config.session_path.exists());
    assert!(matches!(
        client.get_properties("d1", &[POWER]).await,
        Err(Error::NotAuthenticated)
    ));
    assert_eq!(fixture.mock.token_calls.load(Ordering::SeqCst), 1);
}

#[tokio::test]
async fn property_writes_preserve_types_and_per_item_errors() {
    let fixture = Fixture::new().await;
    let client = fixture.client().await;
    fixture.login(&client).await;
    fixture.mock.partial_failure.store(true, Ordering::SeqCst);
    let results = client
        .set_properties(
            "d1",
            &[
                PropertyWrite {
                    siid: 2,
                    piid: 1,
                    value: json!(false),
                },
                PropertyWrite {
                    siid: 2,
                    piid: 2,
                    value: json!(37),
                },
            ],
        )
        .await
        .unwrap();
    assert_eq!(results[0].code, 0);
    assert_eq!(results[1].code, -704030013);
    let calls = fixture.calls("/app/v2/miotspec/prop/set").await;
    assert_eq!(calls[0]["params"][0]["value"], false);
    assert_eq!(calls[0]["params"][1]["value"], 37);
}

#[tokio::test]
async fn unauthorized_write_is_not_replayed_and_next_request_refreshes() {
    let fixture = Fixture::new().await;
    let client = fixture.client().await;
    fixture.login(&client).await;
    fixture.mock.reject_write.store(true, Ordering::SeqCst);
    assert!(matches!(
        client
            .set_properties(
                "d1",
                &[PropertyWrite {
                    siid: 2,
                    piid: 1,
                    value: json!(true)
                }]
            )
            .await,
        Err(Error::Unauthorized)
    ));
    assert_eq!(fixture.calls("/app/v2/miotspec/prop/set").await.len(), 1);
    assert_eq!(fixture.mock.token_calls.load(Ordering::SeqCst), 1);
    client.get_properties("d1", &[POWER]).await.unwrap();
    assert_eq!(fixture.mock.token_calls.load(Ordering::SeqCst), 2);
    assert_eq!(fixture.calls("/app/v2/miotspec/prop/set").await.len(), 1);
}

#[tokio::test]
async fn timed_out_write_is_sent_once() {
    let mut fixture = Fixture::new().await;
    fixture.config.timeout = Duration::from_millis(80);
    let client = fixture.client().await;
    fixture.login(&client).await;
    fixture.mock.property_delay_ms.store(250, Ordering::SeqCst);
    let result = client
        .set_properties(
            "d1",
            &[PropertyWrite {
                siid: 2,
                piid: 1,
                value: json!(true),
            }],
        )
        .await;
    assert!(matches!(result, Err(Error::Timeout)));
    assert_eq!(fixture.calls("/app/v2/miotspec/prop/set").await.len(), 1);
}

#[tokio::test]
async fn mismatched_property_reply_and_duplicate_input_are_rejected() {
    let fixture = Fixture::new().await;
    let client = fixture.client().await;
    fixture.login(&client).await;
    assert!(matches!(
        client.get_properties("d1", &[POWER, POWER]).await,
        Err(Error::InvalidInput(_))
    ));
    assert!(fixture.calls("/app/v2/miotspec/prop/get").await.is_empty());
    fixture.mock.wrong_property.store(true, Ordering::SeqCst);
    assert!(matches!(
        client.get_properties("d1", &[POWER]).await,
        Err(Error::Protocol(_))
    ));
}

#[tokio::test]
async fn action_uses_positional_values_and_checks_response_identity() {
    let fixture = Fixture::new().await;
    let client = fixture.client().await;
    fixture.login(&client).await;
    let result = client
        .action("d1", 3, 1, &[json!(42), json!(false)])
        .await
        .unwrap();
    assert_eq!(result.code, 0);
    assert_eq!(result.out, vec![json!("ok")]);
}

#[tokio::test]
async fn spec_requests_are_cached_and_never_include_account_credentials() {
    let fixture = Fixture::new().await;
    let client = fixture.client().await;
    let urn = "urn:miot-spec-v2:device:light:0000A001:test-light:1";
    let spec = client.specification(urn).await.unwrap();
    assert_eq!(spec["services"][0]["properties"][0]["format"], "bool");
    assert_eq!(client.specification(urn).await.unwrap(), spec);
    assert_eq!(fixture.calls("/spec").await.len(), 1);
}

#[tokio::test]
async fn session_cannot_be_reused_for_a_different_application() {
    let mut fixture = Fixture::new().await;
    let client = fixture.client().await;
    fixture.login(&client).await;
    fixture.config.client_id += 1;
    assert!(matches!(
        MiotClient::new(fixture.config.clone()).await,
        Err(Error::Configuration(_))
    ));
}

#[test]
fn configuration_rejects_plain_http_credentials_and_non_root_api() {
    let mut config = Config::new(
        123,
        "test".into(),
        "https://example.com/token",
        "http://127.0.0.1:8787/callback",
        PathBuf::from("session.json"),
    )
    .unwrap();
    config.api_url = "http://192.168.100.12/".parse().unwrap();
    assert!(config.validate().is_err());
    config.api_url = "https://example.com/something".parse().unwrap();
    assert!(config.validate().is_err());
    config.api_url = "https://user:password@example.com/".parse().unwrap();
    assert!(config.validate().is_err());
}

#[test]
fn integration_profile_preserves_the_existing_login_and_callback_configuration() {
    let config =
        Config::xiaomi_home(laoda_miot::Region::Singapore, PathBuf::from("session.json")).unwrap();
    assert_eq!(config.token_url.host_str(), Some("sg.ha.api.io.mi.com"));
    assert_eq!(config.token_url.path(), "/app/v2/ha/oauth/get_token");
    assert_eq!(config.business_id, "haapi");
    assert_eq!(config.redirect_uri.host_str(), Some("homeassistant.local"));
    assert_eq!(config.redirect_uri.port(), Some(8123));
    config.validate().unwrap();
}

#[tokio::test]
async fn simultaneous_initial_device_reads_share_one_discovery() {
    let fixture = Fixture::new().await;
    let client = Arc::new(fixture.client().await);
    fixture.login(&client).await;
    let mut tasks = vec![];
    for _ in 0..8 {
        let client = client.clone();
        tasks.push(tokio::spawn(async move { client.ensure_inventory().await }));
    }
    for task in tasks {
        assert_eq!(task.await.unwrap().unwrap().devices.len(), 3);
    }
    assert_eq!(fixture.calls("/app/v2/homeroom/gethome").await.len(), 1);
}

#[tokio::test]
async fn compatibility_login_uses_a_persistent_native_identity_and_numeric_webhook() {
    let fixture = Fixture::new().await;
    let config = Config::xiaomi_home(
        laoda_miot::Region::China,
        fixture.directory.join("native-session.json"),
    )
    .unwrap();
    let first = MiotClient::new(config.clone()).await.unwrap();
    let first_login: reqwest::Url = first.authorize().await.unwrap().url.parse().unwrap();
    let first_query: HashMap<_, _> = first_login.query_pairs().into_owned().collect();
    let device = &first_query["device_id"];
    assert_eq!(device.len(), 35);
    assert!(device.starts_with("ha."));
    assert!(device[3..].bytes().all(|byte| byte.is_ascii_hexdigit()));
    let redirect: reqwest::Url = first_query["redirect_uri"].parse().unwrap();
    assert!(
        redirect
            .path()
            .strip_prefix("/api/webhook/")
            .unwrap()
            .parse::<u64>()
            .is_ok()
    );
    let restored = MiotClient::new(config).await.unwrap();
    assert_eq!(restored.device_id(), first.device_id());
    let second_login: reqwest::Url = restored.authorize().await.unwrap().url.parse().unwrap();
    let second_query: HashMap<_, _> = second_login.query_pairs().into_owned().collect();
    assert_eq!(second_query["redirect_uri"], first_query["redirect_uri"]);
    use sha1::{Digest, Sha1};
    let expected: String = Sha1::digest(format!("d={device}").as_bytes())
        .iter()
        .map(|byte| format!("{byte:02x}"))
        .collect();
    assert_eq!(first_query["state"], expected);
    assert_eq!(second_query["state"], expected);
    assert_eq!(first_query["skip_confirm"], "False");
}
