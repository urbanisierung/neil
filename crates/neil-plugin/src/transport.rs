//! The real HTTPS transport for the broker (reqwest + rustls, blocking).
//!
//! Every address a name resolves to must be public ([`crate::broker::ip_is_public`]),
//! checked at connect time, so a name that points at a private address (or flips to
//! one later) cannot be reached. Redirects are off (the broker follows them under its
//! own rules); there is no cookie jar, no automatic decompression and, unless asked,
//! no system proxy (a proxy would do its own DNS and bypass the address check).
use crate::broker::{Transport, TransportError, WireRequest, WireResponse, ip_is_public};
use std::{
    io::Read,
    net::ToSocketAddrs,
    sync::{Arc, OnceLock},
    time::Duration,
};

struct PublicOnly;

impl reqwest::dns::Resolve for PublicOnly {
    fn resolve(&self, name: reqwest::dns::Name) -> reqwest::dns::Resolving {
        let host = name.as_str().to_string();
        Box::pin(async move {
            let addrs = tokio::task::spawn_blocking(move || {
                (host.as_str(), 0u16)
                    .to_socket_addrs()
                    .map(|i| i.collect::<Vec<_>>())
            })
            .await
            .map_err(|e| Box::new(e) as Box<dyn std::error::Error + Send + Sync>)?
            .map_err(|e| Box::new(e) as Box<dyn std::error::Error + Send + Sync>)?;
            // Any non-public answer refuses the whole name (no picking the good one).
            if addrs.is_empty() || addrs.iter().any(|a| !ip_is_public(a.ip())) {
                return Err("refused address range".into());
            }
            Ok(Box::new(addrs.into_iter()) as reqwest::dns::Addrs)
        })
    }
}

pub struct ReqwestTransport {
    use_system_proxy: bool,
    client: OnceLock<Result<reqwest::blocking::Client, String>>,
}

impl ReqwestTransport {
    /// The client is built on first use (on the plugin's HTTP helper thread, never in
    /// the caller's async context).
    pub fn new(use_system_proxy: bool) -> Arc<Self> {
        Arc::new(Self {
            use_system_proxy,
            client: OnceLock::new(),
        })
    }

    fn client(&self) -> Result<&reqwest::blocking::Client, TransportError> {
        self.client
            .get_or_init(|| {
                let mut b = reqwest::blocking::Client::builder()
                    .tls_backend_preconfigured(neil_tls::client_config())
                    .https_only(true)
                    .redirect(reqwest::redirect::Policy::none())
                    .dns_resolver(Arc::new(PublicOnly))
                    .connect_timeout(Duration::from_secs(5))
                    .user_agent("neil-plugin");
                if !self.use_system_proxy {
                    b = b.no_proxy();
                }
                b.build().map_err(|e| e.to_string())
            })
            .as_ref()
            .map_err(|e| TransportError::Network(e.clone()))
    }
}

impl Transport for ReqwestTransport {
    fn send(
        &self,
        req: WireRequest,
        timeout: Duration,
        max_body: usize,
    ) -> Result<WireResponse, TransportError> {
        let method = reqwest::Method::from_bytes(req.method.as_bytes())
            .map_err(|e| TransportError::Network(e.to_string()))?;
        let mut b = self.client()?.request(method, req.url).timeout(timeout);
        for (n, v) in req.headers {
            b = b.header(n, v);
        }
        if let Some(body) = req.body {
            b = b.body(body);
        }
        let r = b.send().map_err(|e| {
            if e.is_timeout() {
                TransportError::Timeout
            } else {
                TransportError::Network(e.without_url().to_string())
            }
        })?;
        let status = r.status().as_u16();
        let headers = r
            .headers()
            .iter()
            .filter_map(|(n, v)| Some((n.to_string(), v.to_str().ok()?.to_string())))
            .collect();
        if r.content_length().is_some_and(|n| n > max_body as u64) {
            return Err(TransportError::TooLarge);
        }
        let mut body = Vec::new();
        r.take(max_body as u64 + 1)
            .read_to_end(&mut body)
            .map_err(|e| {
                if e.kind() == std::io::ErrorKind::TimedOut {
                    TransportError::Timeout
                } else {
                    TransportError::Network("read".into())
                }
            })?;
        if body.len() > max_body {
            return Err(TransportError::TooLarge);
        }
        Ok(WireResponse {
            status,
            headers,
            body,
        })
    }
}
