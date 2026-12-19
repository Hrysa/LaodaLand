//! Host model forwarding only. Tools always execute on the requesting client.
mod credentials;
mod stream;

use anyhow::{Result, ensure};
use axum::{
    Json, Router,
    body::to_bytes,
    extract::{Request, State},
    http::{HeaderMap, Method, StatusCode, header},
    response::{IntoResponse, Response},
    routing::{get, post},
};
use credentials::Host;
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use std::{path::PathBuf, sync::Arc};
use subtle::ConstantTimeEq;

pub const MAX_BODY: usize = 64 * 1024 * 1024;

#[derive(Clone, Serialize, Deserialize)]
#[serde(default)]
pub struct Options {
    pub codex_home: PathBuf,
    pub profile: Option<String>,
    pub codex_bin: String,
    pub timeout_seconds: u64,
}
impl Default for Options {
    fn default() -> Self {
        Self {
            codex_home: PathBuf::new(),
            profile: None,
            codex_bin: "codex".into(),
            timeout_seconds: 300,
        }
    }
}

pub struct Proxy {
    host: Arc<Host>,
    key: String,
}
impl Proxy {
    pub async fn new(options: Options, key: String) -> Result<Arc<Self>> {
        ensure!(
            key.len() >= 16 && key.bytes().all(|b| b.is_ascii_graphic()),
            "请设置至少 16 位的独立代理密钥"
        );
        Ok(Arc::new(Self {
            host: Host::load(options).await?,
            key,
        }))
    }

    pub fn router(self: Arc<Self>) -> Router {
        Router::new()
            .route(
                "/healthz",
                get(|| async { Json(json!({"status":"ok","service":"laoda-hub-proxy"})) }),
            )
            .route("/v1/models", get(dispatch))
            .route("/v1/codex-models", get(dispatch))
            .route("/v1/responses", post(dispatch))
            .route("/v1/responses/compact", post(dispatch))
            .with_state(self)
    }

    pub async fn catalog(&self) -> Result<Value> {
        self.host.catalog(None).await
    }
    pub fn default_model(&self) -> Option<&str> {
        self.host.config["model"].as_str()
    }

    async fn handle(&self, req: Request) -> Response {
        let expected = format!("Bearer {}", self.key);
        if !bool::from(
            req.headers()
                .get(header::AUTHORIZATION)
                .map(|h| h.as_bytes())
                .unwrap_or_default()
                .ct_eq(expected.as_bytes()),
        ) {
            return error(StatusCode::UNAUTHORIZED, "代理密钥无效");
        }
        if req.headers().contains_key(header::UPGRADE) {
            return error(
                StatusCode::BAD_REQUEST,
                "请使用 HTTP 流式接口，关闭客户端 WebSocket",
            );
        }
        let (parts, body) = req.into_parts();
        let body = match to_bytes(body, MAX_BODY).await {
            Ok(body) => body,
            Err(_) => {
                return error(
                    StatusCode::PAYLOAD_TOO_LARGE,
                    "请求体超过 64 MiB 或未完整接收",
                );
            }
        };
        if parts.method == Method::GET && !body.is_empty()
            || parts.method == Method::POST && body.is_empty()
        {
            return error(StatusCode::BAD_REQUEST, "请求体与请求方法不符");
        }
        let path = parts.uri.path().trim_start_matches("/v1/");
        if path == "codex-models" {
            return match self.host.catalog(parts.uri.query()).await {
                Ok(catalog) => Json(catalog).into_response(),
                Err(_) => error(
                    StatusCode::SERVICE_UNAVAILABLE,
                    "模型目录不可用，请检查 Codex 登录、模型缓存或上游配置",
                ),
            };
        }
        let wants_stream = path == "responses"
            && (parts
                .headers
                .get(header::ACCEPT)
                .is_some_and(|v| v.as_bytes().windows(17).any(|w| w == b"text/event-stream"))
                || serde_json::from_slice::<Value>(&body).is_ok_and(|v| v["stream"] == true)
                || parts.headers.contains_key(header::CONTENT_ENCODING));
        let response = match self
            .host
            .request(parts.method, path, parts.uri.query(), &parts.headers, &body)
            .await
        {
            Ok(response) => response,
            Err(e) => {
                if let Some(err) = e.downcast_ref::<reqwest::Error>() {
                    log_transport(err);
                }
                return error(
                    StatusCode::BAD_GATEWAY,
                    "上游连接或认证失败，请检查本机 Codex 登录、提供商配置与网络",
                );
            }
        };
        stream::response(response, path == "responses", wants_stream).await
    }
}

fn log_transport(err: &reqwest::Error) {
    if err.is_timeout() {
        tracing::error!("上游请求超时");
    } else if err.is_connect() {
        tracing::error!("上游连接失败");
    } else if err.is_decode() {
        tracing::error!("上游响应体解码失败");
    } else {
        tracing::error!("上游传输中断");
    }
}

async fn dispatch(State(proxy): State<Arc<Proxy>>, req: Request) -> Response {
    let mut response = proxy.handle(req).await;
    response.headers_mut().insert(
        header::CACHE_CONTROL,
        header::HeaderValue::from_static("no-store"),
    );
    response
}

pub(crate) fn error(status: StatusCode, message: &'static str) -> Response {
    if status.is_server_error() {
        tracing::error!(status = status.as_u16(), "{message}");
    } else {
        tracing::warn!(status = status.as_u16(), "{message}");
    }
    (
        status,
        Json(json!({"error":{"type":"proxy_error","message":message}})),
    )
        .into_response()
}

pub(crate) fn safe_headers(source: &HeaderMap) -> HeaderMap {
    let connections: Vec<&str> = source
        .get(header::CONNECTION)
        .and_then(|h| h.to_str().ok())
        .unwrap_or_default()
        .split(',')
        .map(str::trim)
        .collect();
    source
        .iter()
        .filter(|(name, _)| {
            !matches!(
                name.as_str(),
                "connection"
                    | "keep-alive"
                    | "proxy-authenticate"
                    | "proxy-authorization"
                    | "te"
                    | "trailer"
                    | "transfer-encoding"
                    | "upgrade"
                    | "host"
                    | "content-length"
                    | "authorization"
                    | "chatgpt-account-id"
                    | "cookie"
                    | "set-cookie"
                    | "x-api-key"
                    | "api-key"
                    | "x-gateway-key"
                    | "openai-organization"
                    | "openai-project"
            ) && !connections
                .iter()
                .any(|v| v.eq_ignore_ascii_case(name.as_str()))
        })
        .map(|(k, v)| (k.clone(), v.clone()))
        .collect()
}

pub(crate) async fn read_bounded(mut response: reqwest::Response) -> Result<Vec<u8>> {
    let mut bytes = Vec::new();
    while let Some(chunk) = response.chunk().await.map_err(reqwest::Error::without_url)? {
        ensure!(bytes.len() + chunk.len() <= MAX_BODY, "响应超过 64 MiB");
        bytes.extend_from_slice(&chunk);
    }
    Ok(bytes)
}

/// Public model metadata; account identity fields never leave the host.
pub fn models(catalog: &Value) -> Vec<Value> {
    let mut ids = std::collections::HashSet::new();
    catalog["models"].as_array().into_iter().flatten().filter_map(|m| {
        let id = m["slug"].as_str()?;
        if id.is_empty() || !id.bytes().all(|b| b.is_ascii_alphanumeric() || b"._:/-".contains(&b)) || !ids.insert(id) || m["supported_in_api"] == false || m["visibility"].as_str().is_some_and(|v| v != "list") { return None; }
        let levels: serde_json::Map<String, Value> = m["supported_reasoning_levels"].as_array().into_iter().flatten().filter_map(|level| { let s = level.as_str().or_else(|| level["effort"].as_str())?; Some((s.to_owned(), Value::String(s.to_owned()))) }).collect();
        Some(json!({"id":id,"reasoning":!levels.is_empty() || m["default_reasoning_level"].as_str().is_some_and(|s| s != "none"), "thinkingLevelMap":levels,"contextWindow":m["context_window"],"maxTokens":m["max_output_tokens"],"input":if m["input_modalities"].as_array().is_some_and(|a|a.iter().any(|v|v=="image")){json!(["text","image"])}else{json!(["text"])}}))
    }).collect()
}
