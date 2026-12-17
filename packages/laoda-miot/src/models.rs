use serde::{Deserialize, Deserializer, Serialize};
use serde_json::Value;

fn identifier<'de, D: Deserializer<'de>>(deserializer: D) -> Result<String, D::Error> {
    match Value::deserialize(deserializer)? {
        Value::String(value) => Ok(value),
        Value::Number(value) => Ok(value.to_string()),
        _ => Err(serde::de::Error::custom(
            "expected a string or numeric identifier",
        )),
    }
}

#[derive(Clone, Debug, Deserialize, Serialize)]
pub struct Room {
    #[serde(deserialize_with = "identifier")]
    pub id: String,
    pub name: String,
    #[serde(default)]
    pub dids: Vec<String>,
}

#[derive(Clone, Debug, Deserialize, Serialize)]
pub struct Home {
    #[serde(deserialize_with = "identifier")]
    pub id: String,
    pub name: String,
    #[serde(default, rename(deserialize = "roomlist"))]
    pub rooms: Vec<Room>,
    #[serde(default)]
    pub dids: Vec<String>,
    #[serde(default)]
    pub shared: bool,
}

/// Only public device metadata is retained; cloud tokens, Wi-Fi data and owner
/// credentials from the upstream device response are intentionally discarded.
#[derive(Clone, Debug, Deserialize, Serialize)]
pub struct Device {
    pub did: String,
    pub name: String,
    #[serde(default)]
    pub model: Option<String>,
    #[serde(default)]
    pub spec_type: Option<String>,
    #[serde(default, rename(deserialize = "isOnline"))]
    pub online: bool,
    #[serde(default)]
    pub home_id: Option<String>,
    #[serde(default)]
    pub home_name: Option<String>,
    #[serde(default)]
    pub room_id: Option<String>,
    #[serde(default)]
    pub room_name: Option<String>,
}

#[derive(Clone, Debug, Default, Serialize)]
pub struct Inventory {
    pub homes: Vec<Home>,
    pub devices: Vec<Device>,
    pub synced_at: Option<u64>,
}

#[derive(Clone, Copy, Debug, Deserialize, Serialize, Eq, PartialEq, Ord, PartialOrd)]
#[serde(deny_unknown_fields)]
pub struct PropertyId {
    pub siid: u32,
    pub piid: u32,
}

#[derive(Clone, Debug, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct PropertyWrite {
    pub siid: u32,
    pub piid: u32,
    pub value: Value,
}

#[derive(Clone, Debug, Deserialize, Serialize)]
pub struct PropertyResult {
    pub did: String,
    pub siid: u32,
    pub piid: u32,
    pub code: i64,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub value: Option<Value>,
}

#[derive(Clone, Debug, Deserialize, Serialize)]
pub struct ActionResult {
    pub did: String,
    pub siid: u32,
    pub aiid: u32,
    pub code: i64,
    #[serde(default)]
    pub out: Vec<Value>,
}

#[derive(Serialize)]
pub struct Authorization {
    pub url: String,
    pub expires_in: u64,
}

#[derive(Serialize)]
pub struct SessionStatus {
    pub authenticated: bool,
    pub expires_at: Option<u64>,
}

#[derive(Deserialize, Serialize)]
pub(crate) struct Tokens {
    pub access_token: String,
    pub refresh_token: String,
    pub expires_at: u64,
    pub refresh_at: u64,
}

// Prevent accidental token disclosure through logs/assertions.
impl std::fmt::Debug for Tokens {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Tokens")
            .field("credentials", &"[redacted]")
            .field("expires_at", &self.expires_at)
            .finish()
    }
}

#[derive(Deserialize)]
pub(crate) struct TokenReply {
    pub access_token: String,
    pub refresh_token: String,
    pub expires_in: u64,
}
