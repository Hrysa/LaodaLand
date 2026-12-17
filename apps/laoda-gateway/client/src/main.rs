use anyhow::{Context, Result};
use clap::{Parser, Subcommand};
use laoda_gateway_client::{Client, Kind};
use std::{path::PathBuf, time::Duration};

#[derive(Parser)]
#[command(
    version,
    about = "Expose a local service through Laoda Gateway. Set LAODA_GATEWAY_TOKEN first."
)]
struct Args {
    /// Gateway DNS name, optionally followed by :port (default 443/UDP).
    #[arg(long)]
    server: String,
    /// Additional trusted CA certificates (PEM).
    #[arg(long)]
    ca: Option<PathBuf>,
    /// Retry after a disconnect. Print the address after each registration.
    #[arg(long)]
    reconnect: bool,
    /// Keep the public endpoint closed until enabled in the dashboard, including after reconnect.
    #[arg(long, global = true)]
    disabled: bool,
    #[command(subcommand)]
    command: Command,
}

#[derive(Subcommand)]
enum Command {
    /// Assign an HTTPS URL to a plain HTTP service.
    Http {
        target: String,
        /// Require visitors to sign in with a Gateway account.
        #[arg(long)]
        auth: bool,
        /// Request a subdomain (e.g. app or app.tunnel.example.com). Defaults to random.
        #[arg(long)]
        domain: Option<String>,
    },
    /// Assign a public TCP port to a TCP service.
    Tcp { target: String },
}

#[tokio::main]
async fn main() -> Result<()> {
    let args = Args::parse();
    let token = std::env::var("LAODA_GATEWAY_TOKEN").context("set LAODA_GATEWAY_TOKEN")?;
    let mut client = Client::new(&args.server, token)?.with_start_disabled(args.disabled);
    if let Some(path) = args.ca {
        client = client.with_ca_pem(&std::fs::read(path)?)?;
    }
    let open = || async {
        match &args.command {
            Command::Http {
                target,
                auth,
                domain: Some(domain),
            } => client.open_http_with_domain(target, domain, *auth).await,
            Command::Http {
                target,
                auth,
                domain: None,
            } => client.open_http(target, *auth).await,
            Command::Tcp { target } => client.open(Kind::Tcp, target).await,
        }
    };
    let mut tunnel = open().await?;
    loop {
        println!("{}", tunnel.public_addr());
        tokio::select! {
            result = tokio::signal::ctrl_c() => {
                tunnel.close().await;
                return Ok(result?);
            }
            reason = tunnel.closed() => {
                if matches!(&reason, quinn::ConnectionError::ApplicationClosed(e) if e.error_code == laoda_gateway_protocol::ADMIN_DISCONNECT.into()) {
                    eprintln!("Tunnel disconnected by administrator");
                    return Ok(());
                }
                if !args.reconnect {
                    anyhow::bail!("tunnel disconnected: {reason}");
                }
                eprintln!("tunnel disconnected: {reason}");
            }
        }
        drop(tunnel);
        let mut delay = 1;
        tunnel = loop {
            tokio::select! {
                result = tokio::signal::ctrl_c() => return Ok(result?),
                result = async {
                    tokio::time::sleep(Duration::from_secs(delay)).await;
                    open().await
                } => match result {
                    Ok(tunnel) => break tunnel,
                    Err(error) => eprintln!("reconnect failed: {error:#}"),
                }
            }
            delay = (delay * 2).min(30);
        };
    }
}
