use crate::backend::*;
use crate::pty::PtyHost;
use async_trait::async_trait;
use neil_core::ids::SessionId;
use portable_pty::CommandBuilder;

// VERIFY against `claude --help`: `--cloud [description|session_id|url]` exists; `--environment <id>`
// is documented for *self-hosted* environments only. The env-var name below is unverified.
pub const CLOUD_ARGS: &[&str] = &["--cloud"];
pub const CLOUD_ENV_VAR: &str = "CLAUDE_CODE_REMOTE_ENVIRONMENT_ID";

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct CommandLine {
    pub program: String,
    pub args: Vec<String>,
    pub env: Vec<(String, String)>,
}

#[derive(Clone, Default)]
pub struct CloudCliBackend {
    host: PtyHost,
}

impl CloudCliBackend {
    pub fn new() -> Self {
        Self::default()
    }

    /// Pure. The prompt is deliberately absent: it is written to the PTY after spawn.
    pub fn command_for(spec: &SpawnSpec) -> CommandLine {
        CommandLine {
            program: spec.claude_bin.clone(),
            args: CLOUD_ARGS.iter().map(|s| s.to_string()).collect(),
            env: vec![
                (CLOUD_ENV_VAR.into(), spec.cloud_env_id.clone()),
                ("NEIL_SESSION_ID".into(), spec.session_id.to_string()),
            ],
        }
    }
}

#[async_trait]
impl SessionBackend for CloudCliBackend {
    async fn spawn(&self, spec: SpawnSpec) -> Result<SpawnedSession, BackendError> {
        let cl = Self::command_for(&spec);
        let mut cmd = CommandBuilder::new(&cl.program);
        cmd.args(&cl.args);
        for (k, v) in &cl.env {
            cmd.env(k, v);
        }
        if let Some(cwd) = &spec.cwd {
            cmd.cwd(cwd);
        }
        let s = self.host.spawn_command(&spec.session_id, cmd, spec.size)?;
        if !spec.prompt.is_empty() {
            let mut p = spec.prompt.clone().into_bytes();
            p.push(b'\r');
            self.host.write(&spec.session_id, &p)?;
        }
        Ok(s)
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
