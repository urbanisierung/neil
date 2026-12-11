//! `kind = "plugin"` subscriptions: the pure part. The app calls the plugin's `poll`
//! (see `neil-plugin`); this turns what came back into events for the Feed.
//!
//! The first poll is a baseline: it records the plugin's cursor and drops the events (the
//! plugin sees `None` and may return everything it knows), like the `github` kind, so a
//! new subscription never floods the Feed. Later polls emit.
use crate::Emitted;
use serde::{Deserialize, Serialize};
use serde_json::Value;

/// At most this many events of one poll are kept (the rest are dropped, with an error).
pub const MAX_EVENTS: usize = 100;

/// A `plugin` subscription's stored cursor: the plugin's own cursor string (opaque, up to
/// 4 KiB) and whether the baseline poll has run.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct PluginCursor {
    #[serde(default)]
    pub c: Option<String>,
    #[serde(default)]
    pub init: bool,
}

impl PluginCursor {
    /// Parses the stored cursor; anything unreadable starts over (a new baseline).
    pub fn parse(raw: &str) -> Self {
        serde_json::from_str(raw).unwrap_or_default()
    }
}

/// What one successful poll gives the Feed.
#[derive(Debug, Default, PartialEq)]
pub struct Mapped {
    pub events: Vec<Emitted>,
    pub errors: Vec<String>,
    /// The cursor to store (the plugin's new one, else the old one; `init` is set).
    pub next: PluginCursor,
}

/// Maps the `(kind, json)` pairs a plugin emitted. Events carry `sub` and `plugin`; a
/// non-object JSON value becomes `{"value": …}`; invalid JSON is skipped.
pub fn map_events(
    sub_id: &str,
    plugin: &str,
    cur: PluginCursor,
    new_cursor: Option<String>,
    emitted: Vec<(String, String)>,
) -> Mapped {
    let mut errors = vec![];
    let mut events = vec![];
    if cur.init {
        for (kind, json) in emitted.into_iter().take(MAX_EVENTS + 1) {
            if events.len() == MAX_EVENTS {
                errors.push(format!(
                    "more than {MAX_EVENTS} events in one poll; the rest dropped"
                ));
                break;
            }
            let mut data = match serde_json::from_str::<Value>(&json) {
                Ok(Value::Object(m)) => m,
                Ok(v) => [("value".to_string(), v)].into_iter().collect(),
                Err(_) => continue,
            };
            data.insert("sub".into(), sub_id.into());
            data.insert("plugin".into(), plugin.into());
            events.push(Emitted {
                kind,
                data: Value::Object(data),
            });
        }
    }
    Mapped {
        events,
        errors,
        next: PluginCursor {
            c: new_cursor.or(cur.c),
            init: true,
        },
    }
}
