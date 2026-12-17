use axum::{
    Json,
    extract::{Path, State},
    http::StatusCode,
};
use serde::{Deserialize, Serialize};

use crate::{ApiError, ApiFailure, AppState, xiaomi};
use serde_json::{Value, json};

#[derive(Serialize)]
pub struct Device {
    pub id: String,
    pub name: String,
    pub room: String,
    pub state: String,
}

#[derive(Serialize)]
pub struct Devices {
    pub devices: Vec<Device>,
}

#[derive(Deserialize)]
pub struct DeviceCommand {
    pub action: String,
    pub siid: Option<u32>,
    pub piid: Option<u32>,
    pub aiid: Option<u32>,
    pub value: Option<Value>,
    #[serde(default, rename = "in")]
    pub input: Vec<Value>,
}

pub async fn devices(State(state): State<AppState>) -> Result<Json<Devices>, ApiFailure> {
    let Some(client) = &state.miot else {
        return Ok(Json(Devices { devices: vec![] }));
    };
    let devices = xiaomi::inventory(client)
        .await?
        .devices
        .into_iter()
        .map(|device| Device {
            id: device.did,
            name: device.name,
            room: device.room_name.unwrap_or_default(),
            state: if device.online { "online" } else { "offline" }.into(),
        })
        .collect();
    Ok(Json(Devices { devices }))
}

pub async fn command(
    State(state): State<AppState>,
    Path(id): Path<String>,
    Json(command): Json<DeviceCommand>,
) -> Result<Json<Value>, ApiFailure> {
    if command.action.trim().is_empty() {
        return Err((
            StatusCode::BAD_REQUEST,
            Json(ApiError {
                code: "invalid_action",
                message: "设备操作不能为空".into(),
            }),
        ));
    }
    let Some(client) = &state.miot else {
        return Err((
            StatusCode::NOT_IMPLEMENTED,
            Json(ApiError {
                code: "device_adapter_not_configured",
                message: "尚未接入家庭设备适配器，未执行任何设备操作".into(),
            }),
        ));
    };
    xiaomi::require_device(client, &id).await?;
    let siid = command.siid.filter(|id| *id > 0).ok_or_else(|| {
        xiaomi::failure(
            StatusCode::BAD_REQUEST,
            "invalid_service",
            "请提供设备能力描述中的 siid",
        )
    })?;
    match command.action.as_str() {
        "set_property" => {
            let piid = command.piid.ok_or_else(|| {
                xiaomi::failure(StatusCode::BAD_REQUEST, "invalid_property", "请提供 piid")
            })?;
            let value = command.value.ok_or_else(|| {
                xiaomi::failure(StatusCode::BAD_REQUEST, "invalid_value", "请提供属性值")
            })?;
            let results = client
                .set_properties(&id, &[laoda_miot::PropertyWrite { siid, piid, value }])
                .await
                .map_err(xiaomi::map_error)?;
            Ok(Json(
                json!({"success": results.iter().all(|result| result.code == 0), "results": results}),
            ))
        }
        "invoke_action" => {
            let aiid = command.aiid.ok_or_else(|| {
                xiaomi::failure(StatusCode::BAD_REQUEST, "invalid_action", "请提供 aiid")
            })?;
            let result = client
                .action(&id, siid, aiid, &command.input)
                .await
                .map_err(xiaomi::map_error)?;
            Ok(Json(json!({"success": result.code == 0, "result": result})))
        }
        _ => Err(xiaomi::failure(
            StatusCode::BAD_REQUEST,
            "unsupported_action",
            "支持 set_property 或 invoke_action；请先查询设备能力描述",
        )),
    }
}
