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
        #[serde(default = "d_env")]
        pub default_environment: String,
    }
);
impl Default for Global {
    fn default() -> Self {
        Self {
            data_dir: d_data_dir(),
            max_concurrent_sessions: d_max(),
            claude_bin: d_claude(),
            default_environment: d_env(),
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
cfg!(
    #[derive(Default)]
    pub struct Bridges {
        #[serde(default)]
        pub slack: Option<Slack>,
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
}
