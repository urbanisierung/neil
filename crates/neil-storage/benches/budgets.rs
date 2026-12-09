//! Per-op budgets on a 2000-session / 100k-event database. `cargo bench -p neil-storage
//! --bench budgets` exits non-zero when one is exceeded (see docs/BENCHMARKS.md).
mod common;
use common::{SESSIONS, seeded, sid};
use neil_core::NewEvent;
use neil_storage::SessionFilter;
use std::time::{Duration, Instant};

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

fn main() {
    let dir = tempfile::tempdir().unwrap();
    let db = seeded(dir.path());
    let mut n = 0i64;
    let ms = Duration::from_millis;
    let checks = vec![
        (
            "list_sessions (2000)",
            median(
                || {
                    db.list_sessions(SessionFilter::default()).unwrap();
                },
                30,
            ),
            ms(25),
        ),
        (
            "events_since (one session)",
            median(
                || {
                    db.events_since(&sid(1234), 0).unwrap();
                },
                100,
            ),
            ms(2),
        ),
        (
            "unread_count (one session)",
            median(
                || {
                    db.unread_count(&sid(1232)).unwrap();
                },
                200,
            ),
            ms(1),
        ),
        (
            "unread_count x2000 (board read)",
            median(
                || {
                    for i in 0..SESSIONS {
                        db.unread_count(&sid(i)).unwrap();
                    }
                },
                10,
            ),
            ms(150),
        ),
        (
            "append_event",
            median(
                || {
                    n += 1;
                    db.append_event(
                        &NewEvent {
                            session_id: sid(7),
                            kind: "vt.activity".into(),
                            data: serde_json::json!({}),
                        },
                        n,
                    )
                    .unwrap();
                },
                200,
            ),
            ms(2),
        ),
        (
            "find_by_cloud_session_id (index)",
            median(
                || {
                    db.find_by_cloud_session_id("session_nope").unwrap();
                },
                200,
            ),
            Duration::from_micros(50),
        ),
        (
            "find_by_discovery_key (index)",
            median(
                || {
                    db.find_by_discovery_key("branch:a/b#c").unwrap();
                },
                200,
            ),
            Duration::from_micros(50),
        ),
    ];
    let mut bad = false;
    for (name, got, budget) in checks {
        let ok = got <= budget;
        bad |= !ok;
        println!(
            "{} {name}: {got:?} (budget {budget:?})",
            if ok { "ok  " } else { "FAIL" }
        );
    }
    if bad {
        std::process::exit(1);
    }
}
