//! The closed set of capabilities a plugin can ask for. There is no capability that
//! writes directly: `request-write` only queues a request for the guarded write path.
use serde::{Deserialize, Serialize};
use std::{collections::BTreeSet, fmt, str::FromStr};

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum Capability {
    /// Read the fleet snapshot (session titles, repos, states, lights).
    ReadFleet,
    /// Receive bus events (already redacted) matching the manifest's `events`.
    Events,
    /// Add commands to the palette (`[[command]]` in the manifest).
    Palette,
    /// Post local desktop notices.
    Notify,
    /// Add items to the plugin inbox.
    Inbox,
    /// Contribute attention rules (`[[rule]]`; they can only notify, never widen a guard).
    Rules,
    /// Provide workflow step kinds (`[[step]]`).
    WorkflowSteps,
    /// Ask for a write through the compiled, guarded write shapes (never a direct write).
    RequestWrite,
}

impl Capability {
    pub const ALL: [Capability; 8] = [
        Self::ReadFleet,
        Self::Events,
        Self::Palette,
        Self::Notify,
        Self::Inbox,
        Self::Rules,
        Self::WorkflowSteps,
        Self::RequestWrite,
    ];

    pub fn as_str(self) -> &'static str {
        match self {
            Self::ReadFleet => "read-fleet",
            Self::Events => "events",
            Self::Palette => "palette",
            Self::Notify => "notify",
            Self::Inbox => "inbox",
            Self::Rules => "rules",
            Self::WorkflowSteps => "workflow-steps",
            Self::RequestWrite => "request-write",
        }
    }

    /// One line for `neil plugin enable` / the docs.
    pub fn describe(self) -> &'static str {
        match self {
            Self::ReadFleet => "read session titles, repos, states and lights",
            Self::Events => "receive (redacted) session events",
            Self::Palette => "add commands to the command palette",
            Self::Notify => "post local desktop notices",
            Self::Inbox => "add items to the plugin inbox",
            Self::Rules => "contribute attention rules (notify only)",
            Self::WorkflowSteps => "provide workflow step kinds",
            Self::RequestWrite => "ask for guarded writes (you or the gate still decide)",
        }
    }
}

impl fmt::Display for Capability {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.as_str())
    }
}

impl FromStr for Capability {
    type Err = String;
    fn from_str(s: &str) -> Result<Self, Self::Err> {
        Self::ALL
            .into_iter()
            .find(|c| c.as_str() == s)
            .ok_or_else(|| format!("unknown capability {s:?}"))
    }
}

pub type CapabilitySet = BTreeSet<Capability>;

/// Parses a comma-separated list (`read-fleet,notify`).
pub fn parse_list(s: &str) -> Result<CapabilitySet, String> {
    s.split(',')
        .map(str::trim)
        .filter(|p| !p.is_empty())
        .map(str::parse)
        .collect()
}
