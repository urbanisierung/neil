//! `[mentions]`: the mention inbox (docs/research/round-3-plan.md). Your own config only
//! (H29). Off by default; with `enabled = false` Neil starts no run.
use serde::{Deserialize, Serialize};

/// Lowest `every_secs` (each poll is one model run).
pub const MIN_EVERY_SECS: u64 = 60;
pub const DEFAULT_EVERY_SECS: u64 = 300;
pub const DEFAULT_MAX_RUNS: u32 = 48;

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[serde(deny_unknown_fields, default)]
pub struct MentionsCfg {
    /// Poll for mentions at all.
    pub enabled: bool,
    /// Your Slack user id; a result counts only when its text holds `<@id>` literally.
    pub user_id: String,
    /// Your handle, the other literal that counts (for example `@alex`).
    pub handle: String,
    /// Seconds between polls.
    pub every_secs: u64,
    /// Most runs per day (a cap you see on the row).
    pub max_runs_per_day: u32,
}

impl Default for MentionsCfg {
    fn default() -> Self {
        Self {
            enabled: false,
            user_id: String::new(),
            handle: String::new(),
            every_secs: DEFAULT_EVERY_SECS,
            max_runs_per_day: DEFAULT_MAX_RUNS,
        }
    }
}
