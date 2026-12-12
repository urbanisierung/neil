//! `plugin.toml`: what a plugin is and which capabilities it asks for.
use crate::capability::{Capability, CapabilitySet};
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};

/// The newest WIT API version this host speaks (`wit-v2/`). Version 1 plugins
/// (`wit/`) keep loading unchanged.
pub const API_VERSION: u32 = 2;
/// Host minimum for `[poll] every_secs`.
pub const MIN_POLL_SECS: u64 = 60;
const MAX_DECLS: usize = 64;
const MAX_HOSTS: usize = 16;
const MAX_SECRETS: usize = 8;
/// Largest `plugin.toml` / `state.toml` read or parsed.
pub const MAX_TOML_BYTES: usize = 64 << 10;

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
    /// API v2: the hosts `http-request` may reach (needs capability `http`).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub http: Option<HttpDecl>,
    /// API v2: secrets the host adds to requests (the plugin only names them).
    #[serde(default, rename = "secret", skip_serializing_if = "Vec::is_empty")]
    pub secrets: Vec<SecretDecl>,
    /// API v2: poll schedule (needs capability `poll`).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub poll: Option<PollDecl>,
    /// API v2: event kinds the plugin may emit (needs capability `emit-events`).
    #[serde(default, rename = "emits", skip_serializing_if = "Vec::is_empty")]
    pub emits: Vec<EmitDecl>,
    /// API v2: actions the user can run (`on-action`; they appear in the palette).
    #[serde(default, rename = "action", skip_serializing_if = "Vec::is_empty")]
    pub actions: Vec<ActionDecl>,
    /// API v2: item kinds shown as activity rows (needs capability `activities`).
    #[serde(default, rename = "activity", skip_serializing_if = "Vec::is_empty")]
    pub activities: Vec<ActivityDecl>,
}

/// `[http]`: exact host names (no wildcard, no IP literal, https on port 443).
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct HttpDecl {
    pub hosts: Vec<String>,
    /// Allow `POST` (for example GraphQL queries). Part of the grant the user sees.
    #[serde(default)]
    pub post: bool,
}

/// `[[secret]]`: the value lives in the OS keychain under `keychain`; neil adds
/// `header: <prefix><value>` to a request that names the secret. The plugin never
/// sees the value.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct SecretDecl {
    pub name: String,
    pub header: String,
    pub keychain: String,
    /// Text before the value, e.g. `"Bearer "`.
    #[serde(default)]
    pub prefix: String,
    /// Hosts the secret may be sent to (default: all of `[http].hosts`).
    #[serde(default)]
    pub hosts: Vec<String>,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct PollDecl {
    pub every_secs: u64,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct EmitDecl {
    /// Must start with `<plugin name>.`.
    pub kind: String,
    pub label: String,
    /// JSON field of the event data that holds a URL to open.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub url_field: Option<String>,
}

/// `[[activity]]`: an item kind whose items become activity rows (`a e`). The plugin lists
/// them (`list-items`) and reports their state as events of this kind in `poll`.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ActivityDecl {
    /// Must start with `<plugin name>.`.
    pub kind: String,
    pub label: String,
    /// Hosts an item's URL may point to, besides `[http].hosts` (exact DNS names).
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub hosts: Vec<String>,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ActionDecl {
    pub id: String,
    /// What the palette or the `.` menu shows (`label` is accepted too).
    #[serde(alias = "label")]
    pub title: String,
    /// An item action: the `[[activity]]` kind whose rows list it under `.` (needs
    /// capability `activities`, not `palette`). The host calls `on-action` with
    /// `{"kind": .., "id": ..}`; Neil never runs a shell or a command line for it.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub kind: Option<String>,
    /// The key that runs it in the `.` menu: one ASCII capital letter or digit.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub key: Option<char>,
    /// It changes something outside Neil (closes a ticket). Needs capability
    /// `request-write`, and the grant: without it the host refuses the run.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub write: bool,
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
    #[error("plugin.toml: unsupported api {0} (this neil speaks api 1 and {API_VERSION})")]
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
        if s.len() > MAX_TOML_BYTES {
            return Err(ManifestError::Parse(format!(
                "larger than {MAX_TOML_BYTES} bytes"
            )));
        }
        let m: Self = toml::from_str(s).map_err(|e| ManifestError::Parse(e.to_string()))?;
        m.validate()?;
        Ok(m)
    }

    pub fn validate(&self) -> Result<(), ManifestError> {
        if !(1..=API_VERSION).contains(&self.api) {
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
            self.emits.len(),
            self.actions.len(),
            self.activities.len(),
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
        self.validate_v2()?;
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

    /// An `[[action]]` with `kind`, `key` or `write`: an item action on a declared
    /// `[[activity]]` kind, with a unique key, and `request-write` asked for a write.
    fn validate_item_action(&self, a: &ActionDecl, i: usize) -> Result<(), ManifestError> {
        let bad = |why: &str| invalid("action", format!("{:?}: {why}", a.id));
        let Some(kind) = &a.kind else {
            return match (a.key, a.write) {
                (None, false) => Ok(()),
                _ => Err(bad("`key` and `write` need `kind` (an item action)")),
            };
        };
        if !self.activities.iter().any(|d| &d.kind == kind) {
            return Err(bad("`kind` must name an [[activity]] kind"));
        }
        if let Some(k) = a.key {
            let clash = self.actions[..i]
                .iter()
                .any(|o| o.kind.as_ref() == Some(kind) && o.key == Some(k));
            if !(k.is_ascii_uppercase() || k.is_ascii_digit()) || clash {
                return Err(bad("`key` is one capital letter or digit, unique per kind"));
            }
        }
        if a.write && !self.capabilities.contains(&Capability::RequestWrite) {
            return Err(ManifestError::Missing {
                what: "[[action]] write = true",
                cap: Capability::RequestWrite,
            });
        }
        Ok(())
    }

    /// API v2 sections: shape, limits and which capability each needs.
    fn validate_v2(&self) -> Result<(), ManifestError> {
        let uses_v2 = self.http.is_some()
            || !self.secrets.is_empty()
            || self.poll.is_some()
            || !self.emits.is_empty()
            || !self.actions.is_empty()
            || !self.activities.is_empty();
        if self.api < 2 {
            if uses_v2 || self.capabilities.iter().any(|c| c.needs_v2()) {
                return Err(invalid(
                    "api",
                    "http, poll, emit-events, kv and their sections need api = 2",
                ));
            }
            return Ok(());
        }
        let has = |c| self.capabilities.contains(&c);
        let hosts = self
            .http
            .as_ref()
            .map(|h| h.hosts.as_slice())
            .unwrap_or(&[]);
        if has(Capability::Http) || self.http.is_some() || !self.secrets.is_empty() {
            if !has(Capability::Http) {
                return Err(ManifestError::Missing {
                    what: "[http] / [[secret]]",
                    cap: Capability::Http,
                });
            }
            if hosts.is_empty() || hosts.len() > MAX_HOSTS {
                return Err(invalid("http.hosts", format!("1..={MAX_HOSTS} hosts")));
            }
            for h in hosts {
                if !valid_host(h) {
                    return Err(invalid(
                        "http.hosts",
                        format!("{h:?} (exact DNS name, no IP, no wildcard)"),
                    ));
                }
            }
        }
        if self.secrets.len() > MAX_SECRETS {
            return Err(invalid("secret", format!("at most {MAX_SECRETS}")));
        }
        for (i, sc) in self.secrets.iter().enumerate() {
            if !valid_ident(&sc.name)
                || !valid_header_name(&sc.header)
                || !valid_ident(&sc.keychain)
                || sc.prefix.len() > 32
                || !sc.prefix.chars().all(|c| c.is_ascii_graphic() || c == ' ')
                || sc.hosts.iter().any(|h| !hosts.contains(h))
                || self.secrets[..i].iter().any(|o| o.name == sc.name)
            {
                return Err(invalid("secret", format!("{:?}", sc.name)));
            }
        }
        if has(Capability::Poll) != self.poll.is_some() {
            return Err(if self.poll.is_some() {
                ManifestError::Missing {
                    what: "[poll]",
                    cap: Capability::Poll,
                }
            } else {
                invalid("poll", "capability `poll` needs a [poll] section")
            });
        }
        if let Some(p) = &self.poll
            && !(MIN_POLL_SECS..=86_400).contains(&p.every_secs)
        {
            return Err(invalid(
                "poll.every_secs",
                format!("{MIN_POLL_SECS}..=86400"),
            ));
        }
        if !self.emits.is_empty() && !has(Capability::EmitEvents) {
            return Err(ManifestError::Missing {
                what: "[[emits]]",
                cap: Capability::EmitEvents,
            });
        }
        if self.actions.iter().any(|a| a.kind.is_none()) && !has(Capability::Palette) {
            return Err(ManifestError::Missing {
                what: "[[action]]",
                cap: Capability::Palette,
            });
        }
        let prefix = format!("{}.", self.name);
        for (i, e) in self.emits.iter().enumerate() {
            let rest = e.kind.strip_prefix(&prefix).unwrap_or("");
            if rest.is_empty()
                || e.kind.len() > 64
                || !e
                    .kind
                    .chars()
                    .all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || "-_.".contains(c))
                || e.label.trim().is_empty()
                || e.label.len() > 80
                || e.url_field.as_ref().is_some_and(|f| {
                    f.is_empty()
                        || f.len() > 64
                        || !f
                            .chars()
                            .all(|c| c.is_ascii_alphanumeric() || c == '_' || c == '.')
                })
                || self.emits[..i].iter().any(|o| o.kind == e.kind)
            {
                return Err(invalid(
                    "emits",
                    format!("{:?} (must be `{prefix}<name>`)", e.kind),
                ));
            }
        }
        for (i, a) in self.actions.iter().enumerate() {
            if !valid_ident(&a.id)
                || a.title.trim().is_empty()
                || a.title.len() > 80
                || self.actions[..i].iter().any(|o| o.id == a.id)
            {
                return Err(invalid("action", format!("{:?}", a.id)));
            }
            self.validate_item_action(a, i)?;
        }
        if has(Capability::Activities) != !self.activities.is_empty() {
            return Err(if self.activities.is_empty() {
                invalid("activity", "capability `activities` needs an [[activity]]")
            } else {
                ManifestError::Missing {
                    what: "[[activity]]",
                    cap: Capability::Activities,
                }
            });
        }
        for (i, a) in self.activities.iter().enumerate() {
            let rest = a.kind.strip_prefix(&prefix).unwrap_or("");
            if rest.is_empty()
                || a.kind.len() > 64
                || !a
                    .kind
                    .chars()
                    .all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || "-_.".contains(c))
                || a.label.trim().is_empty()
                || a.label.len() > 40
                || a.hosts.len() > MAX_HOSTS
                || a.hosts.iter().any(|h| !valid_host(h))
                || self.activities[..i].iter().any(|o| o.kind == a.kind)
                || self.emits.iter().any(|e| e.kind == a.kind)
            {
                return Err(invalid(
                    "activity",
                    format!("{:?} (must be `{prefix}<name>`, label 1..=40)", a.kind),
                ));
            }
        }
        Ok(())
    }

    /// The hosts an item URL of this plugin may point to: `[http].hosts` and the
    /// `[[activity]]` hosts.
    pub fn item_hosts(&self) -> Vec<String> {
        let mut v: Vec<String> = (self.http.iter().flat_map(|h| h.hosts.iter()))
            .chain(self.activities.iter().flat_map(|a| a.hosts.iter()))
            .cloned()
            .collect();
        v.sort();
        v.dedup();
        v
    }

    /// The hosts a secret may be sent to.
    pub fn secret_hosts<'a>(&'a self, s: &'a SecretDecl) -> &'a [String] {
        if s.hosts.is_empty() {
            self.http
                .as_ref()
                .map(|h| h.hosts.as_slice())
                .unwrap_or(&[])
        } else {
            &s.hosts
        }
    }

    /// Lines for `neil plugin enable`: what network access and secrets the user is
    /// approving. Empty when the plugin has none.
    pub fn network_summary(&self) -> Vec<String> {
        let mut out = vec![];
        if let Some(h) = &self.http {
            out.push(format!(
                "https to: {}{}",
                h.hosts.join(", "),
                if h.post {
                    " (GET, HEAD, POST)"
                } else {
                    " (GET, HEAD)"
                }
            ));
        }
        for s in &self.secrets {
            out.push(format!(
                "secret `{}`: keychain item `{}` sent as `{}` to {}",
                s.name,
                s.keychain,
                s.header,
                self.secret_hosts(s).join(", ")
            ));
        }
        out
    }

    /// Digest of the network surface (hosts, POST, secrets). A grant is bound to it, so
    /// a new host or secret resets the grant. Empty when there is none (so every v1
    /// plugin keeps an empty digest).
    pub fn surface_digest(&self) -> String {
        if self.http.is_none() && self.secrets.is_empty() {
            return String::new();
        }
        let mut hosts: Vec<_> = self.http.iter().flat_map(|h| h.hosts.clone()).collect();
        hosts.sort();
        let mut c = format!(
            "post={};hosts={}",
            self.http.as_ref().is_some_and(|h| h.post),
            hosts.join(",")
        );
        let mut secrets: Vec<_> = self
            .secrets
            .iter()
            .map(|s| {
                let mut sh = self.secret_hosts(s).to_vec();
                sh.sort();
                format!(
                    "{}|{}|{}|{}|{}",
                    s.name,
                    s.header,
                    s.keychain,
                    s.prefix,
                    sh.join(",")
                )
            })
            .collect();
        secrets.sort();
        for s in secrets {
            c.push_str(";secret=");
            c.push_str(&s);
        }
        hex::encode(Sha256::digest(c.as_bytes()))
    }

    /// Digest of what the plugin declares besides its network surface: `events`,
    /// `[[step]]` kinds and `[[rule]]`s (order-insensitive). A grant is bound to it, so a
    /// reinstall that changes them resets the grant.
    pub fn decls_digest(&self) -> String {
        let mut events: Vec<_> = self.events.iter().map(String::as_str).collect();
        let mut steps: Vec<_> = self.steps.iter().map(|s| s.kind.as_str()).collect();
        let mut rules: Vec<_> = self
            .rules
            .iter()
            .map(|r| (r.name.as_str(), r.when.as_str()))
            .collect();
        events.sort_unstable();
        steps.sort_unstable();
        rules.sort_unstable();
        // JSON keeps the encoding unambiguous whatever the strings contain.
        let c = serde_json::json!([events, steps, rules]).to_string();
        hex::encode(Sha256::digest(c.as_bytes()))
    }
}

/// An exact DNS name: lowercase labels, at least one dot, not an IP literal, not a
/// local-only name.
pub fn valid_host(h: &str) -> bool {
    let labels: Vec<&str> = h.split('.').collect();
    h.len() <= 253
        && labels.len() >= 2
        && labels.iter().all(|l| {
            !l.is_empty()
                && l.len() <= 63
                && !l.starts_with('-')
                && !l.ends_with('-')
                && l.chars()
                    .all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || c == '-')
        })
        && labels
            .last()
            .is_some_and(|t| t.chars().any(|c| c.is_ascii_lowercase()))
        && !matches!(
            labels.last().copied(),
            Some("local" | "localhost" | "internal" | "lan")
        )
}

/// An HTTP header name a secret may use (token characters; no hop-by-hop headers).
pub fn valid_header_name(n: &str) -> bool {
    !n.is_empty()
        && n.len() <= 64
        && n.chars().all(|c| c.is_ascii_alphanumeric() || c == '-')
        && !matches!(
            n.to_ascii_lowercase().as_str(),
            "host"
                | "content-length"
                | "transfer-encoding"
                | "connection"
                | "te"
                | "upgrade"
                | "proxy-authorization"
                | "content-type"
        )
}
