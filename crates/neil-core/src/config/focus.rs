//! `[focus]`: focus mode (docs/research/round-3-plan.md §2.6). Display and notify timing only.
use serde::{Deserialize, Serialize};

pub const DEFAULT_MINUTES: u32 = 45;

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[serde(deny_unknown_fields, default)]
pub struct FocusCfg {
    /// Length of `focus` without a number, in minutes.
    pub default_minutes: u32,
}

impl Default for FocusCfg {
    fn default() -> Self {
        Self {
            default_minutes: DEFAULT_MINUTES,
        }
    }
}
