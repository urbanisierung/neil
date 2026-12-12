//! Workflow file schema (TOML). Parsing only; semantic checks live in `validate`.
use serde::Deserialize;
use std::collections::BTreeMap;

#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[derive(Clone, Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Workflow {
    /// Unique workflow name, `[a-z0-9][a-z0-9-]*`.
    pub name: String,
    /// One line shown in the palette and `neil wf list`.
    #[serde(default)]
    pub description: String,
    /// `[inputs.<name>]`: values a run takes, used as `${{ inputs.<name> }}`.
    #[serde(default)]
    pub inputs: BTreeMap<String, InputDef>,
    /// `[[trigger]]`: what starts a run besides the palette; none = manual only.
    #[serde(default, rename = "trigger")]
    pub triggers: Vec<Trigger>,
    /// Time-based runs (see `schedule`); validated at load.
    pub schedule: Option<Schedule>,
    /// Defaults for every step.
    #[serde(default)]
    pub defaults: Defaults,
    /// `[[step]]`: the steps, run in order.
    #[serde(rename = "step")]
    pub steps: Vec<Step>,
}

#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[derive(Clone, Debug, Default, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct InputDef {
    /// What the input is, for people.
    #[serde(default)]
    pub description: String,
    /// A run without this input is refused.
    #[serde(default)]
    pub required: bool,
    /// Value when the run gives none.
    pub default: Option<String>,
}

#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[derive(Clone, Debug, Deserialize, PartialEq)]
#[serde(tag = "kind", rename_all = "snake_case", deny_unknown_fields)]
pub enum Trigger {
    /// Palette or `neil wf run` only (always allowed).
    Manual,
    /// Replaced by `[schedule]`; still parsed so validation can say so.
    Cron {
        /// Removed: use `[schedule] cron`.
        cron: String,
        /// Removed: use `[schedule] timezone`.
        utc_offset: Option<String>,
    },
    /// A Neil event, e.g. `pr.checks_failed`.
    Event {
        /// Event kind, e.g. `session.exited`, `pr.checks_failed`, `pr.commented`.
        event: String,
        /// CEL filter over `event`.
        #[serde(rename = "if")]
        cond: Option<String>,
        /// Input name to a template over `event`, e.g. `{ pr = "${{ event.pr }}" }`.
        #[serde(default)]
        inputs: BTreeMap<String, String>,
    },
}

fn yes() -> bool {
    true
}

/// `[schedule]`: exactly one of `cron` (with `timezone`) or `every`.
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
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
    /// Civil date or date-time in `timezone`: no run at or after `end`.
    pub end: Option<String>,
    /// `false` keeps the schedule but fires nothing.
    #[serde(default = "yes")]
    pub enabled: bool,
    /// Name of the machine this schedule runs on; recommended when a step has `where = "cloud"`.
    /// Adds a fixed 0-90 s delay per host, so two machines sharing the file do not start
    /// the same cloud session together.
    pub host: Option<String>,
    /// Random delay in `[0, jitter)`, fixed per slot so every process agrees.
    pub jitter: Option<String>,
    /// What a slot missed while Neil was not running does.
    #[serde(default)]
    pub missed: Missed,
    /// What a slot that comes during a run does.
    #[serde(default)]
    pub overlap: Overlap,
    /// Whole-run limit; the run fails when it is exceeded.
    pub max_runtime: Option<String>,
    /// Literal input values (no templates).
    #[serde(default)]
    pub inputs: BTreeMap<String, String>,
}

/// What a slot that passed while neil was not running (or asleep) does.
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[derive(Clone, Copy, Debug, Default, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "kebab-case")]
pub enum Missed {
    #[default]
    Skip,
    /// One catch-up run on wake / start, however many slots passed.
    RunOnce,
}

/// A slot that comes while the previous run still runs.
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[derive(Clone, Copy, Debug, Default, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "kebab-case")]
pub enum Overlap {
    #[default]
    Skip,
    /// Remember one run and start it when the current one ends.
    Queue,
}

#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[derive(Clone, Debug, Default, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Defaults {
    /// Time limit of each step that sets none (`30m`).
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
