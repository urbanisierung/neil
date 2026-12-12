//! The helper process that asks the local `claude` CLI for the cloud session list
//! (docs/design/cloud-api.md, Route A). Neil is the "host" of a headless CLI: it writes control
//! requests on the child's stdin and reads the answers from its stdout. The CLI uses its own
//! login; Neil reads no token and never sends a `user` message, so no model turn starts.
//!
//! Blocking (std process + one reader thread): call it from `spawn_blocking`.

use crate::CommandLine;
use neil_core::{
    cloud_api::{self, CloudSession, ListAnswer, TranscriptPage, Unavailable},
    cloud_routines::{self, RunsAnswer},
    limits::{self, LiveStatus},
};
use std::{
    io::{BufRead, BufReader, Read, Write},
    path::PathBuf,
    process::{Child, ChildStdin, Command, Stdio},
    sync::mpsc::{Receiver, RecvTimeoutError, sync_channel},
    time::{Duration, Instant},
};

/// Arguments of the helper: headless, stream-json both ways. No prompt.
pub const CLOUD_HOST_ARGS: &[&str] = &[
    "-p",
    "--input-format",
    "stream-json",
    "--output-format",
    "stream-json",
    "--verbose",
];
/// Longest stdout line read; a longer one is cut (and then does not parse: "no answer").
pub const MAX_LINE: u64 = 16 * 1024 * 1024;
/// Longest wait for the `get_usage` answer after a list: an old CLI may never answer it, and the
/// list must not wait a whole timeout for that.
pub const USAGE_TIMEOUT: Duration = Duration::from_secs(5);
/// Longest wait for the runs answer (one page) after the list.
pub const RUNS_TIMEOUT: Duration = Duration::from_secs(15);
/// Most `rate_limit_event` lines kept per helper run.
const MAX_LIVE: usize = 16;

#[derive(Clone, Debug)]
pub struct CloudHostSpec {
    /// The profile's `claude` binary.
    pub program: String,
    /// The profile's variables (`CLAUDE_CONFIG_DIR` of that login).
    pub profile_env: Vec<(String, String)>,
    /// An empty scratch directory: the helper adds no project state to a real checkout.
    pub cwd: PathBuf,
    /// For one answer.
    pub timeout: Duration,
}

#[derive(Clone, Debug, thiserror::Error, PartialEq, Eq)]
pub enum CloudHostError {
    #[error("claude could not be started: {0}")]
    Spawn(String),
    /// No answer line in time, or the CLI exited first: an old CLI, or a connection the
    /// requests are not served on.
    #[error("claude did not answer")]
    NoAnswer,
    #[error("the cloud list is unavailable: {0:?}")]
    Unavailable(Unavailable),
}

/// Result of one poll.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct CloudList {
    pub sessions: Vec<CloudSession>,
    /// True when the poll stopped before the end of the list (older pages were not read).
    pub partial: bool,
    pub pages: usize,
    /// The `get_usage` body for the login, when the CLI answered it (experimental: parse with
    /// `neil_core::limits::usage_from_value`). `None` never fails the list.
    pub usage: Option<serde_json::Value>,
    /// `rate_limit_event` lines the helper printed meanwhile (rare: no turn runs).
    pub live: Vec<LiveStatus>,
    /// The runs of the login's scheduled tasks (docs/design/cloud-routines.md): `None` when
    /// the CLI did not answer the runs request (never fails the list).
    pub runs: Option<RunsAnswer>,
}

/// Pure. The child gets exactly this environment (`env_clear` first): the allowlisted part of
/// `inherited`, then the profile's variables. A token in Neil's own environment is not passed.
pub fn command_for(
    spec: &CloudHostSpec,
    inherited: impl IntoIterator<Item = (String, String)>,
) -> CommandLine {
    CommandLine {
        program: spec.program.clone(),
        args: CLOUD_HOST_ARGS.iter().map(|s| s.to_string()).collect(),
        env: neil_core::config::process_env(inherited, &spec.profile_env, &[]),
    }
}

/// One running helper. Dropping it closes stdin and kills the child.
struct Host {
    child: Child,
    stdin: Option<ChildStdin>,
    lines: Receiver<String>,
    timeout: Duration,
    next: u32,
    live: Vec<LiveStatus>,
    /// The CLI printed its `system`/`init` line: it runs headless and reads requests.
    inited: std::sync::Arc<std::sync::atomic::AtomicBool>,
}

impl Host {
    fn start(spec: &CloudHostSpec) -> Result<Self, CloudHostError> {
        let c = command_for(spec, std::env::vars());
        let mut child = Command::new(&c.program)
            .args(&c.args)
            .env_clear()
            .envs(c.env)
            .current_dir(&spec.cwd)
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::null())
            .spawn()
            .map_err(|e| CloudHostError::Spawn(e.kind().to_string()))?;
        let stdin = child.stdin.take();
        let stdout = child.stdout.take();
        let (tx, lines) = sync_channel::<String>(64);
        let inited = std::sync::Arc::new(std::sync::atomic::AtomicBool::new(false));
        let seen = inited.clone();
        std::thread::spawn(move || {
            let Some(out) = stdout else { return };
            let mut r = BufReader::new(out);
            loop {
                let mut buf = Vec::new();
                match (&mut r).take(MAX_LINE).read_until(b'\n', &mut buf) {
                    Ok(0) | Err(_) => return,
                    Ok(_) => {}
                }
                // Only control responses and limit events matter; other output is dropped here.
                let line = String::from_utf8_lossy(&buf);
                if line.contains("\"init\"") && line.contains("\"system\"") {
                    seen.store(true, std::sync::atomic::Ordering::Release);
                }
                let keep = line.contains("control_response") || line.contains("rate_limit_event");
                if keep && tx.send(line.into_owned()).is_err() {
                    return;
                }
            }
        });
        Ok(Self {
            child,
            stdin,
            lines,
            timeout: spec.timeout,
            next: 0,
            live: vec![],
            inited,
        })
    }

    /// Writes one request (built by `make` from a fresh request id) and waits for its answer.
    fn ask<T>(
        &mut self,
        make: impl FnOnce(&str) -> String,
        parse: impl Fn(&str, &str) -> Option<T>,
    ) -> Result<T, CloudHostError> {
        let timeout = self.timeout;
        self.ask_within(timeout, make, parse)
    }

    fn ask_within<T>(
        &mut self,
        timeout: Duration,
        make: impl FnOnce(&str) -> String,
        parse: impl Fn(&str, &str) -> Option<T>,
    ) -> Result<T, CloudHostError> {
        self.next += 1;
        let id = format!("neil-{}", self.next);
        let stdin = self.stdin.as_mut().ok_or(CloudHostError::NoAnswer)?;
        writeln!(stdin, "{}", make(&id))
            .and_then(|()| stdin.flush())
            .map_err(|_| CloudHostError::NoAnswer)?;
        let until = Instant::now() + timeout;
        loop {
            let left = until.saturating_duration_since(Instant::now());
            match self.lines.recv_timeout(left) {
                Ok(line) => {
                    if let Some(l) = limits::parse_rate_limit_event(&line) {
                        if self.live.len() < MAX_LIVE {
                            self.live.push(l);
                        }
                        continue;
                    }
                    if let Some(a) = parse(&line, &id) {
                        return Ok(a);
                    }
                }
                // The helper exited before `initialize` (an old CLI refusing these flags):
                // this version cannot list cloud sessions.
                Err(RecvTimeoutError::Disconnected)
                    if !self.inited.load(std::sync::atomic::Ordering::Acquire) =>
                {
                    return Err(CloudHostError::Unavailable(Unavailable::Unsupported));
                }
                Err(RecvTimeoutError::Timeout | RecvTimeoutError::Disconnected) => {
                    return Err(CloudHostError::NoAnswer);
                }
            }
        }
    }
}

impl Drop for Host {
    fn drop(&mut self) {
        self.stdin = None;
        let _ = self.child.kill();
        let _ = self.child.wait();
    }
}

/// Lists the cloud sessions of the profile's login: pages until the list ends, a page holds
/// nothing adoptable (see [`cloud_api::stop_after`]) or [`cloud_api::MAX_PAGES`] is reached.
/// Starts and stops one helper process.
pub fn list_sessions(
    spec: &CloudHostSpec,
    now: i64,
    adopt_max_age_secs: i64,
) -> Result<CloudList, CloudHostError> {
    let mut host = Host::start(spec)?;
    let mut out = CloudList::default();
    let mut cursor: Option<String> = None;
    loop {
        let answer = host.ask(
            |id| cloud_api::list_request(id, cursor.as_deref()),
            cloud_api::parse_list,
        )?;
        let page = match answer {
            ListAnswer::Ok(p) => p,
            ListAnswer::Unavailable(u) => return Err(CloudHostError::Unavailable(u)),
        };
        out.pages += 1;
        let stop = cloud_api::stop_after(&page, now, adopt_max_age_secs);
        let more = page.next_cursor.is_some();
        // A repeated cursor would loop forever on a broken service.
        let repeated = more && page.next_cursor == cursor;
        cursor = page.next_cursor;
        for s in page.sessions {
            if !out.sessions.iter().any(|k| k.id == s.id) {
                out.sessions.push(s);
            }
        }
        if stop || repeated || out.pages >= cloud_api::MAX_PAGES {
            out.partial = more;
            break;
        }
    }
    // Same helper, one more request: the login's usage. A missing answer is no failure.
    let wait = spec.timeout.min(USAGE_TIMEOUT);
    out.usage = host
        .ask_within(
            wait,
            cloud_api::usage_request,
            cloud_api::parse_usage_answer,
        )
        .ok()
        .and_then(Result::ok);
    // And the runs of the login's scheduled tasks: one page, same helper.
    out.runs = host
        .ask_within(
            spec.timeout.min(RUNS_TIMEOUT),
            cloud_routines::runs_request,
            cloud_routines::parse_runs,
        )
        .ok();
    out.live = std::mem::take(&mut host.live);
    Ok(out)
}

/// One transcript page of `session_id` (the newest page the CLI gives without a cursor), at
/// most `limit` entries. Starts and stops one helper process. Read once when a waiting row is
/// opened, never polled.
pub fn transcript(
    spec: &CloudHostSpec,
    session_id: &str,
    limit: u32,
) -> Result<TranscriptPage, CloudHostError> {
    // checked before a process starts
    cloud_api::transcript_request("x", session_id, None, limit)
        .ok_or(CloudHostError::Unavailable(Unavailable::Unsupported))?;
    let mut host = Host::start(spec)?;
    host.ask(
        |id| cloud_api::transcript_request(id, session_id, None, limit).unwrap_or_default(),
        cloud_api::parse_transcript,
    )?
    .map_err(CloudHostError::Unavailable)
}
