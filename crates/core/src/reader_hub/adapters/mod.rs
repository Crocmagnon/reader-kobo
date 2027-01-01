//! What the domain talks to: the server's JSON, the state file, Plato's EPUB engine.
//! Adapters depend on the domain, never on each other.

pub mod epub;
pub mod firmware;
pub mod package;
pub mod plato;
pub mod store;
pub mod wire;

use std::sync::Arc;

/// HTTPS with ring and the certificate authorities built into the binary: the e-reader has no
/// store of its own, which is what reqwest would read.
fn http_client() -> reqwest::blocking::ClientBuilder {
    let roots = rustls::RootCertStore {
        roots: webpki_roots::TLS_SERVER_ROOTS.to_vec(),
    };
    let provider = Arc::new(rustls::crypto::ring::default_provider());
    let mut tls = rustls::ClientConfig::builder_with_provider(provider)
        .with_safe_default_protocol_versions()
        .expect("ring supports the default TLS versions")
        .with_root_certificates(roots)
        .with_no_client_auth();
    tls.alpn_protocols = vec![b"http/1.1".to_vec()];
    reqwest::blocking::Client::builder().tls_backend_preconfigured(tls)
}
