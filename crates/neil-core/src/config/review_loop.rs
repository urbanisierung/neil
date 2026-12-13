//! `[review_loop]`: the review loop of own pull requests (docs/research/round-3-plan.md).
//! Your own config only (H29): a repo `neil.toml` cannot set it. Off by default; with
//! `enabled = false` Neil makes no call for it.
use serde::{Deserialize, Serialize};

/// Default and lowest `max_rounds`.
pub const DEFAULT_MAX_ROUNDS: u32 = 3;

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[serde(deny_unknown_fields, default)]
pub struct ReviewLoopCfg {
    /// Run review loops at all.
    pub enabled: bool,
    /// Logins that count as review bots (matched with the `Bot` type from `gh` JSON only).
    pub bot_logins: Vec<String>,
    /// Copilot rounds per PR; at the cap the loop stops in `capped`.
    pub max_rounds: u32,
    /// Let Neil re-request a Copilot review itself (bots verified by `gh` only).
    pub auto_copilot: bool,
    /// Let Neil post the "fixed" reply itself. Off: you press a key.
    pub auto_reply: bool,
    /// Slack channel for the review thread (a public channel); none: no Slack half.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub channel: Option<String>,
}

impl Default for ReviewLoopCfg {
    fn default() -> Self {
        Self {
            enabled: false,
            bot_logins: Vec::new(),
            max_rounds: DEFAULT_MAX_ROUNDS,
            auto_copilot: false,
            auto_reply: false,
            channel: None,
        }
    }
}
