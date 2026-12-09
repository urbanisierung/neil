#![allow(dead_code)]
use neil_core::{
    Event, Light, SessionId,
    config::{Config, load_str},
};
use neil_rules::SessionFacts;
use time::OffsetDateTime;

pub fn cfg() -> Config {
    load_str(include_str!("../../../../examples/neil.toml")).unwrap()
}
pub fn sid() -> SessionId {
    "s1".parse().unwrap()
}
pub fn ev(id: i64, kind: &str) -> Event {
    Event {
        id,
        session_id: sid(),
        ts: OffsetDateTime::UNIX_EPOCH,
        kind: kind.into(),
        data: serde_json::json!({}),
    }
}
pub fn facts(state: &str, light: Light, age: u64) -> SessionFacts {
    SessionFacts {
        id: sid(),
        repo: Some("acme/api".into()),
        status: "running".into(),
        state: state.into(),
        light,
        age_secs: age,
        unread: 0,
        context: None,
        blocked_children: 0,
    }
}
