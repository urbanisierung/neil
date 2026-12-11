//! Compose → preview → confirm. A [`Draft`] is what the user typed; [`Draft::prepare`]
//! redacts it (neil's redactor), checks anu's limits and builds the exact request body;
//! the [`Preview`] shows that body and a confirm code (a hash of it). Only
//! [`Preview::confirm`] (the user repeats the code) or [`Preview::confirm_auto`] (an
//! explicit per-workflow opt-in) yields a [`Confirmed`], and a [`Confirmed`] is the only
//! thing [`crate::AnuApi::publish`] accepts. Nothing posts by accident.
use neil_core::sort::Gather;
use neil_runner::Redactor;
use serde::{Deserialize, Serialize};
use serde_json::{Map, Value, json};
use sha2::{Digest, Sha256};
use std::collections::BTreeMap;

/// anu's published limits (`GET /.well-known/anu.json`); `topics`, `products` and
/// `field` are Neil's own caps (anu's exact maxima are not published).
#[derive(Clone, Copy, Debug)]
pub struct Limits {
    pub headline: usize,
    pub summary: usize,
    pub field: usize,
    pub topics: usize,
    pub products: usize,
    pub url: usize,
}

pub const LIMITS: Limits = Limits {
    headline: 120,
    summary: 500,
    field: 200,
    topics: 5,
    products: 5,
    url: 2048,
};

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Kind {
    Release,
    Incident,
    Postmortem,
    Benchmark,
    Tutorial,
    Rfc,
    Other,
    Hiring,
    SeekingRole,
    Beta,
}

#[derive(Clone, Copy)]
enum F {
    Str,
    List,
    Bool,
    Enum(&'static [&'static str]),
}

const WORK_MODE: F = F::Enum(&["remote", "hybrid", "onsite"]);

impl Kind {
    pub const ALL: [Kind; 10] = [
        Kind::Release,
        Kind::Incident,
        Kind::Postmortem,
        Kind::Benchmark,
        Kind::Tutorial,
        Kind::Rfc,
        Kind::Other,
        Kind::Hiring,
        Kind::SeekingRole,
        Kind::Beta,
    ];

    pub fn as_str(self) -> &'static str {
        match self {
            Kind::Release => "release",
            Kind::Incident => "incident",
            Kind::Postmortem => "postmortem",
            Kind::Benchmark => "benchmark",
            Kind::Tutorial => "tutorial",
            Kind::Rfc => "rfc",
            Kind::Other => "other",
            Kind::Hiring => "hiring",
            Kind::SeekingRole => "seeking_role",
            Kind::Beta => "beta",
        }
    }

    pub fn parse(s: &str) -> Option<Self> {
        let s = s.replace('-', "_");
        Self::ALL.into_iter().find(|k| k.as_str() == s)
    }

    pub fn is_signal(self) -> bool {
        !matches!(self, Kind::Hiring | Kind::SeekingRole | Kind::Beta)
    }

    /// Payload fields besides `summary`: (name, required, shape).
    fn fields(self) -> &'static [(&'static str, bool, F)] {
        match self {
            Kind::Release => &[("version", true, F::Str), ("breaking", false, F::Bool)],
            Kind::Incident => &[
                (
                    "severity",
                    true,
                    F::Enum(&["low", "medium", "high", "critical"]),
                ),
                ("cve", false, F::Str),
            ],
            Kind::Postmortem => &[("root_cause", true, F::Str)],
            Kind::Benchmark => &[("subject", true, F::Str)],
            Kind::Tutorial => &[("stack", true, F::List)],
            Kind::Rfc => &[(
                "status",
                true,
                F::Enum(&["draft", "proposed", "accepted", "final"]),
            )],
            Kind::Other => &[("kind", false, F::Str)],
            Kind::Hiring => &[
                ("role", true, F::Str),
                ("stack", true, F::List),
                ("work_mode", true, WORK_MODE),
                ("timezone", true, F::Str),
                ("comp_band", true, F::Str),
            ],
            Kind::SeekingRole => &[
                ("roles", true, F::List),
                ("stack", true, F::List),
                ("work_mode", true, WORK_MODE),
                ("timezone", true, F::Str),
                ("comp_band", true, F::Str),
                ("availability", true, F::Str),
            ],
            Kind::Beta => &[
                ("target_persona", true, F::Str),
                ("requirements", true, F::Str),
                ("incentive", false, F::Str),
            ],
        }
    }

    /// Field names for help texts: `version*, breaking` (`*` = required).
    pub fn field_help(self) -> String {
        self.fields()
            .iter()
            .map(|(n, r, _)| format!("{n}{}", if *r { "*" } else { "" }))
            .collect::<Vec<_>>()
            .join(", ")
    }
}

/// Custom kind for `other` when none is given (not a built-in record type name).
pub const DEFAULT_OTHER_KIND: &str = "update";

#[derive(Debug, PartialEq, Eq, thiserror::Error)]
pub enum DraftError {
    #[error("{0}")]
    Invalid(String),
    #[error("confirm code does not match this preview (the draft changed or the code is wrong)")]
    CodeMismatch,
    #[error(
        "workflow {0:?} may not post without confirmation (add it to auto_post_workflows of the profile in anu.toml)"
    )]
    NotOptedIn(String),
}

fn inv<T>(s: impl Into<String>) -> Result<T, DraftError> {
    Err(DraftError::Invalid(s.into()))
}

/// What the user composed. Text is free; everything is checked in [`Draft::prepare`].
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Draft {
    pub profile: String,
    pub identity: String,
    pub kind: Option<Kind>,
    pub headline: String,
    #[serde(default)]
    pub summary: String,
    #[serde(default)]
    pub url: Option<String>,
    #[serde(default)]
    pub topics: Vec<String>,
    #[serde(default)]
    pub products: Vec<String>,
    #[serde(default)]
    pub fields: BTreeMap<String, String>,
}

pub fn valid_topic(t: &str) -> bool {
    let b = t.as_bytes();
    !b.is_empty()
        && b.len() <= 32
        && (b[0].is_ascii_lowercase() || b[0].is_ascii_digit())
        && b.iter()
            .all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || *c == b'-')
}

/// `github:o/r`, `crate:n`, `npm:[@s/]n`, `pypi:n`, `domain:h` (lowercase), as anu's schema.
pub fn valid_product(p: &str) -> bool {
    let set = |s: &str, extra: &str| {
        !s.is_empty()
            && s.chars()
                .all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || extra.contains(c))
    };
    match p.split_once(':') {
        Some(("github", r)) => r
            .split_once('/')
            .is_some_and(|(o, n)| set(o, "_.-") && set(n, "_.-")),
        Some(("crate", n)) => set(n, "_-"),
        Some(("npm", n)) => match n.strip_prefix('@') {
            Some(sc) => sc
                .split_once('/')
                .is_some_and(|(s, n)| set(s, "_.-") && set(n, "_.-")),
            None => set(n, "_.-"),
        },
        Some(("pypi", n)) => set(n, "_.-"),
        Some(("domain", h)) => set(h, ".-"),
        _ => false,
    }
}

/// `https://` only, no whitespace or control characters.
pub fn valid_url(u: &str) -> bool {
    u.len() <= LIMITS.url
        && u.strip_prefix("https://").is_some_and(|r| {
            !r.is_empty()
                && !r.starts_with('/')
                && !r.chars().any(|c| c.is_whitespace() || c.is_control())
        })
}

/// One line, control characters (terminal escapes) removed, whitespace collapsed.
fn one_line(s: &str) -> String {
    s.split_whitespace()
        .map(|w| w.chars().filter(|c| !c.is_control()).collect::<String>())
        .filter(|w| !w.is_empty())
        .collect::<Vec<_>>()
        .join(" ")
}

impl Draft {
    /// The compose box of the window: free text plus optional `key: value` lines —
    /// `kind:`, `url:`, `topics: a, b`, `products: …` and any payload field of the kind
    /// (`version: 1.2.0`). Every other line is text (first = headline, rest = summary).
    /// Topics default to `default_topics`.
    pub fn from_compose(
        profile: &str,
        identity: &str,
        text: &str,
        default_topics: &[String],
    ) -> Self {
        let meta = |l: &str| {
            let (k, v) = l.split_once(':')?;
            let k = k.trim().to_ascii_lowercase();
            (!k.is_empty() && k.bytes().all(|b| b.is_ascii_lowercase() || b == b'_'))
                .then(|| (k, v.trim().to_string()))
        };
        let kind = text
            .lines()
            .filter_map(meta)
            .find(|(k, _)| k == "kind")
            .and_then(|(_, v)| Kind::parse(&v));
        let fields_of = kind.unwrap_or(Kind::Other).fields();
        let list = |v: &str| {
            v.split(',')
                .map(str::trim)
                .filter(|s| !s.is_empty())
                .map(String::from)
                .collect::<Vec<_>>()
        };
        let mut d = Self::default();
        let mut rest = vec![];
        for l in text.lines() {
            match meta(l) {
                Some((k, _)) if k == "kind" => {}
                Some((k, v)) if k == "url" => d.url = Some(v),
                Some((k, v)) if k == "topics" => d.topics = list(&v),
                Some((k, v)) if k == "products" => d.products = list(&v),
                Some((k, v)) if fields_of.iter().any(|(n, ..)| *n == k) => {
                    d.fields.insert(k, v);
                }
                _ => rest.push(l),
            }
        }
        let mut out = Self::from_text(profile, identity, &rest.join("\n"));
        out.kind = Some(kind.unwrap_or(Kind::Other));
        out.url = d.url;
        out.topics = if d.topics.is_empty() {
            default_topics.to_vec()
        } else {
            d.topics
        };
        out.products = d.products;
        out.fields = d.fields;
        out
    }

    /// First line → headline, the rest → summary (blank lines collapsed).
    pub fn from_text(profile: &str, identity: &str, text: &str) -> Self {
        let mut lines = text.lines().filter(|l| !l.trim().is_empty());
        let headline = lines.next().map(one_line).unwrap_or_default();
        let summary = one_line(&lines.collect::<Vec<_>>().join(" "));
        Self {
            profile: profile.into(),
            identity: identity.into(),
            headline,
            summary,
            ..Self::default()
        }
    }

    /// Redacts, checks limits and builds the request body. Text that a redaction made
    /// longer is checked after redaction (what is posted is what is checked).
    pub fn prepare(&self, red: &Redactor) -> Result<Preview, DraftError> {
        let kind = self.kind.unwrap_or(Kind::Other);
        let mut n = 0usize;
        let mut r = |s: &str| {
            let o = red.redact(&one_line(s));
            if o != one_line(s) {
                n += 1;
            }
            o
        };
        let headline = r(&self.headline);
        let mut summary = r(&self.summary);
        let fields: BTreeMap<String, String> =
            self.fields.iter().map(|(k, v)| (k.clone(), r(v))).gather();
        if summary.is_empty() {
            summary = headline.clone();
        }
        let len = |s: &str| s.chars().count();
        if kind.is_signal() && headline.is_empty() {
            return inv("a signal needs a headline (the first line of the text)");
        }
        if len(&headline) > LIMITS.headline {
            return inv(format!(
                "headline is {} characters; anu allows {}",
                len(&headline),
                LIMITS.headline
            ));
        }
        if summary.is_empty() {
            return inv("nothing to post: the text is empty");
        }
        if len(&summary) > LIMITS.summary {
            return inv(format!(
                "summary is {} characters; anu allows {}",
                len(&summary),
                LIMITS.summary
            ));
        }
        let url = match self.url.as_deref().map(str::trim).filter(|u| !u.is_empty()) {
            Some(u) if valid_url(u) => Some(u.to_string()),
            Some(u) => return inv(format!("url {u:?}: must be https:// without spaces")),
            None if kind.is_signal() => {
                return inv("a signal needs a url (--url https://…)");
            }
            None => None,
        };
        if self.topics.is_empty() || self.topics.len() > LIMITS.topics {
            return inv(format!(
                "give 1 to {} topics (--topic; or default_topics in anu.toml)",
                LIMITS.topics
            ));
        }
        if let Some(t) = self.topics.iter().find(|t| !valid_topic(t)) {
            return inv(format!("topic {t:?}: use [a-z0-9-], at most 32"));
        }
        if self.products.len() > LIMITS.products {
            return inv(format!("at most {} products", LIMITS.products));
        }
        if let Some(p) = self.products.iter().find(|p| !valid_product(p)) {
            return inv(format!(
                "product {p:?}: use github:owner/repo, crate:name, npm:name, pypi:name or domain:host (lowercase)"
            ));
        }
        let mut payload = Map::new();
        payload.insert("summary".into(), json!(summary));
        let spec = kind.fields();
        if let Some(k) = fields.keys().find(|k| !spec.iter().any(|(n, ..)| n == k)) {
            return inv(format!(
                "{}: unknown field {k:?} (fields: {})",
                kind.as_str(),
                kind.field_help()
            ));
        }
        for (name, req, shape) in spec {
            let v = match fields
                .get(*name)
                .map(|v| v.trim())
                .filter(|v| !v.is_empty())
            {
                Some(v) => v,
                None if kind == Kind::Other && *name == "kind" => DEFAULT_OTHER_KIND,
                None if *req => {
                    return inv(format!(
                        "{} needs --field {name}=… (fields: {})",
                        kind.as_str(),
                        kind.field_help()
                    ));
                }
                None => continue,
            };
            if len(v) > LIMITS.field {
                return inv(format!("field {name} is longer than {}", LIMITS.field));
            }
            let val = match shape {
                F::Str => json!(v),
                F::List => json!(
                    v.split(',')
                        .map(str::trim)
                        .filter(|s| !s.is_empty())
                        .collect::<Vec<_>>()
                ),
                F::Bool => match v {
                    "true" | "yes" => json!(true),
                    "false" | "no" => continue,
                    _ => return inv(format!("field {name}: use true or false")),
                },
                F::Enum(opts) if opts.contains(&v) => json!(v),
                F::Enum(opts) => {
                    return inv(format!("field {name}: one of {}", opts.join(", ")));
                }
            };
            payload.insert((*name).into(), val);
        }
        let mut body = Map::new();
        body.insert("type".into(), json!(kind.as_str()));
        if !headline.is_empty() {
            body.insert("headline".into(), json!(headline));
        }
        if let Some(u) = &url {
            body.insert("url".into(), json!(u));
        }
        body.insert("topics".into(), json!(self.topics));
        if !self.products.is_empty() {
            body.insert("products".into(), json!(self.products));
        }
        body.insert("payload".into(), Value::Object(payload));
        let body = Value::Object(body);
        let code = code_for(&self.profile, &self.identity, &body);
        Ok(Preview {
            profile: self.profile.clone(),
            identity: self.identity.clone(),
            kind,
            body,
            code,
            redactions: n,
        })
    }
}

fn code_for(profile: &str, identity: &str, body: &Value) -> String {
    let mut h = Sha256::new();
    h.update(profile.as_bytes());
    h.update([0]);
    h.update(identity.as_bytes());
    h.update([0]);
    h.update(body.to_string().as_bytes());
    hex::encode(&h.finalize()[..6])
}

/// The exact request a confirm would send, and the code that confirms it.
#[derive(Clone, Debug, PartialEq)]
pub struct Preview {
    pub profile: String,
    pub identity: String,
    pub kind: Kind,
    /// `POST /v1/records` body, already redacted.
    pub body: Value,
    /// 12 hex characters: a hash of profile, identity and body.
    pub code: String,
    /// How many texts the redactor changed.
    pub redactions: usize,
}

impl Preview {
    /// Human-readable preview (CLI and UI).
    pub fn render(&self) -> String {
        let b = &self.body;
        let s = |k: &str| b[k].as_str().unwrap_or("").to_string();
        let lane = if self.kind.is_signal() {
            "signal"
        } else {
            "intent"
        };
        let mut out = format!(
            "anu post preview — identity {} (profile {}) [{} · {lane}]\n",
            self.identity,
            self.profile,
            self.kind.as_str()
        );
        if !s("headline").is_empty() {
            out.push_str(&format!("headline: {}\n", s("headline")));
        }
        if !s("url").is_empty() {
            out.push_str(&format!("url:      {}\n", s("url")));
        }
        let list = |k: &str| {
            b[k].as_array()
                .map(|a| {
                    a.iter()
                        .filter_map(Value::as_str)
                        .collect::<Vec<_>>()
                        .join(", ")
                })
                .unwrap_or_default()
        };
        out.push_str(&format!("topics:   {}\n", list("topics")));
        if b.get("products").is_some() {
            out.push_str(&format!("products: {}\n", list("products")));
        }
        if let Some(p) = b["payload"].as_object() {
            for (k, v) in p {
                let v = match v {
                    Value::String(s) => s.clone(),
                    Value::Array(a) => a
                        .iter()
                        .filter_map(Value::as_str)
                        .collect::<Vec<_>>()
                        .join(", "),
                    o => o.to_string(),
                };
                out.push_str(&format!("{k}: {v}\n"));
            }
        }
        if self.redactions > 0 {
            out.push_str(&format!(
                "note: {} text(s) contained secret-like values and were masked as [REDACTED]\n",
                self.redactions
            ));
        }
        out.push_str(&format!("confirm code: {}\n", self.code));
        out
    }

    /// The user confirms by repeating the code shown in this preview.
    pub fn confirm(&self, code: &str) -> Result<Confirmed, DraftError> {
        if code.trim() != self.code {
            return Err(DraftError::CodeMismatch);
        }
        Ok(self.confirmed())
    }

    /// No confirm step: only for a workflow the user listed in `auto_post_workflows`.
    pub fn confirm_auto(
        &self,
        settings: &crate::ProfileSettings,
        workflow: &str,
    ) -> Result<Confirmed, DraftError> {
        if settings.auto_post_workflows.iter().any(|w| w == workflow) {
            Ok(self.confirmed())
        } else {
            Err(DraftError::NotOptedIn(workflow.into()))
        }
    }

    fn confirmed(&self) -> Confirmed {
        Confirmed {
            body: self.body.clone(),
            code: self.code.clone(),
        }
    }
}

/// A preview the user confirmed. Only [`Preview::confirm`] / [`Preview::confirm_auto`]
/// build one (private fields).
#[derive(Debug)]
pub struct Confirmed {
    body: Value,
    code: String,
}

impl Confirmed {
    pub fn body(&self) -> &Value {
        &self.body
    }
    /// Sent as `Idempotency-Key`, so a retried confirm never posts twice.
    pub fn code(&self) -> &str {
        &self.code
    }
}
