use std::{fmt, sync::Arc};

use crate::provider;
use anyhow::{Context, Result, ensure};
use arc_swap::ArcSwapOption;
use rustls::{
    pki_types::{CertificateDer, PrivateKeyDer, pem::PemObject},
    server::{ClientHello, ResolvesServerCert},
    sign::CertifiedKey,
};
use x509_parser::prelude::{GeneralName, parse_x509_certificate};

/// The HTTPS listener consults the current key when starting a handshake.
/// Already established sessions never need to be replaced.
pub struct Certificates {
    active: ArcSwapOption<CertifiedKey>,
    local: Option<(Arc<CertifiedKey>, Option<String>)>,
}

impl Certificates {
    pub fn new(key: CertifiedKey) -> Arc<Self> {
        Arc::new(Self {
            active: ArcSwapOption::from_pointee(key),
            local: None,
        })
    }

    pub fn with_local(key: CertifiedKey, local_host: Option<String>) -> Arc<Self> {
        let key = Arc::new(key);
        Arc::new(Self {
            active: ArcSwapOption::empty(),
            local: Some((key, local_host)),
        })
    }

    pub fn replace(&self, key: CertifiedKey) {
        self.active.store(Some(Arc::new(key)));
    }

    fn for_name(&self, name: Option<&str>) -> Option<Arc<CertifiedKey>> {
        if let Some((key, host)) = &self.local
            && name.is_none_or(|name| {
                name.eq_ignore_ascii_case("localhost")
                    || host
                        .as_deref()
                        .is_some_and(|host| name.eq_ignore_ascii_case(host))
            })
        {
            return Some(key.clone());
        }
        self.active.load_full()
    }
}

impl fmt::Debug for Certificates {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("Certificates")
    }
}

impl ResolvesServerCert for Certificates {
    fn resolve(&self, hello: ClientHello<'_>) -> Option<Arc<CertifiedKey>> {
        self.for_name(hello.server_name())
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

#[cfg(test)]
mod tests {
    use super::*;

    fn test_key(name: &str) -> CertifiedKey {
        let generated = rcgen::generate_simple_self_signed(vec![name.to_owned()]).unwrap();
        parse(
            generated.cert.pem().as_bytes(),
            generated.signing_key.serialize_pem().as_bytes(),
        )
        .unwrap()
    }

    #[test]
    fn local_certificate_is_available_before_and_after_public_issuance() {
        let local = test_key("desk.local");
        let local_chain = local.cert.clone();
        let certs = Certificates::with_local(local, Some("desk.local".into()));
        let assert_local = || {
            for host in [None, Some("localhost"), Some("DESK.local")] {
                assert_eq!(certs.for_name(host).unwrap().cert, local_chain);
            }
        };
        assert_local();
        assert!(certs.for_name(Some("hub.example.test")).is_none());
        let public = test_key("*.example.test");
        let public_chain = public.cert.clone();
        certs.replace(public);
        assert_eq!(
            certs.for_name(Some("hub.example.test")).unwrap().cert,
            public_chain
        );
        assert_local();
    }
}
