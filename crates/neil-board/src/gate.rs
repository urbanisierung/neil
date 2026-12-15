use crate::board::{Board, TreeNode};
use neil_core::{
    ConfigError,
    config::{Config, GuardCeiling},
};
use serde_json::{Map, Value, json};
use std::collections::BTreeSet;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Surface {
    Local,
    Web,
    Remote,
}
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum Verb {
    View,
    Answer,
    SendLine,
    Compact,
    Archive,
    Spawn,
    Terminate,
    /// Return a captured local result to a cloud session (roadmap-next 4.2 step 6, route R2).
    /// Local surface only: no config can open it on Web or Remote.
    SendCloud,
    /// Create a session grant (TUI round 3, E9; `docs/GRANTS.md`). Local surface only: no
    /// config can open it on Web or Remote.
    Grant,
}

impl Verb {
    pub fn parse(s: &str) -> Option<Verb> {
        Some(match s {
            "view" => Verb::View,
            "answer" => Verb::Answer,
            "send_line" => Verb::SendLine,
            "compact" => Verb::Compact,
            "archive" => Verb::Archive,
            "spawn" => Verb::Spawn,
            "terminate" => Verb::Terminate,
            "send_cloud" => Verb::SendCloud,
            "grant" => Verb::Grant,
            _ => return None,
        })
    }

    /// Verbs no remote surface may ever use, whatever the config says.
    pub fn local_only(self) -> bool {
        matches!(self, Verb::SendCloud | Verb::Grant)
    }
}

#[derive(Clone, Debug, Default)]
struct Policy {
    enabled: bool,
    fields: BTreeSet<String>,
    verbs: BTreeSet<Verb>,
}

/// Default denies everything on Web/Remote (fail closed).
#[derive(Clone, Debug, Default)]
pub struct Gate {
    web: Policy,
    remote: Policy,
}

fn policy(
    path: &str,
    s: &neil_core::config::Surface,
    c: &GuardCeiling,
) -> Result<Policy, ConfigError> {
    let mut verbs = BTreeSet::new();
    for v in &s.verbs {
        let verb = Verb::parse(v).ok_or_else(|| {
            ConfigError::invalid(format!("{path}.verbs"), format!("unknown verb {v:?}"))
        })?;
        if verb.local_only() {
            return Err(ConfigError::WidensGuard {
                path: format!("{path}.verbs"),
                msg: format!("{v:?} is local only"),
            });
        }
        if !c.verbs.contains(&v.as_str()) {
            return Err(ConfigError::WidensGuard {
                path: format!("{path}.verbs"),
                msg: format!("{v:?} not allowed by ceiling"),
            });
        }
        verbs.insert(verb);
    }
    for f in &s.fields {
        if !c.fields.contains(&f.as_str()) {
            return Err(ConfigError::WidensGuard {
                path: format!("{path}.fields"),
                msg: format!("{f:?} not allowed by ceiling"),
            });
        }
    }
    Ok(Policy {
        enabled: s.enabled,
        fields: s.fields.iter().cloned().collect(),
        verbs,
    })
}

impl Gate {
    pub fn from_config(cfg: &Config, ceiling: &GuardCeiling) -> Result<Self, ConfigError> {
        Ok(Self {
            web: policy("surface.web", &cfg.surface.web, ceiling)?,
            remote: policy("surface.remote", &cfg.surface.remote, ceiling)?,
        })
    }

    fn pol(&self, s: Surface) -> Option<&Policy> {
        match s {
            Surface::Local => None,
            Surface::Web => Some(&self.web),
            Surface::Remote => Some(&self.remote),
        }
    }

    pub fn allow(&self, s: Surface, v: Verb) -> bool {
        if v.local_only() && s != Surface::Local {
            return false;
        }
        self.pol(s)
            .is_none_or(|p| p.enabled && p.verbs.contains(&v))
    }

    /// Only allowlisted fields are emitted; others are absent (not null). Disabled → `null`.
    pub fn redact(&self, s: Surface, board: &Board) -> Value {
        let allow = |f: &str| self.pol(s).is_none_or(|p| p.fields.contains(f));
        if self.pol(s).is_some_and(|p| !p.enabled) {
            return Value::Null;
        }
        let groups: Vec<Value> = board
            .groups
            .iter()
            .map(|g| {
                let mut m = Map::new();
                // key/title derive from the grouping dimension: gate on it too.
                let by_ok = allow(&g.by);
                if by_ok {
                    m.insert("key".into(), json!(g.key));
                }
                if by_ok && allow("title") {
                    m.insert("title".into(), json!(g.title));
                }
                if allow("light") {
                    m.insert("light".into(), json!(g.light));
                }
                m.insert(
                    "roots".into(),
                    Value::Array(g.roots.iter().map(|n| node(n, &allow)).collect()),
                );
                Value::Object(m)
            })
            .collect();
        let mut out = Map::new();
        out.insert("groups".into(), Value::Array(groups));
        if allow("id") {
            out.insert("needs_me".into(), json!(board.needs_me));
        }
        Value::Object(out)
    }
}

fn node(n: &TreeNode, allow: &dyn Fn(&str) -> bool) -> Value {
    let mut m = Map::new();
    if allow("id") {
        m.insert("id".into(), json!(n.id));
    }
    if allow("title") {
        m.insert("title".into(), json!(n.title));
    }
    if allow("light") {
        m.insert("light".into(), json!(n.light));
        m.insert("own_light".into(), json!(n.own_light));
    }
    if allow("state") {
        m.insert("state".into(), json!(n.state));
    }
    if allow("repo") {
        m.insert("repo".into(), json!(n.repo));
    }
    if allow("unread") {
        m.insert("unread".into(), json!(n.unread));
    }
    if allow("pinned") {
        m.insert("pinned".into(), json!(n.pinned));
    }
    if allow("location") {
        m.insert("location".into(), json!(n.location));
    }
    m.insert(
        "children".into(),
        Value::Array(n.children.iter().map(|c| node(c, allow)).collect()),
    );
    Value::Object(m)
}
