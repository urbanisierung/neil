//! Runs the command watchers stored as activities (kind `WatchCmd`, spec in the newest
//! `watch.spec` event). A fired watch is stored as a `watch.fired` activity event.
use crate::wire::Wire;
use neil_core::project::ActivityKind;
use neil_storage::{ActivityScope, Db};
use neil_subscribe::{Emitted, sched, watch_cmd::CommandWatch};
use std::sync::Arc;
use tokio_util::sync::CancellationToken;

/// Parses a `watch.spec` payload: `{"argv":[..],"every_secs":N}`, `when` (default
/// exit-zero) and `cwd` optional.
fn parse_spec(text: &str) -> Result<CommandWatch, String> {
    let mut v: serde_json::Value = serde_json::from_str(text).map_err(|e| e.to_string())?;
    if let Some(o) = v.as_object_mut() {
        o.entry("when").or_insert_with(|| "exit_zero".into());
    }
    serde_json::from_value(v).map_err(|e| e.to_string())
}

/// Every command watch with a readable spec (a bad one is skipped; `Sched` re-validates).
pub(crate) fn load(db: &Db) -> Vec<(String, CommandWatch)> {
    let Ok(rows) = db.activities(ActivityScope::All) else {
        return Vec::new();
    };
    rows.into_iter()
        .filter(|a| a.kind == ActivityKind::WatchCmd)
        .filter_map(|a| {
            let ev = db.activity_events(a.id, 500).ok()?;
            let spec = ev.iter().rev().find(|e| e.kind == "watch.spec")?;
            Some((a.id.to_string(), parse_spec(&spec.text).ok()?))
        })
        .collect()
}

/// Stores a fired watch (redacted), puts a `watch.fired` event on the bus (on the
/// subscription host session; the TUI toasts "watch fired: <title>" from it) and tells the
/// views. One call is one rising edge: `Sched::observe` emits only on the edge.
pub(crate) fn store(db: &Db, bus: &neil_core::EventBus, id: &str, em: &Emitted, ts: i64) {
    let Ok(aid) = id.parse::<i64>() else { return };
    let text = crate::subscribe::redactor().redact(&em.data.to_string());
    if db.activity_event_add(aid, ts, &em.kind, &text).is_err() {
        return;
    }
    neil_core::activity::data_changed();
    let title = (db.activities(ActivityScope::All).ok())
        .and_then(|v| v.into_iter().find(|a| a.id == aid))
        .map(|a| a.title)
        .unwrap_or_default();
    let Ok(host) = db.sub_host(ts) else { return };
    let e = crate::source::redacted(neil_core::NewEvent {
        session_id: host,
        kind: em.kind.clone(),
        data: serde_json::json!({"activity": aid, "title": title, "result": em.data}),
    });
    if let Ok(ev) = db.append_event(&e, ts) {
        bus.publish(ev);
    }
}

pub fn spawn_watch_cmds(w: &Arc<Wire>, stop: CancellationToken) {
    let (w1, w2) = (w.clone(), w.clone());
    tokio::spawn(neil_core::task::boxed(async move {
        sched::run(
            move || load(&w1.db),
            move |id, em| {
                let ts = time::OffsetDateTime::now_utc().unix_timestamp();
                store(&w2.db, &w2.bus, &id, &em, ts);
            },
            stop.cancelled_owned(),
        )
        .await;
    }));
}

#[cfg(test)]
mod tests {
    use super::*;
    use neil_core::project::Source;
    use neil_subscribe::watch_cmd::{MIN_EVERY, run_once};
    use std::time::{Duration, Instant};

    fn add_watch(db: &Db, key: &str, spec: &str) -> i64 {
        db.activities_refresh(
            &[Source::WatchCmd {
                id: key.into(),
                title: key.into(),
            }],
            1,
        )
        .unwrap();
        let a = db
            .activities(ActivityScope::All)
            .unwrap()
            .into_iter()
            .find(|a| a.key.contains(key))
            .unwrap();
        db.activity_event_add(a.id, 2, "watch.spec", spec).unwrap();
        a.id
    }

    #[tokio::test]
    async fn spec_in_db_runs_and_fires_once_on_a_rising_edge() {
        let db = Db::open_in_memory().unwrap();
        let bus = neil_core::EventBus::new(16);
        let mut rx = bus.subscribe();
        let dir = tempfile::tempdir().unwrap();
        let flag = dir.path().join("flag");
        let spec = serde_json::json!({"argv": ["test", "-e", flag], "every_secs": 15});
        let id = add_watch(&db, "w1", &spec.to_string());
        // Bad specs and floor violations are not loaded / not run.
        add_watch(&db, "w2", "not json");
        add_watch(&db, "w3", r#"{"argv":["true"],"every_secs":14}"#);

        let loaded = load(&db);
        assert_eq!(loaded.len(), 2, "w1 and w3 parse; w2 is skipped");
        let mut s = sched::Sched::new();
        let errs = s.sync(loaded, Instant::now());
        assert_eq!(errs.len(), 1, "the 14 s spec is rejected");
        assert_eq!(s.len(), 1);

        let mut t = Instant::now();
        let mut fired = 0;
        for create in [false, false, true, true] {
            if create {
                std::fs::write(&flag, "x").unwrap();
            }
            for (wid, w) in s.due(t) {
                let r = run_once(&w).await;
                if let Some(em) = s.observe(&wid, &r, t) {
                    store(&db, &bus, &wid, &em, 3);
                    fired += 1;
                }
            }
            t += MIN_EVERY + Duration::from_secs(1);
        }
        assert_eq!(fired, 1);
        let ev = db.activity_events(id, 50).unwrap();
        assert_eq!(ev.iter().filter(|e| e.kind == "watch.fired").count(), 1);
        // The bus carried exactly one event, with the title, on the subscription host.
        let e = rx.try_recv().expect("a bus event");
        assert!(rx.try_recv().is_err(), "once per rising edge");
        assert_eq!(e.kind, "watch.fired");
        assert_eq!(e.data["title"], "w1");
        assert_eq!(e.session_id, db.sub_host(3).unwrap());
    }
}
