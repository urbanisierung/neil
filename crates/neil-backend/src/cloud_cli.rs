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
    /// `env` lists only what Neil sets; see [`Self::command_with_env`] for the full set.
    /// `spec.extra.env` is deliberately absent too (secrets): it is set in `spawn` only.
    pub fn command_for(spec: &SpawnSpec) -> CommandLine {
        Self::command_with_env(spec, std::iter::empty())
    }

    /// Pure. The complete environment of the child: `inherited` minus every `CLAUDE_*` /
    /// `ANTHROPIC_*` variable (and anything the profile overrides), then the profile's
    /// variables, then Neil's own. The child gets exactly this (`env_clear` first), so a
    /// session never sees another profile's login.
    pub fn command_with_env(
        spec: &SpawnSpec,
        inherited: impl IntoIterator<Item = (String, String)>,
    ) -> CommandLine {
        let own = [
            (CLOUD_ENV_VAR.to_string(), spec.cloud_env_id.clone()),
            ("NEIL_SESSION_ID".to_string(), spec.session_id.to_string()),
        ];
        CommandLine {
            program: spec.claude_bin.clone(),
            args: CLOUD_ARGS
                .iter()
                .map(|s| s.to_string())
                .chain(spec.extra.args.iter().cloned())
                .collect(),
            env: neil_core::config::process_env(inherited, &spec.profile_env, &own),
        }
    }
}

#[async_trait]
impl SessionBackend for CloudCliBackend {
    async fn spawn(&self, spec: SpawnSpec) -> Result<SpawnedSession, BackendError> {
        let inherited = std::env::vars_os()
            .filter_map(|(k, v)| Some((k.into_string().ok()?, v.into_string().ok()?)));
        let cl = Self::command_with_env(&spec, inherited);
        // Extras (tool auth vars) may not override the profile's login or Neil's own vars.
        if let Some((k, _)) = spec
            .extra
            .env
            .iter()
            .find(|(k, _)| neil_core::config::profile::reserved_env_key(k))
        {
            return Err(BackendError::Spawn(format!(
                "extra variable {k} is reserved for the profile"
            )));
        }
        let mut cmd = CommandBuilder::new(&cl.program);
        cmd.env_clear();
        cmd.args(&cl.args);
        for (k, v) in &cl.env {
            cmd.env(k, v);
        }
        // Secret-bearing extras go straight onto the child, never into `CommandLine`.
        for (k, v) in &spec.extra.env {
            cmd.env(k, v.as_str());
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
