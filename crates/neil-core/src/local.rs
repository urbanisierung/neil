//! Local sessions: where a session runs, Claude Code's own permission mode, the validated
//! working directory of a local session and locating the `claude` program. See docs/LOCAL.md.
use serde::{Deserialize, Serialize};
use std::path::{Path, PathBuf};

/// Where a session's agent runs.
///
/// * `Cloud`: `claude --cloud` — the agent works in a claude.ai cloud environment; the local
///   process is only a client.
/// * `Local`: `claude` itself in a chosen working directory on this machine — the agent's
///   tools (Bash, edits) act on this machine and can run local CLIs.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Location {
    #[default]
    Cloud,
    Local,
}

impl Location {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Cloud => "cloud",
            Self::Local => "local",
        }
    }
}

impl std::fmt::Display for Location {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(self.as_str())
    }
}

impl std::str::FromStr for Location {
    type Err = String;
    fn from_str(s: &str) -> Result<Self, String> {
        match s {
            "cloud" => Ok(Self::Cloud),
            "local" => Ok(Self::Local),
            o => Err(format!("unknown location {o:?} (local|cloud)")),
        }
    }
}

/// The coding agent a session runs.
///
/// * `Claude`: Claude Code (`claude`, cloud or local).
/// * `Opencode`: the opencode TUI (`opencode`), local only. Neil cannot read its permission
///   prompts or context usage off the screen; see docs/OPENCODE.md.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Agent {
    #[default]
    Claude,
    Opencode,
}

impl Agent {
    pub const ALL: [Agent; 2] = [Agent::Claude, Agent::Opencode];
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Claude => "claude",
            Self::Opencode => "opencode",
        }
    }
    /// Whether the agent can run as `--cloud` (only Claude Code can).
    pub fn supports_cloud(self) -> bool {
        self == Self::Claude
    }
    /// Whether Neil can read this agent's screen signals (pending permission prompt,
    /// context usage, claude.ai session id). Unsupported signals are never guessed.
    pub fn screen_signals(self) -> bool {
        self == Self::Claude
    }
}

impl std::fmt::Display for Agent {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(self.as_str())
    }
}

impl std::str::FromStr for Agent {
    type Err = String;
    fn from_str(s: &str) -> Result<Self, String> {
        match s {
            "claude" => Ok(Self::Claude),
            "opencode" => Ok(Self::Opencode),
            o => Err(format!("unknown agent {o:?} (claude|opencode)")),
        }
    }
}

/// Claude Code's own permission mode for a local session (`--permission-mode <mode>`).
/// Neil never passes `--dangerously-skip-permissions`; `BypassPermissions` must be set
/// explicitly per profile and lets the agent run any command on this machine without asking.
// VERIFY against `claude --help`: `--permission-mode` takes acceptEdits | bypassPermissions |
// default | plan.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum PermissionMode {
    /// Claude asks before edits and commands (Neil surfaces the prompts as usual).
    #[default]
    #[serde(rename = "default")]
    Default,
    /// File edits are accepted without asking; commands still ask.
    #[serde(rename = "acceptEdits")]
    AcceptEdits,
    /// Read-only planning.
    #[serde(rename = "plan")]
    Plan,
    /// Nothing asks. Dangerous on a local machine: see docs/LOCAL.md.
    #[serde(rename = "bypassPermissions")]
    BypassPermissions,
}

impl PermissionMode {
    pub fn as_arg(self) -> &'static str {
        match self {
            Self::Default => "default",
            Self::AcceptEdits => "acceptEdits",
            Self::Plan => "plan",
            Self::BypassPermissions => "bypassPermissions",
        }
    }
    /// Rank by how much runs without a prompt (higher = less asked).
    pub fn laxity(self) -> u8 {
        match self {
            Self::Plan => 0,
            Self::Default => 1,
            Self::AcceptEdits => 2,
            Self::BypassPermissions => 3,
        }
    }
}

/// Directories a local session of a profile may run in: the profile's `work_dirs`
/// (expanded), or the user's home when it has none.
pub fn local_roots(work_dirs: &[String], home: Option<&Path>) -> Vec<PathBuf> {
    if work_dirs.is_empty() {
        home.map(|h| vec![h.to_path_buf()]).unwrap_or_default()
    } else {
        work_dirs
            .iter()
            .map(|d| crate::config::expand_home(d, home))
            .collect()
    }
}

/// The working directory of a local session: `requested` (absolute or `~/…`) canonicalized
/// (every symlink resolved), an existing directory, inside one of the canonicalized `roots`.
/// A symlink inside a root that points outside it is refused, as is `..` out of a root.
pub fn resolve_local_dir(
    requested: &Path,
    roots: &[PathBuf],
    home: Option<&Path>,
) -> Result<PathBuf, String> {
    let req = match requested.to_str().and_then(|s| s.strip_prefix("~/")) {
        Some(rest) => home.ok_or("~ used but HOME is not set")?.join(rest),
        None => requested.to_path_buf(),
    };
    if !req.is_absolute() {
        return Err(format!(
            "working directory {} must be absolute or ~/…",
            req.display()
        ));
    }
    let canon = std::fs::canonicalize(&req)
        .map_err(|e| format!("working directory {}: {e}", req.display()))?;
    if !canon.is_dir() {
        return Err(format!("{} is not a directory", canon.display()));
    }
    if roots.is_empty() {
        return Err("no allowed working directories (set the profile's work_dirs)".into());
    }
    let inside = roots.iter().any(|r| {
        std::fs::canonicalize(r)
            .map(|r| canon.starts_with(&r))
            .unwrap_or(false)
    });
    if !inside {
        return Err(format!(
            "{} is outside the profile's work_dirs",
            canon.display()
        ));
    }
    Ok(canon)
}

/// Where `bin` runs from: a path (contains a separator) must be an existing file; a bare
/// name is looked up in `path` (the `PATH` value), trying `PATHEXT` extensions on Windows.
pub fn locate_program(bin: &str, path: Option<&std::ffi::OsStr>) -> Result<PathBuf, String> {
    let missing = || {
        format!(
            "`{bin}` not found: install Claude Code (https://docs.claude.com/claude-code) or set \
             global.claude_bin / profiles.<name>.claude_bin to its full path"
        )
    };
    if bin.trim().is_empty() {
        return Err(missing());
    }
    let p = Path::new(bin);
    if p.components().count() > 1 || p.is_absolute() {
        return if p.is_file() {
            Ok(p.to_path_buf())
        } else {
            Err(missing())
        };
    }
    let exts: Vec<String> = if cfg!(windows) {
        let pe = std::env::var("PATHEXT").unwrap_or_else(|_| ".COM;.EXE;.BAT;.CMD".into());
        std::iter::once(String::new())
            .chain(pe.split(';').filter(|e| !e.is_empty()).map(str::to_string))
            .collect()
    } else {
        vec![String::new()]
    };
    for dir in std::env::split_paths(path.ok_or_else(missing)?) {
        if dir.as_os_str().is_empty() || !dir.is_absolute() {
            continue; // never resolve against the current directory
        }
        for ext in &exts {
            let c = dir.join(format!("{bin}{ext}"));
            if is_executable(&c) {
                return Ok(c);
            }
        }
    }
    Err(missing())
}

/// Shown once when opencode is used (GUI event, `neil doctor`): Neil cannot enforce it.
pub const OPENCODE_PERMISSION_WARNING: &str = "opencode decides what it may do without asking (its own permissions config); Neil cannot set or check it, and permission_mode is not applied";

/// Whether program `bin` (a path, or a name on `PATH`) exists and can run.
pub fn program_installed(bin: &str) -> bool {
    let path = std::env::var_os("PATH");
    locate_program(bin, path.as_deref()).is_ok()
}

#[cfg(unix)]
fn is_executable(p: &Path) -> bool {
    use std::os::unix::fs::PermissionsExt;
    std::fs::metadata(p).is_ok_and(|m| m.is_file() && m.permissions().mode() & 0o111 != 0)
}

#[cfg(not(unix))]
fn is_executable(p: &Path) -> bool {
    p.is_file()
}

/// A variable name a profile may grant to its local sessions (`local_env`): a plain name
/// (`[A-Za-z_][A-Za-z0-9_]*`) that is not reserved for the profile / Neil.
pub fn grantable_env_name(k: &str) -> bool {
    let b = k.as_bytes();
    !b.is_empty()
        && (b[0].is_ascii_alphabetic() || b[0] == b'_')
        && b.iter().all(|c| c.is_ascii_alphanumeric() || *c == b'_')
        && !crate::config::profile::reserved_env_key(k)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn location_roundtrip() {
        for l in [Location::Cloud, Location::Local] {
            assert_eq!(l.as_str().parse::<Location>().unwrap(), l);
        }
        assert!("moon".parse::<Location>().is_err());
    }

    #[test]
    fn grantable() {
        assert!(grantable_env_name("GOPATH"));
        assert!(!grantable_env_name("HOME"));
        assert!(!grantable_env_name("ANTHROPIC_API_KEY"));
        assert!(!grantable_env_name("NEIL_X"));
        assert!(!grantable_env_name("A-B"));
        assert!(!grantable_env_name("1A"));
    }
}
