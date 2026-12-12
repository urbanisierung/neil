//! Profiles: several Claude logins in one Neil. Resolution, allowlists and the exact
//! environment a spawned process of a profile gets.
use super::schema::{Config, Environment, Profile};
use crate::error::ConfigError;
use std::path::{Path, PathBuf};

/// Name of the implicit profile when no `[profiles.*]` is configured.
pub const DEFAULT_PROFILE: &str = "default";
/// Name of the implicit environment that exists when no `[[environments]]` are configured.
pub const DEFAULT_ENVIRONMENT: &str = "default";
/// Environment variable that selects a profile (below `--profile`).
pub const PROFILE_ENV: &str = "NEIL_PROFILE";
/// Bridges a profile may name in `notify`.
pub const NOTIFY_BRIDGES: [&str; 1] = ["os"];

/// Variables a spawned process never inherits from Neil's own environment: they carry a
/// login or point at one, and each profile sets its own.
pub const SCRUBBED_PREFIXES: [&str; 2] = ["CLAUDE_", "ANTHROPIC_"];

/// Variables only Neil/the profile may set on a session: `HOME`, `NEIL_*` and every
/// login-bearing prefix. Anything else (e.g. tool auth vars) must not use these names.
pub fn reserved_env_key(k: &str) -> bool {
    k == "HOME" || k.starts_with("NEIL_") || SCRUBBED_PREFIXES.iter().any(|p| k.starts_with(p))
}

/// `[a-z0-9][a-z0-9_-]{0,31}`: safe in a keychain account, a file name and a chip.
pub fn valid_profile_name(n: &str) -> bool {
    let b = n.as_bytes();
    !b.is_empty()
        && b.len() <= 32
        && (b[0].is_ascii_lowercase() || b[0].is_ascii_digit())
        && b.iter()
            .all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || *c == b'_' || *c == b'-')
}

/// Which profile is active: `--profile` > `NEIL_PROFILE` > `global.default_profile` > the
/// first by name (a warning from [`super::validate::warnings`] when there are several) > the
/// implicit `default` when none are configured. Unknown names fail and list the known ones.
pub fn active_profile_name(
    cfg: &Config,
    cli: Option<&str>,
    env: Option<&str>,
) -> Result<String, ConfigError> {
    fn nonempty(s: Option<&str>) -> Option<&str> {
        s.map(str::trim).filter(|s| !s.is_empty())
    }
    let pick = nonempty(cli)
        .or(nonempty(env))
        .or(nonempty(Some(cfg.global.default_profile.as_str())));
    let name = match pick {
        Some(n) => n.to_string(),
        None => profile_names(cfg).swap_remove(0),
    };
    if profile(cfg, &name).is_none() {
        return Err(ConfigError::invalid(
            "profile",
            format!(
                "unknown profile {name:?} (defined: {})",
                quoted(&profile_names(cfg))
            ),
        ));
    }
    Ok(name)
}

/// `"a", "b"` for error messages.
pub(crate) fn quoted(names: &[String]) -> String {
    names
        .iter()
        .map(|n| format!("{n:?}"))
        .collect::<Vec<_>>()
        .join(", ")
}

/// The environment a new session gets, and a warning when the choice was a guess.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ResolvedEnv<'a> {
    pub id: &'a str,
    pub warning: Option<String>,
}

/// Where a new session of `profile` on `repo` runs (hub-plan-3 §4.4; a default never names
/// something a user edit can remove):
/// `repos[].environment` → the profile's `default_environment` → `global.default_environment`
/// → the entry with id `default` → the only entry → the first entry, with a warning → the
/// implicit `default` when there are no `[[environments]]`. Only environments the profile
/// may use count in every step. An explicit repository or profile choice the profile may not
/// use is an error; the global default is then skipped.
pub fn resolve_environment<'a>(
    cfg: &'a Config,
    profile: &Profile,
    repo: Option<&str>,
) -> Result<ResolvedEnv<'a>, ConfigError> {
    let names = environment_names(cfg);
    let all: Vec<&'a str> = names_ref(cfg);
    let allowed: Vec<&'a str> = all
        .iter()
        .copied()
        .filter(|e| profile.allows_env(e))
        .collect();
    let explicit = |path: String, id: &str| -> Result<ResolvedEnv<'a>, ConfigError> {
        let Some(id) = all.iter().copied().find(|n| *n == id) else {
            return Err(unknown_env(path, id, &names));
        };
        if !allowed.contains(&id) {
            return Err(ConfigError::invalid(
                path,
                format!(
                    "environment {id:?} is not allowed for this profile (allowed: {})",
                    quoted(&allowed.iter().map(|s| s.to_string()).collect::<Vec<_>>())
                ),
            ));
        }
        Ok(ResolvedEnv { id, warning: None })
    };
    if let Some(r) = repo.and_then(|s| cfg.repos.iter().find(|r| r.slug.as_str() == s))
        && let Some(id) = r.environment.as_deref()
    {
        return explicit(format!("repos[{}].environment", r.slug), id);
    }
    if let Some(id) = profile.default_environment.as_deref() {
        return explicit("profiles.default_environment".into(), id);
    }
    let pick = |id: &'a str| ResolvedEnv { id, warning: None };
    if let Some(id) = cfg.global.default_environment.as_deref()
        && allowed.contains(&id)
    {
        return Ok(pick(id));
    }
    if let Some(id) = allowed.iter().find(|e| **e == DEFAULT_ENVIRONMENT) {
        return Ok(pick(id));
    }
    match allowed.as_slice() {
        [] => Err(ConfigError::invalid(
            "environments",
            format!(
                "this profile may use none of the environments (defined: {})",
                quoted(&names)
            ),
        )),
        [only] => Ok(pick(only)),
        [first, ..] => Ok(ResolvedEnv {
            id: first,
            warning: Some(several_envs_warning(first)),
        }),
    }
}

pub(crate) fn several_envs_warning(first: &str) -> String {
    format!(
        "several environments, none is the default: using the first, {first:?} \
         (set global.default_environment)"
    )
}

pub(crate) fn unknown_env(path: impl Into<String>, id: &str, names: &[String]) -> ConfigError {
    ConfigError::invalid(
        path,
        format!("unknown environment {id:?} (defined: {})", quoted(names)),
    )
}

/// [`environment_names`] borrowing from `cfg`.
fn names_ref(cfg: &Config) -> Vec<&str> {
    if cfg.environments.is_empty() {
        vec![DEFAULT_ENVIRONMENT]
    } else {
        cfg.environments.iter().map(|e| e.id.as_str()).collect()
    }
}

/// The profile of that name. With no `[profiles.*]`, only `default` exists (no overrides).
pub fn profile<'a>(cfg: &'a Config, name: &str) -> Option<std::borrow::Cow<'a, Profile>> {
    if cfg.profiles.is_empty() {
        return (name == DEFAULT_PROFILE).then(|| std::borrow::Cow::Owned(Profile::default()));
    }
    cfg.profiles.get(name).map(std::borrow::Cow::Borrowed)
}

/// The environment of that id. With no `[[environments]]`, only an implicit `default` exists
/// (empty `cloud_env_id` and `prompt`).
pub fn environment<'a>(cfg: &'a Config, id: &str) -> Option<std::borrow::Cow<'a, Environment>> {
    if cfg.environments.is_empty() {
        return (id == DEFAULT_ENVIRONMENT).then(|| {
            std::borrow::Cow::Owned(Environment {
                id: DEFAULT_ENVIRONMENT.to_string(),
                cloud_env_id: String::new(),
                prompt: String::new(),
            })
        });
    }
    cfg.environments
        .iter()
        .find(|e| e.id == id)
        .map(std::borrow::Cow::Borrowed)
}

/// Environment ids in configured order (the implicit `default` when none are configured).
pub fn environment_names(cfg: &Config) -> Vec<String> {
    if cfg.environments.is_empty() {
        vec![DEFAULT_ENVIRONMENT.to_string()]
    } else {
        cfg.environments.iter().map(|e| e.id.clone()).collect()
    }
}

/// Profile names in display order (the implicit `default` when none are configured).
pub fn profile_names(cfg: &Config) -> Vec<String> {
    if cfg.profiles.is_empty() {
        vec![DEFAULT_PROFILE.to_string()]
    } else {
        cfg.profiles.keys().cloned().collect()
    }
}

/// `~/x` → `$HOME/x` (the user's own home, never a profile's override).
pub fn expand_home(p: &str, home: Option<&Path>) -> PathBuf {
    match (p.strip_prefix("~/"), home) {
        (Some(rest), Some(h)) => h.join(rest),
        _ => PathBuf::from(p),
    }
}

/// A configured path must be absolute or `~/…`: a relative one would depend on where Neil
/// was started.
pub fn path_ok(p: &str) -> bool {
    p.starts_with("~/") || Path::new(p).is_absolute()
}

impl Profile {
    pub fn display_label<'a>(&'a self, name: &'a str) -> &'a str {
        if self.label.trim().is_empty() {
            name
        } else {
            self.label.trim()
        }
    }
    pub fn allows_env(&self, env: &str) -> bool {
        self.environments
            .as_ref()
            .is_none_or(|v| v.iter().any(|e| e == env))
    }
    pub fn allows_repo(&self, slug: &str) -> bool {
        // An empty list allows none (what two disjoint layers narrow to), not all.
        self.repos
            .as_ref()
            .is_none_or(|v| !v.is_empty() && crate::cloud_discovery::scope_allows(v, slug))
    }
    pub fn allows_bridge(&self, bridge: &str) -> bool {
        self.notify
            .as_ref()
            .is_none_or(|v| v.iter().any(|b| b == bridge))
    }
    pub fn claude_bin<'a>(&'a self, cfg: &'a Config) -> &'a str {
        self.claude_bin.as_deref().unwrap_or(&cfg.global.claude_bin)
    }
    pub fn opencode_bin<'a>(&'a self, cfg: &'a Config) -> &'a str {
        self.opencode_bin
            .as_deref()
            .unwrap_or(&cfg.global.opencode_bin)
    }
    /// The program this profile runs for `agent`: the single resolver (spawn, the picker,
    /// `neil doctor`). Table agents: this profile's `agent_bin` entry, else the
    /// `[[agent]]` `bin`, else the built-in program.
    pub fn agent_bin<'a>(&'a self, cfg: &'a Config, agent: crate::local::Agent) -> &'a str {
        match agent {
            crate::local::Agent::Claude => self.claude_bin(cfg),
            crate::local::Agent::Opencode => self.opencode_bin(cfg),
            a => self
                .agent_bin
                .get(a.as_str())
                .map_or_else(|| crate::agents::bin(cfg, a), String::as_str),
        }
    }
    pub fn default_agent(&self) -> crate::local::Agent {
        self.default_agent.unwrap_or_default()
    }
    /// The environment of a new session of this profile with no repository: see
    /// [`resolve_environment`]. An unresolvable config (rejected by `validate`) falls back
    /// to the profile's own choice or the implicit `default`.
    pub fn default_environment<'a>(&'a self, cfg: &'a Config) -> &'a str {
        match resolve_environment(cfg, self, None) {
            Ok(r) => r.id,
            Err(_) => self
                .default_environment
                .as_deref()
                .unwrap_or(DEFAULT_ENVIRONMENT),
        }
    }
    /// Variables this profile sets on its processes (on top of the scrubbed inherited set).
    pub fn launch_env(&self, home: Option<&Path>) -> Vec<(String, String)> {
        let mut v = vec![];
        if let Some(d) = &self.claude_config_dir {
            v.push((
                "CLAUDE_CONFIG_DIR".into(),
                expand_home(d, home).to_string_lossy().into_owned(),
            ));
        }
        if let Some(h) = &self.home {
            v.push((
                "HOME".into(),
                expand_home(h, home).to_string_lossy().into_owned(),
            ));
        }
        v
    }
    pub fn default_location(&self) -> crate::local::Location {
        self.default_location.unwrap_or_default()
    }
    pub fn permission_mode(&self) -> crate::local::PermissionMode {
        self.permission_mode.unwrap_or_default()
    }
    pub fn work_dir(&self, home: Option<&Path>) -> Option<PathBuf> {
        self.work_dirs.first().map(|d| expand_home(d, home))
    }
}

/// Variables a session inherits from Neil's own environment (allowlist; anything else is
/// dropped): what the `claude` program, its login and its local helpers need to start.
/// Never `NEIL_*`, tokens (`GH_TOKEN`, Slack, `env:` tool refs), other profiles' scoped
/// overrides, `SSH_AUTH_SOCK` or `GH_*`: a session needs none of them (the work runs in
/// the cloud environment), and a prompt-injected session could read them.
pub const INHERITED_ENV: &[&str] = &[
    "PATH",
    "HOME",
    "USER",
    "LOGNAME",
    "SHELL",
    "LANG",
    "LANGUAGE",
    "TERM",
    "COLORTERM",
    "TMPDIR",
    "TZ",
    "XDG_CONFIG_HOME",
    "XDG_DATA_HOME",
    "XDG_CACHE_HOME",
    "XDG_STATE_HOME",
    "XDG_RUNTIME_DIR",
    "XDG_CONFIG_DIRS",
    "XDG_DATA_DIRS",
    // OS keychain (Secret Service) for `neil tools mcp` started by the session.
    "DBUS_SESSION_BUS_ADDRESS",
    // Network reachability (proxy, extra CA) of the `claude` program itself.
    "HTTPS_PROXY",
    "HTTP_PROXY",
    "NO_PROXY",
    "ALL_PROXY",
    "https_proxy",
    "http_proxy",
    "no_proxy",
    "all_proxy",
    "NODE_EXTRA_CA_CERTS",
    "SSL_CERT_FILE",
    "SSL_CERT_DIR",
    // Windows
    "SYSTEMROOT",
    "SYSTEMDRIVE",
    "WINDIR",
    "USERPROFILE",
    "USERNAME",
    "APPDATA",
    "LOCALAPPDATA",
    "PROGRAMDATA",
    "PROGRAMFILES",
    "TEMP",
    "TMP",
    "PATHEXT",
    "COMSPEC",
    "HOMEDRIVE",
    "HOMEPATH",
];
/// Prefixes inherited like [`INHERITED_ENV`] (locale only).
pub const INHERITED_ENV_PREFIXES: &[&str] = &["LC_"];

/// Whether a variable of Neil's own environment reaches a session. Names are compared
/// case-insensitively on Windows (`Path`, `SystemRoot`), exactly elsewhere.
pub fn inherited_env_ok(k: &str) -> bool {
    let up;
    let k = if cfg!(windows) {
        up = k.to_ascii_uppercase();
        up.as_str()
    } else {
        k
    };
    INHERITED_ENV.contains(&k) || INHERITED_ENV_PREFIXES.iter().any(|p| k.starts_with(p))
}

/// The terminal a session runs in is Neil's own emulator (an xterm-compatible PTY with 256
/// and 24-bit colour), not whatever terminal Neil was started from (or none, from a desktop
/// launcher): these replace the inherited values unless the profile or `extra` sets them.
pub const SESSION_TERM_ENV: &[(&str, &str)] =
    &[("TERM", "xterm-256color"), ("COLORTERM", "truecolor")];

/// The complete environment of a spawned process: only the [`INHERITED_ENV`] allowlist of
/// Neil's own environment (minus anything the profile or `extra` overrides), plus the
/// profile's variables, plus `extra` (set last). Pure, so isolation is testable.
pub fn process_env(
    inherited: impl IntoIterator<Item = (String, String)>,
    profile_env: &[(String, String)],
    extra: &[(String, String)],
) -> Vec<(String, String)> {
    process_env_granted(inherited, &[], profile_env, extra)
}

/// [`process_env`] that also inherits the `granted` names (a profile's `local_env`, already
/// checked by [`crate::local::grantable_env_name`]; a login-bearing name is still dropped).
pub fn process_env_granted(
    inherited: impl IntoIterator<Item = (String, String)>,
    granted: &[String],
    profile_env: &[(String, String)],
    extra: &[(String, String)],
) -> Vec<(String, String)> {
    let overridden =
        |k: &str| profile_env.iter().any(|(p, _)| p == k) || extra.iter().any(|(p, _)| p == k);
    let terminal = |k: &str| SESSION_TERM_ENV.iter().any(|(t, _)| *t == k);
    let mut v: Vec<(String, String)> = inherited
        .into_iter()
        .filter(|(k, _)| {
            (inherited_env_ok(k) || granted.iter().any(|g| g == k))
                && !SCRUBBED_PREFIXES.iter().any(|p| k.starts_with(p))
                && !overridden(k)
                && !terminal(k)
        })
        .collect();
    v.extend(
        SESSION_TERM_ENV
            .iter()
            .filter(|(k, _)| !overridden(k))
            .map(|(k, val)| (k.to_string(), val.to_string())),
    );
    v.extend(profile_env.iter().cloned());
    v.extend(extra.iter().cloned());
    v
}

/// Secret names: `[a-z0-9][a-z0-9_-]{0,63}` — no `/`, so a name can never reach into
/// another profile's `<profile>/<name>` namespace.
pub fn valid_secret_name(n: &str) -> bool {
    let b = n.as_bytes();
    !b.is_empty()
        && b.len() <= 64
        && (b[0].is_ascii_lowercase() || b[0].is_ascii_digit())
        && b.iter()
            .all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || *c == b'_' || *c == b'-')
}

/// Account used for any invalid profile or secret name: `neil secret set` never writes it,
/// so a lookup through it finds nothing (fail closed).
pub const INVALID_SECRET_ACCOUNT: &str = "!invalid";

/// Lookup that never resolves (not a settable variable name): returned by
/// [`profile_env_var`] for an invalid profile or variable, so the caller fails closed.
pub const INVALID_ENV_VAR: &str = "!invalid-env";

/// Separator between a variable and its profile suffix. It never occurs inside a valid
/// variable or suffix, so `<VAR>__<PROFILE>` is unambiguous.
pub const PROFILE_ENV_SEP: &str = "__";

/// `profile` as an env-var suffix: upper-cased, `-` → `_`. `None` when it is not a valid
/// profile name or would contain the separator `__` (consecutive `-`/`_`).
pub fn profile_env_suffix(profile: &str) -> Option<String> {
    if !valid_profile_name(profile) {
        return None;
    }
    let p: String = profile
        .chars()
        .map(|c| {
            if c == '-' {
                '_'
            } else {
                c.to_ascii_uppercase()
            }
        })
        .collect();
    (!p.contains(PROFILE_ENV_SEP)).then_some(p)
}

/// A variable name usable with [`profile_env_var`]: `[A-Za-z0-9_]+` without `__`, so an
/// unscoped lookup can never name another profile's scoped variable.
fn scopable_env_name(v: &str) -> bool {
    !v.is_empty()
        && v.bytes().all(|c| c.is_ascii_alphanumeric() || c == b'_')
        && !v.contains(PROFILE_ENV_SEP)
}

/// Environment variable carrying `var` for `profile`: `var` itself for the implicit
/// `default` profile, `<VAR>__<PROFILE>` otherwise (see [`profile_env_suffix`]), so an
/// override set for one login never reaches another's sessions, workflows or Slack.
/// Injective over valid (profile, var) pairs: neither part may contain `__` and a suffix
/// never starts with `_`. Anything invalid maps to [`INVALID_ENV_VAR`] (fail closed).
pub fn profile_env_var(profile: &str, var: &str) -> String {
    if !scopable_env_name(var) {
        return INVALID_ENV_VAR.to_string();
    }
    if profile.is_empty() || profile == DEFAULT_PROFILE {
        return var.to_string();
    }
    match profile_env_suffix(profile) {
        Some(p) => format!("{var}{PROFILE_ENV_SEP}{p}"),
        None => INVALID_ENV_VAR.to_string(),
    }
}

/// A workflow secret name: [`valid_secret_name`] and no consecutive `-`/`_` (its env
/// form must not contain the profile separator `__`).
pub fn valid_env_secret_name(n: &str) -> bool {
    valid_secret_name(n) && !n.replace('-', "_").contains(PROFILE_ENV_SEP)
}

/// Environment override of workflow secret `name` for `profile`:
/// `NEIL_SECRET_<NAME>` (`default`) or `NEIL_SECRET_<NAME>__<PROFILE>`; `-` in the name
/// becomes `_`. `None` for an invalid name or profile (the lookup must fail closed).
pub fn secret_env_var(profile: &str, name: &str) -> Option<String> {
    if !valid_env_secret_name(name) {
        return None;
    }
    let v = profile_env_var(
        profile,
        &format!(
            "NEIL_SECRET_{}",
            name.to_ascii_uppercase().replace('-', "_")
        ),
    );
    (v != INVALID_ENV_VAR).then_some(v)
}

/// Keychain account (service `neil`) holding secret `name` for `profile`: the bare name for
/// the implicit `default` profile, `<profile>/<name>` otherwise, so two logins never share
/// a webhook or token. Invalid names map to [`INVALID_SECRET_ACCOUNT`].
pub fn secret_account(profile: &str, name: &str) -> String {
    if !valid_profile_name(profile) || !valid_secret_name(name) {
        INVALID_SECRET_ACCOUNT.to_string()
    } else if profile == DEFAULT_PROFILE {
        name.to_string()
    } else {
        format!("{profile}/{name}")
    }
}
