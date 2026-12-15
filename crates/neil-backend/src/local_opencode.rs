use crate::backend::*;
use crate::cloud_cli::CommandLine;
use crate::local_claude::{PromptArg, spawn_local_blocking};
use crate::pty::PtyHost;
use async_trait::async_trait;
use neil_core::ids::SessionId;

/// The opencode TUI (`opencode --prompt "<prompt>"`) in a PTY, in the session's validated
/// working directory on this machine. Same environment isolation as [`crate::LocalClaudeBackend`]. Claude-only inputs are never translated:
/// registered CLI tool argv is refused, the profile's `CLAUDE_*` variables are dropped, and
/// `permission_mode` is not applied (opencode's own `permissions` config governs; see
/// docs/OPENCODE.md) Not enforced: `plan` (read-only) is not refused, only warned about (see docs/OPENCODE.md).
#[derive(Clone, Default)]
pub struct LocalOpencodeBackend {
    host: PtyHost,
}

impl LocalOpencodeBackend {
    pub fn new() -> Self {
        Self::default()
    }

    /// Pure. The full command line of a local opencode session given Neil's environment
    /// `inherited`. The prompt and `extra.env` are deliberately absent (set on the child only).
    pub fn command_with_env(
        spec: &SpawnSpec,
        inherited: impl IntoIterator<Item = (String, String)>,
    ) -> Result<CommandLine, BackendError> {
        if spec.agent != neil_core::Agent::Opencode {
            return Err(BackendError::Spawn(format!(
                "{} session sent to the opencode backend",
                spec.agent
            )));
        }
        if spec.location != neil_core::Location::Local {
            return Err(BackendError::NotSupported(
                "opencode runs local sessions only",
            ));
        }
        if !spec.extra.args.is_empty() {
            return Err(BackendError::Spawn(
                "registered CLI tool arguments are for claude only".into(),
            ));
        }
        let profile_env: Vec<(String, String)> = spec
            .profile_env
            .iter()
            .filter(|(k, _)| !k.starts_with("CLAUDE_"))
            .cloned()
            .collect();
        let own = [("NEIL_SESSION_ID".to_string(), spec.session_id.to_string())];
        Ok(CommandLine {
            program: spec.agent_bin.clone(),
            args: vec![],
            env: neil_core::config::process_env_granted(
                inherited,
                &spec.granted_env,
                &profile_env,
                &own,
            ),
        })
    }
}

#[async_trait]
impl SessionBackend for LocalOpencodeBackend {
    async fn spawn(&self, spec: SpawnSpec) -> Result<SpawnedSession, BackendError> {
        spawn_local_blocking(
            &self.host,
            spec,
            PromptArg::Flag("--prompt".into()),
            Self::command_with_env,
        )
        .await
    }
    async fn reattach(
        &self,
        id: &SessionId,
        _: neil_core::Agent,
        keep: &HolderLayer,
    ) -> Result<SpawnedSession, BackendError> {
        crate::local_claude::reattach_blocking(&self.host, id, keep).await
    }
    async fn send_input(&self, id: &SessionId, bytes: &[u8]) -> Result<(), BackendError> {
        self.host.write(id, bytes)
    }
    async fn resize(&self, id: &SessionId, rows: u16, cols: u16) -> Result<(), BackendError> {
        self.host.resize(id, rows, cols)
    }
    async fn terminate(&self, id: &SessionId) -> Result<(), BackendError> {
        self.host.terminate(id)
    }
    fn pid(&self, id: &SessionId) -> Option<u32> {
        self.host.pid(id)
    }
}
