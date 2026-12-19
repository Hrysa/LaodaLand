use std::{net::IpAddr, time::Duration};

use anyhow::{Context, Result, ensure};
use reqwest::{Client, RequestBuilder};
use serde::{Deserialize, de::DeserializeOwned};
use serde_json::json;

pub(super) struct Cloudflare {
    client: Client,
    records: String,
    token: String,
}

#[derive(Deserialize)]
struct Response<T> {
    success: bool,
    result: Option<T>,
    result_info: Option<Page>,
    #[serde(default)]
    errors: Vec<ErrorCode>,
}

#[derive(Deserialize)]
struct Page {
    total_count: usize,
}

#[derive(Deserialize)]
struct AddressRecord {
    id: String,
    name: String,
    #[serde(rename = "type")]
    kind: String,
    content: String,
    proxied: Option<bool>,
}

#[derive(Deserialize)]
struct ErrorCode {
    code: u32,
}

#[derive(Deserialize)]
struct Record {
    id: String,
}

#[derive(Debug)]
pub(super) struct ApiFailure(reqwest::StatusCode, Vec<u32>);

impl std::fmt::Display for ApiFailure {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(
            f,
            "Cloudflare HTTP {}，错误代码 {:?}",
            self.0.as_u16(),
            self.1
        )
    }
}

impl std::error::Error for ApiFailure {}

impl Cloudflare {
    pub(super) fn from_env() -> Result<Self> {
        let zone = std::env::var("CF_ZONE_ID").context("set CF_ZONE_ID")?;
        let token = std::env::var("CF_DNS_API_TOKEN").context("set CF_DNS_API_TOKEN")?;
        Self::new(zone, token)
    }
    pub(super) fn new(zone: String, token: String) -> Result<Self> {
        ensure!(
            zone.len() == 32 && zone.bytes().all(|b| b.is_ascii_hexdigit()),
            "invalid CF_ZONE_ID"
        );
        ensure!(
            !token.is_empty() && token.bytes().all(|b| b.is_ascii_graphic()),
            "invalid CF_DNS_API_TOKEN"
        );
        let client = Client::builder()
            .redirect(reqwest::redirect::Policy::none())
            .https_only(true)
            .timeout(Duration::from_secs(20))
            .build()?;
        let records = format!("https://api.cloudflare.com/client/v4/zones/{zone}/dns_records");
        Ok(Self {
            client,
            records,
            token,
        })
    }

    #[cfg(test)]
    pub(super) fn test(client: Client, base: &str) -> Self {
        Self {
            client,
            records: format!("{base}/zones/test/dns_records"),
            token: "test-token".into(),
        }
    }

    async fn request<T: DeserializeOwned>(
        &self,
        request: RequestBuilder,
        deleting: bool,
    ) -> Result<Response<T>> {
        let response = request.bearer_auth(&self.token).send().await?;
        let status = response.status();
        let response: Response<T> = response
            .json()
            .await
            .with_context(|| format!("Cloudflare returned HTTP {status}"))?;
        let codes: Vec<_> = response.errors.iter().map(|err| err.code).take(8).collect();
        // Deleting a record again is harmless after a crash between DELETE and clearing the journal.
        if deleting && codes.contains(&81044) {
            return Ok(response);
        }
        if !status.is_success() || !response.success {
            return Err(ApiFailure(status, codes).into());
        }
        Ok(response)
    }

    // Read both names before making changes. An explicit gateway record takes
    // precedence over the wildcard, even when its address is out of date.
    pub(super) async fn sync(&self, domain: &str, ip: IpAddr) -> Result<()> {
        let kind = if ip.is_ipv4() { "A" } else { "AAAA" };
        let mut writes = Vec::new();
        for name in [format!("*.{domain}"), format!("gateway.{domain}")] {
            let query = self
                .client
                .get(&self.records)
                .query(&[("name", name.as_str()), ("per_page", "100")]);
            let response = self.request::<Vec<AddressRecord>>(query, false).await?;
            let records = response.result.context("missing Cloudflare DNS list")?;
            ensure!(
                response
                    .result_info
                    .is_none_or(|p| p.total_count == records.len())
                    && records.len() < 100,
                "incomplete DNS list for {name}"
            );
            let mut current = None;
            for record in records {
                ensure!(
                    record.name.eq_ignore_ascii_case(&name),
                    "unexpected DNS record for {name}"
                );
                ensure!(
                    !matches!(record.kind.as_str(), "CNAME" | "NS"),
                    "conflicting {} for {name}",
                    record.kind
                );
                if record.kind == kind {
                    ensure!(current.is_none(), "multiple {kind} records for {name}");
                    current = Some(record);
                }
            }
            let request = match current {
                None => self.client.post(&self.records).json(&json!({
                    "name": name, "type":kind, "content":ip, "proxied":false, "ttl": 60,
                })),
                Some(record) => {
                    if record.content.parse::<IpAddr>() == Ok(ip) && record.proxied == Some(false) {
                        eprintln!("DNS unchanged: {name} {kind} {ip}");
                        continue;
                    }
                    self.client
                        .patch(self.record_url(&record.id)?)
                        .json(&json!({"content":ip, "proxied":false}))
                }
            };
            writes.push((name, request));
        }
        for (name, request) in writes {
            let written = self
                .request::<AddressRecord>(request, false)
                .await?
                .result
                .context("missing DNS result")?;
            ensure!(
                written.name.eq_ignore_ascii_case(&name)
                    && written.kind == kind
                    && written.content.parse::<IpAddr>() == Ok(ip)
                    && written.proxied == Some(false),
                "unexpected DNS update result for {name}"
            );
            eprintln!("DNS updated: {name} {kind} {ip}");
        }
        Ok(())
    }

    pub(super) async fn create(&self, domain: &str, value: &str) -> Result<String> {
        let request = self.client.post(&self.records).json(&json!({
            "type": "TXT",
            "name": format!("_acme-challenge.{domain}"),
            "content": value,
            "ttl": 60,
        }));
        let record = self
            .request::<Record>(request, false)
            .await?
            .result
            .context("missing Cloudflare record id")?;
        Ok(record.id)
    }

    fn record_url(&self, id: &str) -> Result<String> {
        ensure!(
            !id.is_empty() && id.bytes().all(|b| b.is_ascii_hexdigit()),
            "invalid Cloudflare record ID"
        );
        Ok(format!("{}/{id}", self.records))
    }

    pub(super) async fn delete(&self, id: &str) -> Result<()> {
        self.request::<Record>(self.client.delete(self.record_url(id)?), true)
            .await?;
        Ok(())
    }
}
