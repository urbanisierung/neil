//! TLS for neil's HTTPS clients (updater, anu, plugin broker).
//!
//! reqwest is built with `rustls-no-provider` and gets this config through
//! `ClientBuilder::tls_backend_preconfigured`. It is what reqwest 0.12 `rustls-tls` built: rustls
//! on **ring**, the bundled Mozilla roots (`webpki-roots`, not the OS store), TLS 1.2 and 1.3,
//! HTTP/1.1 ALPN. One crypto library in the binary.

use std::sync::Arc;

/// A fresh client config. Cheap: call once per client.
#[allow(deprecated)] // ring provider lacks PQ kx; intentional until rustls PQ provider is adopted
pub fn client_config() -> rustls::ClientConfig {
    let roots = rustls::RootCertStore {
        roots: webpki_roots::TLS_SERVER_ROOTS.to_vec(),
    };
    let mut c = rustls::ClientConfig::builder_with_provider(Arc::new(
        rustls::crypto::ring::default_provider(),
    ))
    .with_protocol_versions(rustls::DEFAULT_VERSIONS)
    // ring supports both default versions; the error arm is unreachable.
    .unwrap_or_else(|_| unreachable!("ring supports TLS 1.2 and 1.3"))
    .with_root_certificates(roots)
    .with_no_client_auth();
    c.alpn_protocols = vec![b"http/1.1".to_vec()];
    c
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn ring_mozilla_roots_http1() {
        let c = client_config();
        assert_eq!(c.alpn_protocols, vec![b"http/1.1".to_vec()]);
        assert!(c.crypto_provider().cipher_suites.len() >= 6);
        assert!(!webpki_roots::TLS_SERVER_ROOTS.is_empty());
    }
}
