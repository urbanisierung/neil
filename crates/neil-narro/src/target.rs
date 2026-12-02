//! What a browser check may be pointed at: a validated URL whose host is on the configured
//! allowlist, and a bounded viewport. Both are checked before anything runs (fail closed).
use crate::NarroError;
use std::fmt;

/// Longest URL accepted (bytes).
pub const MAX_URL: usize = 2048;

/// Hosts that may be reached over plain `http` (a local dev server); everything else needs
/// `https`.
const LOOPBACK: [&str; 3] = ["localhost", "127.0.0.1", "[::1]"];

/// An `http(s)` URL whose host is on the allowlist. The only constructor is [`TargetUrl::new`];
/// the rendered argv carries it as one positional argument (it always starts with `http`,
/// so it can never be read as an option).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct TargetUrl {
    raw: String,
    host: String,
}

fn bad(why: impl Into<String>) -> NarroError {
    NarroError::Target(why.into())
}

/// `host` matches an allowlist entry: equal, or `*.suffix` matching a strict subdomain.
pub fn host_allowed(host: &str, allowed: &[String]) -> bool {
    allowed.iter().any(|a| {
        let a = a.trim().to_ascii_lowercase();
        match a.strip_prefix("*.") {
            Some(suffix) if !suffix.is_empty() => host
                .strip_suffix(suffix)
                .is_some_and(|head| head.len() > 1 && head.ends_with('.')),
            _ => !a.is_empty() && a == host,
        }
    })
}

fn valid_host(h: &str) -> bool {
    if h == "[::1]" || h == "127.0.0.1" {
        return true;
    }
    // A numeric last label makes a browser read the host as an IPv4 address.
    if h.rsplit('.')
        .next()
        .is_some_and(|l| l.bytes().all(|b| b.is_ascii_digit()))
    {
        return false;
    }
    !h.is_empty()
        && h.len() <= 253
        && h.split('.').all(|l| {
            !l.is_empty()
                && l.len() <= 63
                && !l.starts_with('-')
                && !l.ends_with('-')
                && l.bytes()
                    .all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'-')
        })
}

impl TargetUrl {
    /// Accepts `https://host[:port][/path?query#frag]` (or `http://` for a loopback host),
    /// host lower-case on `allowed_hosts`, no user info, printable ASCII only. An empty
    /// allowlist allows nothing.
    pub fn new(raw: &str, allowed_hosts: &[String]) -> Result<Self, NarroError> {
        let raw = raw.trim_matches(' ');
        if raw.is_empty() {
            return Err(bad("enter a URL"));
        }
        if raw.len() > MAX_URL {
            return Err(bad("URL is too long"));
        }
        if !raw.bytes().all(|b| b.is_ascii_graphic()) {
            return Err(bad("URL has spaces, control or non-ASCII characters"));
        }
        let (https, rest) = if let Some(r) = raw.strip_prefix("https://") {
            (true, r)
        } else if let Some(r) = raw.strip_prefix("http://") {
            (false, r)
        } else {
            return Err(bad("only http(s) URLs"));
        };
        let end = rest.find(['/', '?', '#']).unwrap_or(rest.len());
        let authority = &rest[..end];
        if authority.contains('@') || authority.contains('\\') {
            return Err(bad("no user name or password in the URL"));
        }
        let (host, port) = if authority.starts_with('[') {
            match authority.find(']') {
                Some(i) => (&authority[..=i], &authority[i + 1..]),
                None => return Err(bad("malformed host")),
            }
        } else {
            match authority.find(':') {
                Some(i) => (&authority[..i], &authority[i..]),
                None => (authority, ""),
            }
        };
        if !port.is_empty() {
            let p = port
                .strip_prefix(':')
                .filter(|p| !p.is_empty() && p.len() <= 5 && p.bytes().all(|b| b.is_ascii_digit()))
                .and_then(|p| p.parse::<u32>().ok())
                .ok_or_else(|| bad("malformed port"))?;
            if p == 0 || p > 65_535 {
                return Err(bad("port out of range"));
            }
        }
        if !valid_host(host) {
            return Err(bad("host must be a lower-case name or a loopback address"));
        }
        let loopback = LOOPBACK.contains(&host);
        if !https && !loopback {
            return Err(bad("plain http only for localhost; use https"));
        }
        if !host_allowed(host, allowed_hosts) {
            return Err(bad(format!(
                "{host} is not in integrations.narro.allowed_hosts"
            )));
        }
        Ok(Self {
            raw: raw.to_string(),
            host: host.to_string(),
        })
    }

    pub fn as_str(&self) -> &str {
        &self.raw
    }

    pub fn host(&self) -> &str {
        &self.host
    }

    /// The URL without query and fragment (what is stored and shown: a query may carry a
    /// token or signature).
    pub fn without_query(&self) -> &str {
        strip_query(&self.raw)
    }
}

/// `u` up to its first `?` or `#`.
pub fn strip_query(u: &str) -> &str {
    &u[..u.find(['?', '#']).unwrap_or(u.len())]
}

/// Lower-case host of an `http(s)` URL, `None` for other schemes (`about:`, `data:`, …).
pub fn http_host(u: &str) -> Option<String> {
    let rest = u
        .strip_prefix("https://")
        .or_else(|| u.strip_prefix("http://"))?;
    let auth = &rest[..rest.find(['/', '?', '#', '\\']).unwrap_or(rest.len())];
    let auth = auth.rsplit('@').next().unwrap_or(auth);
    let host = if auth.starts_with('[') {
        &auth[..auth.find(']').map_or(auth.len(), |i| i + 1)]
    } else {
        auth.split(':').next().unwrap_or(auth)
    };
    Some(host.trim_end_matches('.').to_ascii_lowercase())
}

/// Hosts the page reached (per the findings' URLs) that are not on the allowlist. The
/// allowlist only governs the URL a check starts on; a page can navigate or redirect
/// elsewhere, and this makes that visible.
pub fn off_allowlist(findings: &[crate::Finding], allowed: &[String]) -> Vec<String> {
    let mut v: Vec<String> = findings
        .iter()
        .filter_map(|f| http_host(&f.url))
        .filter(|h| !h.is_empty() && !host_allowed(h, allowed))
        .collect();
    v.sort();
    v.dedup();
    v
}

impl fmt::Display for TargetUrl {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.raw)
    }
}

/// Browser viewport, bounded to sane desktop / phone sizes.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Viewport {
    pub w: u32,
    pub h: u32,
}

impl Viewport {
    pub const W: std::ops::RangeInclusive<u32> = 240..=3840;
    pub const H: std::ops::RangeInclusive<u32> = 240..=4320;

    /// Parses `WxH` (e.g. `1280x720`).
    pub fn parse(s: &str) -> Result<Self, NarroError> {
        let (w, h) = s
            .split_once('x')
            .ok_or_else(|| bad("viewport must look like 1280x720"))?;
        let num = |x: &str| {
            (!x.is_empty() && x.len() <= 5 && x.bytes().all(|b| b.is_ascii_digit()))
                .then(|| x.parse::<u32>().ok())
                .flatten()
                .ok_or_else(|| bad("viewport must look like 1280x720"))
        };
        let v = Self {
            w: num(w)?,
            h: num(h)?,
        };
        if !Self::W.contains(&v.w) || !Self::H.contains(&v.h) {
            return Err(bad("viewport out of range"));
        }
        Ok(v)
    }
}

impl Default for Viewport {
    fn default() -> Self {
        Self { w: 1280, h: 800 }
    }
}

impl fmt::Display for Viewport {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{}x{}", self.w, self.h)
    }
}
