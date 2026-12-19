use std::{env, sync::Arc};

use axum::{
    Json,
    extract::{Path, Query, State},
    http::StatusCode,
};
use laoda_miot::{Config, Inventory, MiotClient, PropertyId, PropertyWrite, Region};
use serde::Deserialize;
use serde_json::{Value, json};

use crate::{ApiError, ApiFailure, AppState};

pub async fn from_env() -> Result<Option<Arc<MiotClient>>, Box<dyn std::error::Error>> {
    let profile = env::var("MIOT_PROFILE").unwrap_or_else(|_| "disabled".into());
    if profile == "disabled" {
        return Ok(None);
    }
    let required = |name: &str| {
        env::var(name).map_err(|_| {
            std::io::Error::new(
                std::io::ErrorKind::InvalidInput,
                format!("启用米家接入需要设置 {name}"),
            )
        })
    };
    let region = Region::parse(&env::var("MIOT_REGION").unwrap_or_else(|_| "cn".into()))?;
    let session_path = laoda_paths::file("data/home/xiaomi/session.json")?;
    laoda_paths::ensure_private_dir(&laoda_paths::data_dir()?)?;
    laoda_paths::ensure_private_dir(session_path.parent().unwrap())?;
    let mut config = match profile.as_str() {
        "xiaomi_home" => Config::xiaomi_home(region, session_path)?,
        "custom" => Config::new(
            required("MIOT_CLIENT_ID")?.parse()?,
            required("MIOT_BUSINESS_ID")?,
            &required("MIOT_TOKEN_URL")?,
            &required("MIOT_REDIRECT_URI")?,
            session_path,
        )?,
        _ => return Err("MIOT_PROFILE 应为 disabled、xiaomi_home 或 custom".into()),
    };
    config.api_url = env::var("MIOT_API_URL")
        .unwrap_or_else(|_| region.api_url().into())
        .parse()?;
    if let Ok(device_id) = env::var("MIOT_DEVICE_ID") {
        config.device_id = device_id;
    }
    if let Ok(url) = env::var("MIOT_REDIRECT_URI") {
        config.redirect_uri = url.parse()?;
    }
    if let Ok(url) = env::var("MIOT_TOKEN_URL") {
        config.token_url = url.parse()?;
    }
    if let Ok(url) = env::var("MIOT_AUTHORIZE_URL") {
        config.authorize_url = url.parse()?;
    }
    if let Ok(url) = env::var("MIOT_SPEC_URL") {
        config.spec_url = url.parse()?;
    }
    config.home_ids = env::var("MIOT_HOME_IDS")
        .unwrap_or_default()
        .split(',')
        .map(str::trim)
        .filter(|id| !id.is_empty())
        .map(str::to_owned)
        .collect();
    Ok(Some(Arc::new(MiotClient::new(config).await?)))
}

pub fn client(state: &AppState) -> Result<&MiotClient, ApiFailure> {
    state.miot.as_deref().ok_or_else(|| {
        failure(
            StatusCode::SERVICE_UNAVAILABLE,
            "xiaomi_not_configured",
            "尚未配置米家应用凭据",
        )
    })
}

pub fn failure(status: StatusCode, code: &'static str, message: &'static str) -> ApiFailure {
    (
        status,
        Json(ApiError {
            code,
            message: message.to_owned(),
        }),
    )
}

pub fn map_error(error: laoda_miot::Error) -> ApiFailure {
    use laoda_miot::Error;
    tracing::warn!(error = %error, "米家请求未完成");
    if let Error::OAuthRejected { code, reason } = &error {
        let detail = reason
            .map(|reason| format!("{code} / {reason}"))
            .unwrap_or_else(|| code.to_string());
        return (
            StatusCode::BAD_GATEWAY,
            Json(ApiError {
                code: "xiaomi_oauth_rejected",
                message: format!("米家登录授权失败（{detail}），请重新发起登录。"),
            }),
        );
    }
    let (status, code, message) = match error {
        Error::NotAuthenticated => (
            StatusCode::UNAUTHORIZED,
            "xiaomi_login_required",
            "请先登录米家",
        ),
        Error::Unauthorized => (
            StatusCode::UNAUTHORIZED,
            "xiaomi_authorization_expired",
            "米家授权失效，请重新登录或在令牌刷新后重试",
        ),
        Error::InvalidState => (
            StatusCode::BAD_REQUEST,
            "xiaomi_invalid_state",
            "登录状态不匹配、已使用或已过期，请重新发起登录",
        ),
        Error::InvalidInput(_) => (
            StatusCode::BAD_REQUEST,
            "xiaomi_invalid_input",
            "设备参数无效，请检查属性和动作 ID、数量及重复项",
        ),
        Error::Timeout => (
            StatusCode::GATEWAY_TIMEOUT,
            "xiaomi_timeout",
            "米家请求超时；写入结果可能未知，请读取设备状态后再决定是否重试",
        ),
        Error::Storage(_) => (
            StatusCode::INTERNAL_SERVER_ERROR,
            "xiaomi_storage_error",
            "无法读写米家会话文件",
        ),
        Error::Cloud(_) => (
            StatusCode::BAD_GATEWAY,
            "xiaomi_cloud_error",
            "米家云端拒绝了请求",
        ),
        _ => (
            StatusCode::BAD_GATEWAY,
            "xiaomi_upstream_error",
            "米家网络或响应异常，未自动重试设备操作",
        ),
    };
    // Errors intentionally contain no upstream body, OAuth code, or token.
    tracing::warn!(code, "米家请求未完成");
    failure(status, code, message)
}

pub async fn inventory(client: &MiotClient) -> Result<Inventory, ApiFailure> {
    client.ensure_inventory().await.map_err(map_error)
}

pub async fn require_device(
    client: &MiotClient,
    id: &str,
) -> Result<laoda_miot::Device, ApiFailure> {
    inventory(client)
        .await?
        .devices
        .into_iter()
        .find(|device| device.did == id)
        .ok_or_else(|| {
            failure(
                StatusCode::NOT_FOUND,
                "device_not_found",
                "设备不在当前已同步的家庭中",
            )
        })
}

pub async fn status(State(state): State<AppState>) -> Json<Value> {
    match &state.miot {
        Some(client) => {
            let session = client.status().await;
            let inventory = client.inventory().await;
            Json(json!({
                "configured": true,
                "authenticated": session.authenticated,
                "expires_at": session.expires_at,
                "synced_at": inventory.synced_at,
                "device_count": inventory.devices.len(),
                "transport": "cloud_http",
                "push_supported": false,
                "local_gateway_supported": false,
            }))
        }
        None => Json(json!({"configured": false, "authenticated": false,
            "push_supported": false, "local_gateway_supported": false})),
    }
}

pub async fn authorize(
    State(state): State<AppState>,
) -> Result<Json<laoda_miot::Authorization>, ApiFailure> {
    client(&state)?
        .authorize()
        .await
        .map(Json)
        .map_err(map_error)
}

#[derive(Deserialize)]
pub struct Callback {
    pub state: String,
    pub code: String,
}

async fn complete(state: AppState, callback: Callback) -> Result<Json<Value>, ApiFailure> {
    client(&state)?
        .complete_authorization(&callback.state, &callback.code)
        .await
        .map_err(map_error)?;
    // Login success and device discovery are separate: a discovery failure must
    // not encourage replaying an already-consumed authorization code.
    Ok(Json(
        json!({"authenticated": true, "message": "米家登录完成，可以返回牢大快跑并同步设备"}),
    ))
}

pub async fn callback_get(
    State(state): State<AppState>,
    Query(callback): Query<Callback>,
) -> Result<Json<Value>, ApiFailure> {
    complete(state, callback).await
}

pub async fn callback_post(
    State(state): State<AppState>,
    Json(callback): Json<Callback>,
) -> Result<Json<Value>, ApiFailure> {
    complete(state, callback).await
}

pub async fn logout(State(state): State<AppState>) -> Result<Json<Value>, ApiFailure> {
    client(&state)?.logout().await.map_err(map_error)?;
    Ok(Json(json!({"authenticated": false})))
}

pub async fn sync(State(state): State<AppState>) -> Result<Json<Inventory>, ApiFailure> {
    client(&state)?
        .sync_devices()
        .await
        .map(Json)
        .map_err(map_error)
}

pub async fn homes(State(state): State<AppState>) -> Result<Json<Value>, ApiFailure> {
    Ok(Json(
        json!({"homes": inventory(client(&state)?).await?.homes}),
    ))
}

pub async fn get_inventory(State(state): State<AppState>) -> Result<Json<Inventory>, ApiFailure> {
    inventory(client(&state)?).await.map(Json)
}

pub async fn specification(
    State(state): State<AppState>,
    Path(id): Path<String>,
) -> Result<Json<Value>, ApiFailure> {
    let client = client(&state)?;
    let device = require_device(client, &id).await?;
    let urn = device.spec_type.ok_or_else(|| {
        failure(
            StatusCode::UNPROCESSABLE_ENTITY,
            "device_spec_missing",
            "设备未提供 MIoT 能力描述，无法自动解析能力",
        )
    })?;
    client
        .specification(&urn)
        .await
        .map(Json)
        .map_err(map_error)
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ReadProperties {
    pub properties: Vec<PropertyId>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub struct WriteProperties {
    pub properties: Vec<PropertyWrite>,
}

pub async fn read_properties(
    State(state): State<AppState>,
    Path(id): Path<String>,
    Json(request): Json<ReadProperties>,
) -> Result<Json<Value>, ApiFailure> {
    let client = client(&state)?;
    require_device(client, &id).await?;
    let results = client
        .get_properties(&id, &request.properties)
        .await
        .map_err(map_error)?;
    Ok(Json(
        json!({"success": results.iter().all(|result| result.code == 0), "results": results}),
    ))
}

pub async fn write_properties(
    State(state): State<AppState>,
    Path(id): Path<String>,
    Json(request): Json<WriteProperties>,
) -> Result<Json<Value>, ApiFailure> {
    let client = client(&state)?;
    require_device(client, &id).await?;
    let results = client
        .set_properties(&id, &request.properties)
        .await
        .map_err(map_error)?;
    Ok(Json(
        json!({"success": results.iter().all(|result| result.code == 0), "results": results}),
    ))
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Action {
    pub siid: u32,
    pub aiid: u32,
    #[serde(default, rename = "in")]
    pub input: Vec<Value>,
}

pub async fn action(
    State(state): State<AppState>,
    Path(id): Path<String>,
    Json(request): Json<Action>,
) -> Result<Json<Value>, ApiFailure> {
    let client = client(&state)?;
    require_device(client, &id).await?;
    let result = client
        .action(&id, request.siid, request.aiid, &request.input)
        .await
        .map_err(map_error)?;
    Ok(Json(json!({"success": result.code == 0, "result": result})))
}
