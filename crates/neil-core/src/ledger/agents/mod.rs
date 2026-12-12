//! Session files of other coding agents: which file is a session's, its id, its token
//! usage (docs/design/tui/13-agents-design.md §3, F2 and F3). Pure functions over `std::fs`;
//! every call may block on the disk, so callers run them on a job or blocking thread, never
//! in view or update code.
//!
//! Only counters, ids, the folder, the model and the start time are read from a file. The
//! text of a message is never parsed into any type here.
//!
//! Verified from source: Codex CLI `rust-v0.177.3` (`codex-rs`), Gemini CLI `v0.73.0`.
//! aider writes no session id and no usage file, so it has no reader.
pub mod codex;
pub mod gemini;

use crate::agents::Usage;
use std::collections::HashMap;
use std::io::{BufRead, Read};
use std::path::{Path, PathBuf};
use std::sync::Mutex;
use std::time::{Duration, SystemTime, UNIX_EPOCH};

/// What a session file says about the session's tokens. Counters of the whole session.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct AgentUsage {
    /// The agent's own session id (what its resume command takes).
    pub session_id: Option<String>,
    /// The working folder the file names.
    pub cwd: Option<String>,
    /// The last model named.
    pub model: Option<String>,
    /// Input tokens. Codex: the thread's total input (cached included). Gemini: the sum of
    /// the per-message prompt counts, which repeat the context each turn, so it is the
    /// "billed" input, not the size of the conversation (Claude's reader sums the same way).
    pub input: u64,
    pub output: u64,
    /// Part of `input` served from the cache.
    pub cached: u64,
    /// Reasoning ("thoughts") tokens, where the agent reports them.
    pub reasoning: u64,
    /// The agent's own total when it reports one, else `input + output`.
    pub total: u64,
    /// Usage records that went into the numbers (Codex: 1 or 0; Gemini: model messages).
    pub records: u64,
    /// Lines that did not parse (never counted as usage).
    pub skipped: u64,
}

impl AgentUsage {
    /// Input plus output: the figure Neil shows next to Claude's.
    pub fn io(&self) -> u64 {
        self.input.saturating_add(self.output)
    }
}

/// One session file found by [`locate`].
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SessionFile {
    pub path: PathBuf,
    /// The agent's session id (from the file's first line, else its name).
    pub id: String,
    /// Start time (unix seconds) from the file's first line.
    pub started: Option<i64>,
}

/// The result of looking for the session of a working folder.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Lookup {
    NotFound,
    One(SessionFile),
    /// More than one file fits (two sessions in one folder in the same window): never guessed.
    Ambiguous(usize),
}

/// Which session file to look for.
#[derive(Clone, Copy, Debug)]
pub struct Query<'a> {
    /// The session's working folder (an absolute path).
    pub cwd: &'a str,
    /// The file must have been created at or after this time (the spawn time).
    pub since: SystemTime,
    /// Agent ids already taken by another Neil session: skipped.
    pub exclude: &'a [String],
}

/// File times and clocks can be a little apart.
pub const SLACK: Duration = Duration::from_secs(2);
/// Day folders looked at (Codex), newest first.
pub(crate) const MAX_DAYS: usize = 14;
/// Files looked at in one search.
pub(crate) const MAX_FILES: usize = 600;
/// A first line (session meta) longer than this is not read.
const FIRST_LINE_CAP: u64 = 1 << 20;
/// A file larger than this is read from its tail ([`TAIL`]) only.
pub(crate) const BIG_FILE: u64 = 64 << 20;
pub(crate) const TAIL: u64 = 16 << 20;

/// The agent's home: its own variable when set and not empty, else `<home>/<default>`.
pub fn agent_home(kind: Usage, env: Option<&Path>, home: &Path) -> Option<PathBuf> {
    match kind {
        Usage::Codex => Some(codex::home(env, home)),
        Usage::Gemini => Some(gemini::home(env, home)),
        _ => None,
    }
}

/// The environment variable that overrides the agent's home (read by the caller).
pub fn home_var(kind: Usage) -> Option<&'static str> {
    match kind {
        Usage::Codex => Some("CODEX_HOME"),
        Usage::Gemini => Some("GEMINI_CLI_HOME"),
        _ => None,
    }
}

/// The session created in `q.cwd` at or after `q.since`.
pub fn locate(kind: Usage, agent_home: &Path, q: &Query) -> Lookup {
    match kind {
        Usage::Codex => codex::find(agent_home, q),
        Usage::Gemini => gemini::find(agent_home, q),
        _ => Lookup::NotFound,
    }
}

/// The file of a known session `id` (the id Neil stored), created at or after `from`.
pub fn locate_id(
    kind: Usage,
    agent_home: &Path,
    cwd: &str,
    id: &str,
    from: SystemTime,
) -> Option<PathBuf> {
    if !safe_id(id) {
        return None;
    }
    match kind {
        Usage::Codex => codex::find_id(agent_home, id, from),
        Usage::Gemini => gemini::find_id(agent_home, cwd, id),
        _ => None,
    }
}

/// Read the usage of one session file (no cache).
pub fn read_usage(kind: Usage, path: &Path) -> Option<AgentUsage> {
    match kind {
        Usage::Codex => codex::read(path),
        Usage::Gemini => gemini::read(path),
        _ => None,
    }
}

/// An id Neil may store and pass on a command line: ASCII letters, digits, `-`, `_`, `.`;
/// 1 to 128 characters; not starting with `-` (it would read as a flag).
pub fn safe_id(s: &str) -> bool {
    !s.is_empty()
        && s.len() <= 128
        && !s.starts_with('-')
        && s.bytes()
            .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'-' | b'_' | b'.'))
}

/// Unix seconds of an RFC 3339 time.
pub(crate) fn unix_of(s: &str) -> Option<i64> {
    time::OffsetDateTime::parse(s, &time::format_description::well_known::Rfc3339)
        .ok()
        .map(|t| t.unix_timestamp())
}

pub(crate) fn secs(t: SystemTime) -> i64 {
    t.duration_since(UNIX_EPOCH)
        .map_or(0, |d| d.as_secs() as i64)
}

/// The first line of a file, `None` when missing, unreadable, or longer than the cap.
pub(crate) fn first_line(path: &Path) -> Option<String> {
    let f = std::fs::File::open(path).ok()?;
    let mut r = std::io::BufReader::new(f.take(FIRST_LINE_CAP));
    let mut s = String::new();
    r.read_line(&mut s).ok()?;
    (s.ends_with('\n') || (s.len() as u64) < FIRST_LINE_CAP).then_some(s)
}

/// Whether a file's folder text names `cwd` (a trailing separator is ignored).
pub(crate) fn same_dir(a: &str, b: &str) -> bool {
    let t = |s: &str| {
        let s = s.trim_end_matches(['/', '\\']);
        if s.is_empty() {
            "/".to_string()
        } else {
            s.to_string()
        }
    };
    t(a) == t(b)
}

/// Whether the file was modified at or after `since` (a file untouched since cannot have
/// been created after it).
pub(crate) fn fresh(path: &Path, since: SystemTime) -> bool {
    std::fs::metadata(path)
        .and_then(|m| m.modified())
        .is_ok_and(|t| t + SLACK >= since)
}

/// Decide from the candidates found.
pub(crate) fn pick(mut v: Vec<SessionFile>) -> Lookup {
    match v.len() {
        0 => Lookup::NotFound,
        1 => Lookup::One(v.remove(0)),
        n => Lookup::Ambiguous(n),
    }
}

/// A line reader over a file, from its tail when the file is big. Returns the lines and
/// whether the head was cut off.
pub(crate) fn lines_of(path: &Path, mut each: impl FnMut(&str)) -> Option<()> {
    use std::io::{Seek, SeekFrom};
    let mut f = std::fs::File::open(path).ok()?;
    let len = f.metadata().ok()?.len();
    let cut = len > BIG_FILE;
    if cut {
        f.seek(SeekFrom::Start(len - TAIL)).ok()?;
    }
    let mut r = std::io::BufReader::new(f);
    let mut buf = Vec::new();
    let mut first = true;
    loop {
        buf.clear();
        if r.read_until(b'\n', &mut buf).ok()? == 0 {
            break;
        }
        if cut && std::mem::take(&mut first) {
            continue; // a partial line
        }
        first = false;
        each(String::from_utf8_lossy(&buf).trim_end());
    }
    Some(())
}

/// Located files, by what was asked, so a poll does not walk the folders again.
static PATHS: Mutex<Option<HashMap<String, PathBuf>>> = Mutex::new(None);

/// The usage of one Neil session of an agent: its file found by the stored agent session
/// `id` when there is one, else by `cwd` and the time the session `started` (only when
/// exactly one file fits), then read with [`read_cached`]. Blocks on the disk.
pub fn session_usage(
    kind: Usage,
    agent_home: &Path,
    cwd: &str,
    started: SystemTime,
    id: Option<&str>,
) -> Option<AgentUsage> {
    let key = format!(
        "{kind:?}|{}|{cwd}|{}|{id:?}",
        agent_home.display(),
        secs(started)
    );
    let known = PATHS
        .lock()
        .ok()
        .and_then(|g| g.as_ref()?.get(&key).cloned())
        .filter(|p| p.is_file());
    let path = match known {
        Some(p) => p,
        None => {
            let p = match id.filter(|i| safe_id(i)) {
                Some(i) => locate_id(kind, agent_home, cwd, i, started),
                None => {
                    let q = Query {
                        cwd,
                        since: started,
                        exclude: &[],
                    };
                    match locate(kind, agent_home, &q) {
                        Lookup::One(s) => Some(s.path),
                        _ => None,
                    }
                }
            }?;
            if let Ok(mut g) = PATHS.lock() {
                let m = g.get_or_insert_with(HashMap::new);
                if m.len() >= CACHE_MAX * 4 {
                    m.clear();
                }
                m.insert(key, p.clone());
            }
            p
        }
    };
    read_cached(kind, &path)
}

/// Cached reads keyed by file, valid while `(size, mtime)` is unchanged.
type Entry = (u64, SystemTime, Option<AgentUsage>);
static CACHE: Mutex<Option<HashMap<PathBuf, Entry>>> = Mutex::new(None);
const CACHE_MAX: usize = 64;

/// [`read_usage`] read again only when the file's size or time changed.
pub fn read_cached(kind: Usage, path: &Path) -> Option<AgentUsage> {
    let m = std::fs::metadata(path).ok()?;
    let key = (m.len(), m.modified().ok()?);
    if let Ok(g) = CACHE.lock()
        && let Some((s, t, u)) = g.as_ref().and_then(|c| c.get(path))
        && (*s, *t) == key
    {
        return u.clone();
    }
    let u = read_usage(kind, path);
    if let Ok(mut g) = CACHE.lock() {
        let c = g.get_or_insert_with(HashMap::new);
        if c.len() >= CACHE_MAX {
            c.clear();
        }
        c.insert(path.to_path_buf(), (key.0, key.1, u.clone()));
    }
    u
}

#[cfg(test)]
mod tests;
