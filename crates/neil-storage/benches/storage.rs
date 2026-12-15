//! SQLite hot paths on a 2000-session database.
use criterion::{Criterion, criterion_group, criterion_main};
use std::hint::black_box;
mod common;
use common::{SESSIONS, seeded, sid};
use neil_core::NewEvent;
use neil_storage::SessionFilter;

fn storage(c: &mut Criterion) {
    let dir = tempfile::tempdir().unwrap();
    let db = seeded(dir.path());
    let mut g = c.benchmark_group("storage/2000_sessions");
    let mut n = 0i64;
    g.bench_function("append_event", |b| {
        b.iter(|| {
            n += 1;
            db.append_event(
                &NewEvent {
                    session_id: sid((n % 2000) as usize),
                    kind: "vt.activity".into(),
                    data: serde_json::json!({"line": "x"}),
                },
                n,
            )
            .unwrap()
        })
    });
    g.bench_function("list_sessions", |b| {
        b.iter(|| black_box(db.list_sessions(SessionFilter::default()).unwrap()))
    });
    g.bench_function("events_since_tail", |b| {
        b.iter(|| black_box(db.events_since(&sid(1234), 1000 * 50 + 40).unwrap()))
    });
    g.bench_function("events_since_all_50", |b| {
        b.iter(|| black_box(db.events_since(&sid(1234), 0).unwrap()))
    });
    g.bench_function("recent_events_50", |b| {
        b.iter(|| black_box(db.recent_events(&["vt.decision"], 50).unwrap()))
    });
    g.bench_function("unread_count_one", |b| {
        b.iter(|| black_box(db.unread_count(&sid(1232)).unwrap()))
    });
    g.bench_function("unread_count_all_2000", |b| {
        b.iter(|| {
            (0..SESSIONS)
                .map(|i| db.unread_count(&sid(i)).unwrap())
                .sum::<u32>()
        })
    });
    g.finish();
}

criterion_group!(benches, storage);
criterion_main!(benches);
