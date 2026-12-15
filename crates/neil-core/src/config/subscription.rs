//! `[[subscription]]`: something outside Neil to watch and turn into events
//! (docs/SUBSCRIPTIONS.md). The runtime is in `neil-subscribe`.
use crate::error::ConfigError;
use serde::{Deserialize, Serialize};

/// GitHub event names a subscription may list in `events` (emitted as `gh.<name>`).
pub const GITHUB_EVENTS: [&str; 10] = [
    "pr_opened",
    "pr_updated",
    "pr_merged",
    "pr_closed",
    "label_added",
    "label_removed",
    "review_requested",
    "review",
    "comment",
    "ci_failed",
];
/// Shortest and default poll interval of a `github` subscription.
pub const GITHUB_MIN_SECS: u64 = 30;
pub const GITHUB_DEFAULT_SECS: u64 = 60;
/// Shortest and default interval of a `claude` subscription (each poll is a model run).
pub const CLAUDE_MIN_SECS: u64 = 300;
pub const CLAUDE_DEFAULT_SECS: u64 = 900;
/// Shortest and default interval of a `plugin` subscription (the plugin manifest's
/// `[poll] every_secs` replaces the default; the minimum is the host's floor).
pub const PLUGIN_MIN_SECS: u64 = 60;
pub const PLUGIN_DEFAULT_SECS: u64 = 300;
/// Default and highest `max_runs_per_day` of a `claude` subscription.
pub const CLAUDE_DEFAULT_RUNS: u32 = 48;
pub const CLAUDE_MAX_RUNS: u32 = 288;
pub const CLAUDE_DEFAULT_MODEL: &str = "haiku";
/// Default and highest per-run spend of a `claude` subscription, in US dollars.
pub const CLAUDE_DEFAULT_BUDGET_USD: f64 = 0.05;
pub const CLAUDE_MAX_BUDGET_USD: f64 = 5.0;
/// Read tools of the Slack connector, allowed when `tools` is empty and the connector's
/// name contains "slack".
pub const SLACK_READ_TOOLS: [&str; 4] = [
    "slack_read_channel",
    "slack_read_thread",
    "slack_search_public",
    "slack_search_channels",
];
/// A tool whose name contains one of these may change something: never allowed.
pub const WRITE_WORDS: [&str; 12] = [
    "send", "post", "write", "create", "update", "delete", "edit", "schedule", "upload", "react",
    "invite", "remove",
];

fn d_true() -> bool {
    true
}

/// `[[subscription]]`: watch GitHub repositories (`kind = "github"`) or a Claude
/// connector such as Slack (`kind = "claude"`) and emit events.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[serde(deny_unknown_fields)]
pub struct Subscription {
    pub id: String,
    /// `github` | `claude` | `plugin`.
    pub kind: String,
    #[serde(default = "d_true")]
    pub enabled: bool,
    /// Seconds between polls; default and minimum depend on `kind`.
    #[serde(default)]
    pub every_secs: Option<u64>,
    /// Also show a desktop notification for each event.
    #[serde(default)]
    pub notify: bool,
    /// github: `owner/name` repositories.
    #[serde(default)]
    pub repos: Vec<String>,
    /// github: event names from [`GITHUB_EVENTS`]; empty = all.
    #[serde(default)]
    pub events: Vec<String>,
    /// github: only label events for these labels; empty = any label.
    #[serde(default)]
    pub labels: Vec<String>,
    /// github: drop events by these logins (e.g. bots).
    #[serde(default)]
    pub ignore_authors: Vec<String>,
    /// plugin: name of an installed, enabled plugin granted `poll` (and `emit-events`).
    #[serde(default)]
    pub plugin: String,
    /// claude: the MCP server name as Claude Code lists it (e.g. `slack`).
    #[serde(default)]
    pub connector: String,
    /// claude: what to read, e.g. `#deploys` or a thread link.
    #[serde(default)]
    pub target: String,
    /// claude: tool names of that server that may be used (read only).
    #[serde(default)]
    pub tools: Vec<String>,
    /// claude: model alias for `claude -p --model`.
    #[serde(default)]
    pub model: String,
    #[serde(default)]
    pub max_runs_per_day: Option<u32>,
    /// claude: most US dollars one run may spend (`claude --max-budget-usd`).
    #[serde(default)]
    pub max_budget_usd: Option<f64>,
}

impl Subscription {
    pub fn interval_secs(&self) -> u64 {
        let (min, d) = match self.kind.as_str() {
            "claude" => (CLAUDE_MIN_SECS, CLAUDE_DEFAULT_SECS),
            "plugin" => (PLUGIN_MIN_SECS, PLUGIN_DEFAULT_SECS),
            _ => (GITHUB_MIN_SECS, GITHUB_DEFAULT_SECS),
        };
        self.every_secs.unwrap_or(d).max(min)
    }
    pub fn runs_per_day(&self) -> u32 {
        self.max_runs_per_day
            .unwrap_or(CLAUDE_DEFAULT_RUNS)
            .min(CLAUDE_MAX_RUNS)
    }
    pub fn budget_usd(&self) -> f64 {
        self.max_budget_usd.unwrap_or(CLAUDE_DEFAULT_BUDGET_USD)
    }
    pub fn model_or_default(&self) -> &str {
        if self.model.is_empty() {
            CLAUDE_DEFAULT_MODEL
        } else {
            &self.model
        }
    }
    /// Full tool ids (`mcp__<connector>__<tool>`) passed to `--allowedTools`.
    pub fn allowed_tools(&self) -> Vec<String> {
        let names: Vec<String> =
            if self.tools.is_empty() && self.connector.to_lowercase().contains("slack") {
                SLACK_READ_TOOLS.iter().map(|s| s.to_string()).collect()
            } else {
                self.tools.clone()
            };
        let pre = format!("mcp__{}__", self.connector);
        names
            .into_iter()
            .map(|t| {
                if t.starts_with("mcp__") {
                    t
                } else {
                    format!("{pre}{t}")
                }
            })
            .collect()
    }
    /// The GitHub event names this subscription wants.
    pub fn wants(&self, ev: &str) -> bool {
        self.events.is_empty() || self.events.iter().any(|e| e == ev)
    }
}

fn plain(s: &str, max: usize) -> bool {
    !s.is_empty() && s.len() <= max && !s.chars().any(char::is_control)
}

fn name_ok(s: &str) -> bool {
    !s.is_empty()
        && s.len() <= 64
        && s.chars()
            .all(|c| c.is_ascii_alphanumeric() || c == '_' || c == '-' || c == '.')
}

/// Errors of one subscription (paths `subscription[<id>].<field>`).
pub fn validate_subscription(s: &Subscription) -> Vec<ConfigError> {
    let mut e = vec![];
    let p = |f: &str| format!("subscription[{}].{f}", s.id);
    if !name_ok(&s.id) {
        e.push(ConfigError::invalid(p("id"), "use letters, digits, - _ ."));
    }
    match s.kind.as_str() {
        "github" => {
            if s.repos.is_empty() {
                e.push(ConfigError::invalid(
                    p("repos"),
                    "name at least one owner/name",
                ));
            }
            for r in &s.repos {
                if r.parse::<crate::RepoSlug>().is_err() {
                    e.push(ConfigError::invalid(
                        p("repos"),
                        format!("{r:?} is not owner/name"),
                    ));
                }
            }
            for ev in &s.events {
                if !GITHUB_EVENTS.contains(&ev.as_str()) {
                    e.push(ConfigError::invalid(
                        p("events"),
                        format!("unknown {ev:?}; known: {}", GITHUB_EVENTS.join(", ")),
                    ));
                }
            }
            for l in &s.labels {
                if !plain(l, 100) {
                    e.push(ConfigError::invalid(
                        p("labels"),
                        format!("bad label {l:?}"),
                    ));
                }
            }
        }
        "claude" => {
            if !name_ok(&s.connector) {
                e.push(ConfigError::invalid(
                    p("connector"),
                    "the MCP server name, e.g. slack",
                ));
            }
            if !plain(&s.target, 200) {
                e.push(ConfigError::invalid(
                    p("target"),
                    "one line, at most 200 characters",
                ));
            }
            if !name_ok(s.model_or_default()) {
                e.push(ConfigError::invalid(
                    p("model"),
                    "a model alias, e.g. haiku",
                ));
            }
            let tools = s.allowed_tools();
            if tools.is_empty() {
                e.push(ConfigError::invalid(
                    p("tools"),
                    "name the connector's read tools",
                ));
            }
            let pre = format!("mcp__{}__", s.connector);
            for t in &tools {
                let low = t.to_lowercase();
                let rest = low.strip_prefix(&pre.to_lowercase()).unwrap_or_default();
                if !t.starts_with(&pre) || rest.is_empty() || !name_ok(rest) {
                    e.push(ConfigError::invalid(
                        p("tools"),
                        format!("{t:?} is not a tool of {}", s.connector),
                    ));
                } else if let Some(w) = WRITE_WORDS.iter().find(|w| rest.contains(*w)) {
                    e.push(ConfigError::invalid(
                        p("tools"),
                        format!("{t:?} may change something ({w}); only read tools"),
                    ));
                }
            }
            if let Some(b) = s.max_budget_usd
                && !(b.is_finite() && b > 0.0 && b <= CLAUDE_MAX_BUDGET_USD)
            {
                e.push(ConfigError::invalid(
                    p("max_budget_usd"),
                    format!("more than 0 and at most {CLAUDE_MAX_BUDGET_USD}"),
                ));
            }
            if s.max_runs_per_day == Some(0) {
                e.push(ConfigError::invalid(
                    p("max_runs_per_day"),
                    "must be at least 1",
                ));
            }
        }
        "plugin" => {
            if !name_ok(&s.plugin) {
                e.push(ConfigError::invalid(
                    p("plugin"),
                    "the name of an installed plugin (see `neil plugin list`)",
                ));
            }
        }
        k => e.push(ConfigError::invalid(
            p("kind"),
            format!("unknown {k:?}; use github, claude or plugin"),
        )),
    }
    e
}

#[cfg(test)]
mod tests {
    use super::*;

    fn sub(toml: &str) -> Subscription {
        toml::from_str(toml).unwrap()
    }

    #[test]
    fn github_defaults_and_minimum() {
        let s = sub("id='a'\nkind='github'\nrepos=['acme/api']\nevery_secs=5");
        assert!(validate_subscription(&s).is_empty());
        assert_eq!(s.interval_secs(), GITHUB_MIN_SECS);
        assert!(s.enabled && s.wants("label_added"));
    }

    #[test]
    fn github_rejects_unknown_event_and_bad_repo() {
        let s = sub("id='a'\nkind='github'\nrepos=['nope']\nevents=['pr_exploded']");
        let e: Vec<String> = validate_subscription(&s)
            .iter()
            .map(|e| e.to_string())
            .collect();
        assert_eq!(e.len(), 2, "{e:?}");
    }

    #[test]
    fn claude_slack_defaults_to_read_tools() {
        let s = sub("id='s'\nkind='claude'\nconnector='slack'\ntarget='#deploys'");
        assert!(validate_subscription(&s).is_empty());
        assert_eq!(s.interval_secs(), CLAUDE_DEFAULT_SECS);
        assert_eq!(s.model_or_default(), "haiku");
        assert!(
            s.allowed_tools()
                .iter()
                .all(|t| t.starts_with("mcp__slack__slack_read")
                    || t.starts_with("mcp__slack__slack_search"))
        );
    }

    #[test]
    fn claude_refuses_write_tools_and_other_servers() {
        let s = sub(
            "id='s'\nkind='claude'\nconnector='slack'\ntarget='#x'\ntools=['slack_send_message','mcp__gmail__read']",
        );
        assert_eq!(validate_subscription(&s).len(), 2);
    }

    #[test]
    fn claude_needs_tools_for_unknown_connector_and_one_line_target() {
        let s = sub("id='s'\nkind='claude'\nconnector='linear'\ntarget=\"a\\nb\"");
        assert_eq!(validate_subscription(&s).len(), 2);
    }

    #[test]
    fn claude_per_run_budget_defaults_and_bounds() {
        let s = sub("id='s'\nkind='claude'\nconnector='slack'\ntarget='#x'");
        assert_eq!(s.budget_usd(), CLAUDE_DEFAULT_BUDGET_USD);
        for bad in ["0", "-1", "50"] {
            let s = sub(&format!(
                "id='s'\nkind='claude'\nconnector='slack'\ntarget='#x'\nmax_budget_usd={bad}"
            ));
            assert_eq!(validate_subscription(&s).len(), 1, "{bad}");
        }
    }

    #[test]
    fn plugin_needs_a_name_and_has_a_floor() {
        let s = sub("id='p'\nkind='plugin'\nplugin='linear'\nevery_secs=5");
        assert!(validate_subscription(&s).is_empty());
        assert_eq!(s.interval_secs(), PLUGIN_MIN_SECS);
        let s = sub("id='p'\nkind='plugin'");
        assert_eq!(validate_subscription(&s).len(), 1);
        let s = sub("id='p'\nkind='plugin'\nplugin='../x'");
        assert_eq!(validate_subscription(&s).len(), 1);
        assert_eq!(
            sub("id='p'\nkind='plugin'\nplugin='a'").interval_secs(),
            PLUGIN_DEFAULT_SECS
        );
    }

    #[test]
    fn claude_budget_is_capped() {
        let s = sub(
            "id='s'\nkind='claude'\nconnector='slack'\ntarget='#x'\nmax_runs_per_day=10000\nevery_secs=1",
        );
        assert_eq!(s.runs_per_day(), CLAUDE_MAX_RUNS);
        assert_eq!(s.interval_secs(), CLAUDE_MIN_SECS);
    }
}
