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
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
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
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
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
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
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

/// Folders programs are commonly installed in that a GUI-launched app's `PATH` lacks
/// (a Finder/Dock app on macOS gets `/usr/bin:/bin:/usr/sbin:/sbin`): the native Claude Code
/// installer, Homebrew, and node version managers. Setup detection and [`locate_program`]
/// both search them after `PATH`, so what setup reports is what a session runs.
///
/// `env` reads a variable (`APPDATA` adds `%APPDATA%\npm`); `list_dir` lists a folder's
/// entry names (for `~/.nvm/versions/node/*/bin`, newest version first).
pub fn fallback_bin_dirs(
    home: Option<&Path>,
    env: &dyn Fn(&str) -> Option<String>,
    list_dir: &dyn Fn(&Path) -> Vec<String>,
) -> Vec<PathBuf> {
    let mut v = Vec::new();
    let h = |rel: &str| home.map(|h| h.join(rel));
    v.extend(h(".local/bin"));
    v.extend(h(".claude/local"));
    v.push(PathBuf::from("/opt/homebrew/bin"));
    v.push(PathBuf::from("/usr/local/bin"));
    v.extend(h(".volta/bin"));
    v.extend(h(".bun/bin"));
    v.extend(h(".npm-global/bin"));
    if let Some(nvm) = h(".nvm/versions/node") {
        let mut versions = list_dir(&nvm);
        versions.retain(|n| !n.starts_with('.'));
        // Newest first: compare the dotted numbers, not the text ("v20" > "v9").
        let key = |n: &str| -> Vec<u64> {
            n.trim_start_matches('v')
                .split('.')
                .map(|p| p.parse().unwrap_or(0))
                .collect()
        };
        versions.sort_by_key(|n| std::cmp::Reverse(key(n)));
        v.extend(versions.iter().map(|n| nvm.join(n).join("bin")));
    }
    if let Some(appdata) = env("APPDATA") {
        v.push(PathBuf::from(appdata).join("npm"));
    }
    v
}

/// The user's home folder (`HOME`, `USERPROFILE` on Windows).
pub fn home_dir() -> Option<PathBuf> {
    std::env::var_os("HOME")
        .or_else(|| std::env::var_os("USERPROFILE"))
        .filter(|h| !h.is_empty())
        .map(PathBuf::from)
}

/// [`fallback_bin_dirs`] of this machine.
pub fn system_fallback_bin_dirs(home: Option<&Path>) -> Vec<PathBuf> {
    fallback_bin_dirs(
        home,
        &|k| std::env::var(k).ok().filter(|v| !v.is_empty()),
        &|d| {
            std::fs::read_dir(d)
                .map(|r| {
                    r.flatten()
                        .take(200)
                        .filter_map(|e| e.file_name().into_string().ok())
                        .collect()
                })
                .unwrap_or_default()
        },
    )
}

/// Where `bin` runs from: a path (contains a separator; `~/` is the user's home) must be an
/// existing file; a bare name is looked up in `path` (the `PATH` value), then in
/// [`fallback_bin_dirs`], trying `PATHEXT` extensions on Windows.
pub fn locate_program(bin: &str, path: Option<&std::ffi::OsStr>) -> Result<PathBuf, String> {
    let home = home_dir();
    let fallback = system_fallback_bin_dirs(home.as_deref());
    locate_program_in(bin, path, home.as_deref(), &fallback)
}

/// [`locate_program`] with the home folder and the fallback folders given.
pub fn locate_program_in(
    bin: &str,
    path: Option<&std::ffi::OsStr>,
    home: Option<&Path>,
    fallback: &[PathBuf],
) -> Result<PathBuf, String> {
    let missing = || {
        format!(
            "`{bin}` not found: install Claude Code (https://docs.claude.com/claude-code) or set \
             global.claude_bin / profiles.<name>.claude_bin to its full path"
        )
    };
    if bin.trim().is_empty() {
        return Err(missing());
    }
    let p = match (bin.strip_prefix("~/"), home) {
        (Some(rest), Some(h)) => h.join(rest),
        _ => PathBuf::from(bin),
    };
    if p.components().count() > 1 || p.is_absolute() {
        return if p.is_file() { Ok(p) } else { Err(missing()) };
    }
    let exts: Vec<String> = if cfg!(windows) {
        let pe = std::env::var("PATHEXT").unwrap_or_else(|_| ".COM;.EXE;.BAT;.CMD".into());
        std::iter::once(String::new())
            .chain(pe.split(';').filter(|e| !e.is_empty()).map(str::to_string))
            .collect()
    } else {
        vec![String::new()]
    };
    let on_path = path.map(|p| std::env::split_paths(p).collect::<Vec<_>>());
    for dir in on_path.iter().flatten().chain(fallback) {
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

// ---------- the login shell's PATH ----------

const PATH_START: &str = "__NEIL_PATH__";
const PATH_END: &str = "__END__";
/// Set on the re-executed process so the import happens at most once.
pub const LOGIN_PATH_MARK: &str = "NEIL_LOGIN_PATH_IMPORTED";
/// How long the login shell may take (rc files can be slow; a hung one is killed).
pub const LOGIN_PATH_TIMEOUT: std::time::Duration = std::time::Duration::from_secs(3);
/// Folders a launchd (Finder/Dock) process gets on `PATH` on macOS.
const SYSTEM_DIRS: [&str; 4] = ["/usr/bin", "/bin", "/usr/sbin", "/sbin"];

/// Whether to import the login shell's `PATH` at start-up. Rule: Neil was not started from
/// a terminal (stdin is not one) and `PATH` is unset or holds only the system folders
/// `/usr/bin`, `/bin`, `/usr/sbin`, `/sbin` — what a macOS app started from Finder or the Dock
/// gets. A terminal, a script or a desktop session with a fuller `PATH` pays nothing.
pub fn needs_login_path(path: Option<&std::ffi::OsStr>, stdin_tty: bool) -> bool {
    if stdin_tty {
        return false;
    }
    let Some(path) = path else { return true };
    std::env::split_paths(path)
        .filter(|d| !d.as_os_str().is_empty())
        .all(|d| SYSTEM_DIRS.iter().any(|s| d == Path::new(s)))
}

/// The `PATH` a login shell printed between `__NEIL_PATH__` and `__END__` (the last pair:
/// rc files may print anything).
pub fn parse_login_path(out: &str) -> Option<String> {
    let at = out.rfind(PATH_START)? + PATH_START.len();
    let rest = &out[at..];
    let v = &rest[..rest.find(PATH_END)?];
    (!v.trim().is_empty()).then(|| v.to_string())
}

/// The login shell's entries first, then the current ones; empty entries and duplicates
/// dropped.
pub fn merge_paths(
    login: &std::ffi::OsStr,
    current: Option<&std::ffi::OsStr>,
) -> std::ffi::OsString {
    let mut seen: Vec<PathBuf> = Vec::new();
    for d in std::env::split_paths(login).chain(current.into_iter().flat_map(std::env::split_paths))
    {
        if !d.as_os_str().is_empty() && !seen.contains(&d) {
            seen.push(d);
        }
    }
    std::env::join_paths(seen).unwrap_or_else(|_| login.to_os_string())
}

/// Run `shell -ilc 'printf …$PATH…'` (stdin null, stderr dropped) and return its `PATH`.
/// `None` when the shell fails, prints no marker or runs past `timeout` (then it is killed).
pub fn read_login_shell_path(shell: &Path, timeout: std::time::Duration) -> Option<String> {
    use std::io::Read;
    use std::process::{Command, Stdio};
    let script = format!("printf '\\n{PATH_START}%s{PATH_END}' \"$PATH\"");
    let mut child = Command::new(shell)
        .args(["-ilc", &script])
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .spawn()
        .ok()?;
    let mut out = child.stdout.take()?;
    let (tx, rx) = std::sync::mpsc::channel::<Vec<u8>>();
    // Detached: a background job of the shell may keep the pipe open after it exits.
    std::thread::spawn(move || {
        let mut buf = Vec::new();
        let _ = (&mut out).take(64 * 1024).read_to_end(&mut buf);
        let _ = tx.send(buf);
    });
    let start = std::time::Instant::now();
    loop {
        match child.try_wait() {
            Ok(Some(_)) => break,
            Ok(None) if start.elapsed() < timeout => {
                std::thread::sleep(std::time::Duration::from_millis(10))
            }
            _ => {
                let _ = child.kill();
                let _ = child.wait();
                return None;
            }
        }
    }
    let left = timeout
        .saturating_sub(start.elapsed())
        .max(std::time::Duration::from_millis(100));
    parse_login_path(&String::from_utf8_lossy(&rx.recv_timeout(left).ok()?))
}

/// At start-up (call it first in `main`): when [`needs_login_path`] says so, read the login
/// shell's `PATH` (`$SHELL`, else `/bin/zsh` on macOS and `/bin/sh` elsewhere), merge it in
/// front of the current one and re-execute Neil with it, so every session, `claude`'s own
/// tools (`node`, `gh`, `git`) and helper included, sees the user's real `PATH`. Changing
/// the environment in place is not safe once threads run; `exec` replaces the process.
/// Any failure leaves things as they are. Unix only; elsewhere it does nothing.
#[cfg(unix)]
pub fn import_login_shell_path() {
    use std::io::IsTerminal;
    use std::os::unix::process::CommandExt;
    if std::env::var_os(LOGIN_PATH_MARK).is_some() {
        return;
    }
    let path = std::env::var_os("PATH");
    if !needs_login_path(path.as_deref(), std::io::stdin().is_terminal()) {
        return;
    }
    let shell = std::env::var_os("SHELL")
        .map(PathBuf::from)
        .filter(|s| s.is_absolute() && s.is_file())
        .unwrap_or_else(|| {
            PathBuf::from(if cfg!(target_os = "macos") {
                "/bin/zsh"
            } else {
                "/bin/sh"
            })
        });
    let Some(login) = read_login_shell_path(&shell, LOGIN_PATH_TIMEOUT) else {
        return;
    };
    let merged = merge_paths(std::ffi::OsStr::new(&login), path.as_deref());
    if Some(&merged) == path.as_ref() {
        return;
    }
    let Ok(exe) = std::env::current_exe() else {
        return;
    };
    let mut args = std::env::args_os();
    let arg0 = args.next().unwrap_or_else(|| exe.clone().into_os_string());
    // Only returns on failure; then carry on with the PATH as it was.
    let _ = std::process::Command::new(&exe)
        .arg0(arg0)
        .args(args)
        .env("PATH", &merged)
        .env(LOGIN_PATH_MARK, "1")
        .exec();
}

/// Does nothing: only Unix GUI launches get a minimal `PATH`.
#[cfg(not(unix))]
pub fn import_login_shell_path() {}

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

/// Start time of process `pid`, to tell a live process from a reused pid. The value is only
/// comparable with one read on the same platform (Linux: clock ticks since boot). `None`
/// where unknown or the process is gone.
#[cfg(target_os = "linux")]
pub fn proc_start_time(pid: u32) -> Option<u64> {
    let stat = std::fs::read_to_string(format!("/proc/{pid}/stat")).ok()?;
    // Field 2 (comm) may hold spaces and parens: parse after the last ')'. Field 22 = starttime.
    let rest = stat.get(stat.rfind(')')? + 1..)?;
    rest.split_whitespace().nth(19)?.parse().ok()
}

/// Other unix (macOS, BSD): the process start time from `ps -o lstart=` (second resolution,
/// `LC_ALL=C`), folded into a hash: only equality with an earlier reading is meaningful. No
/// `unsafe` or libc needed (this crate forbids `unsafe`).
#[cfg(all(unix, not(target_os = "linux")))]
pub fn proc_start_time(pid: u32) -> Option<u64> {
    let out = ps(pid, "lstart=")?;
    let t = out.trim();
    if t.is_empty() {
        return None;
    }
    // FNV-1a
    Some(t.bytes().fold(0xcbf2_9ce4_8422_2325, |h, b| {
        (h ^ u64::from(b)).wrapping_mul(0x0100_0000_01b3)
    }))
}

#[cfg(all(unix, not(target_os = "linux")))]
fn ps(pid: u32, field: &str) -> Option<String> {
    let o = std::process::Command::new("ps")
        .env("LC_ALL", "C")
        .args(["-o", field, "-p", &pid.to_string()])
        .stdin(std::process::Stdio::null())
        .stderr(std::process::Stdio::null())
        .output()
        .ok()?;
    o.status
        .success()
        .then(|| String::from_utf8_lossy(&o.stdout).into_owned())
}

/// Windows: not implemented (`GetProcessTimes` would need a Windows binding): `None`.
#[cfg(not(unix))]
pub fn proc_start_time(_pid: u32) -> Option<u64> {
    None
}

/// A process with this pid exists. Linux: `/proc/<pid>`; other unix: `ps -p`. Never signals.
/// Windows: `false` (not implemented, so a leftover claude there is not detected). Used when
/// the start time is unknown, to avoid assuming the process is gone.
#[cfg(target_os = "linux")]
pub fn pid_exists(pid: u32) -> bool {
    std::path::Path::new(&format!("/proc/{pid}")).exists()
}

#[cfg(all(unix, not(target_os = "linux")))]
pub fn pid_exists(pid: u32) -> bool {
    ps(pid, "pid=").is_some_and(|o| !o.trim().is_empty())
}

#[cfg(not(unix))]
pub fn pid_exists(_pid: u32) -> bool {
    false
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
    fn start_time_of_self_and_gone() {
        if cfg!(target_os = "linux") {
            let me = proc_start_time(std::process::id()).expect("own start time");
            assert_eq!(proc_start_time(std::process::id()), Some(me));
        }
        if cfg!(unix) {
            assert!(proc_start_time(std::process::id()).is_some());
        }
        assert_eq!(proc_start_time(u32::MAX - 1), None);
    }

    #[cfg(unix)]
    #[test]
    fn pid_exists_self_and_gone() {
        assert!(pid_exists(std::process::id()));
        assert!(!pid_exists(u32::MAX - 1));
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
