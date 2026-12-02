//! Profiles: several Claude logins in one Neil. Resolution, allowlists and the exact
//! environment a spawned process of a profile gets.
use super::schema::{Config, Profile};
use crate::error::ConfigError;
use std::path::{Path, PathBuf};

/// Name of the implicit profile when no `[profiles.*]` is configured.
pub const DEFAULT_PROFILE: &str = "default";
/// Environment variable that selects a profile (below `--profile`).
pub const PROFILE_ENV: &str = "NEIL_PROFILE";
/// Bridges a profile may name in `notify`.
pub const NOTIFY_BRIDGES: [&str; 2] = ["os", "slack"];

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
/// only profile > the implicit `default` when none are configured. Unknown names fail.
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
    let name = match (pick, cfg.profiles.len()) {
        (Some(n), _) => n.to_string(),
        (None, 0) => DEFAULT_PROFILE.to_string(),
        (None, 1) => cfg.profiles.keys().next().cloned().unwrap_or_default(),
        (None, _) => {
            return Err(ConfigError::invalid(
                "global.default_profile",
                "several profiles: pick one with --profile, NEIL_PROFILE or global.default_profile",
            ));
        }
    };
    if profile(cfg, &name).is_none() {
        return Err(ConfigError::invalid("profile", format!("unknown {name:?}")));
    }
    Ok(name)
}

/// The profile of that name. With no `[profiles.*]`, only `default` exists (no overrides).
pub fn profile<'a>(cfg: &'a Config, name: &str) -> Option<std::borrow::Cow<'a, Profile>> {
    if cfg.profiles.is_empty() {
        return (name == DEFAULT_PROFILE).then(|| std::borrow::Cow::Owned(Profile::default()));
    }
    cfg.profiles.get(name).map(std::borrow::Cow::Borrowed)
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
        self.repos
            .as_ref()
            .is_none_or(|v| v.iter().any(|r| r.as_str() == slug))
    }
    pub fn allows_bridge(&self, bridge: &str) -> bool {
        self.notify
            .as_ref()
            .is_none_or(|v| v.iter().any(|b| b == bridge))
    }
    pub fn claude_bin<'a>(&'a self, cfg: &'a Config) -> &'a str {
        self.claude_bin.as_deref().unwrap_or(&cfg.global.claude_bin)
    }
    pub fn default_environment<'a>(&'a self, cfg: &'a Config) -> &'a str {
        self.default_environment
            .as_deref()
            .unwrap_or(&cfg.global.default_environment)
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
    pub fn work_dir(&self, home: Option<&Path>) -> Option<PathBuf> {
        self.work_dirs.first().map(|d| expand_home(d, home))
    }
}

/// The complete environment of a spawned process: Neil's own environment minus every
/// `CLAUDE_*` / `ANTHROPIC_*` variable (and `HOME` when the profile overrides it), plus the
/// profile's variables, plus `extra` (set last). Pure, so isolation is testable.
pub fn process_env(
    inherited: impl IntoIterator<Item = (String, String)>,
    profile_env: &[(String, String)],
    extra: &[(String, String)],
) -> Vec<(String, String)> {
    let overridden =
        |k: &str| profile_env.iter().any(|(p, _)| p == k) || extra.iter().any(|(p, _)| p == k);
    let mut v: Vec<(String, String)> = inherited
        .into_iter()
        .filter(|(k, _)| !SCRUBBED_PREFIXES.iter().any(|p| k.starts_with(p)) && !overridden(k))
        .collect();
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

/// Environment variable carrying `var` for `profile`: `var` itself for the implicit
/// `default` profile, `<VAR>_<PROFILE>` otherwise (non-alphanumerics become `_`), so an
/// override set for one login never reaches another's sessions, workflows or Slack.
pub fn profile_env_var(profile: &str, var: &str) -> String {
    if profile.is_empty() || profile == DEFAULT_PROFILE {
        return var.to_string();
    }
    let p: String = profile
        .chars()
        .map(|c| {
            if c.is_ascii_alphanumeric() {
                c.to_ascii_uppercase()
            } else {
                '_'
            }
        })
        .collect();
    format!("{var}_{p}")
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
