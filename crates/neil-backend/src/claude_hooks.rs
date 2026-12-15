//! The hook layer of a local `claude` (improve PLAN 3.2): a per-session settings file in
//! Neil's data dir whose hooks run `neil hook-event <event>`, a wake hint for the
//! orchestrator. Nothing is written to `~/.claude` or the working directory.
//!
//! * The wake hints are `"async": true`: claude never waits for them. Stop, Notification
//!   (`permission_prompt` only) and UserPromptSubmit.
//! * Session grants (`docs/GRANTS.md`): `PreToolUse` and `PermissionRequest` for MCP tools
//!   only (`mcp__.*`), synchronous, running `neil hook-grant`; it prints nothing unless a live
//!   grant matches, and then only a `PreToolUse` allow.
//! * The user's own inline `--settings` JSON is merged in (their hooks first); when theirs
//!   is a file, or anything that cannot be merged, the layer is skipped and the spawn is
//!   what it would have been: never a second `--settings`, never a failed start.
//! * The nonce is in the child's environment only: never in argv, never in the file.
use crate::LaunchExtras;
use neil_core::ids::SessionId;
use serde_json::{Value, json};
use std::path::{Path, PathBuf};

/// What a session's hooks need. Set by the orchestrator; `None` = no hook layer.
#[derive(Clone)]
pub struct HookLayer {
    /// Where the settings files live (`<data_dir>/hooks`, made 0700).
    pub dir: PathBuf,
    /// The program the hooks run (`<exe> hook-event <event>`).
    pub exe: PathBuf,
    /// The orchestrator's datagram socket.
    pub sock: PathBuf,
    /// This session's nonce.
    pub nonce: zeroize::Zeroizing<String>,
}

/// (claude hook event, its matcher, the helper's arguments, runs async).
///
/// The two `hook-grant` entries are the session grants (`docs/GRANTS.md`): synchronous, MCP
/// tools only. `PreToolUse` carries the allow (Claude Code still applies the user's `deny`
/// and `ask` rules after it); `PermissionRequest` only reports the waiting call and never
/// prints. The helper gives up silently after 300 ms; `timeout` is claude's own backstop.
const HOOKS: [(&str, Option<&str>, &str, bool); 5] = [
    ("Stop", None, "hook-event stop", true),
    (
        "Notification",
        Some("permission_prompt"),
        "hook-event permission",
        true,
    ),
    ("UserPromptSubmit", None, "hook-event prompt", true),
    ("PreToolUse", Some("mcp__.*"), "hook-grant", false),
    ("PermissionRequest", Some("mcp__.*"), "hook-grant", false),
];

/// `s` as one word of a POSIX shell command (claude runs hook commands through `sh`).
fn sh_quote(s: &str) -> String {
    format!("'{}'", s.replace('\'', "'\\''"))
}

fn entries(exe: &Path) -> impl Iterator<Item = (&'static str, Value)> {
    let exe = sh_quote(&exe.to_string_lossy());
    HOOKS
        .into_iter()
        .map(move |(name, matcher, args, run_async)| {
            let hook = if run_async {
                json!({"type": "command", "command": format!("{exe} {args}"), "async": true})
            } else {
                json!({"type": "command", "command": format!("{exe} {args}"), "timeout": 2})
            };
            let mut e = json!({ "hooks": [hook] });
            if let Some(m) = matcher {
                e["matcher"] = m.into();
            }
            (name, e)
        })
}

/// Pure. Neil's hooks alone, as a claude settings object.
pub fn hook_settings(exe: &Path) -> Value {
    let hooks: serde_json::Map<String, Value> = entries(exe)
        .map(|(n, e)| (n.to_string(), json!([e])))
        .collect();
    json!({ "hooks": hooks })
}

/// The one inline `--settings <json object>` of `args`: its value's index and the object.
/// `Ok(None)` without the flag. Shared by the cloud environment setting and the hook layer.
pub(crate) fn inline_settings(args: &[String]) -> Result<Option<(usize, Value)>, NoInline> {
    let Some(i) = args.iter().position(|a| a == "--settings") else {
        return Ok(None);
    };
    let raw = args.get(i + 1).ok_or(NoInline::Missing)?;
    match serde_json::from_str::<Value>(raw) {
        Ok(v) if v.is_object() => Ok(Some((i + 1, v))),
        _ => Err(NoInline::NotObject),
    }
}

/// Why a `--settings` value cannot be merged into.
pub(crate) enum NoInline {
    /// The flag is the last argument.
    Missing,
    /// A file path (or any other non-object).
    NotObject,
}

/// Pure. `args` with exactly one `--settings <file>` and the settings to write there: the
/// user's inline object plus Neil's hooks (theirs first). `None` when the layer must be
/// skipped: their `--settings` is a file, is given twice or as `--settings=…`, or its
/// `hooks` do not have the documented shape.
pub fn layered_settings(args: &[String], file: &Path, exe: &Path) -> Option<(Vec<String>, Value)> {
    if args.iter().filter(|a| *a == "--settings").count() > 1
        || args.iter().any(|a| a.starts_with("--settings="))
    {
        return None;
    }
    let mut out = args.to_vec();
    let file = file.to_str()?.to_string();
    let mut v = match inline_settings(args).ok()? {
        Some((i, v)) => {
            out[i] = file;
            v
        }
        None => {
            out.extend(["--settings".to_string(), file]);
            json!({})
        }
    };
    let hooks = v
        .as_object_mut()?
        .entry("hooks")
        .or_insert_with(|| json!({}))
        .as_object_mut()?;
    for (name, e) in entries(exe) {
        hooks
            .entry(name)
            .or_insert_with(|| json!([]))
            .as_array_mut()?
            .push(e);
    }
    Some((out, v))
}

/// Pure. Appends `rules` to `permissions.allow` of settings `v` (the user's own entries
/// first, no duplicates). `None` when theirs do not have the documented shape (the layer is
/// then skipped, like [`layered_settings`]).
pub fn add_allow(v: &mut Value, rules: &[String]) -> Option<()> {
    if rules.is_empty() {
        return Some(());
    }
    let allow = v
        .as_object_mut()?
        .entry("permissions")
        .or_insert_with(|| json!({}))
        .as_object_mut()?
        .entry("allow")
        .or_insert_with(|| json!([]))
        .as_array_mut()?;
    for r in rules {
        if !allow.iter().any(|a| a.as_str() == Some(r)) {
            allow.push(r.as_str().into());
        }
    }
    Some(())
}

/// The settings file of session `id` in the hooks dir.
pub fn settings_path(dir: &Path, id: &SessionId) -> PathBuf {
    dir.join(format!("{id}.json"))
}

/// Deletes a session's settings file (the session is over). Blocking, one `unlink`.
pub fn remove_hook_settings(dir: &Path, id: &SessionId) {
    let _ = std::fs::remove_file(settings_path(dir, id));
}

/// Makes the hooks dir (0700) and deletes every settings file left in it: call once at
/// start-up, before any session starts (a session's claude does not outlive Neil).
pub fn prepare_hooks_dir(dir: &Path) -> std::io::Result<()> {
    private_dir(dir)?;
    for e in std::fs::read_dir(dir)?.flatten() {
        if e.path().extension().is_some_and(|x| x == "json") {
            let _ = std::fs::remove_file(e.path());
        }
    }
    Ok(())
}

pub(crate) fn private_dir(dir: &Path) -> std::io::Result<()> {
    std::fs::create_dir_all(dir)?;
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        std::fs::set_permissions(dir, std::fs::Permissions::from_mode(0o700))?;
    }
    Ok(())
}

/// A hook layer written for one spawn.
pub(crate) struct Installed {
    pub file: PathBuf,
    /// For the child only (the nonce is a secret of the session).
    pub env: Vec<(&'static str, zeroize::Zeroizing<String>)>,
}

/// Writes the settings file of `extra.hooks` (0600, in its 0700 dir) and points
/// `extra.args` at it. `None`, with `extra.args` untouched and nothing written, when there
/// is no layer, it must be skipped ([`layered_settings`]) or the file cannot be written.
/// Blocking file IO.
#[cfg(unix)]
pub(crate) fn install(extra: &mut LaunchExtras, id: &SessionId) -> Option<Installed> {
    use std::io::Write;
    use std::os::unix::fs::OpenOptionsExt;
    let h = extra.hooks.as_ref()?;
    let file = settings_path(&h.dir, id);
    let (args, mut v) = layered_settings(&extra.args, &file, &h.exe)?;
    add_allow(&mut v, &extra.allow)?;
    let sock = h.sock.to_str()?.to_string();
    let write = || -> std::io::Result<()> {
        private_dir(&h.dir)?;
        // Never through a link someone left there, never an older file's mode.
        let _ = std::fs::remove_file(&file);
        let mut f = std::fs::OpenOptions::new()
            .write(true)
            .create_new(true)
            .mode(0o600)
            .open(&file)?;
        f.write_all(v.to_string().as_bytes())
    };
    if let Err(e) = write() {
        tracing::debug!(%id, "no hook layer: {e}");
        let _ = std::fs::remove_file(&file);
        return None;
    }
    let env = vec![
        ("NEIL_HOOK_NONCE", h.nonce.clone()),
        ("NEIL_HOOK_SOCK", sock.into()),
    ];
    extra.args = args;
    Some(Installed { file, env })
}

/// Hooks reach Neil over a Unix datagram socket: no layer elsewhere.
#[cfg(not(unix))]
pub(crate) fn install(_: &mut LaunchExtras, _: &SessionId) -> Option<Installed> {
    None
}
