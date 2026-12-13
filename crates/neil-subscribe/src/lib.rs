//! Subscriptions: poll something outside Neil (GitHub, a Claude connector) and turn what
//! is new into events (`gh.*`, `claude.message`). See docs/SUBSCRIPTIONS.md.
//!
//! Each kind keeps its own cursor (JSON in `subscriptions.cursor`). The first poll of a
//! subscription only sets that cursor, so existing history never floods rules and triggers.
pub mod connector;
pub mod github;
pub mod mention;
pub mod plugin;
pub mod sched;
pub mod thread_watch;
pub mod watch_cmd;

use serde_json::Value;

/// One event to record: `kind` and its data (always has `sub`, the subscription id).
#[derive(Clone, Debug, PartialEq)]
pub struct Emitted {
    pub kind: String,
    pub data: Value,
}

/// Text cut to `max` characters (on a char boundary), with `…` when cut.
pub fn excerpt(s: &str, max: usize) -> String {
    let mut out: String = s.chars().take(max).collect();
    if s.chars().count() > max {
        out.push('…');
    }
    out
}
