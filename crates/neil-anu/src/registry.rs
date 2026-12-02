//! `anu.toml`: anu identities per profile and per-profile settings. Holds **no** key:
//! an identity's API key lives in the OS keychain (service `neil`, account
//! `<profile>/anu-<name>`), never in this file, sqlite or a backup.
use neil_core::config::profile::valid_profile_name;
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
}

/// One anu identity (a GitHub account or a domain on anu.network) owned by a profile.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Identity {
    /// `[a-z0-9]` then `[a-z0-9-]`, at most 24, no `--`, no trailing `-`.
    pub name: String,
    pub profile: String,
    /// What the identity is on anu (`example.com`, `github:octocat`); display only.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub handle: Option<String>,
}

/// Per-profile settings. Everything defaults to off / empty.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ProfileSettings {
    /// Identity new posts and sessions use.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub active: Option<String>,
    /// Offer the anu MCP server to this profile's sessions (opt-in).
    #[serde(default)]
    pub mcp: bool,
    /// Also expose anu's write tools (publish, annotate, handshake, retract, mute) over
    /// MCP. Risky: a session could post as you. Each call still needs Claude's own
    /// permission prompt (never pre-allowed).
    #[serde(default)]
    pub mcp_write: bool,
    /// Workflows allowed to post without the confirm step (`neil anu post --auto
    /// --workflow <name>`). Risky; see docs/ANU.md.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub auto_post_workflows: Vec<String>,
    /// Topics used when a post names none.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub default_topics: Vec<String>,
}

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct AnuFile {
    #[serde(default, rename = "identity", skip_serializing_if = "Vec::is_empty")]
    pub identities: Vec<Identity>,
    #[serde(default, skip_serializing_if = "std::collections::BTreeMap::is_empty")]
    pub profiles: std::collections::BTreeMap<String, ProfileSettings>,
}

pub fn valid_identity_name(n: &str) -> bool {
    let b = n.as_bytes();
    !b.is_empty()
        && b.len() <= 24
        && (b[0].is_ascii_lowercase() || b[0].is_ascii_digit())
        && b.iter()
            .all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || *c == b'-')
        && !n.contains("--")
        && !n.ends_with('-')
}

fn valid_handle(h: &str) -> bool {
    !h.is_empty()
        && h.len() <= 128
        && h.chars()
            .all(|c| c.is_ascii_alphanumeric() || "-_.:/@".contains(c))
}

/// A workflow name as Neil writes them (`[a-z0-9][a-z0-9_-]*`, ≤ 64).
fn valid_workflow_name(n: &str) -> bool {
    neil_core::config::profile::valid_secret_name(n)
}

fn home() -> Option<PathBuf> {
    std::env::var_os("HOME")
        .or_else(|| std::env::var_os("USERPROFILE"))
        .map(PathBuf::from)
}

impl AnuFile {
    /// `$NEIL_ANU_FILE`, else `<config dir>/neil/anu.toml` (next to `tools.toml`).
    pub fn default_path() -> PathBuf {
        if let Some(p) = std::env::var_os("NEIL_ANU_FILE") {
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
            .join("anu.toml")
    }

    pub fn parse(s: &str) -> Result<Self, RegistryError> {
        let f: Self = toml::from_str(s).map_err(|e| RegistryError::Parse(e.to_string()))?;
        f.validate()?;
        Ok(f)
    }

    /// A missing file is an empty registry.
    pub fn load(path: &Path) -> Result<Self, RegistryError> {
        match std::fs::read_to_string(path) {
            Ok(s) => Self::parse(&s),
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(Self::default()),
            Err(e) => Err(RegistryError::Io(format!("{}: {e}", path.display()))),
        }
    }

    /// Validates, then writes atomically (temp file + rename).
    pub fn save(&self, path: &Path) -> Result<(), RegistryError> {
        self.validate()?;
        let s = toml::to_string_pretty(self).map_err(|e| RegistryError::Parse(e.to_string()))?;
        let io = |e: std::io::Error| RegistryError::Io(format!("{}: {e}", path.display()));
        if let Some(d) = path.parent() {
            std::fs::create_dir_all(d).map_err(io)?;
        }
        let tmp = path.with_extension("toml.tmp");
        std::fs::write(&tmp, s).map_err(io)?;
        std::fs::rename(&tmp, path).map_err(io)
    }

    pub fn validate(&self) -> Result<(), RegistryError> {
        let bad = |s: String| Err(RegistryError::Invalid(s));
        let mut seen = std::collections::BTreeSet::new();
        for i in &self.identities {
            if !valid_identity_name(&i.name) {
                return bad(format!("invalid identity name {:?}", i.name));
            }
            if !valid_profile_name(&i.profile) {
                return bad(format!(
                    "identity {}: invalid profile {:?}",
                    i.name, i.profile
                ));
            }
            if let Some(h) = &i.handle
                && !valid_handle(h)
            {
                return bad(format!("identity {}: invalid handle {h:?}", i.name));
            }
            if !seen.insert((&i.profile, &i.name)) {
                return bad(format!("duplicate identity {}/{}", i.profile, i.name));
            }
        }
        for (p, s) in &self.profiles {
            if !valid_profile_name(p) {
                return bad(format!("invalid profile {p:?}"));
            }
            if let Some(a) = &s.active
                && self.get(p, a).is_none()
            {
                return bad(format!("profile {p}: active identity {a:?} does not exist"));
            }
            if let Some(w) = s
                .auto_post_workflows
                .iter()
                .find(|w| !valid_workflow_name(w))
            {
                return bad(format!("profile {p}: invalid workflow name {w:?}"));
            }
            if let Some(t) = s
                .default_topics
                .iter()
                .find(|t| !crate::draft::valid_topic(t))
            {
                return bad(format!("profile {p}: invalid topic {t:?}"));
            }
        }
        Ok(())
    }

    pub fn get(&self, profile: &str, name: &str) -> Option<&Identity> {
        self.identities
            .iter()
            .find(|i| i.profile == profile && i.name == name)
    }

    pub fn for_profile(&self, profile: &str) -> Vec<&Identity> {
        self.identities
            .iter()
            .filter(|i| i.profile == profile)
            .collect()
    }

    pub fn settings(&self, profile: &str) -> ProfileSettings {
        self.profiles.get(profile).cloned().unwrap_or_default()
    }

    pub fn settings_mut(&mut self, profile: &str) -> &mut ProfileSettings {
        self.profiles.entry(profile.to_string()).or_default()
    }

    /// The identity posts of `profile` use: `explicit`, else the active one, else the
    /// only one. `Err` explains what to do.
    pub fn pick(&self, profile: &str, explicit: Option<&str>) -> Result<&Identity, String> {
        if let Some(n) = explicit {
            return self
                .get(profile, n)
                .ok_or_else(|| format!("no anu identity {n:?} in profile {profile}"));
        }
        if let Some(a) = self.settings(profile).active {
            return self
                .get(profile, &a)
                .ok_or_else(|| format!("active identity {a:?} is missing"));
        }
        match self.for_profile(profile).as_slice() {
            [one] => Ok(one),
            [] => Err(format!(
                "no anu identity in profile {profile}; add one with `neil anu id add <name>`"
            )),
            _ => Err("several anu identities: pick one with `neil anu id use <name>`".into()),
        }
    }

    /// Adds an identity (the key is stored separately). The first one becomes active.
    pub fn add(&mut self, id: Identity) -> Result<(), RegistryError> {
        if self.get(&id.profile, &id.name).is_some() {
            return Err(RegistryError::Invalid(format!(
                "identity {:?} already exists in profile {}",
                id.name, id.profile
            )));
        }
        let (p, n) = (id.profile.clone(), id.name.clone());
        self.identities.push(id);
        let s = self.settings_mut(&p);
        if s.active.is_none() {
            s.active = Some(n);
        }
        self.validate()
    }

    /// Removes an identity; clears `active` when it pointed there.
    pub fn remove(&mut self, profile: &str, name: &str) -> Result<(), RegistryError> {
        let before = self.identities.len();
        self.identities
            .retain(|i| !(i.profile == profile && i.name == name));
        if self.identities.len() == before {
            return Err(RegistryError::Invalid(format!(
                "no anu identity {name:?} in profile {profile}"
            )));
        }
        let s = self.settings_mut(profile);
        if s.active.as_deref() == Some(name) {
            s.active = None;
        }
        Ok(())
    }

    pub fn set_active(&mut self, profile: &str, name: &str) -> Result<(), RegistryError> {
        if self.get(profile, name).is_none() {
            return Err(RegistryError::Invalid(format!(
                "no anu identity {name:?} in profile {profile}"
            )));
        }
        self.settings_mut(profile).active = Some(name.into());
        Ok(())
    }
}

/// Keychain account of an identity's key (same scheme as `neil secret set`).
pub fn key_account(profile: &str, identity: &str) -> String {
    neil_core::config::profile::secret_account(profile, &crate::secret_name(identity))
}

/// `NEIL_SECRET_ANU_<NAME>[__<PROFILE>]`: the env override the CLI (not the MCP proxy)
/// accepts, like workflow secrets. `None` for invalid names.
pub fn key_env_var(profile: &str, identity: &str) -> Option<String> {
    neil_core::config::profile::secret_env_var(profile, &crate::secret_name(identity))
}
