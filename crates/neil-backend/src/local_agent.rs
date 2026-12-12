use crate::backend::*;
use crate::cloud_cli::CommandLine;
use crate::local_claude::{PromptArg, spawn_local_blocking};
use crate::pty::PtyHost;
use async_trait::async_trait;
use neil_core::ids::SessionId;

/// A table agent (codex, gemini, aider or a `[[agent]]` from the user config) in a PTY, in
/// the session's validated working directory: `<bin> <args…>` with the prompt where the
/// table says (`extra.agent`). Same environment isolation as opencode
/// ([`crate::LocalOpencodeBackend`]): claude tool argv refused, the profile's `CLAUDE_*`
/// variables dropped, `permission_mode` not applied (the agent's own config decides; see
/// docs/AGENTS.md).
#[derive(Clone, Default)]
pub struct LocalAgentBackend {
    host: PtyHost,
}

impl LocalAgentBackend {
    pub fn new() -> Self {
        Self::default()
    }

    /// Pure. The full command line given Neil's environment `inherited`. The prompt and
    /// `extra.env` are deliberately absent (set on the child only).
    pub fn command_with_env(
        spec: &SpawnSpec,
        inherited: impl IntoIterator<Item = (String, String)>,
    ) -> Result<CommandLine, BackendError> {
        if matches!(
            spec.agent,
            neil_core::Agent::Claude | neil_core::Agent::Opencode
        ) {
            return Err(BackendError::Spawn(format!(
                "{} session sent to the agent table backend",
                spec.agent
            )));
        }
        if spec.location != neil_core::Location::Local {
            return Err(BackendError::NotSupported(
                "this agent runs local sessions only",
            ));
        }
        if !spec.extra.args.is_empty() {
            return Err(BackendError::Spawn(
                "registered CLI tool arguments are for claude only".into(),
            ));
        }
        let launch = spec.extra.agent.as_ref().ok_or_else(|| {
            BackendError::Spawn(format!("no start arguments for agent {}", spec.agent))
        })?;
        if launch.args.iter().any(|a| a.chars().any(char::is_control)) {
            return Err(BackendError::Spawn(
                "agent arguments contain a control character".into(),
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
            args: launch.args.clone(),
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
impl SessionBackend for LocalAgentBackend {
    async fn spawn(&self, spec: SpawnSpec) -> Result<SpawnedSession, BackendError> {
        let at = (spec.extra.agent.as_ref())
            .map(|l| PromptArg::from(&l.prompt))
            .unwrap_or(PromptArg::None);
        spawn_local_blocking(&self.host, spec, at, Self::command_with_env).await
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
