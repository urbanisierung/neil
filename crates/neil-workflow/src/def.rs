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
    Cron {
        cron: String,
        /// `+02:00`; default: the machine's local offset (UTC if it cannot be read).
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
