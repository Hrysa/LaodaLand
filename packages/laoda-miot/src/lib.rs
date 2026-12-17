//! Independent MIoT wire client. No Home Assistant runtime or Python dependency.
//! Credentials and endpoint access must belong to the deploying application.

mod client;
mod config;
mod models;
mod storage;

pub use client::MiotClient;
pub use config::{Config, Region};
pub use models::*;

#[derive(Debug, thiserror::Error)]
pub enum Error {
    #[error("配置无效：{0}")]
    Configuration(&'static str),
    #[error("尚未登录米家")]
    NotAuthenticated,
    #[error("登录状态不匹配、已使用或已过期")]
    InvalidState,
    #[error("米家授权已失效，请重新登录")]
    Unauthorized,
    #[error("米家请求超时；写入操作的执行结果可能未知，请先读取状态")]
    Timeout,
    #[error("米家网络请求失败")]
    Transport,
    #[error("米家返回 HTTP {0}")]
    Http(u16),
    #[error("米家返回错误码 {0}")]
    Cloud(i64),
    #[error("米家令牌交换被拒绝（云端码 {code}，授权码 {reason:?}）")]
    OAuthRejected { code: i64, reason: Option<i64> },
    #[error("米家响应无效：{0}")]
    Protocol(&'static str),
    #[error("请求参数无效：{0}")]
    InvalidInput(&'static str),
    #[error("会话文件操作失败：{0}")]
    Storage(#[from] std::io::Error),
    #[error("无法生成安全随机数")]
    Random,
}

impl From<reqwest::Error> for Error {
    fn from(error: reqwest::Error) -> Self {
        // reqwest errors can contain an OAuth code/refresh token in the URL.
        // Deliberately discard URL and server response text.
        if error.is_timeout() {
            Self::Timeout
        } else {
            Self::Transport
        }
    }
}

pub(crate) fn random_id() -> Result<String, Error> {
    let mut bytes = [0u8; 32];
    getrandom::fill(&mut bytes).map_err(|_| Error::Random)?;
    Ok(bytes.iter().map(|byte| format!("{byte:02x}")).collect())
}

pub(crate) fn now() -> u64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .unwrap_or_default()
        .as_secs()
}
