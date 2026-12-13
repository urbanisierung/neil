//! One source of truth for per-key copy and defaults (onboarding D8).
//!
//! The table is seeded from `docs/design/onboarding.md` section 7, with the combined rows
//! split into one entry per key. Paths use the normalised form described on [`normalize`]:
//! map keys become `<p>`, `<n>`, `<s>`, `<id>`, `<kind>` and arrays of tables add no segment
//! (`[[repos]] slug` is `repos.slug`).

use crate::onboard::write::RefKind;
use serde::{Deserialize, Serialize};

/// A setup step. The first-pass wizard and the `Setup: ...` palette entries use these.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Step {
    Claude,
    Location,
    Repos,
    Notify,
    Gh,
    Narro,
    Web,
    Backup,
    Profile,
}

/// How a key is reached.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Tier {
    /// Required to start a session.
    Required,
    /// Asked in the first-pass wizard (optional).
    Wizard,
    /// Reachable later through "Setup: ..." or "Settings: explain".
    Later,
    /// File only; still explained.
    Advanced,
}

/// What kind of value a key holds: the Settings view picks its editor from this (hub-plan-3
/// §7.2 S5). Whether a change applies now or on restart is not stored here: it comes from
/// [`super::hot::classify`]. There is no "masked" kind: config holds no secret (D10).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum FieldKind {
    Bool,
    /// A whole number within `min..=max`.
    Int {
        min: i64,
        max: i64,
    },
    Float,
    /// One line of text.
    Text,
    /// Several lines of text (prompts).
    MultiText,
    /// A file or folder (absolute or `~/…`).
    Path,
    /// Seconds.
    Duration,
    /// Time of day, `HH:MM`.
    Time,
    /// One of these values (taken from the schema's own constants).
    Enum(&'static [&'static str]),
    /// The id of an entry of another section.
    Ref(RefKind),
    /// A list of values of the inner kind.
    List(&'static FieldKind),
    /// No form editor: the structured read-only view, `c` and `ctrl+e` (see [`OPAQUE`]).
    Opaque,
}

impl FieldKind {
    /// Stable name for `neil config schema --json`.
    pub fn word(self) -> String {
        match self {
            FieldKind::Bool => "bool".into(),
            FieldKind::Int { min, max } => format!("int({min}..={max})"),
            FieldKind::Float => "float".into(),
            FieldKind::Text => "text".into(),
            FieldKind::MultiText => "multitext".into(),
            FieldKind::Path => "path".into(),
            FieldKind::Duration => "duration".into(),
            FieldKind::Time => "time".into(),
            FieldKind::Enum(v) => format!("enum({})", v.join("|")),
            FieldKind::Ref(k) => format!("ref({})", ref_word(k)),
            FieldKind::List(k) => format!("list({})", k.word()),
            FieldKind::Opaque => "opaque".into(),
        }
    }
}

fn ref_word(k: RefKind) -> &'static str {
    match k {
        RefKind::Environment => "environment",
        RefKind::Profile => "profile",
        RefKind::Repo => "repo",
    }
}

/// The values of `subscription.kind` (`Subscription::interval_secs` and the validator match
/// on these words; the schema keeps the field a plain string).
pub const SUBSCRIPTION_KINDS: [&str; 3] = ["github", "claude", "plugin"];

/// Copy for one config key.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct FieldDoc {
    /// Normalised key path, for example `profiles.<p>.work_dirs`.
    pub path: &'static str,
    /// One sentence, at most 90 characters, saying what the setting does for the user.
    pub summary: &'static str,
    /// The default, as text for people.
    pub default: &'static str,
    pub tier: Tier,
    pub step: Option<Step>,
    /// The editor the Settings view uses.
    pub kind: FieldKind,
}

const fn f(
    path: &'static str,
    summary: &'static str,
    default: &'static str,
    tier: Tier,
    step: Option<Step>,
    kind: FieldKind,
) -> FieldDoc {
    FieldDoc {
        path,
        summary,
        default,
        tier,
        step,
        kind,
    }
}

use Step as S;
use Tier::{Advanced as A, Later as L, Required as R, Wizard as W};

#[rustfmt::skip]
pub static FIELDS: &[FieldDoc] = &[
    f("global.claude_bin", "The Claude Code program Neil runs for every session.", "`claude` (on PATH)", R, Some(S::Claude), FieldKind::Path),
    f("global.layout", "Window layout: `stage` only; `classic` opens Stage with one notice.", "`stage`", L, None, FieldKind::Enum(&["classic", "stage"])),
    f("global.opencode_bin", "The opencode program Neil runs for opencode sessions.", "`opencode` (on PATH)", A, None, FieldKind::Path),
    f("global.data_dir", "Folder for Neil's database, logs and backups (`--instance NAME`: its `instances/NAME`).", "`~/.local/share/neil`", L, None, FieldKind::Path),
    f("global.max_concurrent_sessions", "How many sessions run at once; more wait in line.", "`4`", L, None, FieldKind::Int { min: 1, max: 1_000 }),
    f("global.default_environment", "The environment a new session uses when you name none.", "`default`", A, None, FieldKind::Ref(RefKind::Environment)),
    f("global.perf_overlay", "Start with the performance overlay on; the key ctrl+shift+d toggles it.", "`false`", A, None, FieldKind::Bool),
    f("global.keep_sessions", "Keep local sessions running while Neil is closed or updated (macOS, Linux).", "`false`", A, None, FieldKind::Bool),
    f("global.default_profile", "The Claude login used when you name none; needed with several profiles.", "the only profile", L, Some(S::Profile), FieldKind::Ref(RefKind::Profile)),
    f("global.browser", "Browser command for links Neil opens; `{url}` marks where the link goes.", "the system default browser", L, None, FieldKind::List(&FieldKind::Text)),
    f("profiles.<p>.label", "Name shown for this login in the window.", "the profile name", L, Some(S::Profile), FieldKind::Text),
    f("profiles.<p>.claude_bin", "A different Claude program for this login.", "`global.claude_bin`", A, None, FieldKind::Path),
    f("profiles.<p>.claude_config_dir", "Folder holding this login's Claude settings and credentials.", "`~/.claude`", L, Some(S::Profile), FieldKind::Path),
    f("profiles.<p>.browser", "Browser command for this login's links, such as one Chrome profile.", "`global.browser`, else the system default", L, None, FieldKind::List(&FieldKind::Text)),
    f("profiles.<p>.gh_config_dir", "Folder of another GitHub login (`gh`) used to find this login's cloud sessions.", "the default `gh` login", L, None, FieldKind::Path),
    f("profiles.<p>.cloud_scope", "Repos whose cloud sessions it shows: `owner/*`, `owner/name`; `!` excludes (empty: all).", "none", L, None, FieldKind::List(&FieldKind::Text)),
    f("profiles.<p>.opencode_bin", "A different opencode program for this login.", "`global.opencode_bin`", A, None, FieldKind::Path),
    f("profiles.<p>.agent_bin", "Per-agent programs for this login (`{ codex = \"/opt/codex\" }`); beat `[[agent]] bin`.", "`[[agent]] bin`", A, None, FieldKind::Opaque),
    f("profiles.<p>.default_agent", "Agent a new session runs when you do not say: `claude`, `codex` or another (AGENTS.md).", "`claude`", L, None, FieldKind::Text),
    f("profiles.<p>.home", "Home folder sessions of this login see.", "your home", A, None, FieldKind::Path),
    f("profiles.<p>.data_dir", "Separate Neil data folder for this login.", "`global.data_dir`", A, None, FieldKind::Path),
    f("profiles.<p>.default_environment", "Environment new sessions of this login use.", "`global.default_environment`", A, None, FieldKind::Ref(RefKind::Environment)),
    f("profiles.<p>.environments", "Environments this login may use.", "all", A, None, FieldKind::List(&FieldKind::Ref(RefKind::Environment))),
    f("profiles.<p>.repos", "Repos it may use: `owner/name`, `owner/*`; `!` excludes and wins (unset: all; `[]`: none).", "all", A, None, FieldKind::List(&FieldKind::Text)),
    f("profiles.<p>.default_location", "Where a new session runs when you do not say: `cloud` or `local`.", "`cloud`", W, Some(S::Location), FieldKind::Text),
    f("profiles.<p>.work_dirs", "Folders local sessions may work in; the first is the default.", "your home", W, Some(S::Location), FieldKind::List(&FieldKind::Path)),
    f("profiles.<p>.permission_mode", "How much a local session may do without asking you.", "`default` (ask)", L, None, FieldKind::Text),
    f("profiles.<p>.local_env", "Extra environment variables local sessions may see.", "none", A, None, FieldKind::Opaque),
    f("profiles.<p>.notify", "Where this login's notifications go: `os` (other names are ignored with a warning).", "all configured", L, None, FieldKind::List(&FieldKind::Enum(&super::profile::NOTIFY_BRIDGES))),
    f("profiles.<p>.summarise", "Write a short diary summary of this login's finished sessions (costs money).", "`false`", L, None, FieldKind::Bool),
    f("profiles.<p>.narro_hosts", "Sites this login's browser checks may open.", "integration list", A, None, FieldKind::List(&FieldKind::Text)),
    f("repos.slug", "A repository offered in the new-session picker (`owner/name`).", "none", W, Some(S::Repos), FieldKind::Text),
    f("repos.path", "Checkout of this repository; optional: found under work_dirs by its origin, else cloned.", "none", W, Some(S::Repos), FieldKind::Path),
    f("repos.environment", "Environment sessions for this repository use.", "`default`", A, None, FieldKind::Ref(RefKind::Environment)),
    f("repos.match", "Folder patterns that count as this repository.", "none", A, None, FieldKind::List(&FieldKind::Text)),
    f("repos.prompt", "Extra instructions added for sessions in this repository.", "empty", L, None, FieldKind::MultiText),
    f("repos.policy", "A stricter review rule set for this repository.", "`none`", A, None, FieldKind::Text),
    f("repos.review_flow.steps", "Review steps a pull request must pass.", "none", A, None, FieldKind::Opaque),
    f("repos.review_flow.reviewers", "Who reviews a pull request in this repository.", "none", A, None, FieldKind::List(&FieldKind::Text)),
    f("repos.review_flow.auto_merge", "Whether a pull request merges by itself once it passes.", "`false`", A, None, FieldKind::Bool),
    f("repos.review_flow.approve", "Allow a confirmed approve of other people's ready watched PRs; never automatic.", "`false`", A, None, FieldKind::Bool),
    f("repos.review_flow.auto_merge_without_review", "Allow auto-merge without an approving review (checks must still be green).", "`false`", A, None, FieldKind::Bool),
    f("repos.cloud_env", "Cloud environment id its cloud sessions start in (user config only).", "none", A, None, FieldKind::Text),
    f("repos.cloud_with", "Other repos (`owner/name`) its cloud sessions also need (user config only).", "none", A, None, FieldKind::List(&FieldKind::Text)),
    f("repos.needs_secrets", "Needs credentials kept on this machine: never sent to the cloud (user config only).", "`false`", A, None, FieldKind::Bool),
    f("environments.id", "Short name of a place sessions run in.", "implicit `default`", A, None, FieldKind::Text),
    f("environments.cloud_env_id", "The Claude cloud environment behind that name.", "Claude's own default", L, None, FieldKind::Text),
    f("environments.prompt", "Extra instructions for sessions in this environment.", "empty", A, None, FieldKind::MultiText),
    f("prompts.base", "Instructions added to every session.", "empty", L, None, FieldKind::MultiText),
    f("prompts.layers", "Order in which instruction parts are joined.", "`base, environment, repo, task`", A, None, FieldKind::Opaque),
    f("notify.enabled", "Desktop notifications when a session needs you.", "`true`", W, Some(S::Notify), FieldKind::Bool),
    f("notify.only_when_unfocused", "Stay silent while the Neil window is in front.", "`true`", L, Some(S::Notify), FieldKind::Bool),
    f("notify.dedupe_secs", "Do not repeat the same notification within this time.", "`60`", A, None, FieldKind::Duration),
    f("notify.max_per_minute", "Upper limit of notifications per minute.", "`6`", A, None, FieldKind::Int { min: 1, max: 1_000 }),
    f("notify.urgency", "How insistent notifications are: `low`, `normal`, `critical`.", "`normal`", L, Some(S::Notify), FieldKind::Enum(&super::schema::NOTIFY_URGENCIES)),
    f("notify.sound", "Play a sound with each notification.", "`true`", L, Some(S::Notify), FieldKind::Bool),
    f("notify.sound_name", "Which system sound to play.", "system", L, None, FieldKind::Text),
    f("notify.sound_file", "A sound file of your own to play instead.", "none", L, None, FieldKind::Path),
    f("notify.quiet.start", "Time of day when quiet hours begin, as `HH:MM`.", "none", L, None, FieldKind::Time),
    f("notify.quiet.end", "Time of day when quiet hours end, as `HH:MM`.", "none", L, None, FieldKind::Time),
    f("notify.quiet.utc_offset_minutes", "Time zone of quiet hours, as minutes from UTC.", "local", L, None, FieldKind::Int { min: -1_440, max: 1_440 }),
    f("notify.quiet.allow_critical", "Whether critical notifications still come through in quiet hours.", "`false`", L, None, FieldKind::Bool),
    f("notify.kinds.<kind>.enabled", "Turn notifications for this kind of event on or off.", "inherit", L, None, FieldKind::Bool),
    f("notify.kinds.<kind>.sound", "Play a sound for this kind of event.", "inherit", L, None, FieldKind::Bool),
    f("notify.kinds.<kind>.sound_name", "Which system sound to play for this kind of event.", "inherit", L, None, FieldKind::Text),
    f("notify.kinds.<kind>.sound_file", "A sound file of your own for this kind of event.", "inherit", L, None, FieldKind::Path),
    f("notify.kinds.<kind>.urgency", "How insistent notifications of this kind are.", "inherit", L, None, FieldKind::Enum(&super::schema::NOTIFY_URGENCIES)),
    f("notify.rules.<n>", "Which rule name raises which kind of notification.", "built-in", A, None, FieldKind::Opaque),
    f("notify.mute_repos", "Repositories (`owner/name`) whose sessions never raise a desktop notification.", "none", A, None, FieldKind::List(&FieldKind::Text)),
    f("notify.mute_sessions", "Session ids that never raise a desktop notification.", "none", A, None, FieldKind::List(&FieldKind::Text)),
    f("thresholds.watchdog_secs", "A session with no screen change for this long is marked stalled.", "`900`", L, None, FieldKind::Duration),
    f("thresholds.context_warn_pct", "Warn when a session's context is this full.", "`80`", L, None, FieldKind::Int { min: 1, max: 100 }),
    f("thresholds.poll_secs", "How often Neil reads each session's screen.", "`5`", A, None, FieldKind::Duration),
    f("thresholds.auto_archive_after_secs", "A finished session leaves the list after this long.", "`3600`", L, None, FieldKind::Duration),
    f("ui.stale_days", "A session this many days old is in the stale fold of the Sessions lens (stage layout).", "`14`", A, None, FieldKind::Int { min: 1, max: 3_650 }),
    f("ui.stuck_after_h", "A running cloud session with no event for this many hours is stuck (stage layout).", "`2`", A, None, FieldKind::Int { min: 1, max: 720 }),
    f("ui.reduce_motion", "Keep the UI free of animation, transitions and smooth scrolling (stage layout).", "`true`", A, None, FieldKind::Bool),
    f("ui.catch_up", "The lanes' catch-up card (`w`) opens by itself after 10 minutes without focus.", "`true`", A, None, FieldKind::Bool),
    f("grants.enabled", "Offer session grants (G): a scoped, expiring auto-allow for one MCP tool of one session.", "`true`", A, None, FieldKind::Bool),
    f("grants.max_minutes", "Longest life of a session grant in minutes; only lowers the 8 h cap.", "`480`", A, None, FieldKind::Int { min: 1, max: 480 }),
    f("retention.enabled", "Turn on the history cleanup below; off by default, nothing is deleted unless set.", "`false`", A, None, FieldKind::Bool),
    f("retention.archived_events_keep", "Newest events kept per archived session; older terminal noise goes.", "`200`", A, None, FieldKind::Int { min: 20, max: 100_000 }),
    f("retention.learnings_max", "Decided learnings kept; the oldest go first (undecided stay).", "`2000`", A, None, FieldKind::Int { min: 1, max: 1_000_000 }),
    f("retention.summaries_max", "Machine summaries of archived sessions kept; the oldest go first.", "`5000`", A, None, FieldKind::Int { min: 1, max: 1_000_000 }),
    f("light.rank", "Which status colour wins when a group mixes several, worst first.", "red ... grey", A, None, FieldKind::Opaque),
    f("overlay.allow", "Personal marks you may put on a session.", "`pin, mute, note, snooze`", A, None, FieldKind::List(&FieldKind::Text)),
    f("source.id", "Short name of an outside feed Neil reads (pull requests).", "none", L, Some(S::Gh), FieldKind::Text),
    f("source.kind", "The kind of outside feed: `github_pr`, `cloud_discovery`, `cloud_api` or `pr_watch`.", "none", L, Some(S::Gh), FieldKind::Text),
    f("source.every_secs", "How often Neil reads that feed.", "`60`", L, Some(S::Gh), FieldKind::Duration),
    f("source.label", "`pr_watch`: list only open pull requests with this label.", "none", L, None, FieldKind::Text),
    f("source.repos", "Repositories (owner/name) to watch, for `cloud_discovery` or `pr_watch`.", "none", L, None, FieldKind::List(&FieldKind::Text)),
    f("source.scan_account", "`cloud_discovery`: also find repositories from your own push events.", "`true`", L, None, FieldKind::Bool),
    f("source.all_branches", "`cloud_discovery`: not implemented yet.", "`false`", L, None, FieldKind::Bool),
    f("source.adopt_max_age_days", "Cloud sources: older sessions are not added; finished adopted ones are archived.", "`3`", L, None, FieldKind::Int { min: 1, max: 3650 }),
    f("source.enabled", "`false` turns the source off; for `cloud_api`, also the implicit one.", "`true`", L, None, FieldKind::Bool),
    f("source.status_ref", "`cloud_discovery`: also read the optional status branch a cloud-session hook writes.", "`false`", L, None, FieldKind::Bool),
    f("subscription.id", "Short name of something outside Neil you watch.", "none", L, None, FieldKind::Text),
    f("subscription.kind", "What to watch: `github` repositories, a `claude` connector or a `plugin`.", "none", L, None, FieldKind::Enum(&SUBSCRIPTION_KINDS)),
    f("subscription.enabled", "Turn this subscription on or off.", "`true`", L, None, FieldKind::Bool),
    f("subscription.every_secs", "Seconds between two looks.", "`60` github, `900` claude", L, None, FieldKind::Duration),
    f("subscription.notify", "Also show a desktop notification for each new event.", "`false`", L, None, FieldKind::Bool),
    f("subscription.repos", "GitHub repositories to watch, as owner/name.", "none", L, None, FieldKind::List(&FieldKind::Text)),
    f("subscription.events", "Which GitHub events to report.", "all", L, None, FieldKind::List(&FieldKind::Enum(&super::subscription::GITHUB_EVENTS))),
    f("subscription.labels", "Report label events only for these labels.", "any", L, None, FieldKind::List(&FieldKind::Text)),
    f("subscription.ignore_authors", "Ignore events by these GitHub logins, for example bots.", "none", L, None, FieldKind::List(&FieldKind::Text)),
    f("subscription.plugin", "The installed plugin to poll (kind `plugin`), see `neil plugin show`.", "none", L, None, FieldKind::Text),
    f("subscription.connector", "The Claude connector (MCP server) to read, for example `slack`.", "none", L, None, FieldKind::Text),
    f("subscription.target", "What to read with it, for example a channel name.", "none", L, None, FieldKind::Text),
    f("subscription.tools", "Read tools of that connector Claude may use.", "Slack read tools", A, None, FieldKind::List(&FieldKind::Text)),
    f("subscription.model", "The Claude model for each look.", "`haiku`", A, None, FieldKind::Text),
    f("subscription.max_budget_usd", "Most US dollars one look may spend.", "`0.05`", L, None, FieldKind::Float),
    f("subscription.max_runs_per_day", "Most looks per day; it stops for the day after that.", "`48`", L, None, FieldKind::Int { min: 1, max: 288 }),
    f("state.name", "Name of a session state.", "built-in set", A, None, FieldKind::Opaque),
    f("state.light", "The status colour of that state.", "none", A, None, FieldKind::Opaque),
    f("state.enter", "The rule that puts a session into that state.", "empty", A, None, FieldKind::Opaque),
    f("state.exit", "The rule that takes a session out of that state.", "none", A, None, FieldKind::Opaque),
    f("flow.<n>.stages", "Stages a pull request moves through, in order.", "none", A, None, FieldKind::Opaque),
    f("flow.<n>.stage.<s>.when", "The rule that detects this stage of a pull request.", "none", A, None, FieldKind::Opaque),
    f("flow.<n>.problems.name", "Name of a problem a pull request can have.", "none", A, None, FieldKind::Opaque),
    f("flow.<n>.problems.when", "The rule that detects that problem.", "none", A, None, FieldKind::Opaque),
    f("flow.<n>.problems.light", "The status colour shown for that problem.", "none", A, None, FieldKind::Opaque),
    f("attention.name", "Name of a rule for \"this needs you\".", "built-in set", A, None, FieldKind::Opaque),
    f("attention.when", "The condition under which a session needs you.", "none", A, None, FieldKind::Opaque),
    f("attention.priority", "How urgent this rule is; higher comes first.", "`0`", A, None, FieldKind::Int { min: 0, max: 1_000 }),
    f("attention.notify", "Where to announce this rule, for example `os`.", "none", A, None, FieldKind::Opaque),
    f("queue.name", "Name of a saved list of sessions.", "none", A, None, FieldKind::Opaque),
    f("queue.filter", "The rule choosing which sessions are in that list.", "none", A, None, FieldKind::Opaque),
    f("queue.order", "How that list is sorted.", "`oldest`", A, None, FieldKind::Opaque),
    f("group.<id>.by", "What the fleet list is grouped by.", "by repository", L, None, FieldKind::Text),
    f("group.<id>.title", "Title shown for each group.", "empty", L, None, FieldKind::Text),
    f("group.<id>.order", "Position of this grouping among the others.", "`0`", L, None, FieldKind::Int { min: 0, max: 1_000 }),
    f("bind.key", "Your own key for an action.", "built-in keys", L, None, FieldKind::Text),
    f("bind.action", "The action that key runs.", "none", L, None, FieldKind::Text),
    f("bind.view", "Only in this view: sessions, prs, feed, ledger, diary or settings.", "every view", L, None, FieldKind::Enum(&super::schema::VIEWS)),
    f("wizard.id", "Short name of your own \"new session\" form.", "built-in form", A, None, FieldKind::Opaque),
    f("wizard.key", "The key that opens your own form.", "none", A, None, FieldKind::Opaque),
    f("wizard.steps.ask", "What this form step asks for.", "none", A, None, FieldKind::Opaque),
    f("wizard.steps.kind", "How this form step takes its answer: `choice` or `text`.", "none", A, None, FieldKind::Opaque),
    f("wizard.steps.from", "Where a choice step takes its options from.", "none", A, None, FieldKind::Opaque),
    f("wizard.run", "What the form does when you finish it.", "none", A, None, FieldKind::Opaque),
    f("write.<n>.shape", "A kind of text Neil may type into a session.", "built-in set", A, None, FieldKind::Opaque),
    f("write.<n>.verify", "The check Neil runs after typing that kind of text.", "built-in set", A, None, FieldKind::Opaque),
    f("surface.web.enabled", "A read-only page of your fleet on this computer only.", "`false`", L, Some(S::Web), FieldKind::Bool),
    f("surface.web.port", "Port of that page (always 127.0.0.1); `0` = a free port (see `web.port`).", "`7341`; `0` in a named instance", L, Some(S::Web), FieldKind::Int { min: 0, max: 65_535 }),
    f("surface.web.fields", "What the page may show; can only be less than the built-in limit.", "none", A, None, FieldKind::Opaque),
    f("surface.web.verbs", "What the page may do; can only be less than the built-in limit.", "none", A, None, FieldKind::Opaque),
    f("surface.remote.enabled", "Remote control through bridges.", "`false`", A, None, FieldKind::Bool),
    f("surface.remote.port", "Port for remote control.", "none", A, None, FieldKind::Int { min: 1, max: 65_535 }),
    f("surface.remote.fields", "What remote control may show; can only be less than the built-in limit.", "none", A, None, FieldKind::Opaque),
    f("surface.remote.verbs", "What remote control may do; can only be less than the built-in limit.", "none", A, None, FieldKind::Opaque),
    f("bridges.slack", "Removed: Slack comes through Claude's own connector; an old section is ignored.", "none", A, None, FieldKind::Opaque),
    f("bridges.slack_threads", "Removed with Slack threads; an old section is ignored.", "none", A, None, FieldKind::Opaque),
    f("web.view.id", "Short name of a tab on the web page.", "none", A, None, FieldKind::Opaque),
    f("web.view.title", "Title of that tab.", "none", A, None, FieldKind::Opaque),
    f("web.view.queue", "The saved list that tab shows.", "none", A, None, FieldKind::Opaque),
    f("integrations.narro.enabled", "Browser checks through the Narro program.", "`false`", L, Some(S::Narro), FieldKind::Bool),
    f("integrations.narro.bin", "The Narro program to run.", "`narro`", L, Some(S::Narro), FieldKind::Path),
    f("integrations.narro.allowed_hosts", "Sites a browser check may open.", "none", L, Some(S::Narro), FieldKind::List(&FieldKind::Text)),
    f("integrations.narro.viewport", "Window size of the browser, as width x height.", "`1280x800`", L, Some(S::Narro), FieldKind::Text),
    f("integrations.narro.timeout_secs", "Time limit for each browser check.", "`120`", L, Some(S::Narro), FieldKind::Duration),
    f("backup.dir", "Where database copies go.", "`<data_dir>/backups`", L, Some(S::Backup), FieldKind::Path),
    f("backup.keep", "How many database copies are kept.", "`7`", L, Some(S::Backup), FieldKind::Int { min: 0, max: 1_000 }),
    f("backup.interval_secs", "How often a database copy is made, in seconds; 0 is off.", "off", L, Some(S::Backup), FieldKind::Duration),
    f("update.auto", "Check for a new Neil version at start.", "`true`", L, None, FieldKind::Bool),
    f("limits.hold_queue_on_forecast", "Hold queued workflow starts while the forecast reaches the plan limit before its reset.", "`true`", L, None, FieldKind::Bool),
    f("ledger.show_usd", "Show an estimated US dollar cost next to usage counts.", "`true`", L, None, FieldKind::Bool),
    f("ledger.daily_warn_usd", "Notify once a day when the day's estimated cost passes this.", "off", L, None, FieldKind::Float),
    f("ledger.prices.<model>.input", "US dollars per million input units for this model.", "built-in", A, None, FieldKind::Float),
    f("ledger.prices.<model>.output", "US dollars per million output units for this model.", "built-in", A, None, FieldKind::Float),
    f("ledger.prices.<model>.cache_read", "US dollars per million cache-read units for this model.", "built-in", A, None, FieldKind::Float),
    f("ledger.prices.<model>.cache_write_5m", "US dollars per million 5-minute cache-write units.", "built-in", A, None, FieldKind::Float),
    f("ledger.prices.<model>.cache_write_1h", "US dollars per million 1-hour cache-write units.", "built-in", A, None, FieldKind::Float),
    f("diary.summary_model", "The Claude model that writes diary summaries.", "`haiku`", L, None, FieldKind::Text),
    f("diary.summary_budget_usd", "Most US dollars one diary summary may spend.", "`0.02`", L, None, FieldKind::Float),
    f("diary.summary_max_per_day", "Most diary summaries per day.", "`50`", L, None, FieldKind::Int { min: 0, max: 100_000 }),
    f("notes.sync_dir", "Folder that also holds each note as a markdown file; edits there are picked up.", "off", L, None, FieldKind::Path),
    f("organize.naming", "Let a cheap Claude model name sessions (costs money).", "`false`", L, None, FieldKind::Bool),
    f("organize.suggest", "Let a cheap Claude model suggest session groups (costs money).", "`false`", L, None, FieldKind::Bool),
    f("organize.model", "The Claude model that names and groups sessions.", "`haiku`", L, None, FieldKind::Text),
    f("organize.budget_usd", "Most US dollars one naming or grouping run may spend.", "`0.01`", L, None, FieldKind::Float),
    f("organize.max_per_day", "Most cheap-model runs per day, naming and grouping together (one shared cap).", "`100`", L, None, FieldKind::Int { min: 0, max: 100_000 }),
    f("rail.relevance", "Put an ACTIVE section on top of the rail; the rest sit in collapsed groups.", "`true`", L, None, FieldKind::Bool),
    f("rail.recent_mins", "Minutes a changed session stays in ACTIVE (0 = only running ones).", "`120`", L, None, FieldKind::Int { min: 0, max: 10_080 }),
    f("rail.pinned_active", "Pinned sessions always stay in ACTIVE.", "`true`", L, None, FieldKind::Bool),
    f("rail.muted_active", "Let muted or snoozed sessions be in ACTIVE (else their group, unless they need you).", "`false`", L, None, FieldKind::Bool),
    f("rail.group_by", "Split collapsed groups by `repo` or `status`; the sidebar switch is remembered.", "`repo`", L, None, FieldKind::Enum(&super::schema::RAIL_GROUP_BY)),
    f("keys.go_modifier", "Linux: modifier of the go chords; `super` keeps `alt` where the desktop takes Super.", "`alt`", L, None, FieldKind::Enum(&["alt", "super", "super!"])),
    f("keys.commit", "The commit key: accepts a confirm, sends a field (any terminal; Ctrl+J, Alt+Enter stay).", "`ctrl+s`", L, None, FieldKind::Text),
    f("open.browser", "Browser for links Neil opens: `system` or `chrome`.", "`system`", L, None, FieldKind::Enum(&["system", "chrome"])),
    f("open.chrome_profile", "Chrome profile folder (`Profile 2`); enter lists your profiles.", "Chrome's last used", L, None, FieldKind::Text),
    f("open.browser_cmd", "Your own browser command, with `{url}` where the link goes (wins over `browser`).", "none", L, None, FieldKind::List(&FieldKind::Text)),
    f("shell.history", "Record commands typed in session shells (bash, zsh, fish; redacted, local only).", "`true`", L, None, FieldKind::Bool),
    f("allow_rules.suggest", "Suggest an exact read-only command after you answered yes to it in 3 sessions on 2 days.", "`true`", L, None, FieldKind::Bool),
    f("allow_rules.rule", "Exact read-only commands new local sessions in that folder run without asking.", "none", L, None, FieldKind::Opaque),
    f("agent.name", "A coding agent to change (`opencode`, `codex`, `gemini`, `aider`) or add.", "none", A, None, FieldKind::Opaque),
    f("agent.label", "Name of that agent in the picker and Details.", "the built-in label, else the name", A, None, FieldKind::Opaque),
    f("agent.bin", "The agent's program: a path or a name on PATH.", "the built-in name, else the name", A, None, FieldKind::Opaque),
    f("agent.args", "Arguments on every start, before the prompt.", "none", A, None, FieldKind::Opaque),
    f("agent.prompt", "Where the first prompt goes: `arg`, `flag:<flag>`, `type` or `none`.", "built-in, else `none`", A, None, FieldKind::Opaque),
    f("agent.resume", "Arguments that resume the folder's last session; `[]`: no resume.", "built-in, else none", A, None, FieldKind::Opaque),
    f("agent.resume_id", "Arguments that resume one known session; `{id}` marks its id.", "built-in (codex, gemini), else none", A, None, FieldKind::Opaque),
    f("agent.usage", "Where usage numbers come from: `codex`, `gemini` (session files) or `none` (—).", "built-in, else `none`", A, None, FieldKind::Opaque),
    f("command.name", "A saved command's name in the `!` palette (WATCHES.md).", "none", L, None, FieldKind::Opaque),
    f("command.argv", "The program and its arguments; no shell unless you write `sh -c`.", "none", L, None, FieldKind::Opaque),
    f("command.project", "A project name or `owner/name` it is for; without it, every project.", "none", L, None, FieldKind::Opaque),
    f("command.cwd", "Folder it runs in (`~/` allowed).", "the project's first repository checkout", L, None, FieldKind::Opaque),
    f("command.kind", "`watch` (runs until stopped) or `once` (a non-zero exit needs you).", "`watch`", L, None, FieldKind::Opaque),
    f("command.parser", "How output becomes state: `auto`, `kubectl-pods`, `docker-ps`, `rules` … (WATCHES.md).", "`auto`", L, None, FieldKind::Opaque),
    f("command.ok", "Regular expressions: a matching line means all is well.", "none", L, None, FieldKind::Opaque),
    f("command.fail", "Regular expressions: a matching line means it failed and needs you.", "none", L, None, FieldKind::Opaque),
    f("command.every", "`once` only: run again this long after the last run ended (`\"10s\"`, `\"1h\"`; min 5s).", "run once", L, None, FieldKind::Opaque),
    f("command.notify", "Notify when it needs you (`true`), never (`false`) or only when it failed (`\"fail\"`).", "`true`", L, None, FieldKind::Opaque),
    f("project.name", "A declared Claude Code project: its name in the Left column and palette (PROJECTS.md).", "none", L, None, FieldKind::Opaque),
    f("project.url", "Its page, `https://claude.ai/code/<id>` (https, claude.ai only); Neil only opens it.", "none", L, None, FieldKind::Opaque),
    f("project.repos", "Repositories (`owner/name`) whose sessions group under it.", "none", L, None, FieldKind::Opaque),
    f("project.dirs", "Folders (`~/` allowed) whose sessions group under it.", "none", L, None, FieldKind::Opaque),
    f("review_loop.enabled", "Run review loops on your own pull requests (user config only).", "`false`", A, None, FieldKind::Bool),
    f("review_loop.bot_logins", "Logins that count as review bots; checked against `gh` bot type.", "none", A, None, FieldKind::List(&FieldKind::Text)),
    f("review_loop.max_rounds", "Copilot rounds per pull request; the loop stops at the cap.", "`3`", A, None, FieldKind::Int { min: 1, max: 10 }),
    f("review_loop.auto_copilot", "Let Neil re-request a Copilot review itself.", "`false`", A, None, FieldKind::Bool),
    f("review_loop.auto_reply", "Let Neil post the \"fixed\" reply itself.", "`false`", A, None, FieldKind::Bool),
    f("review_loop.channel", "Public Slack channel for the review thread; none turns the Slack half off.", "none", A, None, FieldKind::Text),
    f("mentions.enabled", "Look for Slack mentions of you (user config only).", "`false`", A, None, FieldKind::Bool),
    f("mentions.user_id", "Your Slack user id; a result counts only when its text holds `<@id>`.", "none", A, None, FieldKind::Text),
    f("mentions.handle", "Your Slack handle; the other text that counts as a mention.", "none", A, None, FieldKind::Text),
    f("mentions.every_secs", "Seconds between mention polls (at least 60).", "`300`", A, None, FieldKind::Duration),
    f("mentions.max_runs_per_day", "Most mention polls per day.", "`48`", A, None, FieldKind::Int { min: 1, max: 288 }),
    f("focus.default_minutes", "Length of focus mode when you give no number.", "`45`", L, None, FieldKind::Int { min: 1, max: 1_440 }),
    f("config_agent.model", "The Claude model for Configure with agent (`--model` overrides once).", "`haiku`", L, None, FieldKind::Text),
];

/// Keys with no form editor, each with the reason (checked against `FIELDS` by tests).
pub const OPAQUE: &[(&str, &str)] = &[
    ("profiles.<p>.local_env", "map of variable name to value"),
    ("profiles.<p>.agent_bin", "map of agent name to program"),
    (
        "repos.review_flow.steps",
        "ordered list of structured steps",
    ),
    (
        "notify.rules.<n>",
        "table of rule name to notification kind",
    ),
    ("light.rank", "ordered list of colour names"),
    (
        "allow_rules.rule",
        "list of folder and exact command; accept or revoke a suggestion",
    ),
    ("prompts.layers", "ordered list of layer names"),
    ("state.name", "part of a state rule table"),
    ("state.light", "part of a state rule table"),
    ("state.enter", "rule expression"),
    ("state.exit", "rule expression"),
    ("flow.<n>.stages", "ordered list of stage names"),
    ("flow.<n>.stage.<s>.when", "rule expression"),
    ("flow.<n>.problems.name", "part of a problem rule table"),
    ("flow.<n>.problems.when", "rule expression"),
    ("flow.<n>.problems.light", "part of a problem rule table"),
    ("attention.name", "part of an attention rule table"),
    ("attention.when", "rule expression"),
    ("attention.notify", "part of an attention rule table"),
    (
        "agent.name",
        "part of an agent table entry (docs/AGENTS.md)",
    ),
    ("agent.label", "part of an agent table entry"),
    ("agent.bin", "part of an agent table entry"),
    ("agent.args", "ordered list of arguments"),
    ("agent.prompt", "part of an agent table entry"),
    ("agent.resume", "ordered list of arguments"),
    ("agent.resume_id", "ordered list of arguments"),
    ("agent.usage", "part of an agent table entry"),
    (
        "command.name",
        "part of a saved command entry (docs/WATCHES.md)",
    ),
    ("command.argv", "ordered list of arguments"),
    ("command.project", "part of a saved command entry"),
    ("command.cwd", "part of a saved command entry"),
    ("command.kind", "part of a saved command entry"),
    ("command.parser", "part of a saved command entry"),
    ("command.ok", "list of regular expressions"),
    ("command.fail", "list of regular expressions"),
    ("command.every", "part of a saved command entry"),
    ("command.notify", "part of a saved command entry"),
    (
        "project.name",
        "part of a declared Claude Code project (docs/PROJECTS.md)",
    ),
    ("project.url", "part of a declared Claude Code project"),
    ("project.repos", "list of repositories"),
    ("project.dirs", "list of folders"),
    ("queue.name", "part of a queue rule table"),
    ("queue.filter", "rule expression"),
    ("queue.order", "part of a queue rule table"),
    ("wizard.id", "part of a wizard definition"),
    ("wizard.key", "part of a wizard definition"),
    ("wizard.steps.ask", "part of a wizard step table"),
    ("wizard.steps.kind", "part of a wizard step table"),
    ("wizard.steps.from", "part of a wizard step table"),
    ("wizard.run", "structured action list"),
    ("write.<n>.shape", "structured write rule"),
    ("write.<n>.verify", "structured write rule"),
    (
        "surface.web.fields",
        "list limited by the built-in surface limit",
    ),
    (
        "surface.web.verbs",
        "list limited by the built-in surface limit",
    ),
    (
        "surface.remote.fields",
        "list limited by the built-in surface limit",
    ),
    (
        "surface.remote.verbs",
        "list limited by the built-in surface limit",
    ),
    ("web.view.id", "part of a web view table"),
    ("web.view.title", "part of a web view table"),
    (
        "bridges.slack",
        "removed section, kept so an old file still shows",
    ),
    (
        "bridges.slack_threads",
        "removed section, kept so an old file still shows",
    ),
    ("web.view.queue", "part of a web view table"),
];

/// Parents whose children are user-chosen map keys, with the placeholder they become.
const MAP_PARENTS: &[(&str, &str)] = &[
    ("profiles", "<p>"),
    ("flow", "<n>"),
    ("flow.<n>.stage", "<s>"),
    ("group", "<id>"),
    ("write", "<n>"),
    ("notify.kinds", "<kind>"),
    ("notify.rules", "<n>"),
    ("ledger.prices", "<model>"),
];

/// Normalise a concrete key path: map keys become placeholders (`profiles.work.x` is
/// `profiles.<p>.x`) and array indexes are dropped.
pub fn normalize(path: &str) -> String {
    let mut out = String::new();
    for seg in path.split('.') {
        if seg.is_empty() || seg.chars().all(|c| c.is_ascii_digit()) {
            continue;
        }
        let seg = match MAP_PARENTS.iter().find(|(parent, _)| *parent == out) {
            Some((_, ph)) => ph,
            None => seg,
        };
        if !out.is_empty() {
            out.push('.');
        }
        out.push_str(seg);
    }
    out
}

/// The entry for a key path, concrete or normalised.
pub fn get(path: &str) -> Option<&'static FieldDoc> {
    let key = normalize(path);
    FIELDS.iter().find(|d| d.path == key)
}

/// Entries belonging to one setup step, in table order.
pub fn for_step(step: Step) -> impl Iterator<Item = &'static FieldDoc> {
    FIELDS.iter().filter(move |d| d.step == Some(step))
}

fn cell(s: &str) -> String {
    s.replace('|', "\\|")
}

impl Tier {
    pub fn word(self) -> &'static str {
        match self {
            Tier::Required => "required",
            Tier::Wizard => "wizard",
            Tier::Later => "later",
            Tier::Advanced => "advanced",
        }
    }
}

/// Layer order, weakest first (what `neil config schema` states).
pub const LAYER_ORDER: &str = "default < /etc/neil/neil.toml (system, Unix only) < user config < ./neil.toml (project, restricted to CWD_ALLOWED) < $NEIL_CONFIG < --config";

/// The rule that keeps credentials out of files.
pub const SECRET_RULE: &str = "Never write tokens, passwords or API keys into any config file; store them with `neil secret set`.";

fn in_sections(d: &FieldDoc, sections: Option<&[&str]>) -> bool {
    match sections {
        None => true,
        Some(s) => s.contains(&d.path.split('.').next().unwrap_or(d.path)),
    }
}

/// The schema as markdown, optionally limited to the given top-level sections.
pub fn schema_markdown(sections: Option<&[&str]>) -> String {
    let mut out = String::new();
    out.push_str(&format!("Layer order (weakest first): {LAYER_ORDER}\n"));
    out.push_str(&format!(
        "A project `./neil.toml` may only set: {}\n",
        super::CWD_ALLOWED.join(", ")
    ));
    out.push_str(&format!("{SECRET_RULE}\n"));
    out.push_str("Workflow files: see docs/WORKFLOWS.md.\n\n");
    out.push_str("| Key | Explanation | Default | Tier |\n|---|---|---|---|\n");
    for d in FIELDS.iter().filter(|d| in_sections(d, sections)) {
        out.push_str(&format!(
            "| `{}` | {} | {} | {} |\n",
            cell(d.path),
            cell(d.summary),
            cell(d.default),
            d.tier.word()
        ));
    }
    out
}

/// The schema as stable JSON for tools.
pub fn schema_json() -> serde_json::Value {
    serde_json::json!({
        "layer_order": LAYER_ORDER,
        "cwd_allowed": super::CWD_ALLOWED,
        "secret_rule": SECRET_RULE,
        "fields": FIELDS.iter().map(|d| serde_json::json!({
            "path": d.path,
            "summary": d.summary,
            "default": d.default,
            "tier": d.tier.word(),
            "kind": d.kind.word(),
        })).collect::<Vec<_>>(),
    })
}

/// The docs as a markdown table (`Key | Explanation | Default`), for `docs/CONFIG.md`.
pub fn markdown_table() -> String {
    let mut out = String::from("| Key | Explanation | Default |\n|---|---|---|\n");
    for d in FIELDS {
        out.push_str(&format!(
            "| `{}` | {} | {} |\n",
            cell(d.path),
            cell(d.summary),
            cell(d.default)
        ));
    }
    out
}
