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

/// Writes a run's progress to the activity's live log (redacted, split to fit a row) and
/// tells the views: a `watch.out` bus event on the subscription host wakes the TUI, which
/// re-reads the log. Runs on a blocking thread (storage); never the UI.
pub(crate) fn log(db: &Db, bus: &neil_core::EventBus, id: &str, t: &sched::Trace, ts: i64) {
    use sched::Trace;
    let Ok(aid) = id.parse::<i64>() else { return };
    let red = crate::subscribe::redactor();
    let add = |kind: &str, text: &str| {
        let _ = db.activity_log_add(aid, ts, kind, text);
    };
    match t {
        Trace::Start => add("start", ""),
        Trace::Out(c) => {
            let text = red.redact(&String::from_utf8_lossy(&c.bytes));
            for piece in split(&text, 3000) {
                add(if c.stderr { "err" } else { "out" }, piece);
            }
        }
        Trace::Done(r) => {
            let note = if r.timed_out {
                "timed out".to_string()
            } else {
                match r.exit {
                    Some(c) => format!("exit {c}"),
                    None => "ended without an exit code".to_string(),
                }
            };
            let cut = if r.truncated { " (output cut)" } else { "" };
            add("exit", &format!("{note}{cut}"));
        }
    }
    neil_core::activity::data_changed();
    let Ok(host) = db.sub_host(ts) else { return };
    let e = crate::source::redacted(neil_core::NewEvent {
        session_id: host,
        kind: "watch.out".into(),
        data: serde_json::json!({"activity": aid}),
    });
    if let Ok(ev) = db.append_event(&e, ts) {
        bus.publish(ev);
    }
}

/// `s` in pieces of at most `max` bytes, cut on a character boundary.
fn split(s: &str, max: usize) -> Vec<&str> {
    let mut out = vec![];
    let mut rest = s;
    while !rest.is_empty() {
        let mut k = max.min(rest.len());
        while !rest.is_char_boundary(k) {
            k -= 1;
        }
        let (a, b) = rest.split_at(k);
        out.push(a);
        rest = b;
    }
    out
}

pub fn spawn_watch_cmds(w: &Arc<Wire>, stop: CancellationToken) {
    let (w1, w2, w3) = (w.clone(), w.clone(), w.clone());
    tokio::spawn(neil_core::task::boxed(async move {
        sched::run(
            move || load(&w1.db),
            move |id, em| {
                let ts = time::OffsetDateTime::now_utc().unix_timestamp();
                store(&w2.db, &w2.bus, &id, &em, ts);
            },
            move |id, t| {
                let ts = time::OffsetDateTime::now_utc().unix_timestamp();
                log(&w3.db, &w3.bus, id, &t, ts);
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

    /// The bug: a watch's output went nowhere (only a rising edge was stored). Now a real
    /// run is in the live log: start, stdout, stderr, exit status, and the bus woke the views.
    #[tokio::test(flavor = "multi_thread")]
    async fn a_real_run_is_logged_live_with_its_exit_status() {
        let db = Arc::new(Db::open_in_memory().unwrap());
        let bus = Arc::new(neil_core::EventBus::new(64));
        let mut rx = bus.subscribe();
        let spec = serde_json::json!({
            "argv": ["sh", "-c", "echo hello; echo oops >&2; exit 3"],
            "every_secs": 3600
        });
        let id = add_watch(&db, "w1", &spec.to_string());
        let stop = CancellationToken::new();
        let (d1, d2, b2) = (db.clone(), db.clone(), bus.clone());
        let (st, done) = (stop.clone(), stop.clone());
        let run = tokio::spawn(async move {
            sched::run(
                move || load(&d1),
                |_, _| {},
                move |wid, t| log(&d2, &b2, wid, &t, 5),
                st.cancelled_owned(),
            )
            .await;
        });
        // Wait for the exit row (the first tick runs the due watch at once).
        let mut rows = vec![];
        for _ in 0..100 {
            rows = db.activity_log(id, 50).unwrap();
            if rows.iter().any(|r| r.kind == "exit") {
                break;
            }
            tokio::time::sleep(Duration::from_millis(100)).await;
        }
        done.cancel();
        let _ = run.await;
        let kinds: Vec<_> = rows.iter().map(|r| r.kind.as_str()).collect();
        assert_eq!(kinds.first(), Some(&"start"), "{rows:?}");
        assert_eq!(kinds.last(), Some(&"exit"), "{rows:?}");
        let text = |k: &str| {
            rows.iter()
                .filter(|r| r.kind == k)
                .map(|r| r.text.clone())
                .collect::<String>()
        };
        assert_eq!(text("out"), "hello\n");
        assert_eq!(text("err"), "oops\n");
        assert_eq!(text("exit"), "exit 3");
        // The views are told: `watch.out` on the bus; the spec event is untouched.
        assert_eq!(rx.try_recv().unwrap().kind, "watch.out");
        assert!(
            db.activity_events(id, 10)
                .unwrap()
                .iter()
                .any(|e| e.kind == "watch.spec")
        );
    }

    #[test]
    fn an_archived_watch_is_not_loaded_so_it_is_never_run() {
        let db = Db::open_in_memory().unwrap();
        let id = add_watch(&db, "w1", r#"{"argv":["true"],"every_secs":60}"#);
        assert_eq!(load(&db).len(), 1);
        db.activity_archive(id, 9).unwrap();
        assert!(load(&db).is_empty());
    }

    #[test]
    fn long_output_splits_on_character_boundaries() {
        let s = "é".repeat(10);
        let parts = split(&s, 3);
        assert!(parts.iter().all(|p| p.len() <= 3));
        assert_eq!(parts.concat(), s);
    }
}
