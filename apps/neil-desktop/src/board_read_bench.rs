//! Board read bench (plan 5.2): `Wire::views()` plus what the GUI's `read_board` adds that is
//! reachable from here (board build, archive drawer, rail facts). Run:
//! `cargo test -p neil-desktop --release board_read -- --ignored --nocapture`
//! Budgets are measured x 1.5 on the shared 4-core container (docs/design/improve/PLAN.md 5.2).
use super::*;
use neil_backend::FakeBackend;
use neil_core::SessionId;
use std::time::{Duration, Instant};

fn sid(i: usize) -> SessionId {
    format!("s{i:05}").parse().unwrap()
}

/// `n` sessions, `archived_pct` % of them archived, a few events and a name each.
fn seeded(dir: &Path, n: usize, archived_pct: usize) -> Wire {
    let cfg = neil_core::config::load_str("").unwrap();
    let w = wire_from(
        cfg,
        dir,
        Arc::new(FakeBackend::new(vec![])),
        "default".into(),
        false,
    )
    .unwrap();
    w.db.with_conn(|c| c.execute_batch("BEGIN").unwrap());
    for i in 0..n {
        let arch = i * 100 / n < archived_pct;
        w.db.insert_session(&SessionRow {
            id: sid(i),
            parent_id: (i % 10 != 0).then(|| sid(i - i % 10)),
            env_id: "local".into(),
            repo: Some(format!("acme/repo{}", i % 20)),
            title: format!("session {i}"),
            status: if arch {
                neil_storage::SessionStatus::Archived
            } else {
                neil_storage::SessionStatus::Running
            },
            state: "working".into(),
            light: Light::Green,
            pid: None,
            cloud_session_id: None,
            prompt_sha: "x".into(),
            created_at: i as i64,
            updated_at: i as i64,
            archived_at: arch.then_some(i as i64),
            profile: "default".into(),
            location: "cloud".into(),
            work_dir: None,
            agent: "claude".into(),
        })
        .unwrap();
        for k in 0..5 {
            w.db.append_event(
                &neil_core::NewEvent {
                    session_id: sid(i),
                    kind: "vt.activity".into(),
                    data: serde_json::json!({"k": k}),
                },
                (i * 5 + k) as i64,
            )
            .unwrap();
        }
    }
    w.db.with_conn(|c| c.execute_batch("COMMIT").unwrap());
    w
}

fn median(mut f: impl FnMut(), n: usize) -> Duration {
    let mut v: Vec<Duration> = (0..n)
        .map(|_| {
            let t = Instant::now();
            f();
            t.elapsed()
        })
        .collect();
    v.sort();
    v[n / 2]
}

/// views() + board + archive drawer + rail facts, as `read_board` runs them.
fn read(w: &Wire) {
    let v = w.views();
    let archived: std::collections::BTreeSet<SessionId> = v
        .iter()
        .filter(|s| s.archived)
        .map(|s| s.facts.id.clone())
        .collect();
    let b = neil_ui::view::archive_drawer(w.board(&v, BoardFilter::default()), &archived);
    let now = time::OffsetDateTime::now_utc().unix_timestamp();
    let rail = neil_ui::rail::facts(&v, &Default::default(), &Default::default(), now);
    std::hint::black_box((b, rail));
}

#[test]
#[ignore = "bench: run in release with --ignored --nocapture"]
fn board_read() {
    let mut bad = false;
    // (rows, archived %, budget). Budgets: measured x 1.5, rounded up.
    for (n, pct, budget_ms) in [
        (2000, 0, BUDGET_2000_LIVE),
        (2000, 90, BUDGET_2000_ARCH),
        (10000, 0, BUDGET_10000_LIVE),
        (10000, 90, BUDGET_10000_ARCH),
    ] {
        let dir = tempfile::tempdir().unwrap();
        let w = seeded(dir.path(), n, pct);
        let views = median(
            || {
                std::hint::black_box(w.views());
            },
            9,
        );
        let rows = median(
            || {
                std::hint::black_box(
                    w.db.list_sessions(SessionFilter {
                        include_archived: true,
                        parent: None,
                    })
                    .unwrap(),
                );
            },
            9,
        );
        let bulk = median(
            || {
                let d = &w.db;
                std::hint::black_box((
                    d.unread_counts().ok(),
                    d.overlays_all().ok(),
                    d.prs_all().ok(),
                    d.session_names().ok(),
                    d.last_change_all().ok(),
                    d.last_seen_all().ok(),
                ));
            },
            9,
        );
        println!("   parts: list_sessions {rows:?}, bulk reads {bulk:?}");
        let cold = median(
            || {
                w.archived_cache.lock().unwrap().map.clear();
                read(&w)
            },
            9,
        );
        let full = median(|| read(&w), 9);
        println!("   uncached (cache cleared each run): {cold:?}");
        if pct == 90 {
            let fast = full * 2 <= cold;
            bad |= !fast;
            println!(
                "{} cached >= 2x faster than uncached",
                if fast { "ok  " } else { "FAIL" }
            );
        }
        let ok = full <= Duration::from_millis(budget_ms);
        bad |= !ok;
        println!(
            "{} board_read {n} rows, {pct}% archived: views {views:?}, full {full:?} (budget {budget_ms} ms)",
            if ok { "ok  " } else { "FAIL" }
        );
    }
    assert!(!bad, "board_read over budget");
}

const BUDGET_2000_LIVE: u64 = 45;
const BUDGET_2000_ARCH: u64 = 15;
const BUDGET_10000_LIVE: u64 = 205;
const BUDGET_10000_ARCH: u64 = 80;

#[test]
fn archived_views_cached_until_a_fact_changes() {
    let dir = tempfile::tempdir().unwrap();
    let w = seeded(dir.path(), 100, 90);
    let first = w.views();
    assert_eq!(w.archived_cache_hits(), 0);
    let second = w.views();
    assert_eq!(w.archived_cache_hits(), 90, "every archived row hit");
    // `age_secs` is "now − last event" and may tick between the two reads; the rest must match.
    let no_age = |vs: &[_]| -> Vec<_> {
        vs.iter()
            .cloned()
            .map(|mut v: neil_board::SessionView| {
                v.facts.age_secs = 0;
                v
            })
            .collect()
    };
    assert_eq!(no_age(&first), no_age(&second));
    // an archived session changes (a pin) → only its view is rebuilt
    let id = sid(3);
    assert!(first.iter().find(|v| v.facts.id == id).unwrap().archived);
    w.db.set_overlay(&neil_storage::OverlayRow {
        session_id: id.clone(),
        pinned: true,
        muted: false,
        note: None,
        snooze_until: None,
    })
    .unwrap();
    let third = w.views();
    assert_eq!(w.archived_cache_hits(), 90 + 89);
    assert!(
        third
            .iter()
            .find(|v| v.facts.id == id)
            .unwrap()
            .overlay
            .pinned
    );
    // unarchive → live row, rebuilt each time
    w.db.unarchive(&id, neil_storage::SessionStatus::Exited)
        .unwrap();
    let fourth = w.views();
    assert!(!fourth.iter().find(|v| v.facts.id == id).unwrap().archived);
}
