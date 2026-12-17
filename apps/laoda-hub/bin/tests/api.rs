use axum::{
    body::{Body, to_bytes},
    http::{Request, StatusCode},
};
use serde_json::{Value, json};
use tower::ServiceExt;

async fn request(method: &str, path: &str, body: Value) -> (StatusCode, Value) {
    let response = laoda_hub::app()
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
    let is_json = response
        .headers()
        .get("content-type")
        .is_some_and(|value| value.to_str().unwrap_or("").starts_with("application/json"));
    let bytes = to_bytes(response.into_body(), 64 * 1024).await.unwrap();
    let body = if is_json {
        serde_json::from_slice(&bytes).unwrap()
    } else {
        Value::String(String::from_utf8_lossy(&bytes).into_owned())
    };
    (status, body)
}

#[tokio::test]
async fn health_reports_actual_capabilities() {
    let (status, body) = request("GET", "/health", Value::Null).await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(body["service"], "牢大中枢");
    assert_eq!(
        body["capabilities"],
        json!({"device_control": false, "agent_execution": false, "agent_input": true})
    );
}

#[tokio::test]
async fn home_has_no_fabricated_devices() {
    let (status, body) = request("GET", "/v1/devices", Value::Null).await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(body, json!({"devices": []}));
}

#[tokio::test]
async fn agent_does_not_claim_execution() {
    let (status, body) = request(
        "POST",
        "/v1/agent/tasks",
        json!({"instruction": "打开客厅灯"}),
    )
    .await;
    assert_eq!(status, StatusCode::ACCEPTED);
    assert_eq!(body["status"], "received");
    assert_eq!(body["execution_status"], "not_configured");
    assert_eq!(body["source"], "text");
    assert_eq!(body["instruction"], "打开客厅灯");
    assert_eq!(
        body["message"],
        "中枢已收到指令；执行器尚未接入，本次未执行。"
    );
    assert_eq!(body["id"].as_str().unwrap().len(), 32);
    let (status, _) = request("POST", "/v1/agent/tasks", json!({"instruction": "  "})).await;
    assert_eq!(status, StatusCode::BAD_REQUEST);
}

#[tokio::test]
async fn voice_receipt_preserves_unicode_and_rejects_invalid_input() {
    let (status, body) = request(
        "POST",
        "/v1/agent/tasks",
        json!({"instruction": "  把客厅温度调到二十六度。  ", "source": "voice"}),
    )
    .await;
    assert_eq!(status, StatusCode::ACCEPTED);
    assert_eq!(body["instruction"], "把客厅温度调到二十六度。");
    assert_eq!(body["source"], "voice");
    assert_eq!(body["execution_status"], "not_configured");
    assert!(body["received_at"].as_u64().unwrap() > 0);
    let (status, _) = request(
        "POST",
        "/v1/agent/tasks",
        json!({"instruction": "开灯", "source": "invalid"}),
    )
    .await;
    assert_eq!(status, StatusCode::UNPROCESSABLE_ENTITY);
    let (status, _) = request(
        "POST",
        "/v1/agent/tasks",
        json!({"instruction": "灯".repeat(2049)}),
    )
    .await;
    assert_eq!(status, StatusCode::BAD_REQUEST);
}

#[tokio::test]
async fn device_commands_wait_for_adapter() {
    let (status, body) = request(
        "POST",
        "/v1/devices/living-room/commands",
        json!({"action": "turn_on"}),
    )
    .await;
    assert_eq!(status, StatusCode::NOT_IMPLEMENTED);
    assert_eq!(body["code"], "device_adapter_not_configured");
    let (status, _) = request(
        "POST",
        "/v1/devices/living-room/commands",
        json!({"action": " "}),
    )
    .await;
    assert_eq!(status, StatusCode::BAD_REQUEST);
}
