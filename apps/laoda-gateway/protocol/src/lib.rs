//! Wire types and limits shared by the gateway and the connector.
use std::time::Duration;

use anyhow::{Result, ensure};
use quinn::{RecvStream, SendStream, TransportConfig};
use serde::{Deserialize, Serialize, de::DeserializeOwned};

pub const ALPN: &[u8] = b"laoda-gateway/1";
pub const SETUP_TIMEOUT: Duration = Duration::from_secs(10);
pub const MAX_STREAMS: u32 = 128;
pub const ADMIN_DISCONNECT: u32 = 42;
pub const OPEN: u8 = 1;
pub const READY: u8 = 2;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Kind {
    Http,
    // A distinct wire kind makes older gateways reject protected requests.
    #[serde(rename = "http-auth")]
    AuthenticatedHttp,
    Tcp,
}

impl Kind {
    pub fn http(auth: bool) -> Self {
        if auth {
            Self::AuthenticatedHttp
        } else {
            Self::Http
        }
    }
}

// Disabled registrations use a distinct wire shape so old servers cannot
// silently expose them by ignoring an unknown flag.
#[derive(Serialize, Deserialize)]
#[serde(untagged)]
pub enum Registration {
    Enabled(Kind),
    Disabled { disabled: Kind },
}

// The local address is deliberately never part of the wire protocol.
#[derive(Serialize, Deserialize)]
pub struct Register {
    pub kind: Registration,
    pub token: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub domain: Option<String>,
}

#[derive(Debug, Serialize, Deserialize)]
pub enum Reply {
    Bound(String),
    Denied,
    Unavailable,
    AuthUnavailable,
    DashboardUnavailable,
    InvalidDomain,
    DomainInUse,
}

pub fn validate_token(token: &str) -> Result<()> {
    ensure!(
        (32..=256).contains(&token.len()) && token.bytes().all(|b| b.is_ascii_graphic()),
        "LAODA_GATEWAY_TOKEN must contain 32 to 256 printable ASCII characters without spaces"
    );
    Ok(())
}

// One client-initiated stream per registration, FIN delimits each message.
pub async fn send<T: Serialize>(tx: &mut SendStream, value: &T) -> Result<()> {
    tx.write_all(&serde_json::to_vec(value)?).await?;
    tx.finish()?;
    Ok(())
}

pub async fn receive<T: DeserializeOwned>(rx: &mut RecvStream) -> Result<T> {
    let bytes = rx.read_to_end(2048).await?;
    Ok(serde_json::from_slice(&bytes)?)
}

pub fn transport(incoming_streams: u32) -> TransportConfig {
    let mut config = TransportConfig::default();
    config
        .max_concurrent_uni_streams(0u32.into())
        .max_concurrent_bidi_streams(incoming_streams.into())
        .keep_alive_interval(Some(Duration::from_secs(10)))
        .max_idle_timeout(Some(quinn::VarInt::from_u32(30_000).into()));
    config
}

// Pin the provider locally so embedding in a process with multiple TLS backends
// does not depend on the rustls process-wide default.
#[allow(deprecated, reason = "Quinn and the client use the same ring backend")]
pub fn provider() -> std::sync::Arc<quinn::rustls::crypto::CryptoProvider> {
    std::sync::Arc::new(quinn::rustls::crypto::ring::default_provider())
}
