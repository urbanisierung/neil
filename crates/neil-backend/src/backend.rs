use async_trait::async_trait;
use bytes::Bytes;
use neil_core::ids::{EnvId, SessionId};
use std::path::PathBuf;
use tokio::sync::{mpsc, oneshot};

/// Terminal size (own type: callers need not depend on neil-vt).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct PtySize {
    pub rows: u16,
    pub cols: u16,
}

#[derive(Clone, Debug)]
pub struct SpawnSpec {
    pub session_id: SessionId,
    pub env: EnvId,
    pub cloud_env_id: String,
    pub prompt: String,
    pub cwd: Option<PathBuf>,
    pub size: PtySize,
    /// Program of `agent` (the profile's `claude_bin` or `opencode_bin`).
    pub agent_bin: String,
    /// Coding agent this session runs (claude or opencode).
    pub agent: neil_core::Agent,
    /// Profile (Claude login) this process runs under.
    pub profile: String,
    /// The profile's own variables (`CLAUDE_CONFIG_DIR`, `HOME`). Only an allowlist of Neil's
    /// own variables is inherited before these are applied (`neil_core::config::process_env`).
    pub profile_env: Vec<(String, String)>,
    /// Extra `claude` argv and env (registered CLI tools). Filled at spawn time.
    pub extra: LaunchExtras,
    /// Cloud (`claude --cloud`) or local (`claude` in `cwd` on this machine).
    pub location: neil_core::Location,
    /// Claude Code's permission mode for a local session (ignored for cloud).
    pub permission_mode: neil_core::PermissionMode,
    /// Names of Neil's own variables granted to a local session (profile `local_env`).
    pub granted_env: Vec<String>,
}

/// Extra argv and env for the `claude` child. Env values may be secrets: `Debug`
/// prints names only, values are zeroized on drop and only ever set on the child.
#[derive(Clone, Default)]
pub struct LaunchExtras {
    pub args: Vec<String>,
    pub env: Vec<(String, zeroize::Zeroizing<String>)>,
    /// Hook layer of a local `claude` (wake hints; see [`crate::HookLayer`]).
    pub hooks: Option<crate::HookLayer>,
    /// Claude permission rules (`Bash(<exact command>)`) the person accepted for this
    /// directory (improve PLAN 12.3). Written into the hook layer's settings file
    /// (`permissions.allow`) only: no file, no rules; never argv, never `~/.claude`.
    pub allow: Vec<String>,
    /// Keep the session's process across a restart of Neil (`global.keep_sessions`; unix,
    /// local sessions): it runs under a holder process (see `crate::holder`).
    pub keep: Option<HolderLayer>,
    /// How a table agent starts (codex, gemini, aider, `[[agent]]`; see
    /// [`crate::LocalAgentBackend`]). Set by the orchestrator from `neil_core::agents::spec`.
    pub agent: Option<AgentLaunch>,
}

/// The agent table's part of a start: arguments (the agent's `args`, or its `resume` argv)
/// and where the prompt goes.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct AgentLaunch {
    pub args: Vec<String>,
    pub prompt: neil_core::agents::PromptAt,
}

/// Where a kept session's holder lives. Set by the orchestrator; `None` = no holder.
#[derive(Clone, Debug)]
pub struct HolderLayer {
    /// The holders dir (`<data_dir>/holders`, made 0700): one socket and one key per session.
    pub dir: PathBuf,
    /// The program that becomes the holder (`<exe> pty-holder`).
    pub exe: PathBuf,
    /// A holder nobody is attached to for this long stops its session and exits.
    pub ttl: std::time::Duration,
}

impl HolderLayer {
    /// The holders dir of a data dir.
    pub fn dir_in(data_dir: &std::path::Path) -> PathBuf {
        data_dir.join("holders")
    }
}

impl std::fmt::Debug for LaunchExtras {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("LaunchExtras")
            .field("args", &self.args)
            .field(
                "env",
                &self.env.iter().map(|(k, _)| k.as_str()).collect::<Vec<_>>(),
            )
            .field("hooks", &self.hooks.is_some())
            .field("allow", &self.allow.len())
            .field("keep", &self.keep.is_some())
            .field("agent", &self.agent)
            .finish()
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct ExitStatus {
    pub code: Option<i32>,
}

pub struct SpawnedSession {
    pub pid: u32,
    pub output: mpsc::Receiver<Bytes>,
    pub exit: oneshot::Receiver<ExitStatus>,
}

#[derive(Debug, thiserror::Error)]
pub enum BackendError {
    #[error("spawn failed: {0}")]
    Spawn(String),
    #[error("session not found: {0}")]
    NotFound(SessionId),
    #[error("io: {0}")]
    Io(String),
    #[error("not supported: {0}")]
    NotSupported(&'static str),
    #[error("closed")]
    Closed,
}

#[async_trait]
pub trait SessionBackend: Send + Sync {
    async fn spawn(&self, spec: SpawnSpec) -> Result<SpawnedSession, BackendError>;
    /// Attaches again to a local session an earlier Neil kept under a holder
    /// ([`LaunchExtras::keep`]). Backends without holders refuse.
    async fn reattach(
        &self,
        _id: &SessionId,
        _agent: neil_core::Agent,
        _keep: &HolderLayer,
    ) -> Result<SpawnedSession, BackendError> {
        Err(BackendError::NotSupported("kept sessions"))
    }
    async fn send_input(&self, id: &SessionId, bytes: &[u8]) -> Result<(), BackendError>;
    async fn resize(&self, id: &SessionId, rows: u16, cols: u16) -> Result<(), BackendError>;
    async fn terminate(&self, id: &SessionId) -> Result<(), BackendError>;
    fn pid(&self, id: &SessionId) -> Option<u32>;
}
