//! The cryptography amux's connections use.
//!
//! Links between amux hosts, and from a host to the relay, have amux at both
//! ends, so they offer one key exchange and refuse any other: X25519 combined
//! with ML-KEM-768. What was recorded of such a link stays unreadable while
//! either of the two holds. HTTPS to servers amux does not run prefers the
//! same exchange and takes a classical one from a server without it.

use std::sync::{Arc, LazyLock};

use rustls::crypto::{CryptoProvider, aws_lc_rs};

static LINKS: LazyLock<Arc<CryptoProvider>> = LazyLock::new(|| {
    Arc::new(CryptoProvider {
        kx_groups: vec![aws_lc_rs::kx_group::X25519MLKEM768],
        ..aws_lc_rs::default_provider()
    })
});

static HTTPS: LazyLock<rustls::ClientConfig> = LazyLock::new(|| {
    rustls::ClientConfig::builder_with_provider(Arc::new(aws_lc_rs::default_provider()))
        .with_safe_default_protocol_versions()
        .expect("the provider has cipher suites for TLS 1.2 and 1.3")
        .with_root_certificates(rustls::RootCertStore::from_iter(
            webpki_roots::TLS_SERVER_ROOTS.iter().cloned(),
        ))
        .with_no_client_auth()
});

/// The provider for every link, where amux is at both ends.
pub fn links() -> Arc<CryptoProvider> {
    LINKS.clone()
}

/// An HTTPS client to build on. Every client starts here: reqwest is built
/// with no provider of its own, and panics making a client without one.
pub fn https() -> reqwest::ClientBuilder {
    reqwest::Client::builder().use_preconfigured_tls(HTTPS.clone())
}

#[cfg(test)]
mod tests {
    use rustls::NamedGroup;

    #[test]
    fn a_link_offers_only_the_hybrid_key_exchange() {
        let groups: Vec<_> = super::links().kx_groups.iter().map(|g| g.name()).collect();
        assert_eq!(groups, [NamedGroup::X25519MLKEM768]);
    }

    #[test]
    fn https_offers_the_hybrid_key_exchange_first() {
        let groups = &super::HTTPS.crypto_provider().kx_groups;
        assert_eq!(groups[0].name(), NamedGroup::X25519MLKEM768);
        assert!(groups.len() > 1);
    }

    #[test]
    fn an_https_client_builds() {
        super::https().build().unwrap();
    }
}
