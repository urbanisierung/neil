//! Self-update for the `neil` binary.
//!
//! Flow: ask the GitHub API for the latest release, pick the archive for this
//! target, download it plus its `.sha256` and `.minisig`, verify the checksum and
//! the minisign signature against the compiled-in key (fail closed), extract the
//! `neil` executable and atomically replace the running binary. Only HTTPS to
//! GitHub hosts is allowed (redirects included); nothing downloaded is executed.
#![forbid(unsafe_code)]

pub mod progress;
pub mod signature;

use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use std::{
    cmp::Ordering,
    fmt,
    io::Read,
    path::{Path, PathBuf},
    time::Duration,
};

pub const REPO: &str = "urbanisierung/neil";
/// Hosts the updater may talk to (API, release page, release asset CDN).
pub const ALLOWED_HOSTS: &[&str] = &[
    "api.github.com",
    "github.com",
    "objects.githubusercontent.com",
    "release-assets.githubusercontent.com",
];
/// Hard cap on any download (archive or checksum).
const MAX_DOWNLOAD: u64 = 256 * 1024 * 1024;
/// Hard cap on the extracted binary (a decompression bomb in a bad release stops here).
pub const MAX_BINARY: u64 = 512 * 1024 * 1024;
/// Startup check runs at most once per this many seconds.
pub const CHECK_INTERVAL_SECS: i64 = 24 * 60 * 60;

#[derive(Debug, thiserror::Error)]
pub enum Error {
    #[error("invalid version {0:?}")]
    Version(String),
    #[error("no prebuilt binary for this platform ({0})")]
    UnsupportedTarget(String),
    #[error("release {tag} has no asset {name}")]
    MissingAsset { tag: String, name: String },
    #[error("refusing URL {0}: only https to GitHub hosts is allowed")]
    UrlNotAllowed(String),
    #[error("checksum file does not name {0}")]
    BadChecksumFile(String),
    #[error(
        "this build has no release signing key, so it cannot verify updates; \
         install the new version with the installer (see docs/INSTALL.md)"
    )]
    SigningKeyNotConfigured,
    #[error("release signature rejected: {0}")]
    BadSignature(String),
    #[error("checksum mismatch: expected {expected}, got {actual}")]
    ChecksumMismatch { expected: String, actual: String },
    #[error("download larger than {MAX_DOWNLOAD} bytes")]
    TooLarge,
    #[error("archive has no {0} entry")]
    NoBinary(&'static str),
    #[error("archive entry larger than {0} bytes")]
    EntryTooLarge(u64),
    #[error("GitHub answered HTTP {status} for {url}{hint}")]
    Status {
        status: u16,
        url: String,
        hint: &'static str,
    },
    #[error("network error")]
    Http(#[from] reqwest::Error),
    #[error("io: {0}")]
    Io(#[from] std::io::Error),
    #[error("zip: {0}")]
    Zip(#[from] zip::result::ZipError),
    #[error("json: {0}")]
    Json(#[from] serde_json::Error),
}
pub type Result<T> = std::result::Result<T, Error>;

/// `MAJOR.MINOR.PATCH[-PRE]` (a leading `v` is accepted). Build metadata is ignored.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Version {
    pub major: u64,
    pub minor: u64,
    pub patch: u64,
    pub pre: Option<String>,
}

impl std::str::FromStr for Version {
    type Err = Error;
    fn from_str(s: &str) -> Result<Self> {
        let bad = || Error::Version(s.to_string());
        let t = s.trim();
        let t = t.strip_prefix('v').unwrap_or(t);
        let t = t.split('+').next().unwrap_or(t);
        let (core, pre) = match t.split_once('-') {
            Some((c, p)) if !p.is_empty() => (c, Some(p.to_string())),
            Some(_) => return Err(bad()),
            None => (t, None),
        };
        let mut it = core.split('.');
        let mut num = || -> Result<u64> {
            let p = it.next().ok_or_else(bad)?;
            if p.is_empty() || !p.bytes().all(|b| b.is_ascii_digit()) {
                return Err(bad());
            }
            p.parse().map_err(|_| bad())
        };
        let v = Version {
            major: num()?,
            minor: num()?,
            patch: num()?,
            pre,
        };
        if it.next().is_some() {
            return Err(bad());
        }
        Ok(v)
    }
}

impl fmt::Display for Version {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{}.{}.{}", self.major, self.minor, self.patch)?;
        if let Some(p) = &self.pre {
            write!(f, "-{p}")?;
        }
        Ok(())
    }
}

impl Ord for Version {
    fn cmp(&self, o: &Self) -> Ordering {
        (self.major, self.minor, self.patch)
            .cmp(&(o.major, o.minor, o.patch))
            .then_with(|| match (&self.pre, &o.pre) {
                (None, None) => Ordering::Equal,
                (None, Some(_)) => Ordering::Greater,
                (Some(_), None) => Ordering::Less,
                (Some(a), Some(b)) => cmp_pre(a, b),
            })
    }
}
impl PartialOrd for Version {
    fn partial_cmp(&self, o: &Self) -> Option<Ordering> {
        Some(self.cmp(o))
    }
}

fn cmp_pre(a: &str, b: &str) -> Ordering {
    let (mut x, mut y) = (a.split('.'), b.split('.'));
    loop {
        match (x.next(), y.next()) {
            (None, None) => return Ordering::Equal,
            (None, Some(_)) => return Ordering::Less,
            (Some(_), None) => return Ordering::Greater,
            (Some(p), Some(q)) => {
                let o = match (p.parse::<u64>(), q.parse::<u64>()) {
                    (Ok(m), Ok(n)) => m.cmp(&n),
                    (Ok(_), Err(_)) => Ordering::Less,
                    (Err(_), Ok(_)) => Ordering::Greater,
                    (Err(_), Err(_)) => p.cmp(q),
                };
                if o != Ordering::Equal {
                    return o;
                }
            }
        }
    }
}

/// Rust target triple of the release artifact matching `os`/`arch`
/// (`std::env::consts` values).
pub fn target_for(os: &str, arch: &str) -> Option<&'static str> {
    Some(match (os, arch) {
        ("linux", "x86_64") => "x86_64-unknown-linux-gnu",
        ("linux", "aarch64") => "aarch64-unknown-linux-gnu",
        ("macos", "aarch64") => "aarch64-apple-darwin",
        ("macos", "x86_64") => "x86_64-apple-darwin",
        ("windows", "x86_64") => "x86_64-pc-windows-msvc",
        _ => return None,
    })
}

pub fn current_target() -> Result<&'static str> {
    use std::env::consts::{ARCH, OS};
    target_for(OS, ARCH).ok_or_else(|| Error::UnsupportedTarget(format!("{OS}/{ARCH}")))
}

/// `neil-<version>-<target>.tar.gz` (`.zip` for Windows targets).
pub fn asset_name(version: &Version, target: &str) -> String {
    let ext = if target.contains("windows") {
        "zip"
    } else {
        "tar.gz"
    };
    format!("neil-{version}-{target}.{ext}")
}

#[derive(Clone, Debug, Deserialize)]
pub struct Asset {
    pub name: String,
    pub browser_download_url: String,
}

#[derive(Clone, Debug, Deserialize)]
pub struct Release {
    pub tag_name: String,
    #[serde(default)]
    pub assets: Vec<Asset>,
}

impl Release {
    pub fn version(&self) -> Result<Version> {
        self.tag_name.parse()
    }
}

/// The archive, its `.sha256` and its `.minisig` siblings for `target`.
pub struct Selected<'a> {
    pub archive: &'a Asset,
    pub sha256: &'a Asset,
    pub signature: &'a Asset,
}

/// The archive and its `.sha256` and `.minisig` siblings for `target`; any missing one is
/// an error (an unsigned release is never installed).
pub fn select_asset<'a>(rel: &'a Release, target: &str) -> Result<Selected<'a>> {
    let name = asset_name(&rel.version()?, target);
    let find = |n: &str| {
        rel.assets
            .iter()
            .find(|a| a.name == n)
            .ok_or_else(|| Error::MissingAsset {
                tag: rel.tag_name.clone(),
                name: n.to_string(),
            })
    };
    Ok(Selected {
        archive: find(&name)?,
        sha256: find(&format!("{name}.sha256"))?,
        signature: find(&signature::signature_name(&name))?,
    })
}

/// Parse a `sha256sum`-style file (`<hex>  <name>` or a bare hash) and return the
/// hash for `name`.
pub fn parse_sha256_file(text: &str, name: &str) -> Result<String> {
    for line in text.lines() {
        let mut parts = line.split_whitespace();
        let Some(hash) = parts.next() else { continue };
        let file = parts.next().map(|f| f.trim_start_matches('*'));
        let ok_hash = hash.len() == 64 && hash.bytes().all(|b| b.is_ascii_hexdigit());
        if ok_hash && file.is_none_or(|f| f == name) {
            return Ok(hash.to_ascii_lowercase());
        }
    }
    Err(Error::BadChecksumFile(name.to_string()))
}

pub fn sha256_hex(bytes: &[u8]) -> String {
    hex::encode(Sha256::digest(bytes))
}

/// Fail closed unless `bytes` hashes to `expected_hex`.
pub fn verify_sha256(bytes: &[u8], expected_hex: &str) -> Result<()> {
    let actual = sha256_hex(bytes);
    if actual.eq_ignore_ascii_case(expected_hex.trim()) {
        Ok(())
    } else {
        Err(Error::ChecksumMismatch {
            expected: expected_hex.trim().to_string(),
            actual,
        })
    }
}

pub fn binary_name(target: &str) -> &'static str {
    if target.contains("windows") {
        "neil.exe"
    } else {
        "neil"
    }
}

fn basename(p: &str) -> &str {
    p.rsplit(['/', '\\']).next().unwrap_or(p)
}

/// Read at most `limit` bytes; more is an error (never a silently cut binary).
fn read_capped(r: impl Read, limit: u64) -> Result<Vec<u8>> {
    let mut out = Vec::new();
    r.take(limit.saturating_add(1)).read_to_end(&mut out)?;
    if out.len() as u64 > limit {
        return Err(Error::EntryTooLarge(limit));
    }
    Ok(out)
}

/// Pull the `neil` executable (any directory depth) out of a release archive. Only the
/// entry's bytes are read (into memory); entry names never become filesystem paths.
pub fn extract_binary(archive: &[u8], target: &str) -> Result<Vec<u8>> {
    extract_binary_capped(archive, target, MAX_BINARY)
}

/// [`extract_binary`] with an explicit size cap on the extracted entry.
pub fn extract_binary_capped(archive: &[u8], target: &str, limit: u64) -> Result<Vec<u8>> {
    let want = binary_name(target);
    if target.contains("windows") {
        let mut z = zip::ZipArchive::new(std::io::Cursor::new(archive))?;
        for i in 0..z.len() {
            let f = z.by_index(i)?;
            let hit = f.is_file() && f.name().is_ok_and(|n| basename(&n) == want);
            if hit {
                return read_capped(f, limit);
            }
        }
    } else {
        let gz = flate2::read::GzDecoder::new(archive);
        let mut t = tar::Archive::new(gz);
        for e in t.entries()? {
            let e = e?;
            if !e.header().entry_type().is_file() {
                continue;
            }
            let p = e.path()?.to_string_lossy().into_owned();
            if basename(&p) == want {
                return read_capped(e, limit);
            }
        }
    }
    Err(Error::NoBinary(want))
}

/// Only `https://` on [`ALLOWED_HOSTS`], default port; on `github.com` and
/// `api.github.com` only paths of [`REPO`] (SA-32). The asset CDN hosts use signed,
/// opaque paths.
pub fn check_url(url: &reqwest::Url) -> Result<()> {
    let host = url.host_str().unwrap_or("");
    let host_ok = ALLOWED_HOSTS.contains(&host);
    // `Url` normalises `..`, so the prefix test sees the real path.
    let path_ok = match host {
        "github.com" => url.path().starts_with(&format!("/{REPO}/")),
        "api.github.com" => url.path().starts_with(&format!("/repos/{REPO}/")),
        _ => true,
    };
    if url.scheme() == "https"
        && host_ok
        && path_ok
        && url.port().is_none()
        && url.username().is_empty()
    {
        Ok(())
    } else {
        Err(Error::UrlNotAllowed(url.to_string()))
    }
}

fn check_str(url: &str) -> Result<reqwest::Url> {
    let u = reqwest::Url::parse(url).map_err(|_| Error::UrlNotAllowed(url.to_string()))?;
    check_url(&u)?;
    Ok(u)
}

/// HTTPS client that refuses any redirect off the GitHub allowlist.
pub fn client() -> Result<reqwest::Client> {
    let policy = reqwest::redirect::Policy::custom(|a| {
        if a.previous().len() > 5 {
            a.error("too many redirects")
        } else if check_url(a.url()).is_err() {
            let u = a.url().to_string();
            a.error(Error::UrlNotAllowed(u))
        } else {
            a.follow()
        }
    });
    Ok(reqwest::Client::builder()
        .tls_backend_preconfigured(neil_tls::client_config())
        .https_only(true)
        .redirect(policy)
        .user_agent(concat!("neil-updater/", env!("CARGO_PKG_VERSION")))
        .connect_timeout(Duration::from_secs(10))
        .timeout(Duration::from_secs(300))
        .build()?)
}

/// What [`update_with`] is doing; drives the progress shown by `neil update`.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Event {
    /// Asking GitHub for the latest release.
    Checking,
    /// The latest release is known.
    Found {
        current: Version,
        latest: Version,
    },
    /// A download starts; `total` is the size when the server tells it.
    Download {
        name: String,
        total: Option<u64>,
    },
    /// Bytes received so far for the current download.
    Progress {
        done: u64,
        total: Option<u64>,
    },
    /// The current download finished.
    Downloaded {
        bytes: u64,
    },
    Verifying,
    Extracting,
    /// Replacing the binary at this path.
    Installing {
        path: PathBuf,
    },
}

impl Event {
    /// Short name of the step, for error messages ("failed while <step>").
    pub fn step(&self) -> &'static str {
        match self {
            Event::Checking | Event::Found { .. } => "checking for the latest version",
            Event::Download { .. } | Event::Progress { .. } | Event::Downloaded { .. } => {
                "downloading"
            }
            Event::Verifying => "verifying the checksum and signature",
            Event::Extracting => "extracting the archive",
            Event::Installing { .. } => "installing",
        }
    }
}

fn status_err(r: reqwest::Response) -> Result<reqwest::Response> {
    let st = r.status();
    if st.is_success() {
        return Ok(r);
    }
    let hint = match st.as_u16() {
        403 | 429 => " (rate limited or blocked; try again later)",
        404 => " (release or asset not found)",
        500..=599 => " (GitHub is having trouble; try again later)",
        _ => "",
    };
    Err(Error::Status {
        status: st.as_u16(),
        url: r.url().to_string(),
        hint,
    })
}

pub async fn latest_release(c: &reqwest::Client) -> Result<Release> {
    let url = check_str(&format!(
        "https://api.github.com/repos/{REPO}/releases/latest"
    ))?;
    let r = c
        .get(url)
        .header("Accept", "application/vnd.github+json")
        .send()
        .await?;
    Ok(status_err(r)?.json().await?)
}

async fn download(
    c: &reqwest::Client,
    name: &str,
    url: &str,
    on: &mut dyn FnMut(Event),
) -> Result<Vec<u8>> {
    let mut r = status_err(c.get(check_str(url)?).send().await?)?;
    let total = r.content_length();
    if total.is_some_and(|n| n > MAX_DOWNLOAD) {
        return Err(Error::TooLarge);
    }
    on(Event::Download {
        name: name.to_string(),
        total,
    });
    let mut out = Vec::new();
    while let Some(chunk) = r.chunk().await? {
        out.extend_from_slice(&chunk);
        if out.len() as u64 > MAX_DOWNLOAD {
            return Err(Error::TooLarge);
        }
        on(Event::Progress {
            done: out.len() as u64,
            total,
        });
    }
    on(Event::Downloaded {
        bytes: out.len() as u64,
    });
    Ok(out)
}

#[derive(Debug, PartialEq, Eq)]
pub enum Outcome {
    UpToDate(Version),
    Available(Version),
    Updated { from: Version, to: Version },
}

/// Check for (and unless `check_only`, install) the latest release.
pub async fn update(current: &str, check_only: bool) -> Result<Outcome> {
    update_with(current, check_only, &mut |_| {}).await
}

/// [`update`], reporting each step to `on`.
pub async fn update_with(
    current: &str,
    check_only: bool,
    on: &mut dyn FnMut(Event),
) -> Result<Outcome> {
    let cur: Version = current.parse()?;
    on(Event::Checking);
    let c = client()?;
    let rel = latest_release(&c).await?;
    let latest = rel.version()?;
    on(Event::Found {
        current: cur.clone(),
        latest: latest.clone(),
    });
    if latest <= cur {
        return Ok(Outcome::UpToDate(cur));
    }
    if check_only {
        return Ok(Outcome::Available(latest));
    }
    // Fail closed before any download when this build cannot check signatures.
    let key = signature::release_key()?;
    let target = current_target()?;
    let Selected {
        archive,
        sha256: sum,
        signature: sig,
    } = select_asset(&rel, target)?;
    let sum_text =
        String::from_utf8_lossy(&download(&c, &sum.name, &sum.browser_download_url, on).await?)
            .into_owned();
    let expected = parse_sha256_file(&sum_text, &archive.name)?;
    let sig_text =
        String::from_utf8_lossy(&download(&c, &sig.name, &sig.browser_download_url, on).await?)
            .into_owned();
    let bytes = download(&c, &archive.name, &archive.browser_download_url, on).await?;
    on(Event::Verifying);
    verify_sha256(&bytes, &expected)?;
    signature::verify_signature(&key, &bytes, &sig_text, &archive.name)?;
    on(Event::Extracting);
    let bin = extract_binary(&bytes, target)?;
    on(Event::Installing {
        path: std::env::current_exe()?,
    });
    replace_current_exe(&bin)?;
    Ok(Outcome::Updated {
        from: cur,
        to: latest,
    })
}

/// Write `bin` next to the running executable and atomically swap it in.
pub fn replace_current_exe(bin: &[u8]) -> Result<()> {
    let exe = std::env::current_exe()?;
    let dir = exe.parent().unwrap_or(Path::new("."));
    let mut tmp = tempfile::Builder::new()
        .prefix(".neil-new")
        .tempfile_in(dir)?;
    std::io::Write::write_all(&mut tmp, bin)?;
    tmp.as_file().sync_all()?;
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        let old = std::fs::metadata(&exe).ok().map(|m| m.permissions().mode());
        std::fs::set_permissions(
            tmp.path(),
            std::fs::Permissions::from_mode(install_mode(old)),
        )?;
    }
    self_replace::self_replace(tmp.path())?;
    Ok(())
}

/// Unix mode for the new binary: the old binary's permission bits, minus group/world
/// write and setuid/setgid/sticky, plus owner execute. `0o755` when the old mode is
/// unknown.
pub fn install_mode(old: Option<u32>) -> u32 {
    match old {
        Some(m) => (m & 0o755) | 0o100,
        None => 0o755,
    }
}

// ---- startup check ------------------------------------------------------

#[derive(Debug, Default, Serialize, Deserialize, PartialEq)]
pub struct CheckCache {
    pub checked_at: i64,
    pub latest: Option<String>,
}

pub fn cache_path(data_dir: &Path) -> PathBuf {
    data_dir.join("update-check.json")
}

pub fn read_cache(path: &Path) -> CheckCache {
    std::fs::read(path)
        .ok()
        .and_then(|b| serde_json::from_slice(&b).ok())
        .unwrap_or_default()
}

/// Whether the startup check may run: config allows it, not opted out by env,
/// not in CI, not a debug/test build.
pub fn auto_check_allowed(config_auto: bool, env: impl Fn(&str) -> Option<String>) -> bool {
    let set = |k: &str| env(k).is_some_and(|v| !v.is_empty() && v != "0");
    config_auto && !cfg!(debug_assertions) && !set("NEIL_NO_UPDATE_CHECK") && !set("CI")
}

/// Due when the last check is older than [`CHECK_INTERVAL_SECS`] (or in the future).
pub fn check_due(cache: &CheckCache, now: i64) -> bool {
    now - cache.checked_at >= CHECK_INTERVAL_SECS || cache.checked_at > now
}

/// Notice to print when `latest` (from the cache or the network) beats `current`.
pub fn notice(current: &str, latest: Option<&str>) -> Option<String> {
    let cur: Version = current.parse().ok()?;
    let new: Version = latest?.parse().ok()?;
    (new > cur).then(|| format!("neil {new} is available (you have {cur}); run `neil update`"))
}

/// Non-blocking: at most daily, cached in `data_dir`, prints a one-line notice
/// to stderr. Never installs anything, never fails the caller.
pub fn spawn_startup_check(current: &'static str, data_dir: PathBuf) {
    tokio::spawn(async move {
        let path = cache_path(&data_dir);
        let cache = read_cache(&path);
        let now = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map(|d| d.as_secs() as i64)
            .unwrap_or(0);
        let latest = if check_due(&cache, now) {
            let fetch = async { latest_release(&client()?).await };
            let Ok(Ok(rel)) = tokio::time::timeout(Duration::from_secs(15), fetch).await else {
                return;
            };
            let latest = rel.version().ok().map(|v| v.to_string());
            let c = CheckCache {
                checked_at: now,
                latest: latest.clone(),
            };
            let _ = std::fs::create_dir_all(&data_dir);
            if let Ok(b) = serde_json::to_vec(&c) {
                let _ = std::fs::write(&path, b);
            }
            latest
        } else {
            cache.latest
        };
        if let Some(n) = notice(current, latest.as_deref()) {
            eprintln!("{n}");
        }
    });
}
