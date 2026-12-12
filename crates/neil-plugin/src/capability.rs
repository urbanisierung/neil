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
    /// API v2: HTTPS requests to the manifest's declared hosts, through the host broker.
    Http,
    /// API v2: be polled by a `kind = "plugin"` subscription (`[poll]`).
    Poll,
    /// API v2: emit events of the kinds declared in `[[emits]]`.
    EmitEvents,
    /// API v2: a small private key-value store.
    Kv,
    /// API v2: provide activity items (`[[activity]]`, `list-items`, item events).
    Activities,
}

impl Capability {
    pub const ALL: [Capability; 13] = [
        Self::ReadFleet,
        Self::Events,
        Self::Palette,
        Self::Notify,
        Self::Inbox,
        Self::Rules,
        Self::WorkflowSteps,
        Self::RequestWrite,
        Self::Http,
        Self::Poll,
        Self::EmitEvents,
        Self::Kv,
        Self::Activities,
    ];

    /// Capabilities that need `api = 2`.
    pub fn needs_v2(self) -> bool {
        matches!(
            self,
            Self::Http | Self::Poll | Self::EmitEvents | Self::Kv | Self::Activities
        )
    }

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
            Self::Http => "http",
            Self::Poll => "poll",
            Self::EmitEvents => "emit-events",
            Self::Kv => "kv",
            Self::Activities => "activities",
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
            Self::Http => "make HTTPS requests to the hosts listed below (neil adds secrets)",
            Self::Poll => "be polled on a schedule by a plugin subscription",
            Self::EmitEvents => "add its own events (declared kinds) to your Feed",
            Self::Kv => "keep a small private key-value store",
            Self::Activities => "list its items (tickets, incidents) as activity rows",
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
