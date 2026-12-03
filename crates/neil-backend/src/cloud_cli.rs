use crate::backend::*;
use crate::pty::PtyHost;
use async_trait::async_trait;
use neil_core::ids::SessionId;
use portable_pty::CommandBuilder;

// Checked against claude's `--help` and binary: `--cloud [description|session_id|url]` exists;
// the cloud environment is the `remote.defaultEnvironmentId` setting (no environment variable
// is read for it). `--environment <id>` takes only self-hosted `ccpool_` ids and refuses
// `--cloud <session>`, while a `ccpool_` default from `--settings` is trusted and maps to the
// same pool, so every id goes through the setting.
pub const CLOUD_ARGS: &[&str] = &["--cloud"];

/// `extra` with `remote.defaultEnvironmentId = env_id` merged into its one `--settings` JSON
/// object (added when there is none). Err when that `--settings` is not a JSON object (a
/// file): a second `--settings` flag would silently lose one of the two.
fn with_cloud_env(extra: &[String], env_id: &str) -> Result<Vec<String>, String> {
    let mut args = extra.to_vec();
    if env_id.is_empty() {
        return Ok(args);
    }
    let set = |v: &mut serde_json::Value| -> Option<()> {
        let remote = v
            .as_object_mut()?
            .entry("remote")
            .or_insert_with(|| serde_json::json!({}));
        remote
            .as_object_mut()?
            .insert("defaultEnvironmentId".into(), env_id.into());
        Some(())
    };
    match args.iter().position(|a| a == "--settings") {
        Some(i) => {
            let raw = args.get(i + 1).ok_or("--settings without a value")?;
            let mut v: serde_json::Value = serde_json::from_str(raw)
                .map_err(|_| "--settings is not a JSON object; cannot add the cloud environment")?;
            set(&mut v)
                .ok_or("--settings is not a JSON object; cannot add the cloud environment")?;
            args[i + 1] = v.to_string();
        }
        None => {
            let mut v = serde_json::json!({});
            set(&mut v);
            args.extend(["--settings".to_string(), v.to_string()]);
        }
    }
    Ok(args)
}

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

/// Largest prompt passed as one argument. Linux refuses a single argument over 128 KiB
/// (`MAX_ARG_STRLEN`); a whole Windows command line is at most 32767 characters.
pub const MAX_PROMPT_ARG: usize = if cfg!(windows) { 30_000 } else { 100_000 };

/// `prompt` as a command-line argument of the agent, or an error (fail closed).
///
/// The agents take their first prompt on the command line (`claude --cloud "<task>"`,
/// `claude "<prompt>"`, `opencode --prompt "<prompt>"`). Typing it into the terminal instead
/// races the TUI's start-up (first-run dialogs, bracketed paste not yet enabled) and `claude
/// --cloud` refuses to start without it. The text goes in verbatim, newlines included (no
/// shell is involved); control characters other than `\n` / `\t` are refused (see
/// [`prompt_text_ok`]). A leading `-` gets a space in front so it is never read as a flag.
pub fn prompt_arg(prompt: &str) -> Result<String, BackendError> {
    if !prompt_text_ok(prompt) {
        return Err(BackendError::Spawn(
            "prompt contains a control character".into(),
        ));
    }
    if prompt.trim().is_empty() {
        return Err(BackendError::Spawn("the task is empty".into()));
    }
    if prompt.len() > MAX_PROMPT_ARG {
        return Err(BackendError::Spawn(format!(
            "the prompt is {} bytes; at most {MAX_PROMPT_ARG} can be passed to the agent",
            prompt.len()
        )));
    }
    Ok(if prompt.starts_with('-') {
        format!(" {prompt}")
    } else {
        prompt.to_string()
    })
}

/// The bytes that type `prompt` into a terminal as one bracketed paste and submit it, or an
/// error (fail closed) if it holds a control character (see [`prompt_text_ok`]).
///
/// Only used where the prompt cannot be an argument (a Windows `.cmd` shim, whose `cmd.exe`
/// would cut it at a newline and expand `%` / `"` in it), and only written once the agent
/// has switched bracketed paste on (`ESC [ ? 2004 h`, see [`crate::PtyHost`]). Inside the
/// paste newlines are text; the body holds no ESC, so the only paste-end is the one here.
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

/// Whether `program` is a Windows batch shim (npm's `claude.cmd`), run through `cmd.exe`.
pub(crate) fn is_batch_shim(program: &std::path::Path) -> bool {
    let ext = program
        .extension()
        .map(|e| e.to_string_lossy().to_ascii_lowercase());
    cfg!(windows) && matches!(ext.as_deref(), Some("cmd" | "bat"))
}

#[derive(Clone, Default)]
pub struct CloudCliBackend {
    host: PtyHost,
}

impl CloudCliBackend {
    pub fn new() -> Self {
        Self::default()
    }

    /// Pure. The prompt is deliberately absent (it may be private): `spawn` puts it right
    /// after `--cloud` on the child only, never in logs or error messages.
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
        let own = [("NEIL_SESSION_ID".to_string(), spec.session_id.to_string())];
        // `spawn` refuses an unmergeable `--settings` before this is used.
        let extra = with_cloud_env(&spec.extra.args, &spec.cloud_env_id)
            .unwrap_or_else(|_| spec.extra.args.clone());
        CommandLine {
            program: spec.agent_bin.clone(),
            args: CLOUD_ARGS
                .iter()
                .map(|s| s.to_string())
                .chain(extra)
                .collect(),
            env: neil_core::config::process_env(inherited, &spec.profile_env, &own),
        }
    }
}

#[async_trait]
impl SessionBackend for CloudCliBackend {
    async fn spawn(&self, spec: SpawnSpec) -> Result<SpawnedSession, BackendError> {
        // `claude --cloud` needs its task description as the argument right after the flag.
        let prompt = prompt_arg(&spec.prompt)
            .map_err(|e| BackendError::Spawn(format!("cloud session task: {e}")))?;
        if is_batch_shim(std::path::Path::new(&spec.agent_bin)) {
            return Err(BackendError::Spawn(
                "a cloud session cannot start through a .cmd shim (cmd.exe would mangle the \
                 task); point claude_bin at claude.exe"
                    .into(),
            ));
        }
        with_cloud_env(&spec.extra.args, &spec.cloud_env_id).map_err(BackendError::Spawn)?;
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
        // `--cloud <task>`, then the rest (tool argv may take several values: never last).
        let (flag, rest) = cl.args.split_first().expect("CLOUD_ARGS is not empty");
        cmd.arg(flag);
        cmd.arg(&prompt);
        cmd.args(rest);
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
                    "`{} --cloud <task> {}` in {}: {m}",
                    cl.program,
                    rest.join(" "),
                    cwd.as_deref().unwrap_or("(no folder)")
                )),
                e => e,
            })?;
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
