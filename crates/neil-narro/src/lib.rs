#![forbid(unsafe_code)]
//! Browser checks through Narro (<https://getnarro.com>): screenshots (`narro capture-website`)
//! and a smoke UI test (`narro explore start` + `stop`, judged on `findings.json`).
//!
//! Narro is a local CLI (MIT, npm `@getnarro/cli`); there is no hosted API or account. The
//! real adapter ([`CliNarro`]) runs it without a shell through the closed [`NarroShape`]s;
//! [`FakeNarro`] is the scripted stand-in for tests and the demo. See `docs/NARRO.md`.
mod cli;
mod fake;
pub mod findings;
pub mod shape;
pub mod target;

pub use cli::CliNarro;
pub use fake::{DEMO_PNG, FakeNarro, FakeStep};
pub use findings::{Finding, Severity, Summary, Verdict, parse_findings};
pub use shape::{ExploreId, NarroShape, ShotName, deny_scan};
pub use target::{TargetUrl, Viewport, http_host, off_allowlist, strip_query};

use std::path::{Path, PathBuf};

#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum NarroError {
    #[error("target refused: {0}")]
    Target(String),
    #[error("denied: {0}")]
    Denied(String),
    #[error("narro could not be started: {0}")]
    Spawn(String),
    #[error("narro failed: {0}")]
    Failed(String),
    #[error("narro timed out after {0} s")]
    Timeout(u64),
    #[error("unexpected narro output: {0}")]
    Output(String),
}

/// What to check.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum CheckKind {
    /// One screenshot of the page.
    Screenshot,
    /// Load the page in a headless browser, collect findings (console / page errors, failed
    /// requests, accessibility), then take a screenshot.
    UiTest,
}

impl CheckKind {
    pub fn as_str(&self) -> &'static str {
        match self {
            Self::Screenshot => "screenshot",
            Self::UiTest => "ui_test",
        }
    }
    pub fn parse(s: &str) -> Option<Self> {
        match s {
            "screenshot" => Some(Self::Screenshot),
            "ui_test" => Some(Self::UiTest),
            _ => None,
        }
    }
    pub fn label(&self) -> &'static str {
        match self {
            Self::Screenshot => "Screenshot",
            Self::UiTest => "UI test",
        }
    }
}

/// One check. `work_dir` is a fresh, empty directory owned by Neil: Narro runs inside it
/// and every file it writes must stay in it.
#[derive(Clone, Debug)]
pub struct Job {
    pub kind: CheckKind,
    pub url: TargetUrl,
    pub viewport: Viewport,
    pub full_page: bool,
    pub work_dir: PathBuf,
}

/// What an adapter reports. Screenshot paths are inside `Job::work_dir` and are checked
/// again by [`check_shot`] before anyone stores them.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Outcome {
    pub findings: Vec<Finding>,
    pub shots: Vec<PathBuf>,
}

#[async_trait::async_trait]
pub trait NarroClient: Send + Sync {
    fn name(&self) -> &'static str;
    async fn run(&self, job: &Job) -> Result<Outcome, NarroError>;
    /// Called when a run was cut off (overall timeout): stop anything it left running.
    async fn cleanup(&self, _job: &Job) {}
}

/// Largest screenshot kept (bytes).
pub const MAX_SHOT_BYTES: u64 = 20 * 1024 * 1024;
const PNG_MAGIC: [u8; 8] = [0x89, b'P', b'N', b'G', b'\r', b'\n', 0x1a, b'\n'];

/// A screenshot is kept only if it is a regular file (not a link) directly inside
/// `work_dir`, named like a [`ShotName`], at most [`MAX_SHOT_BYTES`], and starts like a PNG.
/// Returns the canonical path.
///
/// The file that is read is the file that was checked: it is opened once, and (on unix)
/// the open handle must be the same inode as the regular, non-link file seen at `p` and at
/// its canonical path, so a swap between the checks is refused.
pub fn check_shot(work_dir: &Path, p: &Path) -> Result<PathBuf, NarroError> {
    let bad = |w: &str| NarroError::Output(format!("screenshot {}: {w}", p.display()));
    let root = work_dir
        .canonicalize()
        .map_err(|_| bad("work dir is gone"))?;
    // lstat first: a link, FIFO or device is refused before anything opens it.
    let meta = std::fs::symlink_metadata(p).map_err(|_| bad("missing"))?;
    if !meta.file_type().is_file() {
        return Err(bad("not a regular file"));
    }
    if meta.len() > MAX_SHOT_BYTES {
        return Err(bad("too large"));
    }
    let real = p.canonicalize().map_err(|_| bad("missing"))?;
    if real.parent() != Some(root.as_path()) {
        return Err(bad("outside the run directory"));
    }
    let name = real.file_name().and_then(|n| n.to_str()).unwrap_or("");
    let ok_name = name
        .strip_prefix("shot-")
        .and_then(|r| r.strip_suffix(".png"))
        .is_some_and(|n| !n.is_empty() && n.len() <= 3 && n.bytes().all(|b| b.is_ascii_digit()));
    if !ok_name {
        return Err(bad("unexpected file name"));
    }
    let f = std::fs::File::open(&real).map_err(|_| bad("unreadable"))?;
    let opened = f.metadata().map_err(|_| bad("unreadable"))?;
    let real_meta = std::fs::symlink_metadata(&real).map_err(|_| bad("missing"))?;
    if !opened.is_file()
        || opened.len() > MAX_SHOT_BYTES
        || !real_meta.file_type().is_file()
        || !same_file(&meta, &opened)
        || !same_file(&real_meta, &opened)
    {
        return Err(bad("changed while being checked"));
    }
    let mut head = [0u8; 8];
    use std::io::Read;
    f.take(8)
        .read_exact(&mut head)
        .map_err(|_| bad("unreadable"))?;
    if head != PNG_MAGIC {
        return Err(bad("not a PNG"));
    }
    Ok(real)
}

/// Same file (device + inode) on unix; elsewhere the type/size checks have to do.
pub(crate) fn same_file(a: &std::fs::Metadata, b: &std::fs::Metadata) -> bool {
    #[cfg(unix)]
    {
        use std::os::unix::fs::MetadataExt;
        a.dev() == b.dev() && a.ino() == b.ino()
    }
    #[cfg(not(unix))]
    {
        let _ = (a, b);
        true
    }
}
