//! Integrations: one description per integration, rendered by the hub (GUI), `neil connect`
//! and `neil doctor` (docs/design/integrations-onboarding.md §4).
//!
//! Pure, no I/O. [`spec`] is the static description, [`Facts`] is gathered by the app,
//! [`assess`] derives a [`Report`] from them. A secret's *value* never enters this module:
//! [`Facts`] carry presence and source only, so no [`Report`] can contain one.

mod assess;
mod facts;
mod secret;
mod spec;

pub use assess::{assess, assess_all, sort_worst_first};
pub use facts::{
    AnuFacts, AnuIdentityFacts, BackupFacts, ClaudeFacts, Facts, Features, GhFacts, GhState,
    NarroFacts, NotifyFacts, PluginFacts, SecretSource, SlackFacts, SlackThreadsFacts, ToolFacts,
    ToolSecretFacts, ToolsFacts, UpdateFacts, WebFacts, WorkflowFacts, WorkflowFile,
    WorkflowSecret,
};
pub use secret::{
    SLACK_USER_SCOPES, ShapeError, check_shape, percent_encode, slack_manifest_json,
    slack_manifest_url,
};
pub use spec::{FieldKind, FieldSpec, SecretSpec, Shape, Spec, WEB_DEFAULT_PORT, spec};

use serde::{Deserialize, Serialize};
use std::path::PathBuf;

/// One integration. Serialised as its kebab-case id (`slack-threads`).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum Id {
    Claude,
    Github,
    SlackThreads,
    Slack,
    Notify,
    Anu,
    Narro,
    Tools,
    Web,
    Plugins,
    Workflows,
    Backup,
    Update,
}

impl Id {
    /// Every integration, in display order (design §2).
    pub const ALL: [Id; 13] = [
        Id::Claude,
        Id::Github,
        Id::SlackThreads,
        Id::Slack,
        Id::Notify,
        Id::Anu,
        Id::Narro,
        Id::Tools,
        Id::Web,
        Id::Plugins,
        Id::Workflows,
        Id::Backup,
        Id::Update,
    ];

    pub const fn as_str(self) -> &'static str {
        match self {
            Id::Claude => "claude",
            Id::Github => "github",
            Id::SlackThreads => "slack-threads",
            Id::Slack => "slack",
            Id::Notify => "notify",
            Id::Anu => "anu",
            Id::Narro => "narro",
            Id::Tools => "tools",
            Id::Web => "web",
            Id::Plugins => "plugins",
            Id::Workflows => "workflows",
            Id::Backup => "backup",
            Id::Update => "update",
        }
    }

    /// The id, or an alias (`gh`, `notifications`, `browser`, `schedules`, …). Case and `_`
    /// vs `-` do not matter. An id always wins over an alias.
    pub fn parse(s: &str) -> Option<Id> {
        let s = s.trim().to_ascii_lowercase().replace('_', "-");
        if let Some(id) = Id::ALL.into_iter().find(|i| i.as_str() == s) {
            return Some(id);
        }
        Some(match s.as_str() {
            "claude-code" => Id::Claude,
            "gh" | "pr" | "prs" => Id::Github,
            "threads" | "slack-thread" => Id::SlackThreads,
            "slack-notify" | "slack-notifications" => Id::Slack,
            "notifications" | "notification" | "os-notify" => Id::Notify,
            "anu-network" => Id::Anu,
            "browser" | "browser-checks" => Id::Narro,
            "tool" | "cli-tools" => Id::Tools,
            "web-page" | "page" => Id::Web,
            "plugin" => Id::Plugins,
            "workflow" | "wf" | "schedules" | "schedule" => Id::Workflows,
            "backups" => Id::Backup,
            "updates" => Id::Update,
            _ => return None,
        })
    }
}

impl std::fmt::Display for Id {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(self.as_str())
    }
}

/// Where an integration stands (design §4 "Status").
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Status {
    /// Everything required is present.
    Connected,
    /// Turned on or partly filled, and something required is missing (or `claude` not ready).
    NeedsSetup,
    /// It was set up and a check fails.
    Error,
    /// Optional and not turned on.
    Off,
    /// This build cannot do it.
    Unavailable,
}

impl Status {
    /// Sort key, worst first: error, needs setup, connected, off, unavailable.
    pub const fn rank(self) -> u8 {
        match self {
            Status::Error => 0,
            Status::NeedsSetup => 1,
            Status::Connected => 2,
            Status::Off => 3,
            Status::Unavailable => 4,
        }
    }

    pub const fn as_str(self) -> &'static str {
        match self {
            Status::Connected => "connected",
            Status::NeedsSetup => "needs_setup",
            Status::Error => "error",
            Status::Off => "off",
            Status::Unavailable => "unavailable",
        }
    }

    /// Words for people (`needs setup`).
    pub const fn label(self) -> &'static str {
        match self {
            Status::Connected => "connected",
            Status::NeedsSetup => "needs setup",
            Status::Error => "error",
            Status::Off => "off",
            Status::Unavailable => "unavailable",
        }
    }
}

/// The one action that fixes a problem (design §4 "Fix kinds").
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "kind", content = "value", rename_all = "snake_case")]
pub enum Fix {
    /// Open the card / run `neil connect <id>`.
    Connect(Id),
    /// A command line for the user to run (copied in the hub, printed in the terminal).
    Run(String),
    /// A web page.
    Open(String),
    /// A file to edit.
    Edit(PathBuf),
}

impl Fix {
    /// The fix as one line for a terminal: the command, the URL or the path.
    pub fn terminal(&self) -> String {
        match self {
            Fix::Connect(id) => format!("neil connect {id}"),
            Fix::Run(c) => c.clone(),
            Fix::Open(u) => u.clone(),
            Fix::Edit(p) => format!("edit {}", p.display()),
        }
    }
}

/// Something missing or broken, with its fix.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Problem {
    pub what: String,
    pub fix: Fix,
}

impl Problem {
    pub fn new(what: impl Into<String>, fix: Fix) -> Self {
        Self {
            what: what.into(),
            fix,
        }
    }
}

/// One thing that was found, and where it came from (`token` · `keychain`).
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Fact {
    pub label: String,
    pub value: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub source: Option<String>,
}

impl Fact {
    pub fn new(label: impl Into<String>, value: impl Into<String>) -> Self {
        Self {
            label: label.into(),
            value: value.into(),
            source: None,
        }
    }
    pub fn from(mut self, source: impl Into<String>) -> Self {
        self.source = Some(source.into());
        self
    }
}

/// What [`assess`] derived for one integration.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Report {
    pub id: Id,
    pub name: String,
    pub status: Status,
    /// One line for the table / list row.
    pub summary: String,
    pub facts: Vec<Fact>,
    /// Worst first; the first one's fix is the default action.
    pub problems: Vec<Problem>,
}

impl Report {
    /// The fix of the first problem, else "open the card" for anything not connected.
    pub fn next_step(&self) -> Option<Fix> {
        if let Some(p) = self.problems.first() {
            return Some(p.fix.clone());
        }
        match self.status {
            Status::NeedsSetup | Status::Error => Some(Fix::Connect(self.id)),
            _ => None,
        }
    }
}

/// Result of a live test (design §4 "Test").
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct TestOutcome {
    pub ok: bool,
    /// Lines the user can read; never a secret value.
    pub lines: Vec<String>,
    pub ms: u64,
}

impl TestOutcome {
    pub fn ok(lines: Vec<String>) -> Self {
        Self {
            ok: true,
            lines,
            ms: 0,
        }
    }
    pub fn failed(lines: Vec<String>) -> Self {
        Self {
            ok: false,
            lines,
            ms: 0,
        }
    }
    pub fn with_ms(mut self, ms: u64) -> Self {
        self.ms = ms;
        self
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn ids_round_trip_and_aliases() {
        for id in Id::ALL {
            assert_eq!(Id::parse(id.as_str()), Some(id));
            assert_eq!(
                serde_json::to_value(id).unwrap(),
                serde_json::Value::String(id.as_str().into())
            );
        }
        assert_eq!(Id::parse("gh"), Some(Id::Github));
        assert_eq!(Id::parse("slack"), Some(Id::Slack));
        assert_eq!(Id::parse("threads"), Some(Id::SlackThreads));
        assert_eq!(Id::parse("slack_threads"), Some(Id::SlackThreads));
        assert_eq!(Id::parse("Notifications"), Some(Id::Notify));
        assert_eq!(Id::parse("browser"), Some(Id::Narro));
        assert_eq!(Id::parse("schedules"), Some(Id::Workflows));
        assert_eq!(Id::parse("nope"), None);
        let mut seen = std::collections::BTreeSet::new();
        assert!(Id::ALL.iter().all(|i| seen.insert(i.as_str())));
    }

    #[test]
    fn status_serde_and_rank() {
        assert_eq!(
            serde_json::to_value(Status::NeedsSetup).unwrap(),
            serde_json::json!("needs_setup")
        );
        let mut v = vec![
            Status::Off,
            Status::Connected,
            Status::Unavailable,
            Status::Error,
            Status::NeedsSetup,
        ];
        v.sort_by_key(|s| s.rank());
        assert_eq!(
            v,
            [
                Status::Error,
                Status::NeedsSetup,
                Status::Connected,
                Status::Off,
                Status::Unavailable
            ]
        );
    }

    #[test]
    fn fix_terminal_and_serde() {
        assert_eq!(
            Fix::Connect(Id::SlackThreads).terminal(),
            "neil connect slack-threads"
        );
        assert_eq!(Fix::Run("gh auth login".into()).terminal(), "gh auth login");
        let v = serde_json::to_value(Fix::Connect(Id::Github)).unwrap();
        assert_eq!(v, serde_json::json!({"kind": "connect", "value": "github"}));
    }
}
