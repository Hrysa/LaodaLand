// Asynchronous implementation from wire-level requirements. Deliberately does
// not import or emulate Home Assistant's entity/config-entry infrastructure.
use std::{
    collections::{BTreeMap, BTreeSet},
    time::{Duration, Instant},
};

use reqwest::{Client, Response, redirect::Policy};
use serde::de::DeserializeOwned;
use serde_json::{Value, json};
use sha1::{Digest, Sha1};
use tokio::sync::{Mutex, RwLock};

use crate::{
    models::{TokenReply, Tokens},
    *,
};

const MAX_RESPONSE: usize = 4 * 1024 * 1024;
const MAX_PAGES: usize = 100;
const BATCH_SIZE: usize = 150;

struct PendingAuthorization {
    state: String,
    created: Instant,
}

pub struct MiotClient {
    config: Config,
    http: Client,
    // Serializes token refresh, login completion and logout. Concurrent calls
    // share a single refreshed token, and logout cannot resurrect a session.
    tokens: Mutex<Option<Tokens>>,
    pending: Mutex<Option<PendingAuthorization>>,
    inventory: RwLock<Inventory>,
    sync_lock: Mutex<()>,
    specs: RwLock<BTreeMap<String, Value>>,
}

impl MiotClient {
    pub async fn new(mut config: Config) -> Result<Self, Error> {
        config.validate()?;
        let compatibility_profile =
            config.client_id == 2_882_303_761_520_251_711 && config.business_id == "haapi";
        if compatibility_profile && config.device_id == "ha.laoda-zhongshu" {
            let identity = storage::identity(&config).await?;
            config.device_id = identity.device_id;
            if config.redirect_uri.path() == "/api/webhook/laoda-zhongshu" {
                config
                    .redirect_uri
                    .set_path(&format!("/api/webhook/{}", identity.webhook_id));
            }
        }
        let user_agent = if compatibility_profile {
            format!(
                "ha_xiaomi_home/v0.5.0 Rust/laoda-zhongshu client/{}",
                config.device_id
            )
        } else {
            concat!("laoda-zhongshu/", env!("CARGO_PKG_VERSION")).to_owned()
        };
        let http = Client::builder()
            .connect_timeout(Duration::from_secs(5))
            .timeout(config.timeout)
            .pool_idle_timeout(Duration::from_secs(60))
            .tcp_nodelay(true)
            .redirect(Policy::none())
            // Never replay device writes, including after a transport failure.
            .retry(reqwest::retry::never())
            .user_agent(user_agent)
            .build()?;
        let tokens = storage::load(&config).await?;
        Ok(Self {
            config,
            http,
            tokens: Mutex::new(tokens),
            pending: Mutex::new(None),
            inventory: RwLock::new(Inventory::default()),
            sync_lock: Mutex::new(()),
            specs: RwLock::new(BTreeMap::new()),
        })
    }

    pub async fn status(&self) -> SessionStatus {
        let tokens = self.tokens.lock().await;
        SessionStatus {
            authenticated: tokens.is_some(),
            expires_at: tokens.as_ref().map(|tokens| tokens.expires_at),
        }
    }

    pub fn device_id(&self) -> &str {
        &self.config.device_id
    }

    pub async fn authorize(&self) -> Result<Authorization, Error> {
        let state = if self.config.client_id == 2_882_303_761_520_251_711
            && self.config.business_id == "haapi"
        {
            // Required compatibility state derivation from the original flow.
            // Pending authorization still has a five-minute, single-use lifetime.
            Sha1::digest(format!("d={}", self.config.device_id).as_bytes())
                .iter()
                .map(|byte| format!("{byte:02x}"))
                .collect()
        } else {
            random_id()?
        };
        let mut url = self.config.authorize_url.clone();
        url.query_pairs_mut()
            .append_pair("client_id", &self.config.client_id.to_string())
            .append_pair("redirect_uri", self.config.redirect_uri.as_str())
            .append_pair("response_type", "code")
            .append_pair("device_id", &self.config.device_id)
            .append_pair("skip_confirm", "False")
            .append_pair("state", &state);
        *self.pending.lock().await = Some(PendingAuthorization {
            state,
            created: Instant::now(),
        });
        Ok(Authorization {
            url: url.into(),
            expires_in: 300,
        })
    }

    pub async fn complete_authorization(&self, state: &str, code: &str) -> Result<(), Error> {
        if code.trim().is_empty() || code.len() > 4096 {
            return Err(Error::InvalidInput("授权码为空或过长"));
        }
        let _sync = self.sync_lock.lock().await;
        let mut pending = self.pending.lock().await;
        if !pending.as_ref().is_some_and(|pending| {
            pending.created.elapsed() < Duration::from_secs(300) && pending.state == state
        }) {
            return Err(Error::InvalidState);
        }
        // Acquire the session lock before consuming the one-time state so a
        // concurrent logout deterministically runs before or after login.
        let mut tokens = self.tokens.lock().await;
        pending.take();
        drop(pending);
        let fresh = self
            .fetch_tokens(json!({
                "client_id": self.config.client_id,
                "redirect_uri": self.config.redirect_uri.as_str(),
                "device_id": self.config.device_id,
                "code": code,
            }))
            .await?;
        storage::save(&self.config, &fresh).await?;
        *tokens = Some(fresh);
        *self.inventory.write().await = Inventory::default();
        Ok(())
    }

    pub async fn logout(&self) -> Result<(), Error> {
        let _sync = self.sync_lock.lock().await;
        let mut pending = self.pending.lock().await;
        let mut tokens = self.tokens.lock().await;
        storage::remove(&self.config).await?;
        *tokens = None;
        *pending = None;
        *self.inventory.write().await = Inventory::default();
        self.specs.write().await.clear();
        Ok(())
    }

    pub async fn inventory(&self) -> Inventory {
        self.inventory.read().await.clone()
    }

    pub async fn sync_devices(&self) -> Result<Inventory, Error> {
        let _sync = self.sync_lock.lock().await;
        self.sync_devices_locked().await
    }

    pub async fn ensure_inventory(&self) -> Result<Inventory, Error> {
        let _sync = self.sync_lock.lock().await;
        let inventory = self.inventory().await;
        if inventory.synced_at.is_some() {
            return Ok(inventory);
        }
        self.sync_devices_locked().await
    }

    async fn sync_devices_locked(&self) -> Result<Inventory, Error> {
        let homes = self.load_homes().await?;
        let wanted: BTreeSet<String> = homes
            .iter()
            .flat_map(|home| {
                home.dids
                    .iter()
                    .chain(home.rooms.iter().flat_map(|room| room.dids.iter()))
                    .cloned()
            })
            .collect();
        let mut devices = BTreeMap::new();
        // Never send an empty dids filter: the upstream interprets it as all
        // devices, which would escape the user's selected home scope.
        for dids in wanted.into_iter().collect::<Vec<_>>().chunks(BATCH_SIZE) {
            for mut device in self.load_devices(dids).await? {
                if !dids.contains(&device.did) {
                    return Err(Error::Protocol("设备列表包含未请求的设备"));
                }
                if let Some(home) = homes.iter().find(|home| {
                    home.dids.contains(&device.did)
                        || home
                            .rooms
                            .iter()
                            .any(|room| room.dids.contains(&device.did))
                }) {
                    device.home_id = Some(home.id.clone());
                    device.home_name = Some(home.name.clone());
                    if let Some(room) = home
                        .rooms
                        .iter()
                        .find(|room| room.dids.contains(&device.did))
                    {
                        device.room_id = Some(room.id.clone());
                        device.room_name = Some(room.name.clone());
                    }
                }
                devices.insert(device.did.clone(), device);
            }
        }
        let inventory = Inventory {
            homes,
            devices: devices.into_values().collect(),
            synced_at: Some(now()),
        };
        *self.inventory.write().await = inventory.clone();
        Ok(inventory)
    }

    async fn load_homes(&self) -> Result<Vec<Home>, Error> {
        let data: Value = self
            .post(
                "/app/v2/homeroom/gethome",
                json!({
                    "limit": 150, "fetch_share": true, "fetch_share_dev": true,
                    "plat_form": 0, "app_ver": 9,
                }),
            )
            .await?;
        let mut homes = BTreeMap::new();
        for (key, shared) in [("homelist", false), ("share_home_list", true)] {
            if let Some(list) = data.get(key).filter(|list| !list.is_null()) {
                for mut home in decode::<Vec<Home>>(list.clone())? {
                    home.shared = shared;
                    if self.config.home_ids.is_empty() || self.config.home_ids.contains(&home.id) {
                        // Prefer the owned entry if a home occurs in both lists.
                        homes.entry(home.id.clone()).or_insert(home);
                    }
                }
            }
        }
        // The gethome reply can truncate device membership; merge its paged
        // membership endpoint before requesting metadata.
        let mut cursor: Option<String> = None;
        let mut seen = BTreeSet::new();
        for _ in 0..MAX_PAGES {
            let page: Value = self
                .post(
                    "/app/v2/homeroom/get_dev_room_page",
                    json!({
                        "start_id": cursor, "limit": 150,
                    }),
                )
                .await?;
            let entries = page
                .get("info")
                .and_then(Value::as_array)
                .ok_or(Error::Protocol("家庭设备分页缺少 info"))?;
            for entry in entries {
                let id = value_id(entry.get("id"))?;
                if let Some(home) = homes.get_mut(&id) {
                    append_dids(&mut home.dids, entry.get("dids"))?;
                    if let Some(rooms) = entry.get("roomlist").and_then(Value::as_array) {
                        for room in rooms {
                            let room_id = value_id(room.get("id"))?;
                            let position = home.rooms.iter().position(|room| room.id == room_id);
                            let position = position.unwrap_or_else(|| {
                                home.rooms.push(Room {
                                    id: room_id,
                                    name: String::new(),
                                    dids: vec![],
                                });
                                home.rooms.len() - 1
                            });
                            append_dids(&mut home.rooms[position].dids, room.get("dids"))?;
                        }
                    }
                }
            }
            if !page
                .get("has_more")
                .and_then(Value::as_bool)
                .unwrap_or(false)
            {
                return Ok(homes.into_values().collect());
            }
            let next = value_id(page.get("max_id"))?;
            if next.is_empty() || !seen.insert(next.clone()) {
                return Err(Error::Protocol("家庭分页游标未推进"));
            }
            cursor = Some(next);
        }
        Err(Error::Protocol("家庭分页超过上限"))
    }

    async fn load_devices(&self, dids: &[String]) -> Result<Vec<Device>, Error> {
        let mut devices = vec![];
        let mut cursor: Option<String> = None;
        let mut seen = BTreeSet::new();
        for _ in 0..MAX_PAGES {
            let mut payload = json!({"limit": 200, "get_split_device": true, "get_third_device": true, "dids": dids});
            if let Some(cursor) = &cursor {
                payload["start_did"] = json!(cursor);
            }
            let page: Value = self.post("/app/v2/home/device_list_page", payload).await?;
            devices.extend(decode::<Vec<Device>>(
                page.get("list")
                    .cloned()
                    .ok_or(Error::Protocol("设备分页缺少 list"))?,
            )?);
            if !page
                .get("has_more")
                .and_then(Value::as_bool)
                .unwrap_or(false)
            {
                return Ok(devices);
            }
            let next = value_id(page.get("next_start_did"))?;
            if next.is_empty() || !seen.insert(next.clone()) {
                return Err(Error::Protocol("设备分页游标未推进"));
            }
            cursor = Some(next);
        }
        Err(Error::Protocol("设备分页超过上限"))
    }

    pub async fn get_properties(
        &self,
        did: &str,
        properties: &[PropertyId],
    ) -> Result<Vec<PropertyResult>, Error> {
        validate_properties(did, properties.iter().copied(), properties.len())?;
        let params: Vec<Value> = properties
            .iter()
            .map(|property| {
                json!({
                    "did": did, "siid": property.siid, "piid": property.piid,
                })
            })
            .collect();
        let results: Vec<PropertyResult> = self
            .post(
                "/app/v2/miotspec/prop/get",
                json!({"datasource": 1, "params": params}),
            )
            .await?;
        validate_results(did, properties, &results, true)?;
        Ok(results)
    }

    pub async fn set_properties(
        &self,
        did: &str,
        properties: &[PropertyWrite],
    ) -> Result<Vec<PropertyResult>, Error> {
        let ids: Vec<_> = properties
            .iter()
            .map(|property| PropertyId {
                siid: property.siid,
                piid: property.piid,
            })
            .collect();
        validate_properties(did, ids.iter().copied(), properties.len())?;
        let params: Vec<Value> = properties.iter().map(|property| json!({
            "did": did, "siid": property.siid, "piid": property.piid, "value": property.value,
        })).collect();
        let results: Vec<PropertyResult> = self
            .post("/app/v2/miotspec/prop/set", json!({"params": params}))
            .await?;
        validate_results(did, &ids, &results, false)?;
        Ok(results)
    }

    pub async fn action(
        &self,
        did: &str,
        siid: u32,
        aiid: u32,
        input: &[Value],
    ) -> Result<ActionResult, Error> {
        if did.trim().is_empty() || siid == 0 || aiid == 0 || input.len() > BATCH_SIZE {
            return Err(Error::InvalidInput(
                "设备 ID、siid、aiid 无效，或动作参数超过 150 项",
            ));
        }
        let result: ActionResult = self
            .post(
                "/app/v2/miotspec/action",
                json!({
                    "params": {"did": did, "siid": siid, "aiid": aiid, "in": input},
                }),
            )
            .await?;
        if result.did != did || result.siid != siid || result.aiid != aiid {
            return Err(Error::Protocol("动作响应与请求不匹配"));
        }
        Ok(result)
    }

    /// Public device specification; no account token is sent to the spec host.
    pub async fn specification(&self, urn: &str) -> Result<Value, Error> {
        if !urn.starts_with("urn:miot-spec-v2:device:") || urn.len() > 1024 {
            return Err(Error::InvalidInput("设备能力 URN 无效"));
        }
        if let Some(spec) = self.specs.read().await.get(urn) {
            return Ok(spec.clone());
        }
        let response = self
            .http
            .get(self.config.spec_url.clone())
            .query(&[("type", urn)])
            .send()
            .await?;
        let spec = response_json(response).await?;
        if spec.get("type").and_then(Value::as_str) != Some(urn)
            || !spec.get("services").is_some_and(Value::is_array)
        {
            return Err(Error::Protocol("设备能力描述缺失或类型不匹配"));
        }
        self.specs.write().await.insert(urn.into(), spec.clone());
        Ok(spec)
    }

    async fn access_token(&self) -> Result<String, Error> {
        let mut tokens = self.tokens.lock().await;
        let current = tokens.as_ref().ok_or(Error::NotAuthenticated)?;
        if current.refresh_at <= now() {
            let fresh = self
                .fetch_tokens(json!({
                    "client_id": self.config.client_id,
                    "redirect_uri": self.config.redirect_uri.as_str(),
                    "refresh_token": current.refresh_token,
                }))
                .await;
            match fresh {
                Ok(fresh) => {
                    let saved = storage::save(&self.config, &fresh).await;
                    *tokens = Some(fresh);
                    saved?;
                }
                Err(Error::Unauthorized) => {
                    storage::remove(&self.config).await?;
                    *tokens = None;
                    *self.inventory.write().await = Inventory::default();
                    return Err(Error::Unauthorized);
                }
                Err(error) => return Err(error),
            }
        }
        Ok(tokens
            .as_ref()
            .ok_or(Error::NotAuthenticated)?
            .access_token
            .clone())
    }

    async fn fetch_tokens(&self, payload: Value) -> Result<Tokens, Error> {
        let response = self
            .http
            .get(self.config.token_url.clone())
            .header(
                reqwest::header::CONTENT_TYPE,
                "application/x-www-form-urlencoded",
            )
            .query(&[("data", payload.to_string())])
            .send()
            .await?;
        let envelope = response_json(response).await?;
        if let Some(code) = envelope
            .get("code")
            .and_then(Value::as_i64)
            .filter(|code| *code != 0)
        {
            // Retain only numeric diagnostics, never an echoed code/token/URL.
            let reason = envelope
                .get("message")
                .and_then(Value::as_str)
                .and_then(|message| serde_json::from_str::<Value>(message).ok())
                .and_then(|message| message.get("error").and_then(Value::as_i64));
            return Err(Error::OAuthRejected { code, reason });
        }
        let reply: TokenReply = decode(unwrap_result(envelope)?)?;
        if reply.access_token.trim().is_empty()
            || reply.refresh_token.trim().is_empty()
            || reply.expires_in == 0
        {
            return Err(Error::Protocol("令牌内容或有效期为空"));
        }
        let issued = now();
        Ok(Tokens {
            access_token: reply.access_token,
            refresh_token: reply.refresh_token,
            expires_at: issued.saturating_add(reply.expires_in),
            refresh_at: issued.saturating_add(reply.expires_in.saturating_mul(4) / 5),
        })
    }

    async fn post<T: DeserializeOwned>(&self, path: &str, body: Value) -> Result<T, Error> {
        let token = self.access_token().await?;
        // MIoT's wire format is "Bearer{token}", without the usual space.
        let authorization = reqwest::header::HeaderValue::from_str(&format!("Bearer{token}"))
            .map_err(|_| Error::Protocol("令牌包含非法字符"))?;
        let mut authorization = authorization;
        authorization.set_sensitive(true);
        let response = self
            .http
            .post(
                self.config
                    .api_url
                    .join(path)
                    .map_err(|_| Error::Configuration("API URL 无效"))?,
            )
            .header("X-Client-AppId", self.config.client_id.to_string())
            .header("X-Client-BizId", &self.config.business_id)
            .header(reqwest::header::AUTHORIZATION, authorization)
            .json(&body)
            .send()
            .await?;
        if response.status() == reqwest::StatusCode::UNAUTHORIZED {
            let mut tokens = self.tokens.lock().await;
            if let Some(current) = tokens
                .as_mut()
                .filter(|current| current.access_token == token)
            {
                current.refresh_at = 0;
            }
            // The next explicitly initiated request can refresh. This failed
            // request is never replayed, especially if it was a device write.
            return Err(Error::Unauthorized);
        }
        decode(unwrap_result(response_json(response).await?)?)
    }
}

fn decode<T: DeserializeOwned>(value: Value) -> Result<T, Error> {
    serde_json::from_value(value).map_err(|_| Error::Protocol("JSON 字段缺失或类型错误"))
}

fn unwrap_result(value: Value) -> Result<Value, Error> {
    match value.get("code").and_then(Value::as_i64) {
        Some(0) => value
            .get("result")
            .cloned()
            .ok_or(Error::Protocol("响应缺少 result")),
        Some(code) => Err(Error::Cloud(code)),
        None => Err(Error::Protocol("响应缺少 code")),
    }
}

async fn response_json(mut response: Response) -> Result<Value, Error> {
    if response.status() == reqwest::StatusCode::UNAUTHORIZED {
        return Err(Error::Unauthorized);
    }
    if !response.status().is_success() {
        return Err(Error::Http(response.status().as_u16()));
    }
    let mut bytes = Vec::new();
    while let Some(chunk) = response.chunk().await? {
        if bytes.len().saturating_add(chunk.len()) > MAX_RESPONSE {
            return Err(Error::Protocol("响应超过 4 MiB"));
        }
        bytes.extend_from_slice(&chunk);
    }
    serde_json::from_slice(&bytes).map_err(|_| Error::Protocol("响应不是合法 JSON"))
}

fn value_id(value: Option<&Value>) -> Result<String, Error> {
    match value {
        Some(Value::String(id)) => Ok(id.clone()),
        Some(Value::Number(id)) => Ok(id.to_string()),
        _ => Err(Error::Protocol("标识符字段缺失")),
    }
}

fn append_dids(target: &mut Vec<String>, value: Option<&Value>) -> Result<(), Error> {
    if let Some(value) = value.filter(|value| !value.is_null()) {
        for did in decode::<Vec<String>>(value.clone())? {
            if !target.contains(&did) {
                target.push(did);
            }
        }
    }
    Ok(())
}

fn validate_properties(
    did: &str,
    ids: impl Iterator<Item = PropertyId>,
    count: usize,
) -> Result<(), Error> {
    if did.trim().is_empty() || count == 0 || count > BATCH_SIZE {
        return Err(Error::InvalidInput(
            "设备 ID 不能为空，每批属性数量须在 1–150 之间",
        ));
    }
    let mut unique = BTreeSet::new();
    for id in ids {
        if id.siid == 0 || id.piid == 0 || !unique.insert(id) {
            return Err(Error::InvalidInput("属性 ID 必须为正整数且不能重复"));
        }
    }
    Ok(())
}

fn validate_results(
    did: &str,
    ids: &[PropertyId],
    results: &[PropertyResult],
    require_value: bool,
) -> Result<(), Error> {
    let mut remaining: BTreeSet<_> = ids.iter().copied().collect();
    for result in results {
        if result.did != did
            || !remaining.remove(&PropertyId {
                siid: result.siid,
                piid: result.piid,
            })
        {
            return Err(Error::Protocol("属性响应包含重复项或与请求不匹配"));
        }
        if require_value && result.code == 0 && result.value.is_none() {
            return Err(Error::Protocol("读取成功的属性缺少值"));
        }
    }
    if !remaining.is_empty() {
        return Err(Error::Protocol("属性响应缺项"));
    }
    Ok(())
}
