//! The HTTP broker: the only way a plugin reaches the network.
//!
//! A plugin never opens a socket. It hands the host a request; the broker checks it
//! against the manifest the user approved and only then lets a [`Transport`] send it:
//!
//! * `https` only, port 443, no user info, no IP literal, host must be one of the
//!   manifest's `[http].hosts` (exact match). Redirects are followed by the broker, not
//!   the transport, and every hop is checked again.
//! * Private, loopback, link-local and other non-public ranges are refused after DNS
//!   resolution (see [`ip_is_public`]; the real transport applies it to every address).
//! * Methods `GET`/`HEAD` (and `POST` only if declared); request body 64 KiB; response
//!   body 1 MiB; a time limit per request; a request count and a byte budget per plugin
//!   call; a request count per minute. A hung transport cannot hang the caller: the
//!   request runs on a helper thread and the broker gives up at the deadline.
//! * Secrets live in the keychain ([`SecretStore`]). The plugin names a declared secret;
//!   the broker adds the header, only for hosts the secret is allowed for, and removes the
//!   value from everything it hands back. There is no way to read a secret.
use crate::manifest::{PluginManifest, SecretDecl, valid_ident};
use std::{
    fmt,
    net::{IpAddr, Ipv4Addr, Ipv6Addr},
    sync::{
        Arc, Mutex,
        atomic::{AtomicBool, AtomicUsize, Ordering},
        mpsc,
    },
    time::{Duration, Instant},
};
use url::{Host, Url};

pub type RedactFn = dyn Fn(&str) -> String + Send + Sync;

/// Keychain namespace of every plugin secret. Neil's own accounts (`<name>`,
/// `<profile>/<name>`) never start with this and have at most one separator.
pub const SECRET_NAMESPACE: &str = "neil-plugin/";

/// The one place a plugin's keychain item becomes a keychain account:
/// `neil-plugin/<plugin-id>/<item>`. `None` unless both are plain identifiers
/// ([`valid_ident`]: no `/`, `\\`, `..`, whitespace, empty), so a hostile id or item can
/// neither reach another plugin's entries nor one of Neil's own.
pub fn scoped_secret_account(plugin: &str, item: &str) -> Option<String> {
    (valid_ident(plugin) && valid_ident(item)).then(|| format!("{SECRET_NAMESPACE}{plugin}/{item}"))
}

/// What to tell the user when a plugin's secret has no keychain value. Entries saved
/// before per-plugin scoping (`plugin.<item>`) are never read or migrated, so the fix is
/// always to enter the value again.
pub fn secret_missing_hint(plugin: &str, secret: &str) -> String {
    format!(
        "secret \"{secret}\" is not set; re-enter it with `neil plugin secret set {plugin} {secret}` (older `plugin.<item>` entries are not migrated)"
    )
}

/// Where secret values live (the OS keychain in the app). Looked up per request.
pub trait SecretStore: Send + Sync {
    /// The value of keychain account `account`, if set. The broker only ever passes a
    /// [`scoped_secret_account`]; an implementation must refuse anything outside
    /// [`SECRET_NAMESPACE`].
    fn get(&self, account: &str) -> Option<String>;
}

/// A secret value; never printed.
struct Secret(String);

impl fmt::Debug for Secret {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("Secret(…)")
    }
}

/// One request as the transport sees it (already checked; redirects off).
#[derive(Debug)]
pub struct WireRequest {
    pub method: String,
    pub url: Url,
    pub headers: Vec<(String, String)>,
    pub body: Option<Vec<u8>>,
}

#[derive(Debug)]
pub struct WireResponse {
    pub status: u16,
    pub headers: Vec<(String, String)>,
    pub body: Vec<u8>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum TransportError {
    Timeout,
    TooLarge,
    Network(String),
}

/// Sends one request. It must not follow redirects, must stop reading after
/// `max_body + 1` bytes (and report [`TransportError::TooLarge`]) and must honour
/// `timeout`; the broker does not trust it to, but a transport that does not wastes a
/// helper thread until it gives up.
pub trait Transport: Send + Sync + 'static {
    fn send(
        &self,
        req: WireRequest,
        timeout: Duration,
        max_body: usize,
    ) -> Result<WireResponse, TransportError>;
}

#[derive(Clone, Debug)]
pub struct BrokerPolicy {
    pub request_timeout: Duration,
    pub max_response: usize,
    pub max_request_body: usize,
    pub max_redirects: u32,
    /// Requests one plugin call (event, command, poll, action) may make.
    pub requests_per_call: u32,
    /// Response bytes one plugin call may receive in total.
    pub bytes_per_call: usize,
    pub requests_per_minute: u32,
    /// Helper threads that may be waiting on a slow transport at once.
    pub max_in_flight: usize,
}

impl Default for BrokerPolicy {
    fn default() -> Self {
        Self {
            request_timeout: Duration::from_secs(10),
            max_response: 1 << 20,
            max_request_body: 64 << 10,
            max_redirects: 3,
            requests_per_call: 10,
            bytes_per_call: 4 << 20,
            requests_per_minute: 30,
            max_in_flight: 4,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum BrokerError {
    Invalid,
    HostNotAllowed,
    Timeout,
    TooLarge,
    Network,
    UnknownSecret,
    /// Declared and allowed, but the keychain holds no value for it.
    SecretNotSet,
    RateLimited,
}

#[derive(Clone, Debug)]
pub struct HttpReq {
    pub method: String,
    pub url: String,
    pub headers: Vec<(String, String)>,
    pub body: Option<Vec<u8>>,
    pub secret: Option<String>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct HttpResp {
    pub status: u16,
    pub headers: Vec<(String, String)>,
    pub body: Vec<u8>,
}

/// What one plugin call has left to spend.
#[derive(Debug)]
pub struct CallBudget {
    requests: u32,
    bytes: usize,
    deadline: Instant,
}

impl CallBudget {
    pub fn new(p: &BrokerPolicy, wall: Duration) -> Self {
        Self {
            requests: p.requests_per_call,
            bytes: p.bytes_per_call,
            deadline: Instant::now() + wall,
        }
    }
}

pub struct Broker {
    hosts: Vec<String>,
    post: bool,
    secrets: Vec<(SecretDecl, Vec<String>)>,
    store: Option<Arc<dyn SecretStore>>,
    plugin: String,
    transport: Arc<dyn Transport>,
    policy: BrokerPolicy,
    redact: Arc<RedactFn>,
    stop: Arc<AtomicBool>,
    minute: Mutex<(Instant, u32)>,
    in_flight: Arc<AtomicUsize>,
}

/// Request headers a plugin may not set (the host owns them, or they are hop-by-hop).
const DENIED_HEADERS: &[&str] = &[
    "host",
    "content-length",
    "transfer-encoding",
    "connection",
    "te",
    "upgrade",
    "proxy-authorization",
    "proxy-connection",
    "cookie",
    "expect",
    "trailer",
];
/// Response headers handed to the plugin (everything else is dropped; no cookies).
const ALLOWED_RESPONSE: &[&str] = &[
    "content-type",
    "link",
    "etag",
    "last-modified",
    "retry-after",
    "location",
];

impl Broker {
    /// `None` when the manifest declares no `[http]` (a plugin without network).
    pub fn new(
        m: &PluginManifest,
        transport: Arc<dyn Transport>,
        store: Option<Arc<dyn SecretStore>>,
        policy: BrokerPolicy,
        redact: Arc<RedactFn>,
        stop: Arc<AtomicBool>,
    ) -> Option<Self> {
        let http = m.http.as_ref()?;
        Some(Self {
            hosts: http.hosts.clone(),
            post: http.post,
            secrets: m
                .secrets
                .iter()
                .map(|s| (s.clone(), m.secret_hosts(s).to_vec()))
                .collect(),
            store,
            plugin: m.name.clone(),
            transport,
            policy,
            redact,
            stop,
            minute: Mutex::new((Instant::now(), 0)),
            in_flight: Arc::new(AtomicUsize::new(0)),
        })
    }

    pub fn policy(&self) -> &BrokerPolicy {
        &self.policy
    }

    fn host_allowed(&self, u: &Url) -> bool {
        u.scheme() == "https"
            && u.username().is_empty()
            && u.password().is_none()
            && matches!(u.port(), None | Some(443))
            && u.fragment().is_none()
            && match u.host() {
                // `Host::Domain` is already lowercased and IDNA-normalised by `url`.
                Some(Host::Domain(d)) => self.hosts.iter().any(|h| h == d),
                _ => false, // IP literals and no host
            }
    }

    fn rate_ok(&self) -> bool {
        let Ok(mut g) = self.minute.lock() else {
            return false;
        };
        if g.0.elapsed() >= Duration::from_secs(60) {
            *g = (Instant::now(), 0);
        }
        g.1 += 1;
        g.1 <= self.policy.requests_per_minute
    }

    /// Makes one request for the plugin. Every failure is a [`BrokerError`] without
    /// any URL, header or secret text in it.
    pub fn request(&self, call: &mut CallBudget, req: HttpReq) -> Result<HttpResp, BrokerError> {
        let mut method = req.method.to_ascii_uppercase();
        match method.as_str() {
            "GET" | "HEAD" => {
                if req.body.is_some() {
                    return Err(BrokerError::Invalid);
                }
            }
            "POST" if self.post => {}
            _ => return Err(BrokerError::Invalid),
        }
        if req.url.len() > 2048
            || req
                .body
                .as_ref()
                .is_some_and(|b| b.len() > self.policy.max_request_body)
            || req.headers.len() > 16
        {
            return Err(BrokerError::Invalid);
        }
        let mut url = Url::parse(&req.url).map_err(|_| BrokerError::Invalid)?;
        if !self.host_allowed(&url) {
            return Err(BrokerError::HostNotAllowed);
        }
        let mut headers = vec![];
        for (n, v) in &req.headers {
            let l = n.to_ascii_lowercase();
            let secret_header = self
                .secrets
                .iter()
                .any(|(s, _)| s.header.eq_ignore_ascii_case(n));
            if n.is_empty()
                || n.len() > 64
                || !n.chars().all(|c| c.is_ascii_alphanumeric() || c == '-')
                || DENIED_HEADERS.contains(&l.as_str())
                || secret_header
                || v.len() > 4096
                || v.chars().any(|c| c.is_control())
            {
                return Err(BrokerError::Invalid);
            }
            headers.push((n.clone(), v.clone()));
        }
        // The secret is resolved before anything is counted or sent.
        let secret = match &req.secret {
            None => None,
            Some(name) => {
                let (decl, hosts) = self
                    .secrets
                    .iter()
                    .find(|(s, _)| &s.name == name)
                    .ok_or(BrokerError::UnknownSecret)?;
                let host = url.host_str().unwrap_or_default();
                if !hosts.iter().any(|h| h == host) {
                    return Err(BrokerError::UnknownSecret);
                }
                let v = self
                    .store
                    .as_ref()
                    .zip(scoped_secret_account(&self.plugin, &decl.keychain))
                    .and_then(|(s, account)| s.get(&account))
                    .filter(|v| !v.is_empty() && !v.chars().any(|c| c.is_control()))
                    .ok_or(BrokerError::SecretNotSet)?;
                Some((decl, hosts, Secret(v)))
            }
        };
        if call.requests == 0 || !self.rate_ok() {
            return Err(BrokerError::RateLimited);
        }
        call.requests -= 1;
        let mut body = req.body;
        let mut hop = 0;
        loop {
            let left = call.deadline.saturating_duration_since(Instant::now());
            let timeout = left.min(self.policy.request_timeout);
            if timeout.is_zero() || self.stop.load(Ordering::Relaxed) {
                return Err(BrokerError::Timeout);
            }
            let mut h = headers.clone();
            if let Some((decl, hosts, v)) = &secret
                && hosts.iter().any(|x| Some(x.as_str()) == url.host_str())
            {
                h.push((decl.header.clone(), format!("{}{}", decl.prefix, v.0)));
            }
            let wire = WireRequest {
                method: method.clone(),
                url: url.clone(),
                headers: h,
                body: body.clone(),
            };
            let resp = self.send_bounded(wire, timeout)?;
            if (300..400).contains(&resp.status)
                && let Some(loc) = resp
                    .headers
                    .iter()
                    .find(|(n, _)| n.eq_ignore_ascii_case("location"))
            {
                hop += 1;
                if hop > self.policy.max_redirects {
                    return Err(BrokerError::Network);
                }
                url = url.join(&loc.1).map_err(|_| BrokerError::Network)?;
                if !self.host_allowed(&url) {
                    return Err(BrokerError::HostNotAllowed);
                }
                if matches!(resp.status, 301..=303) && method != "HEAD" {
                    method = "GET".into();
                    body = None;
                }
                continue;
            }
            if resp.body.len() > self.policy.max_response || resp.body.len() > call.bytes {
                return Err(BrokerError::TooLarge);
            }
            call.bytes -= resp.body.len();
            return Ok(self.scrub(resp, secret.as_ref().map(|(_, _, v)| v.0.as_str())));
        }
    }

    /// Runs the transport on a helper thread and waits at most `timeout` (and not past
    /// shutdown). A transport that hangs costs one helper thread, capped by
    /// `max_in_flight`, never the caller.
    fn send_bounded(
        &self,
        wire: WireRequest,
        timeout: Duration,
    ) -> Result<WireResponse, BrokerError> {
        if self.in_flight.fetch_add(1, Ordering::AcqRel) >= self.policy.max_in_flight {
            self.in_flight.fetch_sub(1, Ordering::AcqRel);
            return Err(BrokerError::Network);
        }
        let (tx, rx) = mpsc::channel();
        let (t, flight) = (self.transport.clone(), self.in_flight.clone());
        let max = self.policy.max_response;
        let spawned = std::thread::Builder::new()
            .name("plugin-http".into())
            .spawn(move || {
                let r = t.send(wire, timeout, max);
                flight.fetch_sub(1, Ordering::AcqRel);
                let _ = tx.send(r);
            });
        if spawned.is_err() {
            self.in_flight.fetch_sub(1, Ordering::AcqRel);
            return Err(BrokerError::Network);
        }
        let end = Instant::now() + timeout + Duration::from_millis(50);
        loop {
            match rx.recv_timeout(Duration::from_millis(25)) {
                Ok(Ok(r)) => return Ok(r),
                Ok(Err(TransportError::Timeout)) => return Err(BrokerError::Timeout),
                Ok(Err(TransportError::TooLarge)) => return Err(BrokerError::TooLarge),
                Ok(Err(TransportError::Network(_))) => return Err(BrokerError::Network),
                Err(mpsc::RecvTimeoutError::Timeout) => {
                    if Instant::now() >= end || self.stop.load(Ordering::Relaxed) {
                        return Err(BrokerError::Timeout);
                    }
                }
                Err(mpsc::RecvTimeoutError::Disconnected) => return Err(BrokerError::Network),
            }
        }
    }

    /// What the plugin gets back: allow-listed headers and the body, with the secret
    /// value removed and the redactor applied to text.
    fn scrub(&self, r: WireResponse, secret: Option<&str>) -> HttpResp {
        let clean = |s: &str| {
            let s = match secret {
                Some(v) => s.replace(v, "[redacted]"),
                None => s.to_string(),
            };
            (self.redact)(&s)
        };
        let headers = r
            .headers
            .iter()
            .filter(|(n, _)| {
                let l = n.to_ascii_lowercase();
                ALLOWED_RESPONSE.contains(&l.as_str()) || l.starts_with("x-ratelimit-")
            })
            .map(|(n, v)| (n.to_ascii_lowercase(), clean(v)))
            .collect();
        let body = match String::from_utf8(r.body) {
            Ok(t) => clean(&t).into_bytes(),
            Err(e) => {
                let mut b = e.into_bytes();
                if let Some(v) = secret.filter(|v| !v.is_empty()) {
                    b = replace_bytes(&b, v.as_bytes(), b"[redacted]");
                }
                b
            }
        };
        HttpResp {
            status: r.status,
            headers,
            body,
        }
    }
}

fn replace_bytes(hay: &[u8], needle: &[u8], with: &[u8]) -> Vec<u8> {
    let mut out = Vec::with_capacity(hay.len());
    let mut i = 0;
    while i < hay.len() {
        if hay[i..].starts_with(needle) {
            out.extend_from_slice(with);
            i += needle.len();
        } else {
            out.push(hay[i]);
            i += 1;
        }
    }
    out
}

/// Whether an address is a public, routable unicast address a plugin may talk to.
/// Refuses loopback, private (RFC 1918, ULA), link-local (incl. cloud metadata
/// 169.254.169.254), carrier-grade NAT, unspecified, multicast, broadcast, benchmarking,
/// documentation and reserved ranges, and IPv6 forms of those (v4-mapped, NAT64 of a
/// private v4, 6to4 of a private v4).
pub fn ip_is_public(ip: IpAddr) -> bool {
    match ip {
        IpAddr::V4(v4) => v4_public(v4),
        IpAddr::V6(v6) => {
            if let Some(m) = v6.to_ipv4_mapped() {
                return v4_public(m);
            }
            let s = v6.segments();
            // NAT64 64:ff9b::/96 and 6to4 2002::/16 carry an IPv4 address.
            if s[..6] == [0x64, 0xff9b, 0, 0, 0, 0] {
                let [a, b] = [s[6].to_be_bytes(), s[7].to_be_bytes()];
                return v4_public(Ipv4Addr::new(a[0], a[1], b[0], b[1]));
            }
            if s[0] == 0x2002 {
                let [a, b] = [s[1].to_be_bytes(), s[2].to_be_bytes()];
                return v4_public(Ipv4Addr::new(a[0], a[1], b[0], b[1]));
            }
            v6_public(v6)
        }
    }
}

fn v4_public(a: Ipv4Addr) -> bool {
    let o = a.octets();
    !(a.is_unspecified()
        || a.is_loopback()
        || a.is_private()
        || a.is_link_local()
        || a.is_broadcast()
        || a.is_multicast()
        || a.is_documentation()
        || o[0] == 0
        || (o[0] == 100 && (64..128).contains(&o[1])) // 100.64.0.0/10 CGNAT
        || (o[0] == 192 && o[1] == 0 && o[2] == 0) // 192.0.0.0/24
        || (o[0] == 198 && (o[1] == 18 || o[1] == 19)) // 198.18.0.0/15 benchmarking
        || o[0] >= 240) // reserved
}

fn v6_public(a: Ipv6Addr) -> bool {
    let s = a.segments();
    !(a.is_unspecified()
        || a.is_loopback()
        || a.is_multicast()
        || (s[0] & 0xfe00) == 0xfc00 // fc00::/7 unique local
        || (s[0] & 0xffc0) == 0xfe80 // fe80::/10 link-local
        || (s[0] & 0xffc0) == 0xfec0 // fec0::/10 site-local (deprecated)
        || (s[0] == 0x2001 && s[1] == 0x0db8) // documentation
        || (s[0] == 0x0100 && s[1..4] == [0, 0, 0])) // discard prefix
}
