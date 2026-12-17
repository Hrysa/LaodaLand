use axum::{Json, http::StatusCode};
use serde::{Deserialize, Serialize};
use std::time::{SystemTime, UNIX_EPOCH};

use crate::{ApiError, ApiFailure};

#[derive(Deserialize)]
pub struct AgentRequest {
    pub instruction: String,
    #[serde(default)]
    pub source: InstructionSource,
}

#[derive(Default, Deserialize, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum InstructionSource {
    #[default]
    Text,
    Voice,
}

#[derive(Serialize)]
pub struct InstructionReceipt {
    pub id: String,
    pub instruction: String,
    pub source: InstructionSource,
    pub status: &'static str,
    pub execution_status: &'static str,
    pub received_at: u64,
    pub message: &'static str,
}

pub async fn submit(
    Json(request): Json<AgentRequest>,
) -> Result<(StatusCode, Json<InstructionReceipt>), ApiFailure> {
    let instruction = request.instruction.trim();
    if instruction.is_empty() || instruction.chars().count() > 2048 {
        return Err((
            StatusCode::BAD_REQUEST,
            Json(ApiError {
                code: "invalid_instruction",
                message: "指令需包含 1–2048 个字符".into(),
            }),
        ));
    }
    let mut bytes = [0u8; 16];
    getrandom::fill(&mut bytes).map_err(|_| {
        (
            StatusCode::SERVICE_UNAVAILABLE,
            Json(ApiError {
                code: "receipt_unavailable",
                message: "暂时无法生成指令回执，请稍后重试".into(),
            }),
        )
    })?;
    let received_at = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_err(|_| {
            (
                StatusCode::INTERNAL_SERVER_ERROR,
                Json(ApiError {
                    code: "clock_error",
                    message: "中枢时间异常，无法接收指令".into(),
                }),
            )
        })?
        .as_secs();
    // A receipt acknowledges delivery only. No task is queued, persisted, or executed.
    Ok((
        StatusCode::ACCEPTED,
        Json(InstructionReceipt {
            id: bytes.iter().map(|byte| format!("{byte:02x}")).collect(),
            instruction: instruction.to_owned(),
            source: request.source,
            status: "received",
            execution_status: "not_configured",
            received_at,
            message: "中枢已收到指令；执行器尚未接入，本次未执行。",
        }),
    ))
}
