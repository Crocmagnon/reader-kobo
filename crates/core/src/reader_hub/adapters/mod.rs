//! What the domain talks to: the server's JSON, the state file, Plato's EPUB engine.
//! Adapters depend on the domain, never on each other.

pub mod epub;
pub mod firmware;
pub mod package;
pub mod plato;
pub mod store;
pub mod wire;

use std::sync::Arc;
use std::time::Duration;
use ureq::config::{Config, RedirectAuthHeaders};
use ureq::tls::{RootCerts, TlsConfig};
use ureq::unversioned::resolver::{DefaultResolver, ResolvedSocketAddrs, Resolver};
use ureq::unversioned::transport::{ConnectionDetails, Connector, DefaultConnector, NextTimeout};
use ureq::{Agent, Body, Error};

type Response = ureq::http::Response<Body>;

/// HTTPS with ring and the certificate authorities built into the binary: the e-reader has no
/// store of its own. `timeout` bounds each step up to the reply's head, then each read of its
/// body.
fn http_client(timeout: Duration) -> Agent {
    // Deprecated for lacking post-quantum key exchange; its successor, aws-lc-rs, weighs more.
    #[expect(deprecated)]
    let provider = rustls::crypto::ring::default_provider();
    let tls = TlsConfig::builder()
        .root_certs(RootCerts::WebPki)
        .unversioned_rustls_crypto_provider(Arc::new(provider))
        .build();
    // The proxy is read from the environment, ureq's default.
    let config = Agent::config_builder()
        .tls_config(tls)
        .http_status_as_error(false)
        .redirect_auth_headers(RedirectAuthHeaders::SameHost)
        .user_agent(crate::reader_hub::user_agent())
        .timeout_resolve(Some(timeout))
        .timeout_connect(Some(timeout))
        .timeout_send_request(Some(timeout))
        .timeout_send_body(Some(timeout))
        .timeout_recv_response(Some(timeout))
        .timeout_per_read(Some(timeout))
        .timeout_per_write(Some(timeout))
        // No idle connections kept: the radio goes off between requests, and a kept connection
        // would then hang until the timeout instead of failing fast as "no network".
        .max_idle_connections(0)
        .max_idle_connections_per_host(0)
        .build();
    Agent::with_parts(config, Connect::default(), Resolve::default())
}

/// The configured server address, ready for a path: spaces around it are no part of it.
fn base_url(url: &str) -> String {
    url.trim().trim_end_matches('/').to_string()
}

/// A failure to resolve or to connect, TLS handshake included. ureq's own errors don't say at
/// which step an I/O error happened: an unknown host looks like a connection cut later on.
#[derive(Debug)]
struct NotConnected(Error);

impl std::fmt::Display for NotConnected {
    fn fmt(&self, f: &mut std::fmt::Formatter) -> std::fmt::Result {
        write!(f, "not connected: {}", self.0)
    }
}

impl std::error::Error for NotConnected {}

/// A timeout stays one: the server is then unreachable rather than the network missing.
fn not_connected(e: Error) -> Error {
    match e {
        Error::Timeout(_) => e,
        e => Error::Other(Box::new(NotConnected(e))),
    }
}

fn is_connect(e: &Error) -> bool {
    matches!(e, Error::Other(e) if e.is::<NotConnected>())
}

#[derive(Debug, Default)]
struct Resolve(DefaultResolver);

impl Resolver for Resolve {
    fn resolve(
        &self,
        uri: &ureq::http::Uri,
        config: &Config,
        timeout: NextTimeout,
    ) -> Result<ResolvedSocketAddrs, Error> {
        self.0.resolve(uri, config, timeout).map_err(not_connected)
    }
}

#[derive(Debug, Default)]
struct Connect(DefaultConnector);

impl Connector for Connect {
    type Out = <DefaultConnector as Connector>::Out;

    fn connect(
        &self,
        details: &ConnectionDetails,
        chained: Option<()>,
    ) -> Result<Option<Self::Out>, Error> {
        self.0.connect(details, chained).map_err(not_connected)
    }
}

#[cfg(test)]
mod tests {
    use crate::reader_hub::domain::ports::{Firmware, Hub};
    use crate::reader_hub::test_support::{http, serve, TempDir};

    #[test]
    fn spaces_around_the_address_are_ignored() {
        let (url, req) = serve(http("404 Not Found", ""));
        let firmware = super::firmware::HttpFirmware::new(&format!(" {url}/ "), "t");
        assert_eq!(firmware.latest(), Ok(None));
        req.recv().unwrap();

        let (url, req) = serve(http("200 OK", "epub"));
        let hub = super::wire::HttpHub::new(&format!(" {url}/ "), "t");
        let dir = TempDir::new("trim");
        // The wrong content, but it was reached.
        let err = hub.fetch("v", 4, &dir.join("f"));
        assert!(err.unwrap_err().contains("SHA-256"));
        assert!(req.recv().unwrap().starts_with("GET /api/v1/files/v "));
    }
}
