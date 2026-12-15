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

/// An item kind a plugin declares (`[[activity]]`), as the item mapping needs it.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct ItemKind {
    pub plugin: String,
    /// `<plugin>.<name>`.
    pub kind: String,
    /// Hosts an item URL may point to (`[http].hosts` and the activity's `hosts`).
    pub hosts: Vec<String>,
}

/// One item's state from a poll: the row key ([`item_key`]) and what Neil stores.
#[derive(Clone, Debug, PartialEq)]
pub struct ItemEvent {
    pub key: String,
    pub title: String,
    pub state: neil_core::kind::ItemState,
}

/// Longest item id kept (chars); a longer one drops the event.
pub const MAX_ITEM_ID: usize = 128;

/// The activity key of item `id` of `kind` (`acme-tracker.ticket#T-4`).
pub fn item_key(kind: &str, id: &str) -> String {
    format!("{kind}#{id}")
}

/// Whether `url` is `https://` on one of `hosts` (exact, any case; no port, no user).
pub fn url_on_hosts(url: &str, hosts: &[String]) -> bool {
    let Some(rest) = url.strip_prefix("https://") else {
        return false;
    };
    let host = rest.split(['/', '?', '#']).next().unwrap_or("");
    !host.contains(['@', ':']) && hosts.iter().any(|h| h.eq_ignore_ascii_case(host))
}

/// Splits a poll's events into item events (of a declared item kind of `plugin`) and the
/// rest (Feed events). Item events always count, the baseline poll included: they carry
/// state, not news. An item's JSON is `{id, title, state, needs, text, url}`; an unknown
/// state reads as unknown, the text is cut at 200 characters, a URL that is not https on a
/// manifest host is dropped, and an event without an id or with bad JSON is dropped.
pub fn split_items(
    plugin: &str,
    kinds: &[ItemKind],
    emitted: Vec<(String, String)>,
    now: i64,
) -> (Vec<ItemEvent>, Vec<(String, String)>) {
    let mut items = vec![];
    let mut rest = vec![];
    for (kind, json) in emitted {
        let Some(k) = kinds.iter().find(|k| k.plugin == plugin && k.kind == kind) else {
            rest.push((kind, json));
            continue;
        };
        let Ok(Value::Object(m)) = serde_json::from_str::<Value>(&json) else {
            continue;
        };
        let s = |f: &str| m.get(f).and_then(Value::as_str).unwrap_or_default();
        let id = s("id").trim();
        if id.is_empty() || id.chars().count() > MAX_ITEM_ID || id.chars().any(char::is_control) {
            continue;
        }
        let url = Some(s("url").trim())
            .filter(|u| url_on_hosts(u, &k.hosts))
            .map(str::to_string);
        let state = neil_core::kind::ItemState {
            state: neil_core::kind::State::parse(s("state").trim()),
            needs: m.get("needs").and_then(Value::as_bool).unwrap_or(false),
            text: s("text").to_string(),
            url,
            facts: vec![],
            read_at: now,
        }
        .clean();
        let title: String = s("title")
            .chars()
            .filter(|c| !c.is_control())
            .take(140)
            .collect();
        items.push(ItemEvent {
            key: item_key(&kind, id),
            title,
            state,
        });
    }
    (items, rest)
}

#[cfg(test)]
mod item_tests {
    use super::*;
    use neil_core::kind::State;

    fn kinds() -> Vec<ItemKind> {
        vec![ItemKind {
            plugin: "acme-tracker".into(),
            kind: "acme-tracker.ticket".into(),
            hosts: vec!["tracker.example".into()],
        }]
    }

    fn ev(json: &str) -> (String, String) {
        ("acme-tracker.ticket".into(), json.into())
    }

    #[test]
    fn items_map_to_states_and_the_rest_stays_feed() {
        let long = "x".repeat(300);
        let (items, rest) = split_items(
            "acme-tracker",
            &kinds(),
            vec![
                ev(
                    r#"{"id":"T-1","title":"a","state":"waiting","needs":true,"text":"t","url":"https://tracker.example/1"}"#,
                ),
                ev(&format!(
                    r#"{{"id":"T-2","state":"later","text":"{long}","url":"https://evil.example/2"}}"#
                )),
                ev(r#"{"id":"T-3","state":"done","url":"http://tracker.example/3"}"#),
                ev(r#"{"id":"T-4","url":"https://user:pw@tracker.example/4"}"#),
                ev(r#"{"id":"T-5","url":"https://tracker.example/5?token=ghp_abcdef0123"}"#),
                ev(r#"{"title":"no id"}"#),
                ev("not json"),
                ("acme-tracker.issue".into(), "{}".into()),
            ],
            7,
        );
        assert_eq!(rest.len(), 1);
        assert_eq!(items.len(), 5);
        assert_eq!(items[0].key, "acme-tracker.ticket#T-1");
        assert_eq!(items[0].state.state, State::Waiting);
        assert!(items[0].state.needs);
        assert_eq!(
            items[0].state.url.as_deref(),
            Some("https://tracker.example/1")
        );
        assert_eq!(items[0].state.read_at, 7);
        // Unknown state, capped text, a URL off the manifest hosts dropped.
        assert_eq!(items[1].state.state, State::Unknown);
        assert!(items[1].state.text.chars().count() <= 201);
        assert_eq!(items[1].state.url, None);
        // Not https, with a user, or carrying a token: dropped.
        assert_eq!(items[2].state.url, None);
        assert_eq!(items[3].state.url, None);
        assert_eq!(items[4].state.url, None);
    }

    #[test]
    fn another_plugins_kind_is_not_an_item() {
        let (items, rest) = split_items("other", &kinds(), vec![ev(r#"{"id":"T-1"}"#)], 0);
        assert!(items.is_empty());
        assert_eq!(rest.len(), 1);
    }
}
