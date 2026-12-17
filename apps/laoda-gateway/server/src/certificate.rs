use std::{fmt, sync::Arc};

use anyhow::{Context, Result, ensure};
use arc_swap::ArcSwap;
use laoda_gateway_protocol::provider;
use rustls::{
    pki_types::{CertificateDer, PrivateKeyDer, pem::PemObject},
    server::{ClientHello, ResolvesServerCert},
    sign::CertifiedKey,
};
use x509_parser::prelude::{GeneralName, parse_x509_certificate};

/// Both rustls configurations consult the same key when starting a handshake.
/// Already established sessions never need to be replaced.
pub struct Certificates(ArcSwap<CertifiedKey>);

impl Certificates {
    pub fn new(key: CertifiedKey) -> Arc<Self> {
        Arc::new(Self(ArcSwap::from_pointee(key)))
    }

    pub fn replace(&self, key: CertifiedKey) {
        self.0.store(Arc::new(key));
    }
}

impl fmt::Debug for Certificates {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("Certificates")
    }
}

impl ResolvesServerCert for Certificates {
    fn resolve(&self, _: ClientHello<'_>) -> Option<Arc<CertifiedKey>> {
        Some(self.0.load_full())
    }
}

pub fn parse(chain: &[u8], key: &[u8]) -> Result<CertifiedKey> {
    let chain = CertificateDer::pem_slice_iter(chain).collect::<Result<Vec<_>, _>>()?;
    ensure!(!chain.is_empty(), "empty certificate chain");
    let key = CertifiedKey::from_der(chain, PrivateKeyDer::from_pem_slice(key)?, &provider())?;
    key.keys_match()?;
    Ok(key)
}

pub fn renewal_time(key: &CertifiedKey, domain: &str, now: i64) -> Result<i64> {
    let (_, leaf) =
        parse_x509_certificate(&key.cert[0]).map_err(|_| anyhow::anyhow!("invalid certificate"))?;
    let names = leaf
        .subject_alternative_name()?
        .context("missing subject alternative names")?;
    let expected = format!("*.{domain}");
    ensure!(
        names.value.general_names.iter().any(
            |name| matches!(name, GeneralName::DNSName(dns) if dns.eq_ignore_ascii_case(&expected))
        ),
        "certificate does not cover {expected}"
    );
    let start = leaf.validity.not_before.timestamp();
    let end = leaf.validity.not_after.timestamp();
    ensure!(
        (start..end).contains(&now),
        "certificate is outside its validity period"
    );
    let lifetime = end - start;
    Ok(end - lifetime / if lifetime < 10 * 86400 { 2 } else { 3 })
}
