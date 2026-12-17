use std::{net::IpAddr, time::Duration};

use anyhow::{Context, Result, ensure};
use reqwest::{Client, RequestBuilder};

pub(super) async fn discover(listen: IpAddr) -> Result<IpAddr> {
    let url = if listen.is_ipv4() {
        "https://api-ipv4.ip.sb/ip"
    } else {
        "https://api-ipv6.ip.sb/ip"
    };
    // Use a separate client so the IP service sees this host's egress address
    // and never receives any Cloudflare credentials.
    let client = Client::builder()
        .no_proxy()
        .https_only(true)
        .redirect(reqwest::redirect::Policy::none())
        .local_address(listen)
        .timeout(Duration::from_secs(10))
        .build()?;
    fetch(client.get(url), listen.is_ipv4()).await
}

pub(super) async fn fetch(request: RequestBuilder, ipv4: bool) -> Result<IpAddr> {
    let mut response = request
        .header(
            "User-Agent",
            concat!("laoda-gateway/", env!("CARGO_PKG_VERSION")),
        )
        .send()
        .await?;
    ensure!(
        response.status().is_success(),
        "ip.sb HTTP {}",
        response.status()
    );
    let mut bytes = Vec::new();
    while let Some(chunk) = response.chunk().await? {
        ensure!(
            bytes.len() + chunk.len() <= 128,
            "unexpected ip.sb response length"
        );
        bytes.extend_from_slice(&chunk);
    }
    let ip: IpAddr = std::str::from_utf8(&bytes)?
        .trim()
        .parse()
        .context("invalid ip.sb response")?;
    ensure!(
        ip.is_ipv4() == ipv4 && is_public(ip),
        "ip.sb returned an unusable address: {ip}"
    );
    Ok(ip)
}

fn is_public(ip: IpAddr) -> bool {
    match ip {
        IpAddr::V4(addr) => {
            !addr.is_private()
                && !addr.is_documentation()
                && !addr.is_loopback()
                && !addr.is_link_local()
                && !matches!(
                    addr.octets(),
                    [0 | 224..=255, ..]
                        | [100, 64..=127, ..]
                        | [198, 18..=19, ..]
                        | [192, 0, 0, _]
                        | [192, 88, 99, _]
                )
        }
        IpAddr::V6(addr) => {
            // Global unicast only, excluding documentation and benchmark ranges.
            matches!(addr.segments()[0], 0x2000..=0x3fff)
                && !matches!(
                    addr.segments(),
                    [0x2001, 0xdb8, ..] | [0x2001, 2, 0, ..] | [0x3fff, 0..=0xfff, ..]
                )
        }
    }
}
