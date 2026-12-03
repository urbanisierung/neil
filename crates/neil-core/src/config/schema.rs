use crate::{ids::RepoSlug, light::Light};
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;

macro_rules! cfg {
    ($(#[$m:meta])* pub struct $n:ident { $($body:tt)* }) => {
        $(#[$m])*
        #[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
        #[serde(deny_unknown_fields)]
        pub struct $n { $($body)* }
    };
}

fn d_data_dir() -> String {
    "~/.local/share/neil".into()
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
fn d_env() -> String {
    "default".into()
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

cfg!(
    pub struct Global {
        #[serde(default = "d_data_dir")]
        pub data_dir: String,
        #[serde(default = "d_max")]
        pub max_concurrent_sessions: u32,
        #[serde(default = "d_claude")]
        pub claude_bin: String,
        /// The opencode program (sessions with `agent = opencode`). User config only.
        #[serde(default = "d_opencode")]
        pub opencode_bin: String,
        #[serde(default = "d_env")]
        pub default_environment: String,
        /// Profile used when neither `--profile` nor `NEIL_PROFILE` names one. Required as
        /// soon as more than one `[profiles.*]` exists.
        #[serde(default)]
        pub default_profile: String,
    }
);
impl Default for Global {
    fn default() -> Self {
        Self {
            data_dir: d_data_dir(),
            max_concurrent_sessions: d_max(),
            claude_bin: d_claude(),
            opencode_bin: d_opencode(),
            default_environment: d_env(),
            default_profile: String::new(),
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
    }
);

cfg!(
    pub struct Repo {
        pub slug: RepoSlug,
        #[serde(default = "d_env")]
        pub environment: String,
        #[serde(default, rename = "match")]
        pub match_globs: Vec<String>,
        #[serde(default)]
        pub prompt: String,
        #[serde(default = "d_policy")]
        pub policy: String,
        #[serde(default)]
        pub review_flow: Option<ReviewFlow>,
        /// Local checkout of this repository on this machine (absolute or `~/…`). Sessions
        /// on it, cloud and local, start there.
        #[serde(default)]
        pub path: Option<String>,
    }
);

cfg!(
    pub struct Source {
        pub id: String,
        pub kind: String,
        #[serde(default = "d_60")]
        pub every_secs: u64,
    }
);
fn d_60() -> u64 {
    60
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
        #[serde(default)]
        pub web: Surface,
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
        #[serde(default)]
        pub view: Vec<WebView>,
    }
);

cfg!(
    pub struct Bind {
        pub key: String,
        pub action: String,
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
    pub struct Slack {
        #[serde(default)]
        pub enabled: bool,
        #[serde(default)]
        pub mode: String,
        #[serde(default)]
        pub channel: String,
        /// Slack user ids whose inbound replies are accepted. Empty ⇒ all inbound denied.
        #[serde(default)]
        pub allowed_user_ids: Vec<String>,
    }
);
fn d_slack_credential() -> String {
    "keychain:slack-user".into()
}
fn d_slack_poll() -> u32 {
    60
}
fn d_slack_lookback() -> u32 {
    72
}

cfg!(
    /// Follow Slack threads where Claude (the Claude Slack app) is mentioned or replying.
    /// Polls the Slack Web API; no public webhook. The token lives in the OS keychain or
    /// an environment variable named by `credential`, never in config.
    pub struct SlackThreads {
        #[serde(default)]
        pub enabled: bool,
        /// Slack user id of the Claude app's bot user (`U…`). Needed for auto-discovery
        /// and for @-mentioning Claude in follow-ups.
        #[serde(default)]
        pub claude_user_id: String,
        /// Channel ids (`C…`/`G…`) scanned for threads Claude replied in. Empty ⇒ links only.
        #[serde(default)]
        pub channels: Vec<String>,
        /// `keychain:<name>` or `env:<VAR>`; a non-default profile appends `.<profile>`
        /// (keychain) or `_<PROFILE>` (env).
        #[serde(default = "d_slack_credential")]
        pub credential: String,
        #[serde(default = "d_slack_poll")]
        pub poll_secs: u32,
        /// How far back auto-discovery looks for thread roots.
        #[serde(default = "d_slack_lookback")]
        pub lookback_hours: u32,
        /// Workspace host for "open in Slack" links, e.g. `acme.slack.com`.
        #[serde(default)]
        pub workspace_host: String,
    }
);
impl Default for SlackThreads {
    fn default() -> Self {
        Self {
            enabled: false,
            claude_user_id: String::new(),
            channels: vec![],
            credential: d_slack_credential(),
            poll_secs: d_slack_poll(),
            lookback_hours: d_slack_lookback(),
            workspace_host: String::new(),
        }
    }
}

cfg!(
    #[derive(Default)]
    pub struct Bridges {
        #[serde(default)]
        pub slack: Option<Slack>,
        #[serde(default)]
        pub slack_threads: Option<SlackThreads>,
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
        /// opencode program for this profile (default: `global.opencode_bin`).
        #[serde(default)]
        pub opencode_bin: Option<String>,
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
        /// Repo slugs this profile may spawn on (and the wizard offers). Absent ⇒ all.
        #[serde(default)]
        pub repos: Option<Vec<RepoSlug>>,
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

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields, default)]
pub struct Config {
    pub global: Global,
    pub light: LightCfg,
    pub thresholds: Thresholds,
    pub overlay: OverlayCfg,
    pub prompts: Prompts,
    pub environments: Vec<Environment>,
    pub repos: Vec<Repo>,
    pub source: Vec<Source>,
    pub state: Vec<StateRule>,
    pub flow: BTreeMap<String, Flow>,
    pub attention: Vec<Attention>,
    pub queue: Vec<Queue>,
    pub group: BTreeMap<String, Group>,
    pub surface: Surfaces,
    pub web: WebCfg,
    pub bind: Vec<Bind>,
    pub wizard: Vec<Wizard>,
    pub write: BTreeMap<String, WriteCfg>,
    pub bridges: Bridges,
    pub integrations: Integrations,
    pub profiles: BTreeMap<String, Profile>,
    pub backup: Option<BackupCfg>,
    pub update: UpdateCfg,
    pub notify: NotifyCfg,
}

/// Event kinds a native notification can announce (`[notify.kinds.<kind>]`).
pub const NOTIFY_KINDS: [&str; 8] = [
    "question_waiting",
    "session_done",
    "session_failed",
    "ci_failed",
    "review_comment",
    "workflow_done",
    "slack_reply",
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
        #[serde(default)]
        pub kinds: BTreeMap<String, NotifyKind>,
        /// Attention-rule name → kind, for rules the built-in name matching gets wrong.
        #[serde(default)]
        pub rules: BTreeMap<String, String>,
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
        }
    }
}
