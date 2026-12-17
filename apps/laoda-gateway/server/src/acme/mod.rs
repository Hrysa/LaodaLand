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

use crate::certificate::{self, Certificates};
use cloudflare::Cloudflare;

pub struct Manager {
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

    pub async fn initial(&self) -> Result<(CertifiedKey, i64)> {
        if let Some(pem) = read(&self.state.join("bundle.pem"))? {
            match self.validate(&pem) {
                Ok(cached) => return Ok(cached),
                Err(e) => eprintln!("Cannot use cached certificate: {e:#}"),
            }
        }
        Ok(self.obtain().await)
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

    pub async fn run(&self, certificates: Arc<Certificates>, mut renew_at: i64) {
        loop {
            if let Err(e) = self.cleanup().await {
                eprintln!("Pending DNS challenge cleanup failed: {e:#}");
            }
            let remaining = renew_at.saturating_sub(now());
            if remaining > 0 {
                sleep(Duration::from_secs(remaining.min(3600) as u64)).await;
                continue;
            }
            let (next, next_renewal) = self.obtain().await;
            certificates.replace(next);
            renew_at = next_renewal;
            eprintln!("Renewed HTTPS and QUIC certificate for *.{}", self.domain);
        }
    }

    async fn obtain(&self) -> (CertifiedKey, i64) {
        let mut delay = 60;
        loop {
            eprintln!(
                "Requesting *.{} via ACME DNS-01 ({})",
                self.domain, self.directory
            );
            match self.issue().await {
                Ok(certificate) => return certificate,
                Err(e) => eprintln!("ACME error: {e:#}. Retrying in {delay}s"),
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
        self.cleanup()
            .await
            .context("cleaning up previous challenge")?;
        let order = timeout(Duration::from_secs(420), self.order()).await;
        // Also clean up if ACME rejected the validation or the order timed out.
        if let Err(e) = self.cleanup().await {
            eprintln!("Failed to remove ACME TXT, will retry: {e:#}");
        }
        let pem = order.context("ACME order timed out")??;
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
        let account = self.account().await.context("loading ACME account")?;
        let wildcard = format!("*.{}", self.domain);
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
                let id = self
                    .dns
                    .create(&self.domain, &challenge.key_authorization().dns_value())
                    .await?;
                if let Err(error) = save(&self.state.join("pending-txt"), id.as_bytes()) {
                    self.dns.delete(&id).await?;
                    return Err(error);
                }
                sleep(self.propagation).await;
                challenge.set_ready().await?;
            }
            status => anyhow::bail!("unexpected authorization status: {status:?}"),
        }
        let retries = RetryPolicy::default().timeout(Duration::from_secs(120));
        ensure!(
            order.poll_ready(&retries).await? == OrderStatus::Ready,
            "ACME validation failed"
        );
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
