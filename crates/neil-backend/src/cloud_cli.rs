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

/// Whether `s` may be typed into a session's terminal as prompt text: no C0 control except
/// `\n` and `\t`, no DEL, no C1 control (`U+0080..=U+009F`). Anything else could act as a
/// keystroke (`\r` submits, `\x03` interrupts, ESC starts a key / CSI sequence and could end
/// a bracketed paste early).
pub fn prompt_text_ok(s: &str) -> bool {
    !s.chars().any(|c| {
        matches!(
            c,
            '\0'..='\x08' | '\x0b'..='\x1f' | '\x7f' | '\u{80}'..='\u{9f}'
        )
    })
}

/// Start / end of a bracketed paste.
const PASTE_START: &[u8] = b"\x1b[200~";
const PASTE_END: &[u8] = b"\x1b[201~";

/// The bytes written to a fresh session's terminal for `prompt`, or an error (fail closed)
/// if it holds a control character (see [`prompt_text_ok`]).
///
/// The prompt is multi-line (layers joined by blank lines, a task that may quote a PR body).
/// Typed bare, every `\n` would act as Enter: the first line would be submitted on its own
/// and later lines typed as new input, where a line starting with `!` or `/` is a shell
/// command or a slash command. So the whole prompt goes in as one bracketed paste, in which
/// newlines are text, followed by a single `\r` that submits it. The paste cannot be ended
/// early: the body is checked to hold no ESC (nor any other control but `\n` / `\t`), so the
/// only paste-end sequence is the one written here.
pub fn prompt_bytes(prompt: &str) -> Result<Vec<u8>, BackendError> {
    if !prompt_text_ok(prompt) {
        return Err(BackendError::Spawn(
            "prompt contains a control character".into(),
        ));
    }
    let mut p = Vec::with_capacity(prompt.len() + PASTE_START.len() + PASTE_END.len() + 1);
    p.extend_from_slice(PASTE_START);
    p.extend_from_slice(prompt.as_bytes());
    p.extend_from_slice(PASTE_END);
    p.push(b'\r');
    Ok(p)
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

    /// Pure. The complete environment of the child: only the allowlisted variables of
    /// `inherited` (`neil_core::config::process_env`), then the profile's variables, then
    /// Neil's own. The child gets exactly this (`env_clear` first), so a session never sees
    /// another profile's login or a token from Neil's environment.
    pub fn command_with_env(
        spec: &SpawnSpec,
        inherited: impl IntoIterator<Item = (String, String)>,
    ) -> CommandLine {
        let own = [
            (CLOUD_ENV_VAR.to_string(), spec.cloud_env_id.clone()),
            ("NEIL_SESSION_ID".to_string(), spec.session_id.to_string()),
        ];
        CommandLine {
            program: spec.agent_bin.clone(),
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
        // Checked (fail closed) before anything is started; these exact bytes are written.
        let prompt = if spec.prompt.is_empty() {
            None
        } else {
            Some(prompt_bytes(&spec.prompt)?)
        };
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
        let cwd = spec.cwd.as_ref().map(|d| d.display().to_string());
        // Names only: values may hold a profile's login.
        let env_names: Vec<&str> = cl.env.iter().map(|(k, _)| k.as_str()).collect();
        tracing::debug!(
            id = %spec.session_id,
            program = %cl.program,
            args = ?cl.args,
            ?cwd,
            ?env_names,
            "starting cloud session"
        );
        let s = self
            .host
            .spawn_command(&spec.session_id, cmd, spec.size)
            .map_err(|e| match e {
                BackendError::Spawn(m) => BackendError::Spawn(format!(
                    "`{} {}` in {}: {m}",
                    cl.program,
                    cl.args.join(" "),
                    cwd.as_deref().unwrap_or("(no folder)")
                )),
                e => e,
            })?;
        if let Some(p) = prompt {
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
