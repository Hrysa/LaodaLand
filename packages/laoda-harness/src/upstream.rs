use crate::ModelError;
use reqwest::{Client, Response, Url, header::HeaderMap};
use std::{path::PathBuf, time::Duration};

pub enum Credential {
    ApiKey(String),
    File(PathBuf),
    Anonymous,
}

pub enum Endpoint {
    Models,
    Responses,
}

pub struct Upstream {
    base: Url,
    client: Client,
    auth: Credential,
}

impl Upstream {
    pub fn new(base: &str, auth: Credential) -> Result<Self, ModelError> {
        let base = Url::parse(&format!("{}/", base.trim_end_matches('/')))
            .map_err(|_| ModelError::Protocol)?;
        let local = matches!(base.host_str(), Some("localhost" | "127.0.0.1" | "[::1]"));
        if !(base.scheme() == "https" || (base.scheme() == "http" && local))
            || !base.username().is_empty()
            || base.password().is_some()
            || base.query().is_some()
            || base.fragment().is_some()
        {
            return Err(ModelError::Protocol);
        }
        let client = Client::builder()
            .connect_timeout(Duration::from_secs(10))
            .read_timeout(Duration::from_secs(60))
            .redirect(reqwest::redirect::Policy::none())
            .retry(reqwest::retry::never())
            .build()
            .map_err(|_| ModelError::Transport)?;
        Ok(Self { base, auth, client })
    }

    pub async fn request(
        &self,
        endpoint: Endpoint,
        headers: HeaderMap,
        body: Vec<u8>,
        version: Option<&str>,
    ) -> Result<Response, ModelError> {
        let mut request = match endpoint {
            Endpoint::Models => {
                let mut url = self.base.join("models").map_err(|_| ModelError::Protocol)?;
                if let Some(version) = version {
                    url.query_pairs_mut().append_pair("client_version", version);
                }
                self.client.get(url)
            }
            Endpoint::Responses => self
                .client
                .post(
                    self.base
                        .join("responses")
                        .map_err(|_| ModelError::Protocol)?,
                )
                .header("content-type", "application/json")
                .body(body),
        }
        .headers(headers);
        let file;
        let key = match &self.auth {
            Credential::ApiKey(value) => Some(value.as_str()),
            Credential::File(path) => {
                file = tokio::fs::read_to_string(path)
                    .await
                    .map_err(|_| ModelError::Credential)?;
                Some(file.trim())
            }
            Credential::Anonymous => None,
        };
        if let Some(key) = key {
            if key.is_empty() || key.contains(char::is_whitespace) {
                return Err(ModelError::Credential);
            }
            request = request.bearer_auth(key);
        }
        request.send().await.map_err(|_| ModelError::Transport)
    }
}
