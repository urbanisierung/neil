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

/// The coding agent a session runs. Built-ins plus agents added in the user config
/// (`[[agent]]`, see [`crate::agents`] and docs/AGENTS.md).
///
/// * `Claude`: Claude Code (`claude`, cloud or local).
/// * `Opencode`: the opencode TUI (`opencode`), local only. Neil cannot read its permission
///   prompts or context usage off the screen; see docs/OPENCODE.md.
/// * `Codex`, `Gemini`, `Aider`: OpenAI Codex CLI, Gemini CLI, aider; local only, same limits
///   as opencode (docs/AGENTS.md).
/// * `Custom`: an agent named in the user config's `[[agent]]` table.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub enum Agent {
    #[default]
    Claude,
    Opencode,
    Codex,
    Gemini,
    Aider,
    Custom(AgentName),
}

/// The name of an agent from the user config. Interned (each distinct name is stored once
/// for the life of the process, at most [`AgentName::MAX`] names), so [`Agent`] stays `Copy`.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct AgentName(&'static str);

impl AgentName {
    /// Most distinct custom names one process keeps (config and stored rows together).
    pub const MAX: usize = 64;
    /// Whether `s` is a valid agent name: `[a-z][a-z0-9_-]{0,23}`.
    pub fn valid(s: &str) -> bool {
        let b = s.as_bytes();
        !b.is_empty()
            && b.len() <= 24
            && b[0].is_ascii_lowercase()
            && b.iter()
                .all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || *c == b'-' || *c == b'_')
    }
    /// The interned name, or why not.
    pub fn intern(s: &str) -> Result<Self, String> {
        if !Self::valid(s) {
            return Err(format!(
                "agent name {s:?} must be lower-case letters, digits, '-' or '_' (at most 24, a letter first)"
            ));
        }
        static NAMES: std::sync::Mutex<Vec<&'static str>> = std::sync::Mutex::new(Vec::new());
        let mut v = NAMES.lock().unwrap_or_else(|e| e.into_inner());
        if let Some(n) = v.iter().find(|n| **n == s) {
            return Ok(Self(n));
        }
        if v.len() >= Self::MAX {
            return Err(format!("too many agent names (at most {})", Self::MAX));
        }
        let n: &'static str = Box::leak(s.to_string().into_boxed_str());
        v.push(n);
        Ok(Self(n))
    }
    pub fn as_str(self) -> &'static str {
        self.0
    }
}

impl Agent {
    /// The built-in agents, in picker order.
    pub const ALL: [Agent; 5] = [
        Agent::Claude,
        Agent::Opencode,
        Agent::Codex,
        Agent::Gemini,
        Agent::Aider,
    ];
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Claude => "claude",
            Self::Opencode => "opencode",
            Self::Codex => "codex",
            Self::Gemini => "gemini",
            Self::Aider => "aider",
            Self::Custom(n) => n.as_str(),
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
    /// Whether a quiet screen with the cursor showing is reported as "maybe waiting"
    /// (`vt.maybe_waiting`): the low-confidence stand-in for agents whose prompts Neil
    /// cannot read. Every agent but Claude Code.
    pub fn soft_wait_signal(self) -> bool {
        !self.screen_signals()
    }
}

impl std::fmt::Display for Agent {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(self.as_str())
    }
}

impl std::str::FromStr for Agent {
    type Err = String;
    /// A built-in name, else any valid name (a config `[[agent]]`; whether it is defined is
    /// checked where it runs, see [`crate::agents::spec`]).
    fn from_str(s: &str) -> Result<Self, String> {
        Ok(match s {
            "claude" => Self::Claude,
            "opencode" => Self::Opencode,
            "codex" => Self::Codex,
            "gemini" => Self::Gemini,
            "aider" => Self::Aider,
            o => Self::Custom(AgentName::intern(o).map_err(|e| format!("unknown agent: {e}"))?),
        })
    }
}

impl Serialize for Agent {
    fn serialize<S: serde::Serializer>(&self, s: S) -> Result<S::Ok, S::Error> {
        s.serialize_str(self.as_str())
    }
}

impl<'de> Deserialize<'de> for Agent {
    fn deserialize<D: serde::Deserializer<'de>>(d: D) -> Result<Self, D::Error> {
        let s = String::deserialize(d)?;
        s.parse().map_err(serde::de::Error::custom)
    }
}

#[cfg(feature = "schema")]
impl schemars::JsonSchema for Agent {
    fn schema_name() -> std::borrow::Cow<'static, str> {
        "Agent".into()
    }
    fn json_schema(_: &mut schemars::SchemaGenerator) -> schemars::Schema {
        schemars::json_schema!({
            "description": "A coding agent: claude, opencode, codex, gemini, aider, or a name from `[[agent]]`.",
            "type": "string",
            "pattern": "^[a-z][a-z0-9_-]{0,23}$"
        })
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
        crate::sort::by_key(&mut versions, |n| std::cmp::Reverse(key(n)));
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

// ---------- the cached login-shell PATH (PLAN 6.4) ----------

/// Set on the re-executed process when its `PATH` came from the cache, so the app refreshes
/// the cache in the background ([`spawn_login_path_refresh`]).
pub const LOGIN_PATH_CACHED_MARK: &str = "NEIL_LOGIN_PATH_CACHED";
#[cfg(unix)]
const CACHE_PREFIX: &str = "login-path-";
#[cfg(unix)]
const CACHE_MAX: u64 = 64 * 1024;

#[cfg(unix)]
/// Where the cache lives: `$XDG_CACHE_HOME/neil`, else `~/.cache/neil`.
pub fn login_path_cache_dir() -> Option<PathBuf> {
    std::env::var_os("XDG_CACHE_HOME")
        .map(PathBuf::from)
        .filter(|p| p.is_absolute())
        .or_else(|| {
            std::env::var_os("HOME")
                .map(PathBuf::from)
                .filter(|p| p.is_absolute())
                .map(|h| h.join(".cache"))
        })
        .map(|d| d.join("neil"))
}

#[cfg(unix)]
/// The start-up files a login shell reads (zsh, bash, sh, fish and the system ones). A file
/// they source is not followed: the background refresh covers that within one start.
pub fn login_rc_files(home: Option<&Path>, zdotdir: Option<&Path>) -> Vec<PathBuf> {
    let mut v: Vec<PathBuf> = [
        "/etc/profile",
        "/etc/paths",
        "/etc/paths.d",
        "/etc/zshenv",
        "/etc/zprofile",
        "/etc/zshrc",
        "/etc/zsh/zshenv",
        "/etc/zsh/zprofile",
        "/etc/zsh/zshrc",
        "/etc/bash.bashrc",
        "/etc/environment",
    ]
    .iter()
    .map(PathBuf::from)
    .collect();
    const ZSH: [&str; 4] = [".zshenv", ".zprofile", ".zshrc", ".zlogin"];
    if let Some(h) = home {
        v.extend(ZSH.iter().map(|f| h.join(f)));
        v.extend(
            [
                ".profile",
                ".bash_profile",
                ".bash_login",
                ".bashrc",
                ".config/fish/config.fish",
            ]
            .iter()
            .map(|f| h.join(f)),
        );
    }
    if let Some(z) = zdotdir.filter(|z| z.is_absolute()) {
        v.extend(ZSH.iter().map(|f| z.join(f)));
    }
    v
}

#[cfg(unix)]
/// The cache key: the shell and every rc file with its size and mtime (or "absent"). Any
/// change gives another key, so the old cache is not read.
pub fn login_path_key(shell: &Path, rc: &[PathBuf]) -> String {
    use std::os::unix::ffi::OsStrExt;
    // FNV-1a: stable across builds (a std hasher is not promised to be).
    let mut h: u64 = 0xcbf2_9ce4_8422_2325;
    let mut eat = |b: &[u8]| {
        for x in b.iter().chain(&[0xff]) {
            h = (h ^ u64::from(*x)).wrapping_mul(0x0000_0100_0000_01b3);
        }
    };
    for f in std::iter::once(shell).chain(rc.iter().map(PathBuf::as_path)) {
        eat(f.as_os_str().as_bytes());
        match std::fs::metadata(f) {
            Ok(m) => {
                let t = m
                    .modified()
                    .ok()
                    .and_then(|t| t.duration_since(std::time::UNIX_EPOCH).ok())
                    .map_or(0, |d| d.as_nanos());
                eat(format!("{}:{t}", m.len()).as_bytes());
            }
            Err(_) => eat(b"absent"),
        }
    }
    format!("{h:016x}")
}

#[cfg(unix)]
/// A `PATH` value and nothing else: one line, no control character, every entry absolute.
fn is_path_value(v: &str) -> bool {
    !v.trim().is_empty()
        && v.len() as u64 <= CACHE_MAX
        && !v.chars().any(char::is_control)
        && v.split(':').all(|d| d.is_empty() || d.starts_with('/'))
}

#[cfg(unix)]
fn cache_file(dir: &Path, key: &str) -> Option<PathBuf> {
    (!key.is_empty() && key.chars().all(|c| c.is_ascii_alphanumeric()))
        .then(|| dir.join(format!("{CACHE_PREFIX}{key}")))
}

/// The cached `PATH` for `key`. `None` (run the shell) unless the file is a plain file (a
/// link is not followed), owner-only, small and holds a `PATH` value.
#[cfg(unix)]
pub fn read_login_path_cache(dir: &Path, key: &str) -> Option<String> {
    use std::os::unix::fs::PermissionsExt;
    let f = cache_file(dir, key)?;
    let m = std::fs::symlink_metadata(&f).ok()?;
    if !m.is_file() || m.permissions().mode() & 0o077 != 0 || m.len() > CACHE_MAX {
        return None;
    }
    let v = std::fs::read_to_string(&f).ok()?;
    is_path_value(&v).then_some(v)
}

/// Store `path` (the `PATH` value only, never anything else) for `key`: mode 0600, written
/// to a new file and renamed, so a link at the name is replaced, never written through.
/// Caches of other keys are removed.
#[cfg(unix)]
pub fn write_login_path_cache(dir: &Path, key: &str, path: &str) -> std::io::Result<()> {
    use std::os::unix::fs::DirBuilderExt;
    let bad = |m: &str| std::io::Error::new(std::io::ErrorKind::InvalidInput, m.to_string());
    if !is_path_value(path) {
        return Err(bad("not a PATH value"));
    }
    let f = cache_file(dir, key).ok_or_else(|| bad("bad cache key"))?;
    std::fs::DirBuilder::new()
        .recursive(true)
        .mode(0o700)
        .create(dir)?;
    crate::onboard::write::write_atomic(&f, path.as_bytes()).map_err(std::io::Error::other)?;
    for e in std::fs::read_dir(dir)?.flatten() {
        let n = e.file_name();
        if e.path() != f && n.to_string_lossy().starts_with(CACHE_PREFIX) {
            let _ = std::fs::remove_file(e.path());
        }
    }
    Ok(())
}

/// The login shell's `PATH` and whether it came from the cache (then no shell ran). A miss,
/// a stale key or an unusable file runs the shell and stores its answer.
#[cfg(unix)]
pub fn login_path_cached(
    cache: &Path,
    shell: &Path,
    rc: &[PathBuf],
    timeout: std::time::Duration,
) -> Option<(String, bool)> {
    let key = login_path_key(shell, rc);
    if let Some(p) = read_login_path_cache(cache, &key) {
        return Some((p, true));
    }
    let p = read_login_shell_path(shell, timeout)?;
    let _ = write_login_path_cache(cache, &key, &p);
    Some((p, false))
}

/// `$SHELL` when it is an absolute file, else `/bin/zsh` on macOS and `/bin/sh` elsewhere.
#[cfg(unix)]
fn login_shell() -> PathBuf {
    std::env::var_os("SHELL")
        .map(PathBuf::from)
        .filter(|s| s.is_absolute() && s.is_file())
        .unwrap_or_else(|| {
            PathBuf::from(if cfg!(target_os = "macos") {
                "/bin/zsh"
            } else {
                "/bin/sh"
            })
        })
}

#[cfg(unix)]
fn login_rc_from_env() -> Vec<PathBuf> {
    let dir = |k: &str| std::env::var_os(k).map(PathBuf::from);
    login_rc_files(dir("HOME").as_deref(), dir("ZDOTDIR").as_deref())
}

/// After a start whose `PATH` came from the cache ([`LOGIN_PATH_CACHED_MARK`]): ask the
/// login shell once, `delay` later and on its own thread, and store the answer for the next
/// start (an rc file may source a file the key does not see). Otherwise it does nothing.
#[cfg(unix)]
pub fn spawn_login_path_refresh(delay: std::time::Duration) {
    if std::env::var_os(LOGIN_PATH_CACHED_MARK).is_none() {
        return;
    }
    let Some(cache) = login_path_cache_dir() else {
        return;
    };
    let _ = std::thread::Builder::new()
        .name("neil-path".into())
        .spawn(move || {
            std::thread::sleep(delay);
            let (shell, rc) = (login_shell(), login_rc_from_env());
            if let Some(p) = read_login_shell_path(&shell, LOGIN_PATH_TIMEOUT) {
                let key = login_path_key(&shell, &rc);
                if read_login_path_cache(&cache, &key).as_deref() != Some(&p) {
                    let _ = write_login_path_cache(&cache, &key, &p);
                }
            }
        });
}

/// Does nothing: only Unix GUI launches import a `PATH`.
#[cfg(not(unix))]
pub fn spawn_login_path_refresh(_delay: std::time::Duration) {}

/// At start-up (call it first in `main`): when [`needs_login_path`] says so, read the login
/// shell's `PATH` (`$SHELL`, else `/bin/zsh` on macOS and `/bin/sh` elsewhere; from the cache
/// on a warm start, see [`login_path_cached`]), merge it in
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
    let shell = login_shell();
    // Warm start: the cached answer (keyed by the rc files), no shell.
    let got = match login_path_cache_dir() {
        Some(c) => login_path_cached(&c, &shell, &login_rc_from_env(), LOGIN_PATH_TIMEOUT),
        None => read_login_shell_path(&shell, LOGIN_PATH_TIMEOUT).map(|p| (p, false)),
    };
    let Some((login, cached)) = got else {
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
    let mut cmd = std::process::Command::new(&exe);
    cmd.arg0(arg0)
        .args(args)
        .env("PATH", &merged)
        .env(LOGIN_PATH_MARK, "1");
    if cached {
        cmd.env(LOGIN_PATH_CACHED_MARK, "1");
    }
    let _ = cmd.exec();
}

/// Does nothing: only Unix GUI launches get a minimal `PATH`.
#[cfg(not(unix))]
pub fn import_login_shell_path() {}

/// Claude Code versions whose screens Neil's fixtures cover: one per line of
/// `neil-vt/tests/screens/TESTED_VERSIONS`, beside the fixture sets (`real-<version>/`).
const TESTED_VERSIONS: &str = include_str!("../../neil-vt/tests/screens/TESTED_VERSIONS");

pub fn tested_claude_versions() -> Vec<&'static str> {
    TESTED_VERSIONS
        .lines()
        .map(str::trim)
        .filter(|l| !l.is_empty() && !l.starts_with('#'))
        .collect()
}

/// Whether Neil's screen reading was tested with Claude Code `version`.
pub fn claude_version_tested(version: &str) -> bool {
    tested_claude_versions().contains(&version)
}

/// The version in the output of `claude --version` (`2.1.339 (Claude Code)`): the first
/// word of the first non-empty line, when it looks like one (`N.N…`, at most 32 plain
/// characters).
pub fn parse_claude_version(out: &str) -> Option<String> {
    let w = out
        .lines()
        .find(|l| !l.trim().is_empty())?
        .split_whitespace()
        .next()?;
    let plain = w.len() <= 32
        && w.bytes()
            .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'.' | b'-' | b'+'));
    let mut parts = w.split('.');
    let num =
        |p: Option<&str>| p.is_some_and(|p| !p.is_empty() && p.bytes().all(|b| b.is_ascii_digit()));
    (plain && num(parts.next()) && num(parts.next())).then(|| w.to_string())
}

/// Longest wait for `<agent> --version`.
pub const VERSION_TIMEOUT: std::time::Duration = std::time::Duration::from_secs(5);

/// The version `program` reports, read once per (path, modification time): an update
/// replaces the file and is read again. `None` when it cannot be read. Blocking (runs the
/// program for up to [`VERSION_TIMEOUT`] the first time): call it on the blocking pool.
pub fn agent_version(program: &Path) -> Option<String> {
    type Key = (PathBuf, Option<std::time::SystemTime>);
    static CACHE: std::sync::Mutex<Vec<(Key, Option<String>)>> = std::sync::Mutex::new(vec![]);
    let mtime = std::fs::metadata(program).and_then(|m| m.modified()).ok();
    let key: Key = (program.to_path_buf(), mtime);
    let cached = |k: &Key| {
        let g = CACHE.lock().unwrap_or_else(|e| e.into_inner());
        g.iter().find(|(c, _)| c == k).map(|(_, v)| v.clone())
    };
    if let Some(v) = cached(&key) {
        return v;
    }
    let v = read_agent_version(program, VERSION_TIMEOUT);
    let mut g = CACHE.lock().unwrap_or_else(|e| e.into_inner());
    // One entry per path: the newest.
    g.retain(|(c, _)| c.0 != key.0);
    g.push((key, v.clone()));
    v
}

/// Runs `program --version` (stdin null, stderr dropped; of Neil's environment only `PATH`,
/// which a `#!/usr/bin/env node` launcher needs: no login, no token) and parses its first
/// line. Killed after `timeout`.
pub fn read_agent_version(program: &Path, timeout: std::time::Duration) -> Option<String> {
    use std::io::Read;
    use std::process::{Command, Stdio};
    let mut cmd = Command::new(program);
    cmd.arg("--version")
        .env_clear()
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::null());
    if let Some(p) = std::env::var_os("PATH") {
        cmd.env("PATH", p);
    }
    let mut child = cmd.spawn().ok()?;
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
    // One read: the line is short and already in the pipe (nothing to wait for).
    let mut buf = [0u8; 512];
    let n = child.stdout.take()?.read(&mut buf).ok()?;
    parse_claude_version(&String::from_utf8_lossy(&buf[..n]))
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

#[cfg(all(test, unix))]
mod version_tests {
    use super::*;
    use std::os::unix::fs::PermissionsExt;
    use std::time::Duration;

    fn script(dir: &Path, name: &str, body: &str) -> PathBuf {
        let p = dir.join(name);
        std::fs::write(&p, format!("#!/bin/sh\n{body}\n")).unwrap();
        std::fs::set_permissions(&p, std::fs::Permissions::from_mode(0o755)).unwrap();
        p
    }

    #[test]
    fn version_line_is_parsed() {
        assert_eq!(
            parse_claude_version("2.1.339 (Claude Code)\n").as_deref(),
            Some("2.1.339")
        );
        assert_eq!(parse_claude_version("\n1.0.0\n").as_deref(), Some("1.0.0"));
        assert_eq!(
            parse_claude_version("2.2.0-beta.1 (Claude Code)").as_deref(),
            Some("2.2.0-beta.1")
        );
        for bad in [
            "",
            "Claude Code",
            "v",
            "error: no such option",
            "2",
            "2.x.1 rm -rf",
        ] {
            assert_eq!(parse_claude_version(bad), None, "{bad:?}");
        }
    }

    #[test]
    fn tested_list_is_the_fixture_list() {
        let t = tested_claude_versions();
        assert!(t.contains(&"2.1.335"), "{t:?}");
        assert!(
            t.iter()
                .all(|v| parse_claude_version(v).as_deref() == Some(*v))
        );
        assert!(claude_version_tested("2.1.335"));
        assert!(!claude_version_tested("2.1.3350") && !claude_version_tested("9.9.9"));
    }

    #[test]
    fn version_is_read_once_per_path_and_mtime() {
        let d = tempfile::tempdir().unwrap();
        let runs = d.path().join("runs");
        let body = |v: &str| format!("echo x >> {runs:?}\necho '{v} (Claude Code)'");
        let bin = script(d.path(), "claude", &body("2.1.335"));
        let count = || std::fs::read_to_string(&runs).map_or(0, |s| s.lines().count());
        assert_eq!(agent_version(&bin).as_deref(), Some("2.1.335"));
        assert_eq!(agent_version(&bin).as_deref(), Some("2.1.335"));
        assert_eq!(count(), 1, "cached");
        // An update replaces the file: read again.
        script(d.path(), "claude", &body("2.1.400"));
        let later = std::time::SystemTime::now() + Duration::from_secs(120);
        std::fs::File::options()
            .write(true)
            .open(&bin)
            .unwrap()
            .set_modified(later)
            .unwrap();
        assert_eq!(agent_version(&bin).as_deref(), Some("2.1.400"));
        assert_eq!(agent_version(&bin).as_deref(), Some("2.1.400"));
        assert_eq!(count(), 2);
        assert_eq!(agent_version(&d.path().join("gone")), None);
    }

    #[test]
    fn version_probe_gets_no_secret_and_is_killed_when_slow() {
        let d = tempfile::tempdir().unwrap();
        let env = d.path().join("env");
        let bin = script(d.path(), "claude", &format!("env > {env:?}\necho 1.2.3"));
        assert_eq!(agent_version(&bin).as_deref(), Some("1.2.3"));
        for line in std::fs::read_to_string(&env).unwrap().lines() {
            let k = line.split('=').next().unwrap();
            assert!(
                matches!(k, "PATH" | "PWD" | "SHLVL" | "_" | "OLDPWD"),
                "the child saw {k}"
            );
        }
        let slow = script(d.path(), "slow", "sleep 30\necho 1.2.3");
        let t = std::time::Instant::now();
        assert_eq!(read_agent_version(&slow, Duration::from_millis(300)), None);
        assert!(t.elapsed() < Duration::from_secs(5));
    }
}
