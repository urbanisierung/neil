//! What the engine needs from the rest of neil. The desktop app implements it over the
//! orchestrator, runner and bridges; tests use a mock.
use async_trait::async_trait;
use neil_runner::Secret;
use serde_json::Value;
use std::{path::PathBuf, time::Duration};

#[derive(Clone, Debug, Default, PartialEq)]
pub struct ClaudeReq {
    pub prompt: String,
    pub repo: Option<String>,
    pub env: Option<String>,
    pub title: Option<String>,
    pub profile: Option<String>,
    /// `where = "local" | "cloud"`; `None` ⇒ the profile's `default_location`.
    pub location: Option<neil_core::Location>,
    /// Working directory of a local session (literal, validated by the orchestrator).
    pub dir: Option<String>,
    /// `agent = "claude" | "opencode"`; `None` ⇒ the profile's `default_agent`.
    pub agent: Option<neil_core::Agent>,
}

#[derive(Clone, Debug, PartialEq, Default)]
pub struct SessionState {
    pub ended: bool,
    pub status: String,
    pub exit_code: Option<i64>,
    /// Still running, and claude finished its turn (`vt.idle`) with nothing pending after
    /// it: no decision, no blocking screen, no new turn.
    pub turn_done: bool,
}

/// One process, argv only. `env` values may hold secrets: never log this struct.
pub struct ProcSpec {
    pub argv: Vec<String>,
    pub cwd: Option<PathBuf>,
    pub env: Vec<(String, EnvVal)>,
    /// Names copied from neil's environment on top of [`crate::proc::BASELINE`].
    pub inherit: Vec<String>,
}
pub enum EnvVal {
    Plain(String),
    Secret(Secret),
}
impl EnvVal {
    pub fn expose(&self) -> &str {
        match self {
            EnvVal::Plain(s) => s,
            EnvVal::Secret(s) => s.expose(),
        }
    }
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct ProcOut {
    pub code: Option<i32>,
    pub stdout: String,
    pub stderr: String,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum GhRead {
    View,
    Checks,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum GhWrite {
    Comment {
        pr: String,
        body: String,
    },
    AutoMerge {
        pr: String,
    },
    /// An approving review pinned to the head the host reads now; only in a confirmed run.
    Approve {
        pr: String,
    },
}

#[async_trait]
pub trait Host: Send + Sync {
    async fn spawn_claude(&self, req: ClaudeReq) -> Result<String, String>;
    async fn session_state(&self, id: &str) -> Result<SessionState, String>;
    /// Stop a session this run started (a `claude` step whose turn finished).
    async fn terminate(&self, _id: &str) -> Result<(), String> {
        Err("this host cannot stop sessions".into())
    }
    /// Drive hosted sessions (pump output, watchdog). Called while waiting.
    async fn tick(&self) {}
    /// Pending question of a session (redacted), if it shows a prompt now.
    async fn pending_question(&self, id: &str) -> Result<Option<String>, String>;
    /// Answer through the orchestrator's guarded path. `answer`: y / n / enter / 1–9.
    async fn answer(&self, id: &str, answer: &str) -> Result<(), String>;
    async fn run_process(&self, p: ProcSpec) -> Result<ProcOut, String> {
        crate::proc::run(p).await
    }
    async fn gh_read(&self, what: GhRead, pr: &str) -> Result<Value, String>;
    /// CAS-verified write; returns the outcome text. Never retried by the engine.
    async fn gh_write(&self, w: GhWrite) -> Result<String, String>;
    async fn notify(&self, title: &str, text: &str) -> Result<(), String>;
    /// Keychain (or `NEIL_SECRET_<NAME>`) lookup. Fails closed.
    fn secret(&self, name: &str) -> Result<Secret, String>;
    /// Poll interval while waiting on sessions / conditions.
    fn poll(&self) -> Duration {
        Duration::from_secs(1)
    }
}

/// `owner/repo#n` or `https://github.com/owner/repo/pull/n` → (`owner/repo`, n).
pub fn parse_pr(s: &str) -> Result<(neil_core::RepoSlug, u64), String> {
    let s = s.trim();
    let (repo, n) = if let Some(rest) = s.strip_prefix("https://github.com/") {
        let p: Vec<&str> = rest.trim_end_matches('/').split('/').collect();
        match p[..] {
            [o, r, "pull", n, ..] => (format!("{o}/{r}"), n.to_string()),
            _ => return Err(format!("not a pull request URL: {s:?}")),
        }
    } else {
        let (r, n) = s
            .split_once('#')
            .ok_or(format!("pull request must be owner/repo#n: {s:?}"))?;
        (r.to_string(), n.to_string())
    };
    let n: u64 = n.parse().map_err(|_| format!("bad PR number in {s:?}"))?;
    let repo = repo.parse().map_err(|e| format!("{e}"))?;
    Ok((repo, n))
}

#[cfg(test)]
mod tests {
    #[test]
    fn pr_forms() {
        let (r, n) = super::parse_pr("acme/api#42").unwrap();
        assert_eq!((r.to_string().as_str(), n), ("acme/api", 42));
        let (r, n) = super::parse_pr("https://github.com/acme/api/pull/7").unwrap();
        assert_eq!((r.to_string().as_str(), n), ("acme/api", 7));
        assert!(super::parse_pr("acme/api").is_err());
        assert!(super::parse_pr("-x/y#1").is_err());
    }
}
