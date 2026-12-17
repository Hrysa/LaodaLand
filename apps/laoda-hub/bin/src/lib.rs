pub mod admin;
pub mod agent;
pub mod discovery;
pub mod home;
pub mod migration;
pub mod runs;
pub mod xiaomi;

use std::sync::Arc;

use axum::{
    Json, Router,
    extract::{DefaultBodyLimit, State},
    http::StatusCode,
    routing::{get, post},
};
use serde::Serialize;
use tower_http::trace::TraceLayer;

#[derive(Serialize)]
pub struct Capabilities {
    pub device_control: bool,
    pub agent_execution: bool,
    pub agent_input: bool,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub agent_mode: Option<String>,
}

#[derive(Serialize)]
struct Health {
    status: &'static str,
    service: &'static str,
    version: &'static str,
    capabilities: Capabilities,
}

#[derive(Serialize)]
pub struct ApiError {
    pub code: &'static str,
    pub message: String,
}

pub type ApiFailure = (StatusCode, Json<ApiError>);

#[derive(Clone, Default)]
pub struct AppState {
    pub miot: Option<Arc<laoda_miot::MiotClient>>,
}

pub fn app() -> Router {
    app_with_state(AppState::default())
}

pub fn app_with_state(state: AppState) -> Router {
    router(state, None)
}

pub fn router(state: AppState, mode: Option<String>) -> Router {
    Router::new()
        .route("/health", get(move |state| health(state, mode)))
        .route("/v1/devices", get(home::devices))
        .route("/v1/devices/{id}/commands", post(home::command))
        .route("/v1/devices/{id}/specification", get(xiaomi::specification))
        .route(
            "/v1/devices/{id}/properties/read",
            post(xiaomi::read_properties),
        )
        .route(
            "/v1/devices/{id}/properties/write",
            post(xiaomi::write_properties),
        )
        .route("/v1/devices/{id}/actions", post(xiaomi::action))
        .route("/v1/integrations/xiaomi", get(xiaomi::status))
        .route("/v1/integrations/xiaomi/authorize", post(xiaomi::authorize))
        .route(
            "/v1/integrations/xiaomi/callback",
            get(xiaomi::callback_get).post(xiaomi::callback_post),
        )
        .route("/v1/integrations/xiaomi/logout", post(xiaomi::logout))
        .route("/api/webhook/laoda-zhongshu", get(xiaomi::callback_get))
        .route("/api/webhook/{webhook_id}", get(xiaomi::callback_get))
        .route("/v1/integrations/xiaomi/sync", post(xiaomi::sync))
        .route(
            "/v1/integrations/xiaomi/inventory",
            get(xiaomi::get_inventory),
        )
        .route("/v1/homes", get(xiaomi::homes))
        .route("/v1/agent/tasks", post(agent::submit))
        .fallback(|| async {
            (
                StatusCode::NOT_FOUND,
                Json(ApiError {
                    code: "not_found",
                    message: "接口不存在".into(),
                }),
            )
        })
        .layer(DefaultBodyLimit::max(16 * 1024))
        .layer(TraceLayer::new_for_http().make_span_with(
            |request: &axum::http::Request<axum::body::Body>| {
                // Never log the callback query, which contains an OAuth code.
                tracing::info_span!("http", method = %request.method(), path = request.uri().path())
            },
        ))
        .with_state(state)
}

async fn health(State(state): State<AppState>, mode: Option<String>) -> Json<Health> {
    let device_control = match state.miot {
        Some(client) => client.status().await.authenticated,
        None => false,
    };
    Json(Health {
        status: "ok",
        service: "牢大中枢",
        version: env!("CARGO_PKG_VERSION"),
        capabilities: Capabilities {
            device_control,
            agent_execution: mode.is_some(),
            agent_mode: mode,
            agent_input: true,
        },
    })
}
