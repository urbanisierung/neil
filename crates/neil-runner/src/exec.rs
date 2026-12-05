use crate::{runner::RunnerError, shape::Rendered};
use async_trait::async_trait;
use std::{
    collections::{HashMap, VecDeque},
    process::Stdio,
    sync::Mutex,
    time::Duration,
};
use tokio::io::{AsyncRead, AsyncReadExt, AsyncWriteExt};

#[derive(Clone, Debug, PartialEq, Eq, Default)]
pub struct Output {
    pub code: i32,
    pub stdout: String,
    pub stderr: String,
}

#[async_trait]
pub trait Exec: Send + Sync {
    /// Runs a rendered shape. Returns `Ok` for any exit code; `Err` only for
    /// spawn/IO failure or timeout.
    async fn run(&self, r: &Rendered, timeout: Duration) -> Result<Output, RunnerError>;
}

/// Output cap of a runner child. `gh` JSON lists (pages of PRs/runs) are the largest legitimate
/// output; 8 MiB is far above them and still bounds memory.
pub const MAX_OUTPUT: usize = 8 * 1024 * 1024;

/// Read a child's pipe, keeping at most `cap` bytes. Keeps draining past the cap (so the child
/// never blocks on a full pipe) and reports that it was exceeded: callers must fail closed
/// rather than parse the truncated bytes.
pub async fn read_capped<R: AsyncRead + Unpin>(r: Option<R>, cap: usize) -> (Vec<u8>, bool) {
    let (mut buf, mut over) = (vec![], false);
    if let Some(mut r) = r {
        let mut chunk = [0u8; 8192];
        while let Ok(n) = r.read(&mut chunk).await {
            if n == 0 {
                break;
            }
            let room = cap.saturating_sub(buf.len());
            if n > room {
                over = true;
            }
            buf.extend_from_slice(&chunk[..n.min(room)]);
        }
    }
    (buf, over)
}

/// Real process execution: no shell, cleared env + allowlist, killed on drop.
pub struct ProcessExec {
    env: Vec<(String, String)>,
}

/// Inherited variables besides `GH_*`: what `gh` / `git` need to find their stored login
/// (config dir, OS keyring over D-Bus), reach the network (proxy, CA bundle) and run.
/// No other token: `GITHUB_TOKEN` and friends are not passed (see `docs/SECURITY.md`).
const KEEP_ENV: &[&str] = &[
    "PATH",
    "HOME",
    "USER",
    "LOGNAME",
    "LANG",
    "XDG_CONFIG_HOME",
    "XDG_DATA_HOME",
    "XDG_CACHE_HOME",
    "XDG_STATE_HOME",
    "XDG_RUNTIME_DIR",
    "DBUS_SESSION_BUS_ADDRESS",
    "HTTPS_PROXY",
    "HTTP_PROXY",
    "NO_PROXY",
    "ALL_PROXY",
    "https_proxy",
    "http_proxy",
    "no_proxy",
    "all_proxy",
    "SSL_CERT_FILE",
    "SSL_CERT_DIR",
];

/// Windows only (names compared case-insensitively there): profile and config dirs gh
/// keeps its login under, and what a Go / Git for Windows binary needs to start.
const KEEP_ENV_WINDOWS: &[&str] = &[
    "APPDATA",
    "LOCALAPPDATA",
    "USERPROFILE",
    "SYSTEMROOT",
    "SYSTEMDRIVE",
    "WINDIR",
    "PROGRAMDATA",
    "TEMP",
    "TMP",
    "PATHEXT",
    "HOMEDRIVE",
    "HOMEPATH",
    "USERNAME",
];

fn keep_env(k: &str) -> bool {
    k.starts_with("GH_")
        || KEEP_ENV.contains(&k)
        || (cfg!(windows)
            && (KEEP_ENV_WINDOWS.iter().any(|w| w.eq_ignore_ascii_case(k))
                || KEEP_ENV.iter().any(|w| w.eq_ignore_ascii_case(k))))
}

impl ProcessExec {
    pub fn new() -> Self {
        Self::from_env(std::env::vars())
    }
    /// Keeps only `GH_*` and the explicit [`KEEP_ENV`] allowlist (plus [`KEEP_ENV_WINDOWS`]
    /// on Windows), then forces non-interactive flags and `GIT_OPTIONAL_LOCKS=0`.
    pub fn from_env(vars: impl IntoIterator<Item = (String, String)>) -> Self {
        let mut env: Vec<(String, String)> =
            vars.into_iter().filter(|(k, _)| keep_env(k)).collect();
        for (k, v) in [
            ("GH_PROMPT_DISABLED", "1"),
            ("GH_NO_UPDATE_NOTIFIER", "1"),
            ("GIT_TERMINAL_PROMPT", "0"),
            ("NO_COLOR", "1"),
            ("GIT_CONFIG_NOSYSTEM", "1"),
            // `git status` and friends take no `.git/index.lock`, so the user's own `git
            // commit` never fails because Neil is looking (blocking audit B16).
            ("GIT_OPTIONAL_LOCKS", "0"),
        ] {
            env.retain(|(ek, _)| ek != k);
            env.push((k.into(), v.into()));
        }
        Self { env }
    }
    pub fn env_names(&self) -> Vec<&str> {
        self.env.iter().map(|(k, _)| k.as_str()).collect()
    }
}
impl Default for ProcessExec {
    fn default() -> Self {
        Self::new()
    }
}

#[async_trait]
impl Exec for ProcessExec {
    async fn run(&self, r: &Rendered, timeout: Duration) -> Result<Output, RunnerError> {
        let mut cmd = tokio::process::Command::new(r.program());
        cmd.args(r.argv())
            .env_clear()
            .envs(self.env.iter().map(|(k, v)| (k, v)))
            .stdin(if r.stdin().is_some() {
                Stdio::piped()
            } else {
                Stdio::null()
            })
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .kill_on_drop(true);
        let fut = async {
            let mut child = cmd.spawn().map_err(|e| RunnerError::Io(e.to_string()))?;
            if let (Some(data), Some(mut si)) = (r.stdin(), child.stdin.take()) {
                si.write_all(data)
                    .await
                    .map_err(|e| RunnerError::Io(e.to_string()))?;
                drop(si);
            }
            let ((out, o_over), (err, e_over), st) = tokio::join!(
                read_capped(child.stdout.take(), MAX_OUTPUT),
                read_capped(child.stderr.take(), MAX_OUTPUT),
                child.wait()
            );
            let st = st.map_err(|e| RunnerError::Io(e.to_string()))?;
            if o_over || e_over {
                return Err(RunnerError::Io(format!(
                    "output exceeds {} MiB",
                    MAX_OUTPUT >> 20
                )));
            }
            Ok(Output {
                code: st.code().unwrap_or(-1),
                stdout: String::from_utf8_lossy(&out).into_owned(),
                stderr: String::from_utf8_lossy(&err).into_owned(),
            })
        };
        tokio::time::timeout(timeout, fut)
            .await
            .map_err(|_| RunnerError::Timeout)?
    }
}

/// Scripted exec for tests. Replies are queued per shape name; the last reply
/// for a shape is sticky. Unscripted shapes fail with `Io`.
#[derive(Default)]
pub struct MockExec {
    replies: Mutex<HashMap<&'static str, VecDeque<Result<Output, RunnerError>>>>,
    calls: Mutex<Vec<Rendered>>,
}

impl MockExec {
    pub fn new() -> Self {
        Self::default()
    }
    pub fn script(&self, shape: &'static str, reply: Result<Output, RunnerError>) -> &Self {
        self.replies
            .lock()
            .expect("mock lock")
            .entry(shape)
            .or_default()
            .push_back(reply);
        self
    }
    pub fn ok(&self, shape: &'static str, stdout: &str) -> &Self {
        self.script(
            shape,
            Ok(Output {
                code: 0,
                stdout: stdout.into(),
                stderr: String::new(),
            }),
        )
    }
    pub fn calls(&self) -> Vec<Rendered> {
        self.calls.lock().expect("mock lock").clone()
    }
    pub fn count(&self, shape: &str) -> usize {
        self.calls().iter().filter(|r| r.shape() == shape).count()
    }
}

#[async_trait]
impl Exec for MockExec {
    async fn run(&self, r: &Rendered, _timeout: Duration) -> Result<Output, RunnerError> {
        self.calls.lock().expect("mock lock").push(r.clone());
        let mut m = self.replies.lock().expect("mock lock");
        match m.get_mut(r.shape()) {
            Some(q) if q.len() > 1 => q.pop_front().expect("non-empty"),
            Some(q) if q.len() == 1 => q[0].clone(),
            _ => Err(RunnerError::Io(format!("unscripted shape {}", r.shape()))),
        }
    }
}
