//! Workflow file schema (TOML). Parsing only; semantic checks live in `validate`.
use serde::Deserialize;
use std::collections::BTreeMap;

#[derive(Clone, Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Workflow {
    pub name: String,
    #[serde(default)]
    pub description: String,
    #[serde(default)]
    pub inputs: BTreeMap<String, InputDef>,
    #[serde(default, rename = "trigger")]
    pub triggers: Vec<Trigger>,
    /// Time-based runs (see `schedule`); validated at load.
    pub schedule: Option<Schedule>,
    #[serde(default)]
    pub defaults: Defaults,
    #[serde(rename = "step")]
    pub steps: Vec<Step>,
}

#[derive(Clone, Debug, Default, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct InputDef {
    #[serde(default)]
    pub description: String,
    #[serde(default)]
    pub required: bool,
    pub default: Option<String>,
}

#[derive(Clone, Debug, Deserialize, PartialEq)]
#[serde(tag = "kind", rename_all = "snake_case", deny_unknown_fields)]
pub enum Trigger {
    Manual,
    /// Replaced by `[schedule]`; still parsed so validation can say so.
    Cron {
        cron: String,
        utc_offset: Option<String>,
    },
    Event {
        event: String,
        #[serde(rename = "if")]
        cond: Option<String>,
        #[serde(default)]
        inputs: BTreeMap<String, String>,
    },
}

fn yes() -> bool {
    true
}

/// `[schedule]`: exactly one of `cron` (with `timezone`) or `every`.
#[derive(Clone, Debug, Deserialize, PartialEq)]
#[serde(deny_unknown_fields)]
pub struct Schedule {
    /// Five fields, `m h dom mon dow`, in `timezone`.
    pub cron: Option<String>,
    /// Fixed interval (`15m`, `6h`), anchored at `start` (else the Unix epoch).
    pub every: Option<String>,
    /// IANA name (`Europe/Berlin`, `UTC`); required with `cron`, `start` or `end`.
    pub timezone: Option<String>,
    /// Profile every scheduled run uses; required (no implicit default).
    pub profile: Option<String>,
    /// Civil date or date-time in `timezone`: no run before `start`, none at or after `end`.
    pub start: Option<String>,
    pub end: Option<String>,
    #[serde(default = "yes")]
    pub enabled: bool,
    /// Random delay in `[0, jitter)`, fixed per slot so every process agrees.
    pub jitter: Option<String>,
    #[serde(default)]
    pub missed: Missed,
    #[serde(default)]
    pub overlap: Overlap,
    /// Whole-run limit; the run fails when it is exceeded.
    pub max_runtime: Option<String>,
    /// Literal input values (no templates).
    #[serde(default)]
    pub inputs: BTreeMap<String, String>,
}

/// What a slot that passed while neil was not running (or asleep) does.
#[derive(Clone, Copy, Debug, Default, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "kebab-case")]
pub enum Missed {
    #[default]
    Skip,
    /// One catch-up run on wake / start, however many slots passed.
    RunOnce,
}

/// A slot that comes while the previous run still runs.
#[derive(Clone, Copy, Debug, Default, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "kebab-case")]
pub enum Overlap {
    #[default]
    Skip,
    /// Remember one run and start it when the current one ends.
    Queue,
}

#[derive(Clone, Debug, Default, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Defaults {
    pub timeout: Option<String>,
}

/// One step. Kind-specific fields stay in `params`; the kind parses them itself.
#[derive(Clone, Debug, Deserialize)]
pub struct Step {
    pub id: String,
    pub kind: String,
    #[serde(rename = "if")]
    pub cond: Option<String>,
    pub timeout: Option<String>,
    #[serde(default)]
    pub retries: u32,
    pub backoff: Option<String>,
    #[serde(default)]
    pub continue_on_error: bool,
    #[serde(flatten)]
    pub params: toml::Table,
}

impl Workflow {
    pub fn parse(src: &str) -> Result<Self, String> {
        toml::from_str(src).map_err(|e| e.to_string())
    }
    pub fn needs_inputs(&self) -> bool {
        self.inputs
            .values()
            .any(|i| i.required && i.default.is_none())
    }
}
