use neil_subscribe::plugin::{MAX_EVENTS, PluginCursor, map_events};
use serde_json::json;

fn ev(n: u64) -> (String, String) {
    (
        "acme-tracker.issue".into(),
        format!("{{\"id\":{n},\"title\":\"widgets #{n}\"}}"),
    )
}

#[test]
fn the_first_poll_is_a_baseline_and_emits_nothing() {
    let m = map_events(
        "s",
        "acme-tracker",
        PluginCursor::default(),
        Some("2".into()),
        vec![ev(1), ev(2)],
    );
    assert!(m.events.is_empty() && m.errors.is_empty());
    assert_eq!(
        m.next,
        PluginCursor {
            c: Some("2".into()),
            init: true
        }
    );
}

#[test]
fn later_polls_become_feed_events_with_sub_and_plugin() {
    let cur = PluginCursor {
        c: Some("2".into()),
        init: true,
    };
    let m = map_events(
        "s",
        "acme-tracker",
        cur,
        Some("4".into()),
        vec![ev(3), ev(4)],
    );
    assert_eq!(m.events.len(), 2);
    assert_eq!(m.events[0].kind, "acme-tracker.issue");
    assert_eq!(
        m.events[1].data,
        json!({"id":4,"title":"widgets #4","sub":"s","plugin":"acme-tracker"})
    );
    assert_eq!(m.next.c.as_deref(), Some("4"));
}

#[test]
fn the_old_cursor_is_kept_when_the_plugin_returns_none() {
    let cur = PluginCursor {
        c: Some("7".into()),
        init: true,
    };
    assert_eq!(
        map_events("s", "p", cur, None, vec![]).next.c.as_deref(),
        Some("7")
    );
}

#[test]
fn bad_json_is_skipped_and_scalars_are_wrapped() {
    let cur = PluginCursor {
        c: None,
        init: true,
    };
    let m = map_events(
        "s",
        "p",
        cur,
        None,
        vec![
            ("p.x".into(), "not json".into()),
            ("p.y".into(), "5".into()),
        ],
    );
    assert_eq!(m.events.len(), 1);
    assert_eq!(m.events[0].data["value"], 5);
}

#[test]
fn one_poll_is_capped() {
    let cur = PluginCursor {
        c: None,
        init: true,
    };
    let many = (0..(MAX_EVENTS as u64 + 20)).map(ev).collect();
    let m = map_events("s", "p", cur, None, many);
    assert_eq!(m.events.len(), MAX_EVENTS);
    assert_eq!(m.errors.len(), 1);
}

#[test]
fn an_unreadable_stored_cursor_starts_a_new_baseline() {
    assert_eq!(PluginCursor::parse("{{{"), PluginCursor::default());
}
