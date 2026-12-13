use crate::{ids::RepoSlug, light::Light};
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;

macro_rules! cfg {
    ($(#[$m:meta])* pub struct $n:ident { $($body:tt)* }) => {
        $(#[$m])*
        #[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
        #[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
        #[serde(deny_unknown_fields)]
        pub struct $n { $($body)* }
    };
}

/// Environment variable that names the instance (`neil --instance NAME`).
pub const INSTANCE_ENV: &str = "NEIL_INSTANCE";

static INSTANCE: std::sync::OnceLock<String> = std::sync::OnceLock::new();

/// A valid instance name: 1-32 chars of `a-z 0-9 - _`, starting with a letter or digit.
/// It becomes a directory name, so nothing else is allowed.
pub fn valid_instance_name(n: &str) -> bool {
    let b = n.as_bytes();
    (1..=32).contains(&b.len())
        && (b[0].is_ascii_lowercase() || b[0].is_ascii_digit())
        && b.iter()
            .all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || matches!(c, b'-' | b'_'))
}

/// Name this process as an instance. Call once, before the first config load; later calls
/// (and a second name) are ignored. Returns the name in effect.
pub fn set_instance(name: &str) -> Option<&'static str> {
    if valid_instance_name(name) {
        let _ = INSTANCE.set(name.to_string());
    }
    instance()
}

/// The instance this process runs as, if any.
pub fn instance() -> Option<&'static str> {
    INSTANCE.get().map(String::as_str)
}

/// `<base>/instances/<name>`; unchanged when `base` already ends that way (idempotent, so a
/// config written back and read again keeps one suffix).
pub fn instance_dir(base: &str, name: &str) -> String {
    let tail = format!("instances/{name}");
    let b = base.trim_end_matches('/');
    if b.ends_with(&tail) {
        b.to_string()
    } else {
        format!("{b}/{tail}")
    }
}

fn scoped_dir(base: &str) -> String {
    instance().map_or_else(|| base.to_string(), |n| instance_dir(base, n))
}

/// Web port when `surface.web.port` is unset: 7341, or 0 (the OS picks a free one, written
/// to `<data_dir>/web.port`) for a named instance, so two instances never clash.
pub fn default_web_port() -> u16 {
    if instance().is_some() { 0 } else { 7341 }
}

fn d_data_dir() -> String {
    scoped_dir("~/.local/share/neil")
}

/// `global.data_dir` as written, moved under `instances/<name>` for a named instance. The
/// data dir holds the lock, the database, the log, prefs and plugins, so nothing is shared
/// between instances.
fn de_data_dir<'de, D: serde::Deserializer<'de>>(d: D) -> Result<String, D::Error> {
    String::deserialize(d).map(|s| scoped_dir(&s))
}
fn d_max() -> u32 {
    4
}
fn d_claude() -> String {
    "claude".into()
}
fn d_opencode() -> String {
    "opencode".into()
}
fn d_rank() -> Vec<Light> {
    Light::ALL.to_vec()
}
fn d_overlay() -> Vec<String> {
    ["pin", "mute", "note", "snooze"].map(String::from).to_vec()
}
fn d_layers() -> Vec<String> {
    ["base", "environment", "repo", "task"]
        .map(String::from)
        .to_vec()
}
fn d_policy() -> String {
    "none".into()
}
fn d_order() -> String {
    "oldest".into()
}

/// The window layout (`global.layout`). `stage` is the only layout; `classic` is kept so old
/// files load, and opens Stage with one notice.
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[derive(Copy, Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum UiLayout {
    Classic,
    #[default]
    Stage,
}

cfg!(
    pub struct Global {
        /// Window layout: `stage` (the only one). `classic` opens Stage with one notice.
        #[serde(default)]
        pub layout: UiLayout,
        #[serde(default = "d_data_dir", deserialize_with = "de_data_dir")]
        pub data_dir: String,
        #[serde(default = "d_max")]
        pub max_concurrent_sessions: u32,
        #[serde(default = "d_claude")]
        pub claude_bin: String,
        /// The opencode program (sessions with `agent = opencode`). User config only.
        #[serde(default = "d_opencode")]
        pub opencode_bin: String,
        /// Environment of a new session when neither its repository nor its profile names
        /// one. Unset: see [`super::profile::resolve_environment`].
        #[serde(default, skip_serializing_if = "Option::is_none")]
        pub default_environment: Option<String>,
        /// Profile used when neither `--profile` nor `NEIL_PROFILE` names one. Unset with
        /// several `[profiles.*]`: the first by name, with a warning.
        #[serde(default)]
        pub default_profile: String,
        /// Start with the performance overlay on (frame time, memory, wakeups). A key
        /// toggles it at any time.
        #[serde(default)]
        pub perf_overlay: bool,
        /// Keep local sessions running when Neil closes, restarts or updates (unix): each
        /// runs under a small holder process and Neil attaches again at the next start.
        /// Off: a session's process ends with Neil and is resumed. User config only.
        #[serde(default)]
        pub keep_sessions: bool,
        /// Browser for the links Neil opens (argv list; `{url}` is replaced, else the URL
        /// is appended). Unset: the OS default. A profile's own `browser` wins. User
        /// config only.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        pub browser: Option<Vec<String>>,
    }
);
impl Default for Global {
    fn default() -> Self {
        Self {
            layout: UiLayout::default(),
            data_dir: d_data_dir(),
            max_concurrent_sessions: d_max(),
            claude_bin: d_claude(),
            opencode_bin: d_opencode(),
            default_environment: None,
            default_profile: String::new(),
            perf_overlay: false,
            keep_sessions: false,
            browser: None,
        }
    }
}

cfg!(
    pub struct LightCfg {
        #[serde(default = "d_rank")]
        pub rank: Vec<Light>,
    }
);
impl Default for LightCfg {
    fn default() -> Self {
        Self { rank: d_rank() }
    }
}

cfg!(
    pub struct Thresholds {
        #[serde(default = "d_900")]
        pub watchdog_secs: u64,
        #[serde(default = "d_80")]
        pub context_warn_pct: u8,
        #[serde(default = "d_5")]
        pub poll_secs: u64,
        #[serde(default = "d_3600")]
        pub auto_archive_after_secs: u64,
    }
);
fn d_900() -> u64 {
    900
}
fn d_80() -> u8 {
    80
}
fn d_5() -> u64 {
    5
}
fn d_3600() -> u64 {
    3600
}
impl Default for Thresholds {
    fn default() -> Self {
        Self {
            watchdog_secs: 900,
            context_warn_pct: 80,
            poll_secs: 5,
            auto_archive_after_secs: 3600,
        }
    }
}

cfg!(
    /// What the stage layout reads (`[ui]`, stage-spec §2.2).
    pub struct UiCfg {
        /// A session this many days old is in the stale fold of the Sessions lens.
        #[serde(default = "d_stale_days")]
        pub stale_days: u32,
        /// A running cloud session with no event for this many hours is stuck.
        #[serde(default = "d_stuck_after_h")]
        pub stuck_after_h: u32,
        /// Keep the UI free of animation, transitions and smooth scrolling (stage-spec §11:
        /// no motion anywhere). On unless set to `false`.
        #[serde(default = "d_reduce_motion")]
        pub reduce_motion: bool,
        /// The lanes' catch-up card opens by itself after 10 minutes without focus. On
        /// unless set to `false`; `w` opens it either way.
        #[serde(default = "d_catch_up")]
        pub catch_up: bool,
    }
);
/// `ui.stale_days` unless set.
pub const DEFAULT_STALE_DAYS: u32 = 14;
/// `ui.stuck_after_h` unless set.
pub const DEFAULT_STUCK_AFTER_H: u32 = 2;
fn d_stale_days() -> u32 {
    DEFAULT_STALE_DAYS
}
fn d_stuck_after_h() -> u32 {
    DEFAULT_STUCK_AFTER_H
}
fn d_reduce_motion() -> bool {
    true
}
fn d_catch_up() -> bool {
    true
}
impl Default for UiCfg {
    fn default() -> Self {
        Self {
            stale_days: DEFAULT_STALE_DAYS,
            stuck_after_h: DEFAULT_STUCK_AFTER_H,
            reduce_motion: true,
            catch_up: true,
        }
    }
}

cfg!(
    /// How much history Neil keeps (`[retention]`). Live sessions and asks are never cut.
    pub struct RetentionCfg {
        /// Off unless set: retention deletes history, so an upgrade never removes data by itself.
        #[serde(default)]
        pub enabled: bool,
        /// Newest events kept per archived session; older terminal noise is deleted.
        #[serde(default = "d_keep_events")]
        pub archived_events_keep: u32,
        /// Decided learnings kept; the oldest are deleted first.
        #[serde(default = "d_learnings_max")]
        pub learnings_max: u32,
        /// Machine-written summaries of archived sessions kept; the oldest go first.
        #[serde(default = "d_summaries_max")]
        pub summaries_max: u32,
    }
);
/// `retention.archived_events_keep` unless set.
pub const DEFAULT_KEEP_EVENTS: u32 = 200;
/// `retention.learnings_max` unless set.
pub const DEFAULT_LEARNINGS_MAX: u32 = 2_000;
/// `retention.summaries_max` unless set.
pub const DEFAULT_SUMMARIES_MAX: u32 = 5_000;
fn d_keep_events() -> u32 {
    DEFAULT_KEEP_EVENTS
}
fn d_learnings_max() -> u32 {
    DEFAULT_LEARNINGS_MAX
}
fn d_summaries_max() -> u32 {
    DEFAULT_SUMMARIES_MAX
}
cfg!(
    /// Session grants (`[grants]`, `docs/GRANTS.md`): a scoped, expiring auto-allow for one
    /// MCP tool of one local claude session, made in the terminal UI only.
    pub struct GrantsCfg {
        /// Offer grants (`G`). Off: no new grant, and live ones stop matching.
        #[serde(default = "d_true")]
        pub enabled: bool,
        /// Longest life of a grant, in minutes. Can only lower the built-in 8 h cap.
        #[serde(default = "d_grant_minutes")]
        pub max_minutes: u32,
    }
);
/// `grants.max_minutes` unless set (the hard cap: config can only lower it).
pub const GRANT_CAP_MINUTES: u32 = 480;
fn d_grant_minutes() -> u32 {
    GRANT_CAP_MINUTES
}
impl Default for GrantsCfg {
    fn default() -> Self {
        Self {
            enabled: true,
            max_minutes: GRANT_CAP_MINUTES,
        }
    }
}

impl Default for RetentionCfg {
    fn default() -> Self {
        Self {
            enabled: false,
            archived_events_keep: DEFAULT_KEEP_EVENTS,
            learnings_max: DEFAULT_LEARNINGS_MAX,
            summaries_max: DEFAULT_SUMMARIES_MAX,
        }
    }
}

cfg!(
    pub struct OverlayCfg {
        #[serde(default = "d_overlay")]
        pub allow: Vec<String>,
    }
);
impl Default for OverlayCfg {
    fn default() -> Self {
        Self { allow: d_overlay() }
    }
}

cfg!(
    pub struct Prompts {
        #[serde(default)]
        pub base: String,
        #[serde(default = "d_layers")]
        pub layers: Vec<String>,
    }
);
impl Default for Prompts {
    fn default() -> Self {
        Self {
            base: String::new(),
            layers: d_layers(),
        }
    }
}

cfg!(
    pub struct Environment {
        pub id: String,
        #[serde(default)]
        pub cloud_env_id: String,
        #[serde(default)]
        pub prompt: String,
    }
);

cfg!(
    pub struct ReviewFlow {
        #[serde(default)]
        pub steps: Vec<String>,
        #[serde(default)]
        pub reviewers: Vec<String>,
        #[serde(default)]
        pub auto_merge: bool,
        /// Skip the "approved" precondition of auto-merge (checks must still be green).
        #[serde(default)]
        pub auto_merge_without_review: bool,
        /// Allow a deliberate, confirmed approve of other people's ready PRs from the PR
        /// watch list (never automatic). Also needs `[write.approve]`.
        #[serde(default)]
        pub approve: bool,
    }
);

cfg!(
    pub struct Repo {
        pub slug: RepoSlug,
        /// Environment of this repository's sessions. Unset: the profile's, then the global
        /// default (see [`super::profile::resolve_environment`]).
        #[serde(default, skip_serializing_if = "Option::is_none")]
        pub environment: Option<String>,
        #[serde(default, rename = "match")]
        pub match_globs: Vec<String>,
        #[serde(default)]
        pub prompt: String,
        #[serde(default = "d_policy")]
        pub policy: String,
        /// How pull requests of this repository are reviewed.
        #[serde(default)]
        pub review_flow: Option<ReviewFlow>,
        /// Local checkout of this repository on this machine (absolute or `~/…`). Sessions
        /// on it, cloud and local, start there. Optional: without it Neil finds a checkout
        /// one level under the profile's `work_dirs` by its `origin` remote, and offers to
        /// clone one for a cloud session that has none.
        #[serde(default)]
        pub path: Option<String>,
        /// Cloud environment id sessions of this repository start in (for example `env_demo`).
        /// Your own config only (H29).
        #[serde(default, skip_serializing_if = "Option::is_none")]
        pub cloud_env: Option<String>,
        /// Other repositories (`owner/name`) a cloud session of this one also needs. Your own
        /// config only.
        #[serde(default, skip_serializing_if = "Vec::is_empty")]
        pub cloud_with: Vec<String>,
        /// Work on this repository needs secrets that live on this machine: it never goes to
        /// the cloud. Your own config only.
        #[serde(default, skip_serializing_if = "std::ops::Not::not")]
        pub needs_secrets: bool,
    }
);

cfg!(
    pub struct Source {
        pub id: String,
        pub kind: String,
        #[serde(default = "d_60")]
        pub every_secs: u64,
        /// `cloud_discovery`: repositories (`owner/name`) always watched for cloud sessions.
        #[serde(default)]
        pub repos: Vec<String>,
        /// `pr_watch`: only open PRs carrying this label are listed.
        #[serde(default)]
        pub label: String,
        /// `cloud_discovery`: also find repositories from the user's own push events.
        #[serde(default = "d_true")]
        pub scan_account: bool,
        /// `cloud_discovery`: not implemented yet (accepted, ignored): non-`claude/` branches.
        #[serde(default)]
        pub all_branches: bool,
        /// `cloud_discovery`: sessions whose last commit is older are not adopted (and
        /// adopted rows that old and finished are archived).
        #[serde(default = "d_3")]
        pub adopt_max_age_days: u64,
        /// `cloud_discovery`: also read the optional status ref `claude/neil-status/<id>`
        /// a hook in the cloud session writes (busy / idle / done, children, subagents).
        #[serde(default)]
        pub status_ref: bool,
        /// `false` turns the source off. With a `cloud_api` source of `enabled = false` the
        /// implicit one (signed-in `claude`, every 60 s) is off too.
        #[serde(default = "d_true")]
        pub enabled: bool,
    }
);
fn d_60() -> u64 {
    60
}
fn d_3() -> u64 {
    3
}

cfg!(
    pub struct StateRule {
        pub name: String,
        pub light: Light,
        #[serde(default)]
        pub enter: String,
        #[serde(default)]
        pub exit: Option<String>,
    }
);

cfg!(
    pub struct Stage {
        pub when: String,
    }
);
cfg!(
    pub struct Problem {
        pub name: String,
        pub when: String,
        pub light: Light,
    }
);
cfg!(
    pub struct Flow {
        #[serde(default)]
        pub stages: Vec<String>,
        #[serde(default)]
        pub stage: BTreeMap<String, Stage>,
        #[serde(default)]
        pub problems: Vec<Problem>,
    }
);

cfg!(
    pub struct Attention {
        pub name: String,
        pub when: String,
        #[serde(default)]
        pub priority: i64,
        #[serde(default)]
        pub notify: Vec<String>,
    }
);
cfg!(
    pub struct Queue {
        pub name: String,
        pub filter: String,
        #[serde(default = "d_order")]
        pub order: String,
    }
);
cfg!(
    pub struct Group {
        pub by: String,
        #[serde(default)]
        pub title: String,
        #[serde(default)]
        pub order: i64,
    }
);

cfg!(
    #[derive(Default)]
    pub struct Surface {
        #[serde(default)]
        pub enabled: bool,
        #[serde(default)]
        pub port: Option<u16>,
        #[serde(default)]
        pub fields: Vec<String>,
        #[serde(default)]
        pub verbs: Vec<String>,
    }
);
cfg!(
    #[derive(Default)]
    pub struct Surfaces {
        /// A read-only page of your fleet on 127.0.0.1.
        #[serde(default)]
        pub web: Surface,
        /// Remote control through bridges.
        #[serde(default)]
        pub remote: Surface,
    }
);

cfg!(
    pub struct WebView {
        pub id: String,
        pub title: String,
        pub queue: String,
    }
);
fn d_true() -> bool {
    true
}
cfg!(
    /// `[update]`: self-update behaviour of the `neil` binary.
    pub struct UpdateCfg {
        /// Check GitHub for a newer release at startup (at most daily). `false` opts out.
        #[serde(default = "d_true")]
        pub auto: bool,
    }
);
impl Default for UpdateCfg {
    fn default() -> Self {
        Self { auto: true }
    }
}
cfg!(
    #[derive(Default)]
    pub struct WebCfg {
        /// Tabs of the web page.
        #[serde(default)]
        pub view: Vec<WebView>,
    }
);

cfg!(
    pub struct Bind {
        pub key: String,
        pub action: String,
        /// Only in this hub view (one of [`VIEWS`]); absent = everywhere the action applies.
        #[serde(default)]
        pub view: Option<String>,
    }
);

/// The hub views a `[[bind]]` may be limited to.
pub const VIEWS: [&str; 6] = ["sessions", "prs", "feed", "ledger", "diary", "settings"];

cfg!(
    /// `[ledger.prices.<model>]`: US dollars per million tokens, for the cost estimate.
    #[derive(Default)]
    pub struct Price {
        #[serde(default)]
        pub input: f64,
        #[serde(default)]
        pub output: f64,
        #[serde(default)]
        pub cache_read: f64,
        #[serde(default)]
        pub cache_write_5m: f64,
        #[serde(default)]
        pub cache_write_1h: f64,
    }
);

cfg!(
    /// `[ledger]`: token and cost view. User layer only; applied without restart.
    pub struct LedgerCfg {
        /// Show the US dollar estimate next to tokens.
        #[serde(default = "d_true")]
        pub show_usd: bool,
        /// One notification per day once the day's estimate passes this. Unset = off.
        #[serde(default)]
        pub daily_warn_usd: Option<f64>,
        /// Model name → price, on top of the built-in table.
        #[serde(default)]
        pub prices: BTreeMap<String, Price>,
    }
);
impl Default for LedgerCfg {
    fn default() -> Self {
        Self {
            show_usd: true,
            daily_warn_usd: None,
            prices: BTreeMap::new(),
        }
    }
}

cfg!(
    /// `[limits]`: plan limits. User layer only; applied without restart.
    pub struct LimitsCfg {
        /// Hold queued and workflow starts while the forecast says the plan limit is hit
        /// before it resets. A start by hand is never held; a thin history never holds.
        #[serde(default = "d_true")]
        pub hold_queue_on_forecast: bool,
    }
);
impl Default for LimitsCfg {
    fn default() -> Self {
        Self {
            hold_queue_on_forecast: true,
        }
    }
}

fn d_haiku() -> String {
    "haiku".into()
}
fn d_summary_budget() -> f64 {
    0.02
}
fn d_50() -> u32 {
    50
}
cfg!(
    /// `[diary]`: the opt-in session summariser. User layer only; applied without restart.
    pub struct DiaryCfg {
        #[serde(default = "d_haiku")]
        pub summary_model: String,
        /// Most US dollars one summary may spend.
        #[serde(default = "d_summary_budget")]
        pub summary_budget_usd: f64,
        #[serde(default = "d_50")]
        pub summary_max_per_day: u32,
    }
);
impl Default for DiaryCfg {
    fn default() -> Self {
        Self {
            summary_model: d_haiku(),
            summary_budget_usd: d_summary_budget(),
            summary_max_per_day: d_50(),
        }
    }
}
fn d_name_budget() -> f64 {
    0.01
}
fn d_100() -> u32 {
    100
}
cfg!(
    /// `[notes]`: where notes are mirrored as markdown files (docs/LANES.md). User layer only.
    #[derive(Default)]
    pub struct NotesCfg {
        /// Folder for one markdown file per note (absolute or `~/…`). Unset: no sync.
        #[serde(default)]
        pub sync_dir: Option<String>,
    }
);
cfg!(
    /// `[organize]`: AI names for sessions. User layer only; applied without restart.
    pub struct OrganizeCfg {
        /// Name sessions with a cheap model (costs money).
        #[serde(default)]
        pub naming: bool,
        /// Let the model suggest session groups (costs money; `neil organize`).
        #[serde(default)]
        pub suggest: bool,
        #[serde(default = "d_haiku")]
        pub model: String,
        /// Most US dollars one naming run may spend.
        #[serde(default = "d_name_budget")]
        pub budget_usd: f64,
        /// One shared cap: most cheap-model runs per day, naming and grouping together.
        #[serde(default = "d_100")]
        pub max_per_day: u32,
    }
);
impl Default for OrganizeCfg {
    fn default() -> Self {
        Self {
            naming: false,
            suggest: false,
            model: d_haiku(),
            budget_usd: d_name_budget(),
            max_per_day: d_100(),
        }
    }
}
fn d_120() -> u32 {
    120
}
cfg!(
    /// `[rail]`: what the session rail lists in its ACTIVE section; the rest sits in collapsed groups. User layer only; applied without restart.
    pub struct RailCfg {
        /// ACTIVE section on top, other sessions in collapsed counted groups. `false` = the older rail (groups open).
        #[serde(default = "d_true")]
        pub relevance: bool,
        /// A session that changed within this many minutes stays in ACTIVE (0 = only running ones).
        #[serde(default = "d_120")]
        pub recent_mins: u32,
        /// Pinned sessions always stay in ACTIVE.
        #[serde(default = "d_true")]
        pub pinned_active: bool,
        /// Muted or snoozed sessions may be in ACTIVE (else they go to their group unless they need you).
        #[serde(default)]
        pub muted_active: bool,
        /// How the collapsed groups under ACTIVE are split: `repo` (repo and user groups) or `status` (Idle / Done / Stale / Archived / Muted). The sidebar header and the palette switch it without restart; the last choice is remembered.
        #[serde(default = "d_group_by")]
        pub group_by: String,
    }
);
fn d_group_by() -> String {
    "repo".into()
}
pub const RAIL_GROUP_BY: [&str; 2] = ["repo", "status"];
impl Default for RailCfg {
    fn default() -> Self {
        Self {
            relevance: true,
            recent_mins: d_120(),
            pinned_active: true,
            muted_active: false,
            group_by: d_group_by(),
        }
    }
}
cfg!(
    /// `[shell]`: manual shell terminals of a session. User layer only; applied without restart.
    pub struct ShellCfg {
        /// Record the commands typed in a session's shell terminals (commands only, redacted,
        /// local database).
        #[serde(default = "d_true")]
        pub history: bool,
    }
);
impl Default for ShellCfg {
    fn default() -> Self {
        Self { history: true }
    }
}
/// Which modifier makes the go chords, the `Alt` class (`keys.go_modifier`). Linux only:
/// Windows and macOS always use `Alt` / Option.
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[derive(Copy, Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub enum GoModifier {
    /// `Alt` (the default everywhere).
    #[default]
    #[serde(rename = "alt")]
    Alt,
    /// Super, unless the desktop takes Super chords itself; then Neil keeps `Alt` and says so.
    #[serde(rename = "super")]
    Super,
    /// Super everywhere, no desktop check.
    #[serde(rename = "super!")]
    SuperForced,
}
cfg!(
    /// `[keys]`: how key chords are read. User layer only.
    #[derive(Default)]
    pub struct KeysCfg {
        /// Modifier of the go chords on Linux: `alt` (default), `super` (falls back to `alt`
        /// on a desktop that takes Super chords) or `super!` (Super, no check).
        #[serde(default)]
        pub go_modifier: GoModifier,
        /// The commit key: accepts a confirm and sends a field (`ctrl+s` when empty). Only a
        /// chord every terminal sends without the kitty protocol and no field uses:
        /// `ctrl+` one of `b f l o r s`, `alt+<letter>` or `f2`–`f9`; another keeps `ctrl+s`.
        #[serde(default, skip_serializing_if = "String::is_empty")]
        pub commit: String,
    }
);
cfg!(
    /// `[open]`: which browser opens the links Neil shows (pull requests, claude.ai pages).
    /// User layer only. `profiles.<p>.browser` and `global.browser` (an argv) still win.
    #[derive(Default)]
    pub struct OpenCfg {
        /// `""` / `system`: the OS opener; `chrome`: Google Chrome (with `chrome_profile`).
        #[serde(default)]
        pub browser: String,
        /// Chrome profile directory (`Default`, `Profile 2`) for `browser = "chrome"`.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        pub chrome_profile: Option<String>,
        /// Your own command, `{url}` marks the link (else it is appended). Wins over `browser`.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        pub browser_cmd: Option<Vec<String>>,
    }
);
cfg!(
    /// `[config_agent]`: the model "Configure with agent" (`neil config agent`) starts claude
    /// with. User layer only; applied without restart.
    pub struct ConfigAgentCfg {
        #[serde(default = "d_haiku")]
        pub model: String,
    }
);
impl Default for ConfigAgentCfg {
    fn default() -> Self {
        Self { model: d_haiku() }
    }
}
cfg!(
    /// `[allow_rules]`: Neil suggests an exact command after you answered yes to it in at
    /// least 3 sessions on at least 2 days; nothing is applied until it is listed here.
    pub struct AllowRulesCfg {
        /// Count answered asks and offer suggestions. Any layer can turn it off.
        #[serde(default = "d_true")]
        pub suggest: bool,
        /// Rules you accepted: given to new local claude sessions in `cwd` only.
        #[serde(default)]
        pub rule: Vec<AllowRule>,
    }
);
impl Default for AllowRulesCfg {
    fn default() -> Self {
        Self {
            suggest: true,
            rule: vec![],
        }
    }
}
cfg!(
    /// One exact read-only command in one working directory (`[[allow_rules.rule]]`).
    #[derive(Eq, Hash, PartialOrd, Ord)]
    pub struct AllowRule {
        /// The session's working directory (absolute), exactly as Neil starts it.
        pub cwd: String,
        /// The exact command (no wildcard, no shell syntax; read-only programs only).
        pub command: String,
    }
);
cfg!(
    pub struct WizardStep {
        pub ask: String,
        pub kind: String,
        #[serde(default)]
        pub from: Option<String>,
    }
);
cfg!(
    pub struct Wizard {
        pub id: String,
        pub key: String,
        /// The questions of the form, in order.
        #[serde(default)]
        pub steps: Vec<WizardStep>,
        pub run: String,
    }
);
cfg!(
    pub struct WriteCfg {
        pub shape: String,
        pub verify: String,
    }
);

cfg!(
    #[derive(Default)]
    pub struct Bridges {
        /// Removed: Slack now comes through Claude's own Slack connector. A leftover section
        /// is accepted and ignored so an older `neil.toml` still loads.
        #[serde(default, skip_serializing)]
        #[cfg_attr(feature = "schema", schemars(with = "Option<serde_json::Value>"))]
        pub slack: Option<toml::Value>,
        /// Removed with Slack threads; accepted and ignored, like `slack`.
        #[serde(default, skip_serializing)]
        #[cfg_attr(feature = "schema", schemars(with = "Option<serde_json::Value>"))]
        pub slack_threads: Option<toml::Value>,
    }
);

fn d_narro_bin() -> String {
    "narro".into()
}
fn d_viewport() -> String {
    "1280x800".into()
}
fn d_narro_timeout() -> u64 {
    120
}

cfg!(
    /// Browser checks through the local Narro CLI (`docs/NARRO.md`). Off unless `enabled`;
    /// targets must be on `allowed_hosts` (empty ⇒ none). Runs only on an explicit user
    /// action in the local window.
    pub struct Narro {
        #[serde(default)]
        pub enabled: bool,
        /// The `narro` executable (fixed by the first layer that sets it).
        #[serde(default = "d_narro_bin")]
        pub bin: String,
        /// Hosts a check may open: exact names or `*.suffix`; plain http only for localhost.
        #[serde(default)]
        pub allowed_hosts: Vec<String>,
        /// Browser viewport `WxH`.
        #[serde(default = "d_viewport")]
        pub viewport: String,
        /// Per Narro command.
        #[serde(default = "d_narro_timeout")]
        pub timeout_secs: u64,
    }
);
cfg!(
    #[derive(Default)]
    pub struct Integrations {
        #[serde(default)]
        pub narro: Option<Narro>,
    }
);

cfg!(
    /// One Claude login. Everything a spawned `claude` process of this profile sees that
    /// differs from another profile lives here. Identity fields (`claude_bin`,
    /// `claude_config_dir`, `home`, `data_dir`) are fixed by the layer that introduces the
    /// profile; allowlists only narrow in later layers (see `narrow.rs`).
    #[derive(Default)]
    pub struct Profile {
        /// Shown in the top bar and palette; defaults to the profile name.
        #[serde(default)]
        pub label: String,
        /// Program for this profile (default: `global.claude_bin`).
        #[serde(default)]
        pub claude_bin: Option<String>,
        /// `CLAUDE_CONFIG_DIR` for this profile's processes (absolute or `~/…`).
        #[serde(default)]
        pub claude_config_dir: Option<String>,
        /// `GH_CONFIG_DIR` for the `gh` calls of this profile's cloud discovery (absolute or
        /// `~/…`): another GitHub login. Unset: the one login `gh` has by default.
        #[serde(default)]
        pub gh_config_dir: Option<String>,
        /// `cloud_discovery`: repositories (`owner/*` or `owner/name`) whose cloud sessions
        /// belong to this profile. Unset: no scope.
        #[serde(default)]
        pub cloud_scope: Option<Vec<String>>,
        /// opencode program for this profile (default: `global.opencode_bin`).
        #[serde(default)]
        pub opencode_bin: Option<String>,
        /// Programs of `[[agent]]` table agents for this profile (`agent_bin = { codex =
        /// "/opt/codex" }`): beats the entry's `bin`. Not for claude or opencode (their own
        /// `*_bin`). Fixed by the introducing layer.
        #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
        pub agent_bin: BTreeMap<String, String>,
        /// Agent of a new session unless the spawn says otherwise (`claude` | `opencode`;
        /// default `claude`). Fixed by the introducing layer.
        #[serde(default)]
        pub default_agent: Option<crate::local::Agent>,
        /// `HOME` override for this profile's processes (absolute or `~/…`).
        #[serde(default)]
        pub home: Option<String>,
        /// Directory for this profile's own files (UI preferences). The session database
        /// stays in `global.data_dir` so one window sees every profile.
        #[serde(default)]
        pub data_dir: Option<String>,
        /// Environment for spawns of this profile (default: `global.default_environment`).
        #[serde(default)]
        pub default_environment: Option<String>,
        /// `[[environments]]` ids this profile may use. Absent ⇒ all.
        #[serde(default)]
        pub environments: Option<Vec<String>>,
        /// Repos this profile may spawn on (and the wizard offers): `owner/name` or
        /// `owner/*`, each with `!` in front to exclude (an exclude wins; only excludes ⇒ all
        /// the others). Absent ⇒ all; empty ⇒ none.
        #[serde(default)]
        pub repos: Option<Vec<String>>,
        /// Working directories for spawned processes; the first is used.
        #[serde(default)]
        pub work_dirs: Vec<String>,
        /// Bridges that may carry this profile's notifications (`os`, `slack`).
        /// Absent ⇒ all configured bridges.
        #[serde(default)]
        pub notify: Option<Vec<String>>,
        /// Browser checks (`[integrations.narro]`) for this profile's sessions: only these
        /// of the global `allowed_hosts`. Absent ⇒ the global list; `[]` ⇒ no checks.
        #[serde(default)]
        pub narro_hosts: Option<Vec<String>>,
        /// Where this profile's sessions run unless the spawn says otherwise (`cloud` |
        /// `local`; default `cloud`). Fixed by the introducing layer.
        #[serde(default)]
        pub default_location: Option<crate::local::Location>,
        /// Claude Code's permission mode for this profile's *local* sessions
        /// (`default` | `acceptEdits` | `plan` | `bypassPermissions`; default `default`).
        /// A later layer can only make it stricter. See docs/LOCAL.md for the risk.
        #[serde(default)]
        pub permission_mode: Option<crate::local::PermissionMode>,
        /// Extra variables of Neil's own environment granted to this profile's *local*
        /// sessions (e.g. `GOPATH`, `AWS_PROFILE`), on top of the inherited allowlist.
        /// Never login-bearing or reserved names. Later layers only narrow it.
        #[serde(default)]
        pub local_env: Vec<String>,
        /// Summarise this profile's finished sessions into the diary (`[diary]`; costs
        /// money). Absent ⇒ off.
        #[serde(default)]
        pub summarise: Option<bool>,
        /// Browser (argv list, no shell) for the links of this login: claude.ai pages and
        /// pull requests. `{url}` is replaced, else the URL is appended. Unset: the
        /// global one, else the OS default. Fixed by the introducing layer.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        pub browser: Option<Vec<String>>,
    }
);

fn d_keep() -> u32 {
    7
}

cfg!(
    /// Automatic database backups while the app runs (`neil backup` works without it).
    pub struct BackupCfg {
        /// Where rotated backups go (absolute or `~/…`). Default: `<data_dir>/backups`.
        #[serde(default)]
        pub dir: Option<String>,
        /// Backups kept by rotation (oldest removed first), at least 1.
        #[serde(default = "d_keep")]
        pub keep: u32,
        /// Seconds between automatic backups; 0 = off.
        #[serde(default)]
        pub interval_secs: u64,
    }
);
impl Default for BackupCfg {
    fn default() -> Self {
        Self {
            dir: None,
            keep: d_keep(),
            interval_secs: 0,
        }
    }
}

cfg!(
    /// One coding agent (`[[agent]]`, docs/AGENTS.md): overrides a built-in agent (`opencode`,
    /// `codex`, `gemini`, `aider`) field by field, or adds a new one. Your own config only.
    #[derive(Default)]
    pub struct AgentEntry {
        /// The agent's name: a built-in to override, or a new one (`[a-z][a-z0-9_-]*`).
        pub name: String,
        /// Shown in the picker and Details.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        pub label: Option<String>,
        /// The program (a path, or a name on `PATH`).
        #[serde(default, skip_serializing_if = "Option::is_none")]
        pub bin: Option<String>,
        /// Arguments before the prompt, on every start.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        pub args: Option<Vec<String>>,
        /// Where the first prompt goes: `arg`, `flag:<flag>`, `type` or `none`.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        pub prompt: Option<String>,
        /// Arguments of a resume start (in the old folder); `[]` = cannot resume.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        pub resume: Option<Vec<String>>,
        /// Arguments of a resume start of one known session, with `{id}` (once) for the
        /// agent's own session id; used instead of `resume` when Neil learned the id.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        pub resume_id: Option<Vec<String>>,
        /// Token usage source: `codex`, `gemini` (the agent writes that format's session
        /// files) or `none` (Details show `—`).
        #[serde(default, skip_serializing_if = "Option::is_none")]
        pub usage: Option<String>,
    }
);

cfg!(
    /// One saved command (`[[command]]`, docs/WATCHES.md): started from the `!` palette as a
    /// service row, its output read by a parser. Your own config only; Neil never writes it
    /// into a repository.
    #[derive(Default)]
    pub struct CommandEntry {
        /// Shown in the palette; unique per project (and among the global ones).
        pub name: String,
        /// The program and its arguments. No shell runs unless you write `sh -c`.
        pub argv: Vec<String>,
        /// A project name, or an `owner/name` repository; none: every project.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        pub project: Option<String>,
        /// The folder it runs in (`~/` allowed); none: the project's first repository checkout.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        pub cwd: Option<String>,
        /// `watch` (runs until stopped) or `once` (one run; a non-zero exit needs you).
        #[serde(default, skip_serializing_if = "Option::is_none")]
        pub kind: Option<String>,
        /// `auto`, `kubectl-pods`, `kubectl-rollout`, `docker-ps`, `rules` or `none`.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        pub parser: Option<String>,
        /// Regular expressions: a matching line means all is well.
        #[serde(default, skip_serializing_if = "Vec::is_empty")]
        pub ok: Vec<String>,
        /// Regular expressions: a matching line means it failed (needs you).
        #[serde(default, skip_serializing_if = "Vec::is_empty")]
        pub fail: Vec<String>,
        /// `once` only: run it again this long after the last run ended (`"10s"`, `"2m"`,
        /// `"1h"`; at least 5 seconds).
        #[serde(default, skip_serializing_if = "Option::is_none")]
        pub every: Option<String>,
        /// `true` (default): notify when it needs you. `false`: never. `"fail"`: only when it
        /// failed.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        pub notify: Option<CommandNotify>,
    }
);

cfg!(
    /// One Claude Code project you declare (`[[project]]`, docs/PROJECTS.md): a name, the link
    /// of its page on claude.ai/code, and the repositories and folders that belong to it.
    /// Sessions of those repositories or folders group under it in the Left column. Neil
    /// cannot list or read Claude Code projects and never reads a token, so this is a link
    /// you wrote yourself. Your own config only.
    #[derive(Default)]
    pub struct ProjectEntry {
        /// Shown in the Left column and the palette; unique (ignoring case).
        pub name: String,
        /// The project's page: `https://claude.ai/code/<id>` (https and host claude.ai only).
        pub url: String,
        /// Repositories of the project: `owner/name`.
        #[serde(default, skip_serializing_if = "Vec::is_empty")]
        pub repos: Vec<String>,
        /// Folders of the project (`~/` allowed): a session working inside one belongs to it.
        #[serde(default, skip_serializing_if = "Vec::is_empty")]
        pub dirs: Vec<String>,
    }
);

/// The `notify` setting of a saved command: `true`, `false` or `"fail"`.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[serde(untagged)]
pub enum CommandNotify {
    Flag(bool),
    Word(String),
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[serde(deny_unknown_fields, default)]
pub struct Config {
    /// Programs, data folder and session limits (`[global]`).
    pub global: Global,
    /// Status colours (`[light]`).
    pub light: LightCfg,
    /// Timers and limits for watching sessions (`[thresholds]`).
    pub thresholds: Thresholds,
    /// What the stage layout reads (`[ui]`).
    pub ui: UiCfg,
    /// How much history is kept (`[retention]`).
    pub retention: RetentionCfg,
    /// Session grants (`[grants]`).
    pub grants: GrantsCfg,
    /// Personal marks on sessions (`[overlay]`).
    pub overlay: OverlayCfg,
    /// Instructions added to sessions (`[prompts]`).
    pub prompts: Prompts,
    /// Places sessions run in (`[[environments]]`).
    pub environments: Vec<Environment>,
    /// Repositories offered for new sessions (`[[repos]]`).
    pub repos: Vec<Repo>,
    /// Outside feeds Neil reads, such as pull requests (`[[source]]`, docs/CONFIG.md).
    pub source: Vec<Source>,
    /// Things outside Neil to watch: GitHub repositories or a Claude connector (`[[subscription]]`, docs/SUBSCRIPTIONS.md).
    pub subscription: Vec<super::subscription::Subscription>,
    /// Session state rules (`[[state]]`); replaces the built-in set.
    pub state: Vec<StateRule>,
    /// Pull request flows by name (`[flow.<n>]`).
    pub flow: BTreeMap<String, Flow>,
    /// Rules for when a session needs you (`[[attention]]`).
    pub attention: Vec<Attention>,
    /// Saved lists of sessions (`[[queue]]`).
    pub queue: Vec<Queue>,
    /// Groupings of the fleet list by name (`[group.<id>]`).
    pub group: BTreeMap<String, Group>,
    /// Read-only web page and remote control (`[surface.web]`, `[surface.remote]`).
    pub surface: Surfaces,
    /// Tabs of the web page (`[[web.view]]`).
    pub web: WebCfg,
    /// Your own keys for actions (`[[bind]]`).
    pub bind: Vec<Bind>,
    /// How key chords are read (`[keys]`).
    pub keys: KeysCfg,
    /// Which browser opens links (`[open]`, docs/CONFIG.md). User config only.
    pub open: OpenCfg,
    /// Your own "new session" forms (`[[wizard]]`).
    pub wizard: Vec<Wizard>,
    /// Kinds of text Neil may type into a session (`[write.<n>]`).
    pub write: BTreeMap<String, WriteCfg>,
    /// Removed bridges; accepted and ignored so older files still load.
    pub bridges: Bridges,
    /// Optional integrations (`[integrations.narro]`).
    pub integrations: Integrations,
    /// Claude logins by name (`[profiles.<p>]`, docs/PROFILES.md).
    pub profiles: BTreeMap<String, Profile>,
    pub backup: Option<BackupCfg>,
    pub update: UpdateCfg,
    pub notify: NotifyCfg,
    pub ledger: LedgerCfg,
    pub limits: LimitsCfg,
    pub diary: DiaryCfg,
    pub organize: OrganizeCfg,
    pub notes: NotesCfg,
    pub rail: RailCfg,
    pub shell: ShellCfg,
    pub config_agent: ConfigAgentCfg,
    /// Exact read-only commands new local sessions may run without asking
    /// (`[allow_rules]`, docs/CONFIG.md). Your own config only.
    pub allow_rules: AllowRulesCfg,
    /// Coding agents: overrides of the built-ins and new ones (`[[agent]]`, docs/AGENTS.md).
    /// Your own config only.
    pub agent: Vec<AgentEntry>,
    /// Saved commands for the `!` palette (`[[command]]`, docs/WATCHES.md). Your own config
    /// only.
    pub command: Vec<CommandEntry>,
    /// Claude Code projects you declared (`[[project]]`, docs/PROJECTS.md). Your own config
    /// only.
    pub project: Vec<ProjectEntry>,
    /// The review loop of your own pull requests (`[review_loop]`). Your own config only.
    pub review_loop: super::review_loop::ReviewLoopCfg,
    /// The mention inbox (`[mentions]`). Your own config only.
    pub mentions: super::mentions::MentionsCfg,
    /// Focus mode (`[focus]`).
    pub focus: super::focus::FocusCfg,
}

/// Event kinds a native notification can announce (`[notify.kinds.<kind>]`).
pub const NOTIFY_KINDS: [&str; 16] = [
    "question_waiting",
    "session_done",
    "session_failed",
    "ci_failed",
    "review_comment",
    "workflow_done",
    "subscription",
    "budget_warn",
    "limit_warn",
    "limit_hit",
    "limit_reset",
    "review_loop",
    "mention",
    "reminder",
    "digest",
    "test",
];
pub const NOTIFY_URGENCIES: [&str; 3] = ["low", "normal", "critical"];

cfg!(
    /// `[notify.quiet]`: no notifications between `start` and `end` (local `HH:MM`, may wrap
    /// midnight). Both empty = no quiet hours.
    #[derive(Default)]
    pub struct NotifyQuiet {
        #[serde(default)]
        pub start: String,
        #[serde(default)]
        pub end: String,
        /// Offset from UTC in minutes for the quiet window. Unset = system local time.
        #[serde(default)]
        pub utc_offset_minutes: Option<i32>,
        /// `critical` notifications still pass during quiet hours.
        #[serde(default)]
        pub allow_critical: bool,
    }
);
cfg!(
    /// `[notify.kinds.<kind>]`: per-kind overrides of the `[notify]` defaults.
    #[derive(Default)]
    pub struct NotifyKind {
        #[serde(default)]
        pub enabled: Option<bool>,
        #[serde(default)]
        pub sound: Option<bool>,
        #[serde(default)]
        pub sound_name: Option<String>,
        #[serde(default)]
        pub sound_file: Option<String>,
        #[serde(default)]
        pub urgency: Option<String>,
    }
);
fn d_dedupe() -> u64 {
    60
}
fn d_per_min() -> u32 {
    6
}
fn d_normal() -> String {
    "normal".into()
}
cfg!(
    /// `[notify]`: native OS notifications (see docs/NOTIFICATIONS.md).
    pub struct NotifyCfg {
        #[serde(default = "d_true")]
        pub enabled: bool,
        /// Stay silent while the neil window has focus.
        #[serde(default = "d_true")]
        pub only_when_unfocused: bool,
        /// The same (kind, session) is shown at most once per this many seconds. 0 = off.
        #[serde(default = "d_dedupe")]
        pub dedupe_secs: u64,
        /// Hard cap on notifications per minute across all kinds. 0 = unlimited.
        #[serde(default = "d_per_min")]
        pub max_per_minute: u32,
        #[serde(default = "d_normal")]
        pub urgency: String,
        #[serde(default = "d_true")]
        pub sound: bool,
        /// OS sound name (empty = the OS default notification sound).
        #[serde(default)]
        pub sound_name: String,
        /// Custom sound file (absolute path; wav/ogg/mp3 as far as the OS player takes it).
        #[serde(default)]
        pub sound_file: String,
        #[serde(default)]
        pub quiet: NotifyQuiet,
        /// Per-kind overrides, keyed by event kind (`question_waiting`, `ci_failed`, ...).
        #[serde(default)]
        pub kinds: BTreeMap<String, NotifyKind>,
        /// Attention-rule name → kind, for rules the built-in name matching gets wrong.
        #[serde(default)]
        pub rules: BTreeMap<String, String>,
        /// Repositories (`owner/name`) whose sessions never raise a native notification.
        #[serde(default)]
        pub mute_repos: Vec<String>,
        /// Session ids that never raise a native notification.
        #[serde(default)]
        pub mute_sessions: Vec<String>,
    }
);
impl Default for NotifyCfg {
    fn default() -> Self {
        Self {
            enabled: true,
            only_when_unfocused: true,
            dedupe_secs: d_dedupe(),
            max_per_minute: d_per_min(),
            urgency: d_normal(),
            sound: true,
            sound_name: String::new(),
            sound_file: String::new(),
            quiet: NotifyQuiet::default(),
            kinds: BTreeMap::new(),
            rules: BTreeMap::new(),
            mute_repos: Vec::new(),
            mute_sessions: Vec::new(),
        }
    }
}

#[cfg(test)]
mod instance_tests {
    use super::*;

    #[test]
    fn names_are_directory_safe() {
        for ok in ["a", "work", "w-1_x", "0a"] {
            assert!(valid_instance_name(ok), "{ok}");
        }
        for bad in ["", "-a", "_a", "A", "a/b", "..", "a b", &"x".repeat(33)] {
            assert!(!valid_instance_name(bad), "{bad}");
        }
    }

    #[test]
    fn instance_dir_is_idempotent_and_distinct() {
        let a = instance_dir("~/.local/share/neil", "a");
        assert_eq!(a, "~/.local/share/neil/instances/a");
        assert_eq!(instance_dir(&a, "a"), a);
        assert_ne!(a, instance_dir("~/.local/share/neil", "b"));
        assert_eq!(instance_dir("/d/", "a"), "/d/instances/a");
    }

    #[test]
    fn no_instance_changes_nothing() {
        // unit tests never name an instance
        assert_eq!(instance(), None);
        assert_eq!(d_data_dir(), "~/.local/share/neil");
        assert_eq!(default_web_port(), 7341);
    }
}
