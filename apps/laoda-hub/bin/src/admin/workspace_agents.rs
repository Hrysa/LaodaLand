use super::{Admin, secure_response};
use anyhow::{Context, Result, ensure};
use axum::{
    Json,
    body::Body,
    extract::{Path, Request, State},
    http::{HeaderMap, StatusCode, header},
    response::{IntoResponse, Response},
};
use laoda_hub_harness::{
    agent::{PAIR_TTL, PairCredential, PairRequest, PairTicket, Poll, random_hex, valid_hostname},
    server::{Agents, Device},
};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use sha2::{Digest, Sha256};
use std::{
    collections::{BTreeMap, HashSet},
    path::{Path as FsPath, PathBuf},
    sync::{Arc, Mutex},
    time::Instant,
};
use subtle::ConstantTimeEq;
use tower::ServiceExt;

#[derive(Clone, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
struct Entry {
    name: String,
    token: String,
}

#[derive(Default)]
pub(super) struct Registry {
    pub agents: Arc<Agents>,
    path: Option<PathBuf>,
    state: Mutex<RegistryState>,
}

#[derive(Default)]
struct RegistryState {
    entries: BTreeMap<String, Entry>,
    credentials: BTreeMap<String, [u8; 32]>,
    pending: BTreeMap<String, Pending>,
}

struct Pending {
    hostname: String,
    secret_digest: [u8; 32],
    created: Instant,
    approved: bool,
    issued: Option<PairCredential>,
}

impl Registry {
    pub fn load(directory: &FsPath) -> Result<Self> {
        let path = directory.join("agents.json");
        let file = match std::fs::File::open(&path) {
            Ok(file) => file,
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => {
                return Ok(Self {
                    path: Some(path),
                    ..Self::default()
                });
            }
            Err(error) => return Err(error).context("无法读取 agents.json"),
        };
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            ensure!(
                file.metadata()?.permissions().mode() & 0o077 == 0,
                "agents.json 必须仅当前用户可访问（0600）"
            );
        }
        let map: BTreeMap<String, Entry> =
            serde_json::from_reader(file).map_err(|_| anyhow::anyhow!("agents.json 格式错误"))?;
        ensure!(map.len() <= 64, "最多配置 64 个 Agent");
        let mut credentials = BTreeMap::new();
        let mut tokens = HashSet::new();
        for (id, entry) in &map {
            ensure!(
                valid_token(&entry.token),
                "Agent 密钥应为 64 个十六进制字符"
            );
            let digest = digest(&entry.token);
            ensure!(tokens.insert(digest), "禁止多个 Agent 共用密钥");
            credentials.insert(id.clone(), digest);
        }
        Ok(Self {
            path: Some(path),
            agents: Arc::new(devices(&map)?),
            state: Mutex::new(RegistryState {
                entries: map,
                credentials,
                ..RegistryState::default()
            }),
        })
    }

    fn request(&self, hostname: String) -> PairResult<PairTicket> {
        if !valid_hostname(&hostname) {
            return Err(StatusCode::BAD_REQUEST);
        }
        if self.path.is_none() {
            return Err(StatusCode::SERVICE_UNAVAILABLE);
        }
        let mut state = self.state.lock().unwrap();
        state
            .pending
            .retain(|_, request| request.created.elapsed() < PAIR_TTL);
        if state.entries.len() >= 64 {
            return Err(StatusCode::CONFLICT);
        }
        if state.pending.len() >= 128 {
            return Err(StatusCode::TOO_MANY_REQUESTS);
        }
        let code = loop {
            let code = random_hex::<6>().map_err(internal)?.to_ascii_uppercase();
            if !state.pending.contains_key(&code) {
                break code;
            }
        };
        let secret = random_hex::<32>().map_err(internal)?;
        state.pending.insert(
            code.clone(),
            Pending {
                hostname,
                secret_digest: digest(&secret),
                created: Instant::now(),
                approved: false,
                issued: None,
            },
        );
        Ok(PairTicket { code, secret })
    }

    fn approve(&self, code: &str) -> PairResult<()> {
        let mut state = self.state.lock().unwrap();
        let request = state
            .pending
            .get_mut(&code.trim().to_ascii_uppercase())
            .filter(|request| request.created.elapsed() < PAIR_TTL)
            .ok_or(StatusCode::NOT_FOUND)?;
        request.approved = true;
        Ok(())
    }

    fn claim(&self, ticket: PairTicket) -> PairResult<Option<PairCredential>> {
        let path = self.path.as_ref().ok_or(StatusCode::SERVICE_UNAVAILABLE)?;
        let mut state = self.state.lock().unwrap();
        let request = state
            .pending
            .get(&ticket.code)
            .filter(|request| {
                request.created.elapsed() < PAIR_TTL
                    && valid_token(&ticket.secret)
                    && bool::from(request.secret_digest.ct_eq(&digest(&ticket.secret)))
            })
            .ok_or(StatusCode::NOT_FOUND)?;
        if !request.approved {
            return Ok(None);
        }
        if let Some(issued) = &request.issued {
            return Ok(Some(issued.clone())); // A lost HTTPS response must not create another device.
        }
        if state.entries.len() >= 64 {
            return Err(StatusCode::CONFLICT);
        }
        let device = loop {
            let id = format!("agent-{}", random_hex::<16>().map_err(internal)?);
            if !state.entries.contains_key(&id) {
                break id;
            }
        };
        let token = random_hex::<32>().map_err(internal)?;
        let mut entries = state.entries.clone();
        entries.insert(
            device.clone(),
            Entry {
                name: request.hostname.clone(),
                token: token.clone(),
            },
        );
        let updated = devices(&entries).map_err(internal)?;
        save(path, &entries).map_err(|_| {
            tracing::error!("无法保存 Agent 配对设置");
            StatusCode::INTERNAL_SERVER_ERROR
        })?;
        self.agents.update_devices(updated);
        state.entries = entries;
        state.credentials.insert(device.clone(), digest(&token));
        let credential = PairCredential { device, token };
        state.pending.get_mut(&ticket.code).unwrap().issued = Some(credential.clone());
        Ok(Some(credential))
    }

    fn record_hostname(&self, id: &str, hostname: &str) -> Result<()> {
        let mut state = self.state.lock().unwrap();
        if !state
            .entries
            .get(id)
            .is_some_and(|entry| entry.name != hostname)
        {
            return Ok(());
        }
        let path = self.path.as_ref().context("找不到 Agent 登记文件")?;
        let mut entries = state.entries.clone();
        entries.get_mut(id).unwrap().name = hostname.into();
        let updated = devices(&entries)?;
        save(path, &entries)?;
        self.agents.update_devices(updated);
        state.entries = entries;
        Ok(())
    }

    fn revoke(&self, id: &str) -> PairResult<()> {
        let path = self.path.as_ref().ok_or(StatusCode::SERVICE_UNAVAILABLE)?;
        let mut state = self.state.lock().unwrap();
        let mut entries = state.entries.clone();
        entries.remove(id).ok_or(StatusCode::NOT_FOUND)?;
        let updated = devices(&entries).map_err(internal)?;
        save(path, &entries).map_err(|_| {
            tracing::error!("无法保存 Agent 撤销设置");
            StatusCode::INTERNAL_SERVER_ERROR
        })?;
        self.agents.update_devices(updated);
        state.entries = entries;
        state.credentials.remove(id);
        state.pending.retain(|_, request| {
            request
                .issued
                .as_ref()
                .is_none_or(|issued| issued.device != id)
        });
        Ok(())
    }

    fn authenticate(&self, headers: &HeaderMap) -> Option<String> {
        authenticated_device(&self.state.lock().unwrap(), headers).map(str::to_owned)
    }
}

fn authenticated_device<'a>(state: &RegistryState, headers: &'a HeaderMap) -> Option<&'a str> {
    let id = headers.get("x-laoda-agent")?.to_str().ok()?;
    let token = headers
        .get(header::AUTHORIZATION)?
        .to_str()
        .ok()?
        .strip_prefix("Bearer ")?;
    let expected = state.credentials.get(id)?;
    (valid_token(token) && bool::from(expected.ct_eq(&digest(token)))).then_some(id)
}

fn valid_token(token: &str) -> bool {
    token.len() == 64 && token.bytes().all(|b| b.is_ascii_hexdigit())
}

fn digest(value: &str) -> [u8; 32] {
    Sha256::digest(value.as_bytes()).into()
}

fn devices(entries: &BTreeMap<String, Entry>) -> Result<Agents> {
    Agents::new(
        entries
            .iter()
            .map(|(id, entry)| {
                (
                    id.clone(),
                    Device {
                        name: entry.name.clone(),
                    },
                )
            })
            .collect(),
    )
}

fn save(path: &FsPath, entries: &impl Serialize) -> Result<()> {
    let mut file = tempfile::NamedTempFile::new_in(path.parent().context("无效的配对配置目录")?)?;
    serde_json::to_writer_pretty(file.as_file_mut(), entries)?;
    file.as_file().sync_all()?;
    file.persist(path)?;
    Ok(())
}

type PairResult<T> = std::result::Result<T, StatusCode>;
fn internal<T>(_: T) -> StatusCode {
    StatusCode::INTERNAL_SERVER_ERROR
}

pub(super) async fn pair_request(
    State(admin): State<Arc<Admin>>,
    Json(input): Json<PairRequest>,
) -> Response {
    secure_response(match admin.agents.request(input.hostname) {
        Ok(ticket) => Json(ticket).into_response(),
        Err(status) => status.into_response(),
    })
}

pub(super) async fn pair_claim(
    State(admin): State<Arc<Admin>>,
    Json(ticket): Json<PairTicket>,
) -> Response {
    secure_response(match admin.agents.claim(ticket) {
        Ok(Some(credential)) => Json(credential).into_response(),
        Ok(None) => StatusCode::ACCEPTED.into_response(),
        Err(status) => status.into_response(),
    })
}

pub(super) async fn list(State(admin): State<Arc<Admin>>) -> Response {
    if admin.agents.path.is_none() {
        return (
            StatusCode::SERVICE_UNAVAILABLE,
            Json(json!({"error":"无法读取设备登记"})),
        )
            .into_response();
    }
    Json(json!({"devices":admin.agents.agents.device_list()})).into_response()
}

#[derive(Deserialize)]
pub(super) struct Revocation {
    id: String,
}

pub(super) async fn revoke(
    State(admin): State<Arc<Admin>>,
    Json(input): Json<Revocation>,
) -> Response {
    match admin.agents.revoke(&input.id) {
        Ok(()) => StatusCode::NO_CONTENT.into_response(),
        Err(status) => {
            let message = match status {
                StatusCode::NOT_FOUND => "设备已不在列表中，请刷新列表。",
                _ => "无法撤销设备授权，请重试。",
            };
            (status, Json(json!({"error":message}))).into_response()
        }
    }
}

#[derive(Deserialize)]
pub(super) struct Approval {
    code: String,
}

pub(super) async fn pair_approve(
    State(admin): State<Arc<Admin>>,
    Json(approval): Json<Approval>,
) -> Response {
    match admin.agents.approve(&approval.code) {
        Ok(()) => StatusCode::NO_CONTENT.into_response(),
        Err(status) => (status, Json(json!({"error":"配对码无效或已过期"}))).into_response(),
    }
}

pub(super) async fn auth(
    State(admin): State<Arc<Admin>>,
    request: Request,
    next: axum::middleware::Next,
) -> Response {
    if admin.agents.authenticate(request.headers()).is_none() {
        return secure_response(StatusCode::UNAUTHORIZED.into_response());
    }
    secure_response(next.run(request).await)
}

pub(super) async fn poll(
    State(admin): State<Arc<Admin>>,
    headers: HeaderMap,
    Json(poll): Json<Poll>,
) -> Response {
    let Some(device) = admin.agents.authenticate(&headers) else {
        return StatusCode::UNAUTHORIZED.into_response();
    };
    let modules = admin.modules.lock().await;
    let Some(harness) = &modules.harness else {
        return StatusCode::SERVICE_UNAVAILABLE.into_response();
    };
    let hostname = poll
        .hostname
        .as_deref()
        .filter(|name| valid_hostname(name))
        .map(str::to_owned);
    match harness.agents.poll(&device, poll) {
        Some(reply) => {
            if let Some(hostname) = hostname
                && let Err(error) = admin.agents.record_hostname(&device, &hostname)
            {
                tracing::warn!(%error, "无法保存 Agent 主机名");
            }
            Json(reply).into_response()
        }
        None => StatusCode::CONFLICT.into_response(),
    }
}

pub(super) async fn responses(
    State(admin): State<Arc<Admin>>,
    Path(run): Path<u64>,
    headers: HeaderMap,
    Json(body): Json<Value>,
) -> Response {
    model(admin, run, headers, body, false).await
}

pub(super) async fn compact(
    State(admin): State<Arc<Admin>>,
    Path(run): Path<u64>,
    headers: HeaderMap,
    Json(body): Json<Value>,
) -> Response {
    model(admin, run, headers, body, true).await
}

async fn model(
    admin: Arc<Admin>,
    run: u64,
    headers: HeaderMap,
    body: Value,
    compact: bool,
) -> Response {
    let Some(device) = admin.agents.authenticate(&headers) else {
        return StatusCode::UNAUTHORIZED.into_response();
    };
    let Some(instance) = headers
        .get("x-laoda-agent-instance")
        .and_then(|s| s.to_str().ok())
    else {
        return StatusCode::FORBIDDEN.into_response();
    };
    let Some(model) = body["model"].as_str() else {
        return StatusCode::BAD_REQUEST.into_response();
    };
    let (router, key) = {
        let modules = admin.modules.lock().await;
        let (Some(harness), Some(proxy)) = (&modules.harness, &modules.proxy) else {
            return StatusCode::SERVICE_UNAVAILABLE.into_response();
        };
        if !harness.agents.allow_model(&device, instance, run, model) {
            return StatusCode::FORBIDDEN.into_response();
        }
        (
            proxy.proxy.clone().router(),
            modules.settings.proxy.key.clone(),
        )
    };
    let request = Request::builder()
        .method("POST")
        .uri(if compact {
            "/v1/responses/compact"
        } else {
            "/v1/responses"
        })
        .header(header::AUTHORIZATION, format!("Bearer {key}"))
        .header(header::CONTENT_TYPE, "application/json")
        .body(Body::from(body.to_string()))
        .expect("valid internal proxy request");
    router.oneshot(request).await.expect("infallible router")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn revocation_invalidates_a_recent_pairing_ticket_without_affecting_other_devices() {
        let dir = tempfile::tempdir().unwrap();
        let registry = Registry::load(dir.path()).unwrap();
        let ticket = registry.request("first.local".into()).unwrap();
        registry.approve(&ticket.code).unwrap();
        let replay = PairTicket {
            code: ticket.code.clone(),
            secret: ticket.secret.clone(),
        };
        let device = registry.claim(ticket).unwrap().unwrap().device;
        let other = registry.request("other.local".into()).unwrap();
        registry.approve(&other.code).unwrap();
        let other = registry.claim(other).unwrap().unwrap().device;
        registry.revoke(&device).unwrap();
        assert_eq!(registry.claim(replay).err(), Some(StatusCode::NOT_FOUND));
        assert_eq!(
            registry.agents.device_list(),
            vec![json!({"id":other,"name":"other.local","online":false})]
        );
    }
}
