use std::path::Path;

use serde::{Deserialize, Serialize};
use tokio::io::AsyncWriteExt;

use crate::{Config, Error, models::Tokens, random_id};

#[derive(Deserialize, Serialize)]
pub(crate) struct Identity {
    pub device_id: String,
    pub webhook_id: String,
}

pub(crate) async fn identity(config: &Config) -> Result<Identity, Error> {
    let path = config.session_path.with_extension("identity.json");
    if let Ok(bytes) = tokio::fs::read(&path).await {
        let identity: Identity =
            serde_json::from_slice(&bytes).map_err(|_| Error::Protocol("中枢身份文件损坏"))?;
        let valid_device = identity
            .device_id
            .strip_prefix("ha.")
            .is_some_and(|id| id.len() == 32 && id.bytes().all(|byte| byte.is_ascii_hexdigit()));
        if !valid_device || identity.webhook_id.parse::<u64>().is_err() {
            return Err(Error::Protocol("中枢身份文件格式无效"));
        }
        return Ok(identity);
    }
    let random = random_id()?;
    let identity = Identity {
        device_id: format!("ha.{}", &random[..32]),
        webhook_id: u64::from_str_radix(&random[32..48], 16)
            .map_err(|_| Error::Random)?
            .to_string(),
    };
    if let Some(parent) = path.parent() {
        let mut directory = tokio::fs::DirBuilder::new();
        directory.recursive(true);
        #[cfg(unix)]
        directory.mode(0o700);
        directory.create(parent).await?;
    }
    let mut options = tokio::fs::OpenOptions::new();
    options.write(true).create_new(true);
    #[cfg(unix)]
    options.mode(0o600);
    let mut file = options.open(path).await?;
    file.write_all(
        &serde_json::to_vec(&identity).map_err(|_| Error::Protocol("身份文件无法序列化"))?,
    )
    .await?;
    file.sync_all().await?;
    Ok(identity)
}

#[derive(Deserialize, Serialize)]
struct SessionFile {
    version: u8,
    client_id: u64,
    api_url: String,
    token_url: String,
    device_id: String,
    tokens: Tokens,
}

pub(crate) async fn load(config: &Config) -> Result<Option<Tokens>, Error> {
    let bytes = match tokio::fs::read(&config.session_path).await {
        Ok(bytes) => bytes,
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => return Ok(None),
        Err(error) => return Err(error.into()),
    };
    let stored: SessionFile =
        serde_json::from_slice(&bytes).map_err(|_| Error::Protocol("会话文件损坏"))?;
    if stored.version != 1
        || stored.client_id != config.client_id
        || stored.api_url != config.api_url.as_str()
        || stored.token_url != config.token_url.as_str()
        || stored.device_id != config.device_id
    {
        return Err(Error::Configuration(
            "会话文件属于不同应用、设备或区域，请使用单独的会话文件",
        ));
    }
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        tokio::fs::set_permissions(&config.session_path, std::fs::Permissions::from_mode(0o600))
            .await?;
    }
    Ok(Some(stored.tokens))
}

pub(crate) async fn save(config: &Config, tokens: &Tokens) -> Result<(), Error> {
    let parent = config
        .session_path
        .parent()
        .filter(|path| !path.as_os_str().is_empty())
        .unwrap_or_else(|| Path::new("."));
    let mut directory = tokio::fs::DirBuilder::new();
    directory.recursive(true);
    #[cfg(unix)]
    directory.mode(0o700);
    directory.create(parent).await?;
    let temporary = parent.join(format!(".miot-session-{}.tmp", random_id()?));
    let stored = serde_json::json!({
        "version": 1,
        "client_id": config.client_id,
        "api_url": config.api_url.as_str(),
        "token_url": config.token_url.as_str(),
        "device_id": config.device_id,
        "tokens": tokens,
    });
    let bytes = serde_json::to_vec(&stored).map_err(|_| Error::Protocol("无法序列化会话"))?;
    let result = async {
        let mut options = tokio::fs::OpenOptions::new();
        options.write(true).create_new(true);
        #[cfg(unix)]
        options.mode(0o600);
        let mut file = options.open(&temporary).await?;
        file.write_all(&bytes).await?;
        file.sync_all().await?;
        drop(file);
        tokio::fs::rename(&temporary, &config.session_path).await
    }
    .await;
    if result.is_err() {
        let _ = tokio::fs::remove_file(&temporary).await;
    }
    result.map_err(Error::Storage)
}

pub(crate) async fn remove(config: &Config) -> Result<(), Error> {
    match tokio::fs::remove_file(&config.session_path).await {
        Ok(()) => Ok(()),
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => Ok(()),
        Err(error) => Err(error.into()),
    }
}
