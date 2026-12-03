use crate::backend::*;
use crate::cloud_cli::{CommandLine, prompt_bytes};
use crate::pty::PtyHost;
use async_trait::async_trait;
use neil_core::ids::SessionId;
use portable_pty::CommandBuilder;
use std::path::Path;

/// Flags never passed to a local `claude`, whatever adds them (tool argv included): they
/// turn off Claude Code's own permission prompts. Use the profile's `permission_mode`.
pub const LOCAL_FORBIDDEN_ARGS: &[&str] = &[
    "--dangerously-skip-permissions",
    "--allow-dangerously-skip-permissions",
];

/// `claude` itself (no `--cloud`) in a PTY, in the session's validated working directory on
/// this machine, so the agent's tools can run local CLIs. Same prompt path (one bracketed
/// paste, control characters refused) and same environment isolation as the cloud backend,
/// plus the profile's explicitly granted `local_env` names.
#[derive(Clone, Default)]
pub struct LocalClaudeBackend {
    host: PtyHost,
}

impl LocalClaudeBackend {
    pub fn new() -> Self {
        Self::default()
    }

    /// Pure. The full command line of a local session given Neil's environment `inherited`:
    /// allowlisted + granted variables, the profile's, then `NEIL_SESSION_ID`. The prompt and
    /// the secret-bearing `extra.env` are deliberately absent (set on the child only).
    pub fn command_with_env(
        spec: &SpawnSpec,
        inherited: impl IntoIterator<Item = (String, String)>,
    ) -> Result<CommandLine, BackendError> {
        if let Some(a) = spec
            .extra
            .args
            .iter()
            .find(|a| LOCAL_FORBIDDEN_ARGS.iter().any(|f| a.starts_with(f)))
        {
            return Err(BackendError::Spawn(format!(
                "{a} is never passed to a local session; set the profile's permission_mode"
            )));
        }
        let own = [("NEIL_SESSION_ID".to_string(), spec.session_id.to_string())];
        Ok(CommandLine {
            program: spec.agent_bin.clone(),
            args: ["--permission-mode", spec.permission_mode.as_arg()]
                .into_iter()
                .map(String::from)
                .chain(spec.extra.args.iter().cloned())
                .collect(),
            env: neil_core::config::process_env_granted(
                inherited,
                &spec.granted_env,
                &spec.profile_env,
                &own,
            ),
        })
    }
}

/// On Windows a `.cmd` / `.bat` shim (npm's `claude.cmd`) only runs through `cmd.exe /c`.
fn builder_for(program: &Path, env: &[(String, String)]) -> CommandBuilder {
    let ext = program
        .extension()
        .map(|e| e.to_string_lossy().to_ascii_lowercase());
    if cfg!(windows) && matches!(ext.as_deref(), Some("cmd" | "bat")) {
        let comspec = env
            .iter()
            .find(|(k, _)| k.eq_ignore_ascii_case("COMSPEC"))
            .map(|(_, v)| v.clone())
            .unwrap_or_else(|| "cmd.exe".into());
        let mut c = CommandBuilder::new(comspec);
        c.args(["/d", "/s", "/c"]);
        c.arg(program);
        c
    } else {
        CommandBuilder::new(program)
    }
}

/// Spawns a local agent `spec` in a PTY: validated working directory, environment from
/// `command` (given Neil's own variables), secret-bearing `extra.env` on the child only, then
/// the prompt as one bracketed paste. Shared by every local agent backend.
pub(crate) fn spawn_local(
    host: &PtyHost,
    spec: SpawnSpec,
    command: impl FnOnce(&SpawnSpec, Vec<(String, String)>) -> Result<CommandLine, BackendError>,
) -> Result<SpawnedSession, BackendError> {
    let prompt = if spec.prompt.is_empty() {
        None
    } else {
        Some(prompt_bytes(&spec.prompt)?)
    };
    let cwd = spec
        .cwd
        .clone()
        .filter(|d| d.is_absolute() && d.is_dir())
        .ok_or_else(|| {
            BackendError::Spawn("a local session needs an existing working directory".into())
        })?;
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
    let inherited: Vec<(String, String)> = std::env::vars_os()
        .filter_map(|(k, v)| Some((k.into_string().ok()?, v.into_string().ok()?)))
        .collect();
    let path = inherited
        .iter()
        .find(|(k, _)| k == "PATH" || (cfg!(windows) && k.eq_ignore_ascii_case("PATH")))
        .map(|(_, v)| std::ffi::OsString::from(v));
    let program = neil_core::local::locate_program(&spec.agent_bin, path.as_deref())
        .map_err(BackendError::Spawn)?;
    let cl = command(&spec, inherited)?;
    let mut cmd = builder_for(&program, &cl.env);
    cmd.env_clear();
    cmd.args(&cl.args);
    for (k, v) in &cl.env {
        cmd.env(k, v);
    }
    for (k, v) in &spec.extra.env {
        cmd.env(k, v.as_str());
    }
    cmd.cwd(&cwd);
    let s = host.spawn_command(&spec.session_id, cmd, spec.size)?;
    if let Some(p) = prompt {
        host.write(&spec.session_id, &p)?;
    }
    Ok(s)
}

#[async_trait]
impl SessionBackend for LocalClaudeBackend {
    async fn spawn(&self, spec: SpawnSpec) -> Result<SpawnedSession, BackendError> {
        spawn_local(&self.host, spec, Self::command_with_env)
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
