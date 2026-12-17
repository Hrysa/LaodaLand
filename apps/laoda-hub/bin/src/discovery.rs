use std::net::SocketAddr;

use mdns_sd::{ServiceDaemon, ServiceInfo};

pub struct Advertisement(ServiceDaemon, pub String);

impl Advertisement {
    pub fn start(
        address: SocketAddr,
        identity: Option<&str>,
        secure: bool,
    ) -> Result<Option<Self>, Box<dyn std::error::Error>> {
        if address.ip().is_loopback() {
            return Ok(None);
        }
        let mut random = [0u8; 6];
        getrandom::fill(&mut random).map_err(|_| "无法生成中枢发现标识")?;
        let suffix: String = identity
            .map(|value| {
                value
                    .chars()
                    .filter(|character| character.is_ascii_hexdigit())
                    .take(12)
                    .collect()
            })
            .filter(|value: &String| value.len() == 12)
            .unwrap_or_else(|| random.iter().map(|value| format!("{value:02x}")).collect());
        // Installed iPhone apps may have saved this hostname.
        let hostname = format!("laoda-zhongshu-{suffix}.local.");
        let scheme = if secure { "https" } else { "http" };
        let properties = [
            (
                "url",
                format!(
                    "{scheme}://{}:{}",
                    hostname.trim_end_matches('.'),
                    address.port()
                ),
            ),
            ("version", env!("CARGO_PKG_VERSION").to_owned()),
        ];
        let service = ServiceInfo::new(
            "_laoda-hub._tcp.local.",
            "牢大中枢",
            &hostname,
            "",
            address.port(),
            &properties[..],
        )?
        .enable_addr_auto();
        let daemon = ServiceDaemon::new()?;
        daemon.register(service)?;
        Ok(Some(Self(
            daemon,
            hostname.trim_end_matches('.').to_owned(),
        )))
    }
}

impl Drop for Advertisement {
    fn drop(&mut self) {
        let _ = self.0.shutdown();
    }
}
