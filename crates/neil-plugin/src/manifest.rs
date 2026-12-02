//! `plugin.toml`: what a plugin is and which capabilities it asks for.
use crate::capability::{Capability, CapabilitySet};
use serde::{Deserialize, Serialize};

/// The WIT API version this host speaks.
pub const API_VERSION: u32 = 1;
const MAX_DECLS: usize = 64;

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct PluginManifest {
    pub name: String,
    pub version: String,
    #[serde(default)]
    pub description: String,
    /// WIT API version the plugin was built against.
    pub api: u32,
    /// Path of the component, relative to the manifest (no `..`, not absolute).
    #[serde(default = "default_component")]
    pub component: String,
    #[serde(default)]
    pub capabilities: CapabilitySet,
    /// Event kinds to receive: exact (`state_changed`), prefix (`pty.*`) or `*`.
    #[serde(default)]
    pub events: Vec<String>,
    #[serde(default, rename = "command")]
    pub commands: Vec<CommandDecl>,
    #[serde(default, rename = "step")]
    pub steps: Vec<StepDecl>,
    #[serde(default, rename = "rule")]
    pub rules: Vec<RuleDecl>,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct CommandDecl {
    pub id: String,
    pub title: String,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct StepDecl {
    pub kind: String,
    #[serde(default)]
    pub description: String,
}

/// An attention rule: when the CEL expression holds, notify locally. Rules never
/// change a guard, a gate or a write shape.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct RuleDecl {
    pub name: String,
    pub when: String,
}

fn default_component() -> String {
    "plugin.wasm".into()
}

#[derive(Debug, thiserror::Error)]
pub enum ManifestError {
    #[error("plugin.toml: {0}")]
    Parse(String),
    #[error("plugin.toml: unsupported api {0} (this neil speaks api {API_VERSION})")]
    Api(u32),
    #[error("plugin.toml: invalid {field}: {why}")]
    Invalid { field: &'static str, why: String },
    #[error("plugin.toml: {what} needs capability `{cap}`")]
    Missing { what: &'static str, cap: Capability },
}

fn invalid(field: &'static str, why: impl Into<String>) -> ManifestError {
    ManifestError::Invalid {
        field,
        why: why.into(),
    }
}

/// `[a-z0-9][a-z0-9-_.]*`, at most 64 bytes.
pub fn valid_ident(s: &str) -> bool {
    !s.is_empty()
        && s.len() <= 64
        && s.starts_with(|c: char| c.is_ascii_lowercase() || c.is_ascii_digit())
        && s.chars()
            .all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || "-_.".contains(c))
        && !s.contains("..")
}

fn secret_like(s: &str) -> bool {
    let s = s.to_ascii_lowercase();
    ["token", "secret", "password", "api_key", "apikey"]
        .iter()
        .any(|k| s.contains(k))
}

fn safe_relative(p: &str) -> bool {
    !p.is_empty()
        && p.len() <= 256
        && p.ends_with(".wasm")
        && !p.starts_with(['/', '\\'])
        && !p.contains(':')
        && !p.contains('\\')
        && p.split('/')
            .all(|seg| !seg.is_empty() && seg != ".." && seg != ".")
}

impl PluginManifest {
    pub fn from_toml(s: &str) -> Result<Self, ManifestError> {
        let m: Self = toml::from_str(s).map_err(|e| ManifestError::Parse(e.to_string()))?;
        m.validate()?;
        Ok(m)
    }

    pub fn validate(&self) -> Result<(), ManifestError> {
        if self.api != API_VERSION {
            return Err(ManifestError::Api(self.api));
        }
        if !valid_ident(&self.name) {
            return Err(invalid("name", format!("{:?}", self.name)));
        }
        if self.version.is_empty() || self.version.len() > 32 {
            return Err(invalid("version", "1..=32 bytes"));
        }
        if self.description.len() > 512 {
            return Err(invalid("description", "at most 512 bytes"));
        }
        if !safe_relative(&self.component) {
            return Err(invalid(
                "component",
                format!(
                    "{:?} must be a relative .wasm path inside the plugin",
                    self.component
                ),
            ));
        }
        let need = |what, cap: Capability, used: bool| {
            if used && !self.capabilities.contains(&cap) {
                Err(ManifestError::Missing { what, cap })
            } else {
                Ok(())
            }
        };
        need("events", Capability::Events, !self.events.is_empty())?;
        need(
            "[[command]]",
            Capability::Palette,
            !self.commands.is_empty(),
        )?;
        need(
            "[[step]]",
            Capability::WorkflowSteps,
            !self.steps.is_empty(),
        )?;
        need("[[rule]]", Capability::Rules, !self.rules.is_empty())?;
        let counts = [
            self.events.len(),
            self.commands.len(),
            self.steps.len(),
            self.rules.len(),
        ];
        if counts.iter().any(|n| *n > MAX_DECLS) {
            return Err(invalid(
                "declarations",
                format!("at most {MAX_DECLS} of each"),
            ));
        }
        for e in &self.events {
            let base = e.strip_suffix('*').unwrap_or(e);
            if e != "*" && (base.is_empty() || base.contains('*') || e.len() > 64) {
                return Err(invalid("events", format!("{e:?}")));
            }
        }
        for c in &self.commands {
            if !valid_ident(&c.id) || c.title.trim().is_empty() || c.title.len() > 80 {
                return Err(invalid("command", format!("{:?}", c.id)));
            }
        }
        for s in &self.steps {
            if !valid_ident(&s.kind) {
                return Err(invalid("step", format!("{:?}", s.kind)));
            }
        }
        for r in &self.rules {
            if !valid_ident(&r.name) || r.when.trim().is_empty() || r.when.len() > 1024 {
                return Err(invalid("rule", format!("{:?}", r.name)));
            }
        }
        let names = self
            .commands
            .iter()
            .map(|c| c.id.as_str())
            .chain(self.steps.iter().map(|s| s.kind.as_str()))
            .chain(self.rules.iter().map(|r| r.name.as_str()));
        for n in names.chain([self.name.as_str()]) {
            if secret_like(n) {
                return Err(invalid("name", format!("{n:?} looks like a secret")));
            }
        }
        Ok(())
    }

    /// Whether an event kind matches the manifest's `events` (exact, `prefix*`, `*`).
    pub fn wants_event(&self, kind: &str) -> bool {
        self.events.iter().any(|e| match e.strip_suffix('*') {
            Some(prefix) => kind.starts_with(prefix),
            None => e == kind,
        })
    }
}
