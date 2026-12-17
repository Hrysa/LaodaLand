mod acme;
mod auth;
mod certificate;
mod gateway;
mod http;
mod portal;

#[cfg(test)]
mod tests;

use anyhow::{Context, Result, ensure};
use certificate::Certificates;
use clap::Parser;
use gateway::Gateway;
use rustls::pki_types::DnsName;
use std::{net::SocketAddr, ops::RangeInclusive, path::PathBuf};

#[derive(Parser)]
#[command(
    version,
    about = "Laoda Gateway HTTPS/TCP tunnel server. Set LAODA_GATEWAY_TOKEN first."
)]
struct Args {
    /// Wildcard DNS suffix, e.g. tunnels.example.com (no *. prefix).
    #[arg(long)]
    domain: String,
    /// Address for HTTPS (TCP) and client connections (QUIC/UDP).
    #[arg(long, default_value = "0.0.0.0:443")]
    listen: SocketAddr,
    /// Use an existing PEM certificate chain for *.DOMAIN.
    #[arg(long, requires = "key", required_unless_present = "acme_email")]
    cert: Option<PathBuf>,
    /// PEM private key for --cert.
    #[arg(long, requires = "cert")]
    key: Option<PathBuf>,
    /// Enable Let's Encrypt via Cloudflare DNS-01 (CF_ZONE_ID and CF_DNS_API_TOKEN).
    #[arg(long, conflicts_with_all = ["cert","key"], requires = "agree_tos")]
    acme_email: Option<String>,
    /// Accept Let's Encrypt's Subscriber Agreement.
    #[arg(long, requires = "acme_email")]
    agree_tos: bool,
    /// Persistent private directory for ACME account, key and certificate.
    #[arg(long, requires = "acme_email")]
    acme_dir: Option<PathBuf>,
    /// Use Let's Encrypt staging with separate state and untrusted test certificates.
    #[arg(long, requires = "acme_email")]
    acme_staging: bool,
    /// Keep existing DNS routing (production ACME normally syncs addresses on startup).
    #[arg(long, requires = "acme_email")]
    no_dns_sync: bool,
    /// SQLite account database. Bootstrap once with LAODA_GATEWAY_ADMIN_PASSWORD.
    #[arg(long)]
    accounts: Option<PathBuf>,
    /// Inclusive public TCP port range.
    #[arg(long, default_value = "20000-29999", value_parser = port_range)]
    tcp_ports: RangeInclusive<u16>,
}

fn port_range(value: &str) -> Result<RangeInclusive<u16>, String> {
    let Some((start, end)) = value
        .split_once('-')
        .and_then(|(a, b)| Some((a.parse::<u16>().ok()?, b.parse::<u16>().ok()?)))
        .filter(|&(a, b)| a > 0 && a <= b)
    else {
        return Err("expected START-END within 1..=65535".into());
    };
    Ok(start..=end)
}

#[tokio::main]
async fn main() -> Result<()> {
    let _ = (*laoda_gateway_protocol::provider())
        .clone()
        .install_default();
    let args = Args::parse();
    let token = std::env::var("LAODA_GATEWAY_TOKEN").context("set LAODA_GATEWAY_TOKEN")?;
    laoda_gateway_protocol::validate_token(&token)?;
    let domain = args.domain.to_ascii_lowercase();
    ensure!(
        DnsName::try_from(format!("{}.{}", "a".repeat(24), domain)).is_ok()
            && !domain.ends_with('.')
            && !domain.contains('_'),
        "invalid wildcard domain"
    );
    let data_dir = laoda_paths::file("gateway")?;
    laoda_paths::ensure_private_dir(&laoda_paths::data_dir()?)?;
    laoda_paths::ensure_private_dir(&data_dir)?;
    let accounts = args
        .accounts
        .unwrap_or_else(|| data_dir.join("accounts.db"));
    let auth = auth::Auth::open(
        &accounts,
        std::env::var("LAODA_GATEWAY_ADMIN_PASSWORD").ok(),
    )?;
    if auth.is_none() {
        eprintln!(
            "Dashboard and protected tunnels disabled. Set LAODA_GATEWAY_ADMIN_PASSWORD to initialize accounts."
        );
    }
    let (certificates, renewal) = if let Some(email) = args.acme_email {
        let manager = acme::Manager::new(
            &domain,
            email,
            args.acme_dir.unwrap_or_else(|| data_dir.join("acme")),
            args.acme_staging,
        )?;
        let (key, renew_at) = manager.initial().await?;
        (Certificates::new(key), Some((manager, renew_at)))
    } else {
        let chain = std::fs::read(args.cert.context("missing --cert")?)
            .context("reading certificate chain")?;
        let key =
            std::fs::read(args.key.context("missing --key")?).context("reading private key")?;
        (Certificates::new(certificate::parse(&chain, &key)?), None)
    };
    let dashboard = auth.is_some().then(|| format!("gateway.{domain}"));
    let server = Gateway::bind(
        args.listen,
        domain,
        args.tcp_ports,
        token,
        certificates.clone(),
        auth,
    )
    .await?;
    eprintln!("Listening on {} (HTTPS/TCP and QUIC/UDP)", server.addr());
    if let Some(host) = dashboard {
        eprintln!(
            "Dashboard: {}/",
            gateway::https_url(&host, server.addr().port())
        );
    }
    let renew = async {
        if let Some((manager, renew_at)) = renewal {
            let sync = async {
                if !args.no_dns_sync && !args.acme_staging {
                    manager.sync_dns(args.listen.ip()).await;
                }
            };
            tokio::join!(sync, manager.run(certificates, renew_at));
        }
        std::future::pending::<()>().await
    };
    tokio::select! {
        result = server.run() => result,
        _ = renew => unreachable!(),
        result = tokio::signal::ctrl_c() => Ok(result?),
    }
}
