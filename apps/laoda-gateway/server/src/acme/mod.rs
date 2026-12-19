mod cloudflare;
mod public_ip;
#[cfg(test)]
mod tests;

use anyhow::{Context, Result, ensure};
use instant_acme::{
    Account, AuthorizationStatus, ChallengeType, Identifier, LetsEncrypt, NewAccount, NewOrder,
    OrderStatus, RetryPolicy,
};
use rustls::sign::CertifiedKey;
use std::{
    fs::{self, File},
    io::{ErrorKind, Write},
    path::{Path, PathBuf},
    sync::Arc,
    time::{Duration, SystemTime, UNIX_EPOCH},
};
use tempfile::NamedTempFile;
use tokio::time::{sleep, timeout};

use crate::{
    certificate::{self, Certificates},
    status::{Monitor, report},
};
use cloudflare::Cloudflare;

pub struct Manager {
    pub(crate) monitor: Option<Monitor>,
    domain: String,
    email: String,
    directory: String,
    dns: Cloudflare,
    state: PathBuf,
    propagation: Duration,
    _lock: File,
    #[cfg(test)]
    test_root: Option<PathBuf>,
}

impl Manager {
    pub fn configured(
        domain: &str,
        email: String,
        dir: PathBuf,
        zone: String,
        token: String,
    ) -> Result<Self> {
        Self::open(domain, email, dir, false, Cloudflare::new(zone, token)?)
    }
    pub fn new(domain: &str, email: String, dir: PathBuf, staging: bool) -> Result<Self> {
        Self::open(domain, email, dir, staging, Cloudflare::from_env()?)
    }

    fn open(
        domain: &str,
        email: String,
        dir: PathBuf,
        staging: bool,
        dns: Cloudflare,
    ) -> Result<Self> {
        ensure!(
            email
                .split_once('@')
                .is_some_and(|(a, b)| !a.is_empty() && !b.is_empty())
                && !email.contains(char::is_whitespace),
            "invalid --acme-email"
        );
        let (env, ca) = if staging {
            ("staging", LetsEncrypt::Staging)
        } else {
            ("production", LetsEncrypt::Production)
        };
        let state = dir.join(env).join(domain);
        let mut dirs = fs::DirBuilder::new();
        #[cfg(unix)]
        {
            use std::os::unix::fs::DirBuilderExt;
            dirs.mode(0o700);
        }
        dirs.recursive(true)
            .create(&state)
            .context("creating ACME state directory")?;
        let lock = File::create(state.join("manager.lock"))?;
        lock.try_lock().context("ACME state is already in use")?;
        Ok(Self {
            monitor: None,
            domain: domain.into(),
            email,
            directory: ca.url().into(),
            dns,
            state,
            _lock: lock,
            propagation: Duration::from_secs(60),
            #[cfg(test)]
            test_root: None,
        })
    }

    pub fn cached(&self) -> Result<Option<(CertifiedKey, i64)>> {
        if let Some(pem) = read(&self.state.join("bundle.pem"))? {
            match self.validate(&pem) {
                Ok(cached) => return Ok(Some(cached)),
                Err(_) => self.progress(
                    "cache_invalid",
                    "working",
                    "缓存证书无效或过期，需要重新申请",
                ),
            }
        }
        Ok(None)
    }

    pub async fn initial(&self) -> Result<(CertifiedKey, i64)> {
        match self.cached()? {
            Some(cached) => {
                self.progress("cached", "success", "已加载缓存的正式证书");
                Ok(cached)
            }
            None => {
                let issued = self.obtain(false).await;
                self.progress("issued", "success", "正式证书已获取并保存");
                Ok(issued)
            }
        }
    }

    pub async fn sync_dns(&self, listen: std::net::IpAddr) {
        for delay in [0, 10, 60] {
            sleep(Duration::from_secs(delay)).await;
            let result = async {
                let ip = public_ip::discover(listen)
                    .await
                    .context("querying ip.sb")?;
                self.dns.sync(&self.domain, ip).await
            }
            .await;
            match result {
                Ok(()) => return,
                Err(e) => eprintln!("Startup DNS sync failed: {e:#}"),
            }
        }
        eprintln!(
            "DNS sync stopped after three attempts. Check Cloudflare records for {}.",
            self.domain
        );
    }

    pub async fn run(&self, certificates: Arc<Certificates>, renew_at: Option<i64>) {
        let mut has_certificate = renew_at.is_some();
        let mut renew_at = renew_at.unwrap_or_else(now);
        loop {
            if let Err(e) = self.cleanup().await {
                eprintln!("Pending DNS challenge cleanup failed: {e:#}");
            }
            let remaining = renew_at.saturating_sub(now());
            if remaining > 0 {
                sleep(Duration::from_secs(remaining.min(3600) as u64)).await;
                continue;
            }
            let (next, next_renewal) = self.obtain(has_certificate).await;
            certificates.replace(next);
            renew_at = next_renewal;
            let message = if has_certificate {
                "正式证书续期成功，已启用"
            } else {
                "正式证书签发成功，已启用"
            };
            self.progress("activated", "success", message);
            has_certificate = true;
        }
    }

    fn progress(&self, stage: &'static str, state: &'static str, message: impl Into<String>) {
        report(self.monitor.as_ref(), "certificate", stage, state, message);
    }

    async fn obtain(&self, renewing: bool) -> (CertifiedKey, i64) {
        let mut delay = 60;
        let action = if renewing { "续期" } else { "签发" };
        loop {
            self.progress(
                "request",
                "working",
                format!("开始{action} *.{} 的正式证书（DNS-01）", self.domain),
            );
            match self.issue().await {
                Ok(certificate) => return certificate,
                Err(error) => {
                    let stage = self
                        .monitor
                        .as_ref()
                        .map(|monitor| monitor.borrow().certificate.message.clone())
                        .unwrap_or_else(|| "ACME 请求".into());
                    let reason = failure_reason(&error);
                    self.progress(
                        "retry",
                        "error",
                        format!("证书{action}失败：{stage} — {reason}。{delay} 秒后重试"),
                    );
                }
            }
            sleep(Duration::from_secs(delay)).await;
            delay = (delay * 5).min(21600);
        }
    }

    fn validate(&self, pem: &[u8]) -> Result<(CertifiedKey, i64)> {
        let key = certificate::parse(pem, pem)?;
        let renew_at = certificate::renewal_time(&key, &self.domain, now())?;
        Ok((key, renew_at))
    }

    async fn issue(&self) -> Result<(CertifiedKey, i64)> {
        self.progress("cleanup", "working", "正在检查上次 DNS 验证记录");
        self.cleanup()
            .await
            .context("cleaning up previous challenge")?;
        let order = timeout(Duration::from_secs(420), self.order()).await;
        // Also clean up if ACME rejected the validation or the order timed out.
        if let Err(e) = self.cleanup().await {
            eprintln!("Failed to remove ACME TXT, will retry: {e:#}");
        }
        let pem = order.context("ACME order timed out")??;
        self.progress("save", "working", "正在校验并保存正式证书");
        let (key, renew_at) = self.validate(pem.as_bytes())?;
        ensure!(renew_at > now(), "new certificate already needs renewal");
        // Commit the matched pair as one file before exposing it to either listener.
        save(&self.state.join("bundle.pem"), pem.as_bytes())?;
        Ok((key, renew_at))
    }

    async fn account(&self) -> Result<Account> {
        #[cfg(test)]
        let builder = match &self.test_root {
            Some(path) => Account::builder_with_root(path)?,
            None => Account::builder()?,
        };
        #[cfg(not(test))]
        let builder = Account::builder()?;
        let path = self.state.join("account.json");
        if let Some(data) = read(&path)? {
            return Ok(builder
                .from_credentials(serde_json::from_slice(&data)?)
                .await?);
        }
        let (account, credentials) = builder
            .create(
                &NewAccount {
                    contact: &[&format!("mailto:{}", self.email)],
                    terms_of_service_agreed: true,
                    only_return_existing: false,
                },
                self.directory.clone(),
                None,
            )
            .await?;
        save(&path, &serde_json::to_vec(&credentials)?)?;
        Ok(account)
    }

    async fn order(&self) -> Result<String> {
        self.progress("account", "working", "正在查询 ACME 账号");
        let account = self.account().await.context("loading ACME account")?;
        let wildcard = format!("*.{}", self.domain);
        self.progress("order", "working", "正在创建 ACME 证书订单并查询授权");
        let mut order = account
            .new_order(&NewOrder::new(&[Identifier::Dns(wildcard.clone())]))
            .await?;
        ensure!(
            order.state().authorizations.len() == 1,
            "expected one wildcard authorization"
        );
        let mut authorizations = order.authorizations();
        let mut auth = authorizations
            .next()
            .await
            .context("missing authorization")??;
        ensure!(
            auth.identifier().to_string() == wildcard,
            "unexpected ACME identifier"
        );
        match auth.status {
            AuthorizationStatus::Valid => {}
            AuthorizationStatus::Pending => {
                let mut challenge = auth
                    .challenge(ChallengeType::Dns01)
                    .context("DNS-01 unavailable")?;
                self.progress("txt", "working", "正在通过 Cloudflare 写入 DNS 验证记录");
                let id = self
                    .dns
                    .create(&self.domain, &challenge.key_authorization().dns_value())
                    .await?;
                if let Err(error) = save(&self.state.join("pending-txt"), id.as_bytes()) {
                    self.dns.delete(&id).await?;
                    return Err(error);
                }
                self.progress(
                    "propagation",
                    "working",
                    format!(
                        "DNS 验证记录已写入，等待传播（{} 秒）",
                        self.propagation.as_secs()
                    ),
                );
                sleep(self.propagation).await;
                self.progress("validation", "working", "正在等待证书机构完成 DNS 验证");
                challenge.set_ready().await?;
            }
            status => anyhow::bail!("unexpected authorization status: {status:?}"),
        }
        let retries = RetryPolicy::default().timeout(Duration::from_secs(120));
        ensure!(
            order.poll_ready(&retries).await? == OrderStatus::Ready,
            "ACME validation failed"
        );
        self.progress("download", "working", "DNS 验证通过，正在获取正式证书");
        let private_key = order.finalize().await?;
        let chain = order.poll_certificate(&retries).await?;
        Ok(format!("{chain}\n{private_key}"))
    }

    async fn cleanup(&self) -> Result<()> {
        let path = self.state.join("pending-txt");
        if let Some(id) = read(&path)? {
            self.dns.delete(std::str::from_utf8(&id)?).await?;
            fs::remove_file(path)?;
        }
        Ok(())
    }
}

// Upstream responses can contain arbitrary text. Only expose fixed categories and numeric codes.
fn failure_reason(error: &anyhow::Error) -> String {
    for cause in error.chain() {
        if let Some(error) = cause.downcast_ref::<cloudflare::ApiFailure>() {
            return error.to_string();
        }
        if cause.is::<tokio::time::error::Elapsed>()
            || cause
                .downcast_ref::<reqwest::Error>()
                .is_some_and(reqwest::Error::is_timeout)
        {
            return "请求超时".into();
        }
        if let Some(error) = cause.downcast_ref::<instant_acme::Error>() {
            return match error {
                instant_acme::Error::Timeout(_) => "等待 ACME 响应超时".into(),
                instant_acme::Error::Api(problem) => {
                    let detail = match problem.r#type.as_deref() {
                        Some("urn:ietf:params:acme:error:rateLimited") => "ACME 请求达到限额",
                        Some("urn:ietf:params:acme:error:dns") => "ACME 无法验证 DNS 记录",
                        Some("urn:ietf:params:acme:error:unauthorized") => {
                            "ACME 授权失败，请检查 DNS 记录"
                        }
                        Some("urn:ietf:params:acme:error:caa") => "域名 CAA 记录不允许签发",
                        _ => "ACME 拒绝请求",
                    };
                    problem
                        .status
                        .map_or_else(|| detail.into(), |code| format!("{detail}（HTTP {code}）"))
                }
                instant_acme::Error::Http(_) | instant_acme::Error::Hyper(_) => {
                    "无法完成 ACME 网络请求".into()
                }
                _ => "ACME 请求失败".into(),
            };
        }
    }
    "请检查 DNS 设置、网络连接或证书目录权限".into()
}

fn now() -> i64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap_or_default()
        .as_secs() as i64
}

fn read(path: &Path) -> Result<Option<Vec<u8>>> {
    match fs::read(path) {
        Ok(data) => Ok(Some(data)),
        Err(e) if e.kind() == ErrorKind::NotFound => Ok(None),
        Err(e) => Err(e.into()),
    }
}

fn save(path: &Path, data: &[u8]) -> Result<()> {
    let mut tmp = NamedTempFile::new_in(path.parent().context("missing state directory")?)?;
    tmp.write_all(data)?;
    tmp.as_file().sync_all()?;
    tmp.persist(path)?;
    Ok(())
}
