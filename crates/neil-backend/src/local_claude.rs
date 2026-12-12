use crate::backend::*;
use crate::cloud_cli::{CommandLine, is_batch_shim, prompt_arg, prompt_bytes};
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
/// this machine, so the agent's tools can run local CLIs. The prompt is the first argument
/// (`claude "<prompt>" --permission-mode …`, control characters refused); same environment
/// isolation as the cloud backend, plus the profile's explicitly granted `local_env` names.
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
    /// the secret-bearing `extra.env` are deliberately absent (set on the child only; the
    /// prompt goes first, see [`PromptArg::First`]).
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

/// Where an agent takes its first prompt.
#[derive(Clone, Debug)]
pub(crate) enum PromptArg {
    /// The first argument (`claude "<prompt>" …`): before any tool argv, which may take
    /// several values and would swallow a trailing prompt.
    First,
    /// The last argument (`codex … "<prompt>"`).
    Last,
    /// After a flag (`opencode --prompt "<prompt>"`).
    Flag(String),
    /// Pasted into the terminal once the program is ready, then Enter (aider).
    Type,
    /// Not passed at all.
    None,
}

impl From<&neil_core::agents::PromptAt> for PromptArg {
    fn from(p: &neil_core::agents::PromptAt) -> Self {
        use neil_core::agents::PromptAt as P;
        match p {
            P::First => Self::First,
            P::Last => Self::Last,
            P::Flag(f) => Self::Flag(f.clone()),
            P::Type => Self::Type,
            P::None => Self::None,
        }
    }
}

/// On Windows a `.cmd` / `.bat` shim (npm's `claude.cmd`) only runs through `cmd.exe /c`.
fn builder_for(program: &Path, env: &[(String, String)]) -> CommandBuilder {
    if is_batch_shim(program) {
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
/// `command` (given Neil's own variables), secret-bearing `extra.env` on the child only, the
/// prompt as an argument (`at`). Through a Windows `.cmd` shim (cmd.exe would cut the prompt
/// at a newline and expand `%` in it) the prompt is pasted instead, once the agent has
/// switched bracketed paste on. Shared by every local agent backend.
pub(crate) fn spawn_local(
    host: &PtyHost,
    mut spec: SpawnSpec,
    at: PromptArg,
    command: impl FnOnce(&SpawnSpec, Vec<(String, String)>) -> Result<CommandLine, BackendError>,
) -> Result<SpawnedSession, BackendError> {
    // Checked (fail closed) before anything is started.
    let prompt = if spec.prompt.is_empty() || matches!(at, PromptArg::None) {
        None
    } else {
        Some(prompt_arg(&spec.prompt)?)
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
    // The hook layer (claude only; nobody else sets one): its settings file exists from
    // here until the session ends, or until this spawn fails.
    let hooks = crate::claude_hooks::install(&mut spec.extra, &spec.session_id);
    let unhook = |e| {
        if let Some(h) = &hooks {
            let _ = std::fs::remove_file(&h.file);
        }
        e
    };
    let cl = command(&spec, inherited).map_err(unhook)?;
    let shim = is_batch_shim(&program);
    let typed = shim || matches!(at, PromptArg::Type);
    let paste = match (&prompt, typed) {
        (Some(_), true) => Some(prompt_bytes(&spec.prompt).map_err(unhook)?),
        _ => None,
    };
    let arg = prompt.filter(|_| !typed);
    let mut cmd = builder_for(&program, &cl.env);
    cmd.env_clear();
    if let (Some(p), PromptArg::First) = (&arg, &at) {
        cmd.arg(p);
    }
    cmd.args(&cl.args);
    match (&arg, &at) {
        (Some(p), PromptArg::Flag(f)) => {
            cmd.arg(f);
            cmd.arg(p);
        }
        (Some(p), PromptArg::Last) => {
            cmd.arg(p);
        }
        _ => {}
    }
    for (k, v) in &cl.env {
        cmd.env(k, v);
    }
    for (k, v) in &spec.extra.env {
        cmd.env(k, v.as_str());
    }
    for (k, v) in hooks.iter().flat_map(|h| &h.env) {
        cmd.env(k, v.as_str());
    }
    cmd.cwd(&cwd);
    host.spawn_command_keep(
        &spec.session_id,
        cmd,
        spec.size,
        paste,
        spec.extra.keep.as_ref(),
    )
    .map_err(unhook)
}

/// [`spawn_local`] off the async thread: it stats the working directory, walks `PATH` for
/// the program, opens a terminal and forks (slow on a cold or remote disk).
pub(crate) async fn spawn_local_blocking(
    host: &PtyHost,
    spec: SpawnSpec,
    at: PromptArg,
    command: impl FnOnce(&SpawnSpec, Vec<(String, String)>) -> Result<CommandLine, BackendError>
    + Send
    + 'static,
) -> Result<SpawnedSession, BackendError> {
    let host = host.clone();
    tokio::task::spawn_blocking(neil_core::task::blocking(move || {
        spawn_local(&host, spec, at, command)
    }))
    .await
    .map_err(|e| BackendError::Spawn(format!("could not start the session: {e}")))?
}

/// [`PtyHost::attach`] off the async thread (it waits for the holder, bounded).
pub(crate) async fn reattach_blocking(
    host: &PtyHost,
    id: &SessionId,
    keep: &HolderLayer,
) -> Result<SpawnedSession, BackendError> {
    #[cfg(unix)]
    {
        let (host, id, dir) = (host.clone(), id.clone(), keep.dir.clone());
        tokio::task::spawn_blocking(neil_core::task::blocking(move || host.attach(&id, &dir)))
            .await
            .map_err(|e| BackendError::Io(format!("could not attach: {e}")))?
    }
    #[cfg(not(unix))]
    {
        let _ = (host, id, keep);
        Err(BackendError::NotSupported("kept sessions"))
    }
}

#[async_trait]
impl SessionBackend for LocalClaudeBackend {
    async fn spawn(&self, spec: SpawnSpec) -> Result<SpawnedSession, BackendError> {
        spawn_local_blocking(&self.host, spec, PromptArg::First, Self::command_with_env).await
    }
    async fn reattach(
        &self,
        id: &SessionId,
        _: neil_core::Agent,
        keep: &HolderLayer,
    ) -> Result<SpawnedSession, BackendError> {
        reattach_blocking(&self.host, id, keep).await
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

#[cfg(all(test, unix))]
mod blocking_tests {
    use super::*;
    use neil_core::ids::SessionId;

    /// Blocking audit (improve PLAN 2.6): the synchronous part of a local spawn does not
    /// run on the caller's (async) thread.
    #[tokio::test]
    async fn local_spawn_runs_off_the_async_thread() {
        let dir = tempfile::tempdir().unwrap();
        let spec = SpawnSpec {
            session_id: SessionId::new(),
            env: "default".parse().unwrap(),
            cloud_env_id: String::new(),
            prompt: String::new(),
            cwd: Some(dir.path().into()),
            size: PtySize { rows: 24, cols: 80 },
            agent_bin: "sh".into(),
            agent: neil_core::Agent::Claude,
            profile: "default".into(),
            profile_env: vec![],
            extra: LaunchExtras::default(),
            location: neil_core::Location::Local,
            permission_mode: neil_core::PermissionMode::Default,
            granted_env: vec![],
        };
        let (tx, rx) = std::sync::mpsc::channel();
        let r = spawn_local_blocking(&PtyHost::default(), spec, PromptArg::First, move |_, _| {
            let _ = tx.send(std::thread::current().id());
            Err(BackendError::Spawn("demo: stop before the fork".into()))
        })
        .await;
        assert!(matches!(r, Err(BackendError::Spawn(_))));
        assert_ne!(rx.recv().unwrap(), std::thread::current().id());
    }
}
