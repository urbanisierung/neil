//! `tools.toml`: the registered CLIs. Holds no secret values: auth env vars only
//! *reference* a keychain entry (`keychain:<name>`, set with `neil secret set`) or a
//! variable of neil's own environment (`env:<VAR>`). Literal values are rejected.
use crate::pattern::{ArgPattern, Verdict, check};
use serde::{Deserialize, Serialize};
use std::path::{Path, PathBuf};

#[derive(Debug, thiserror::Error)]
pub enum RegistryError {
    #[error("io: {0}")]
    Io(String),
    #[error("parse: {0}")]
    Parse(String),
    #[error("{0}")]
    Invalid(String),
    #[error("no tool named {0:?}")]
    NotFound(String),
}

/// How Claude reaches the tool.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Expose {
    /// Only through neil's MCP server, which enforces allow/deny itself; direct
    /// `Bash(<bin> …)` use is denied in the session's settings. Secrets never reach
    /// the Claude process.
    #[default]
    Mcp,
    /// Through Claude's Bash tool with a generated permission allowlist; the auth
    /// env vars are resolved into the Claude process env.
    Bash,
    Both,
}

impl Expose {
    pub fn mcp(self) -> bool {
        matches!(self, Expose::Mcp | Expose::Both)
    }
    pub fn bash(self) -> bool {
        matches!(self, Expose::Bash | Expose::Both)
    }
}

/// Where an env var's value comes from. Never a literal.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum EnvRef {
    /// OS keychain entry (service `neil`), stored with `neil secret set <name>`.
    Keychain(String),
    /// A variable in neil's own environment.
    Env(String),
}

impl EnvRef {
    pub fn parse(s: &str) -> Result<Self, String> {
        let ok_name = |n: &str| {
            !n.is_empty()
                && n.len() <= 128
                && n.chars()
                    .all(|c| c.is_ascii_alphanumeric() || "_-.".contains(c))
        };
        match s.split_once(':') {
            Some(("keychain", n)) if ok_name(n) => Ok(Self::Keychain(n.into())),
            Some(("env", n)) if valid_env_name(n) => Ok(Self::Env(n.into())),
            _ => Err(
                "must be `keychain:<name>` or `env:<VAR>` (literal secret values are not allowed)"
                    .into(),
            ),
        }
    }
}

impl std::fmt::Display for EnvRef {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Keychain(n) => write!(f, "keychain:{n}"),
            Self::Env(n) => write!(f, "env:{n}"),
        }
    }
}

/// Names a tool may not set: they would break profile isolation or the child's login.
pub fn reserved_env(n: &str) -> bool {
    ["CLAUDE_", "ANTHROPIC_", "NEIL_"]
        .iter()
        .any(|p| n.starts_with(p))
        || ["HOME", "PATH", "USERPROFILE"].contains(&n)
}

pub fn valid_env_name(n: &str) -> bool {
    let mut c = n.chars();
    matches!(c.next(), Some(x) if x.is_ascii_uppercase() || x == '_')
        && c.all(|x| x.is_ascii_uppercase() || x.is_ascii_digit() || x == '_')
        && n.len() <= 128
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ToolEnv {
    /// Variable name set in the tool's process (e.g. `GH_TOKEN`).
    pub name: String,
    /// `keychain:<name>` or `env:<VAR>`.
    pub from: String,
    /// Only for this profile; `None` = every profile.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub profile: Option<String>,
}

fn d_timeout() -> u64 {
    60
}
fn d_test() -> Vec<String> {
    vec!["--version".into()]
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ToolDef {
    /// `[a-z0-9_-]{1,32}`; also the MCP tool name.
    pub name: String,
    /// Binary on `PATH` or an absolute path.
    pub bin: String,
    /// When Claude should use it (becomes the MCP description and the prompt note).
    pub purpose: String,
    #[serde(default)]
    pub allow: Vec<String>,
    #[serde(default)]
    pub deny: Vec<String>,
    #[serde(default)]
    pub expose: Expose,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub cwd: Option<String>,
    #[serde(default = "d_timeout")]
    pub timeout_secs: u64,
    /// Health-check argv (`neil tools test`); default `--version`.
    #[serde(default = "d_test")]
    pub test: Vec<String>,
    /// Non-secret variables passed through from neil's env (e.g. `KUBECONFIG`).
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub pass_env: Vec<String>,
    /// Profiles this tool is offered in; empty = all.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub profiles: Vec<String>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub env: Vec<ToolEnv>,
}

impl ToolDef {
    pub fn new(name: &str, bin: &str, purpose: &str) -> Self {
        Self {
            name: name.into(),
            bin: bin.into(),
            purpose: purpose.into(),
            allow: vec![],
            deny: vec![],
            expose: Expose::default(),
            cwd: None,
            timeout_secs: d_timeout(),
            test: d_test(),
            pass_env: vec![],
            profiles: vec![],
            env: vec![],
        }
    }

    pub fn allow_patterns(&self) -> Vec<ArgPattern> {
        self.allow
            .iter()
            .filter_map(|s| ArgPattern::parse(s).ok())
            .collect()
    }
    pub fn deny_patterns(&self) -> Vec<ArgPattern> {
        self.deny
            .iter()
            .filter_map(|s| ArgPattern::parse(s).ok())
            .collect()
    }

    /// Allow/deny verdict for one invocation. Validation failures deny.
    pub fn check(&self, args: &[String]) -> Verdict {
        if let Err(e) = self.validate() {
            return Verdict::Denied(format!("invalid tool definition: {e}"));
        }
        check(&self.allow_patterns(), &self.deny_patterns(), args)
    }

    /// Offered in this profile?
    pub fn in_profile(&self, profile: Option<&str>) -> bool {
        self.profiles.is_empty() || profile.is_some_and(|p| self.profiles.iter().any(|x| x == p))
    }

    /// Env refs that apply in this profile (a profile-specific entry beats a generic one).
    pub fn env_for(&self, profile: Option<&str>) -> Vec<(String, EnvRef)> {
        let mut out: Vec<(String, EnvRef)> = vec![];
        for specific in [false, true] {
            for e in &self.env {
                let hit = match (&e.profile, specific) {
                    (None, false) => true,
                    (Some(p), true) => Some(p.as_str()) == profile,
                    _ => false,
                };
                if let (true, Ok(r)) = (hit, EnvRef::parse(&e.from)) {
                    out.retain(|(n, _)| n != &e.name);
                    out.push((e.name.clone(), r));
                }
            }
        }
        out
    }

    pub fn validate(&self) -> Result<(), String> {
        let n = &self.name;
        if n.is_empty()
            || n.len() > 32
            || !n
                .chars()
                .all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || c == '-' || c == '_')
        {
            return Err(format!("name {n:?}: use 1-32 of a-z 0-9 - _"));
        }
        let bad_bin = self.bin.trim().is_empty()
            || self.bin.contains('\0')
            || self.bin.contains('\n')
            || self.bin.starts_with('-');
        if bad_bin {
            return Err(format!("{n}: bin must be a program name or path"));
        }
        if self.purpose.trim().is_empty() || self.purpose.len() > 1000 {
            return Err(format!("{n}: purpose must be 1-1000 characters"));
        }
        for p in self.allow.iter().chain(&self.deny) {
            ArgPattern::parse(p).map_err(|e| format!("{n}: {e}"))?;
        }
        if !(1..=3600).contains(&self.timeout_secs) {
            return Err(format!("{n}: timeout_secs must be 1..=3600"));
        }
        if self.test.iter().any(|a| a.contains('\0')) {
            return Err(format!("{n}: test argv contains NUL"));
        }
        for v in &self.pass_env {
            if !valid_env_name(v) {
                return Err(format!("{n}: pass_env {v:?} is not an env var name"));
            }
        }
        for e in &self.env {
            if !valid_env_name(&e.name) {
                return Err(format!("{n}: env {:?} is not an env var name", e.name));
            }
            if reserved_env(&e.name) {
                return Err(format!(
                    "{n}: env {} is reserved (login / profile isolation)",
                    e.name
                ));
            }
            let r = EnvRef::parse(&e.from).map_err(|m| format!("{n}: env {}: {m}", e.name))?;
            // The MCP server is started by the Claude session, so an `env:` value would
            // have to be in the session's (Claude process) environment — which is
            // exactly where an MCP tool's secrets must never be. Keychain only.
            if self.expose.mcp() && matches!(r, EnvRef::Env(_)) {
                return Err(format!(
                    "{n}: env {}: `env:` refs are not allowed for MCP-exposed tools (the MCP \
                     server runs inside the session); use `keychain:<entry>` \
                     (`neil secret set <entry>`) or `expose = \"bash\"`",
                    e.name
                ));
            }
        }
        if let Some(c) = &self.cwd
            && (c.trim().is_empty() || c.contains('\0'))
        {
            return Err(format!("{n}: cwd is empty"));
        }
        Ok(())
    }

    pub fn cwd_path(&self) -> Option<PathBuf> {
        self.cwd.as_deref().map(expand_home)
    }
}

pub fn expand_home(p: &str) -> PathBuf {
    match (p.strip_prefix("~/"), home()) {
        (Some(rest), Some(h)) => h.join(rest),
        _ if p == "~" => home().unwrap_or_else(|| PathBuf::from(p)),
        _ => PathBuf::from(p),
    }
}

fn home() -> Option<PathBuf> {
    std::env::var_os("HOME")
        .or_else(|| std::env::var_os("USERPROFILE"))
        .map(PathBuf::from)
}

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Registry {
    #[serde(default, rename = "tool")]
    pub tools: Vec<ToolDef>,
}

impl Registry {
    /// Default location: `$NEIL_TOOLS_FILE`, else `<config dir>/neil/tools.toml`
    /// (`$XDG_CONFIG_HOME` or `~/.config`; `%APPDATA%` on Windows).
    pub fn default_path() -> PathBuf {
        if let Some(p) = std::env::var_os("NEIL_TOOLS_FILE") {
            return PathBuf::from(p);
        }
        let base = if cfg!(windows) {
            std::env::var_os("APPDATA").map(PathBuf::from)
        } else {
            std::env::var_os("XDG_CONFIG_HOME")
                .map(PathBuf::from)
                .or_else(|| home().map(|h| h.join(".config")))
        };
        base.unwrap_or_else(|| PathBuf::from("."))
            .join("neil")
            .join("tools.toml")
    }

    pub fn parse(s: &str) -> Result<Self, RegistryError> {
        let r: Self = toml::from_str(s).map_err(|e| RegistryError::Parse(e.to_string()))?;
        r.validate()?;
        Ok(r)
    }

    /// Missing file ⇒ empty registry.
    pub fn load(path: &Path) -> Result<Self, RegistryError> {
        match std::fs::read_to_string(path) {
            Ok(s) => Self::parse(&s),
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(Self::default()),
            Err(e) => Err(RegistryError::Io(format!("{}: {e}", path.display()))),
        }
    }

    pub fn to_toml(&self) -> Result<String, RegistryError> {
        toml::to_string_pretty(self).map_err(|e| RegistryError::Parse(e.to_string()))
    }

    /// Validates, then writes atomically (temp file + rename).
    pub fn save(&self, path: &Path) -> Result<(), RegistryError> {
        self.validate()?;
        let s = self.to_toml()?;
        let io = |e: std::io::Error| RegistryError::Io(format!("{}: {e}", path.display()));
        if let Some(d) = path.parent() {
            std::fs::create_dir_all(d).map_err(io)?;
        }
        let tmp = path.with_extension("toml.tmp");
        std::fs::write(&tmp, s).map_err(io)?;
        std::fs::rename(&tmp, path).map_err(io)
    }

    pub fn validate(&self) -> Result<(), RegistryError> {
        let mut seen = std::collections::BTreeSet::new();
        for t in &self.tools {
            t.validate().map_err(RegistryError::Invalid)?;
            if !seen.insert(&t.name) {
                return Err(RegistryError::Invalid(format!(
                    "duplicate tool name {:?}",
                    t.name
                )));
            }
        }
        Ok(())
    }

    pub fn get(&self, name: &str) -> Option<&ToolDef> {
        self.tools.iter().find(|t| t.name == name)
    }

    /// Adds or replaces by name.
    pub fn upsert(&mut self, t: ToolDef) -> Result<(), RegistryError> {
        t.validate().map_err(RegistryError::Invalid)?;
        match self.tools.iter_mut().find(|x| x.name == t.name) {
            Some(x) => *x = t,
            None => self.tools.push(t),
        }
        Ok(())
    }

    pub fn remove(&mut self, name: &str) -> Result<ToolDef, RegistryError> {
        let i = self
            .tools
            .iter()
            .position(|t| t.name == name)
            .ok_or_else(|| RegistryError::NotFound(name.into()))?;
        Ok(self.tools.remove(i))
    }

    /// Tools offered in this profile.
    pub fn for_profile(&self, profile: Option<&str>) -> Vec<&ToolDef> {
        self.tools
            .iter()
            .filter(|t| t.in_profile(profile))
            .collect()
    }
}
