use super::{Database, fail, now};
use crate::ApiFailure;
use axum::{
    Json,
    extract::{Request, State},
    http::StatusCode,
    middleware::Next,
    response::Response,
};
use axum_server::tls_rustls::RustlsConfig;
use base64::{Engine, engine::general_purpose::STANDARD};
use serde::Deserialize;
use serde_json::{Value, json};
use sha2::{Digest, Sha256};
use std::{path::Path, sync::Arc};
use tokio::sync::Mutex;

#[derive(Clone)]
pub struct Pairing {
    db: Database,
    code: Arc<Mutex<Option<String>>>,
    expires: u64,
}

#[derive(Clone)]
pub struct Owner(pub String);

fn digest(value: &str) -> String {
    format!("{:x}", Sha256::digest(value.as_bytes()))
}

fn random() -> Result<String, ApiFailure> {
    let mut bytes = [0; 32];
    getrandom::fill(&mut bytes)
        .map_err(|_| fail(StatusCode::SERVICE_UNAVAILABLE, "无法生成配对凭据"))?;
    Ok(STANDARD.encode(bytes))
}

impl Pairing {
    pub async fn create(
        db: Database,
        dir: &Path,
        addr: &str,
    ) -> Result<(Self, RustlsConfig), Box<dyn std::error::Error>> {
        let (cert, key) = db.identity()?;
        let fingerprint = STANDARD.encode(Sha256::digest(&cert));
        let tls = RustlsConfig::from_der(vec![cert], key).await?;
        let code = random().map_err(|_| "无法生成配对码")?;
        let payload = json!({"v":1,"hub":addr,"fingerprint":fingerprint,"code":code});
        let qr = qrcode::QrCode::new(payload.to_string())?;
        let svg = qr
            .render::<qrcode::render::svg::Color>()
            .min_dimensions(480, 480)
            .build();
        let path = dir.join("pair.svg");
        std::fs::write(&path, svg)?;
        tracing::info!(path=%path.display(),"在牢大快跑设置中扫描此二维码，5 分钟内可配对一台手机");
        Ok((
            Self {
                db,
                code: Arc::new(Mutex::new(Some(digest(&code)))),
                expires: now() + 300,
            },
            tls,
        ))
    }
}

#[derive(Deserialize)]
pub struct Enrollment {
    code: String,
}

pub async fn pair(
    State(state): State<Pairing>,
    Json(input): Json<Enrollment>,
) -> Result<Json<Value>, ApiFailure> {
    let mut code = state.code.lock().await;
    if now() >= state.expires || code.as_ref() != Some(&digest(&input.code)) {
        return Err(fail(StatusCode::UNAUTHORIZED, "配对码已失效，请重新生成"));
    }
    let token = random()?;
    state
        .db
        .enroll(digest(&token))
        .await
        .map_err(super::storage_error)?;
    *code = None;
    Ok(Json(json!({"token":token})))
}

pub async fn authenticate(
    State(state): State<Pairing>,
    mut req: Request,
    next: Next,
) -> Result<Response, ApiFailure> {
    let token = req
        .headers()
        .get("authorization")
        .and_then(|v| v.to_str().ok())
        .and_then(|v| v.strip_prefix("Bearer "))
        .filter(|v| v.len() == 44)
        .ok_or_else(|| fail(StatusCode::UNAUTHORIZED, "请先扫码配对中枢"))?;
    let owner = digest(token);
    if !state
        .db
        .paired(owner.clone())
        .await
        .map_err(super::storage_error)?
    {
        return Err(fail(StatusCode::UNAUTHORIZED, "中枢配对已失效"));
    }
    req.extensions_mut().insert(Owner(owner));
    Ok(next.run(req).await)
}
