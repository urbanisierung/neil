//! Improve 8.4: scheduling delay of async work on the app's shared runtime (2 workers)
//! while another connection holds the database's write lock. Two writes wait for it: an
//! event of the orchestrator's loops (every session asks) and one write made on a shared
//! worker, as the app's own call sites do. A heartbeat task sleeps 1 ms in a loop; its
//! delay is how late each wake-up is. Measured with the loops on their own thread
//! (`run_isolated`, what the app does) and, for comparison, on the shared runtime, where
//! the two waiting writes hold both workers.
//! `cargo bench -p neil-orchestrator --bench heartbeat` exits non-zero when the isolated
//! p99 is over budget (see docs/PERFORMANCE.md).
#[path = "../tests/common/mod.rs"]
mod common;
use common::{CEIL, cfg, req};
use neil_backend::FakeBackend;
use neil_board::Gate;
use neil_core::EventBus;
use neil_orchestrator::{Deps, Orchestrator, SystemClock};
use neil_rules::Rules;
use neil_runner::Redactor;
use neil_storage::Db;
use std::{
    sync::Arc,
    time::{Duration, Instant},
};
use tokio_util::sync::CancellationToken;

/// Budget for the heartbeat's p99 delay with the loops isolated (PLAN 8.4).
const P99_BUDGET: Duration = Duration::from_millis(5);
/// The lock is held longer than the writer's 3 s busy timeout: writes really wait it out.
const HOLD: Duration = Duration::from_millis(4000);
const SESSIONS: usize = 8;
const BEAT: Duration = Duration::from_millis(1);

fn pct(v: &[Duration], p: usize) -> Duration {
    v[((v.len() * p).div_ceil(100)).clamp(1, v.len()) - 1]
}

struct Out {
    delays: Vec<Duration>,
    /// Writes that gave up on the lock (proof the loops were blocked).
    blocked: u64,
}

async fn measure(isolated: bool) -> Out {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("n.db");
    let db = Db::open(&path).unwrap();
    let mut c = cfg();
    c.global.max_concurrent_sessions = 64;
    let fake = FakeBackend::new(vec![b"working".to_vec()]);
    let o = Orchestrator::new(Deps {
        profile: neil_core::config::active_profile_name(&c, None, None).unwrap(),
        gate: Gate::from_config(&c, &CEIL).unwrap(),
        rules: Arc::new(Rules::compile(&c).unwrap()),
        cfg: Arc::new(c),
        db: db.clone(),
        bus: EventBus::new(256),
        backend: Arc::new(fake.clone()),
        bridges: vec![],
        clock: Arc::new(SystemClock),
        redactor: Arc::new(Redactor::default()),
    });
    let stop = CancellationToken::new();
    let done = if isolated {
        let rx = o.clone().run_isolated(stop.clone()).unwrap();
        tokio::spawn(async move {
            let _ = rx.await;
        })
    } else {
        tokio::spawn(o.clone().run(stop.clone()))
    };
    let mut ids = vec![];
    for i in 0..SESSIONS {
        ids.push(o.spawn(req(&format!("demo task {i}"))).await.unwrap());
    }
    let end = Instant::now() + Duration::from_secs(30);
    while !ids
        .iter()
        .all(|id| db.get_session(id).is_ok_and(|r| r.state == "working"))
    {
        assert!(Instant::now() < end, "sessions did not start");
        tokio::time::sleep(Duration::from_millis(5)).await;
    }
    // "Another process": a second connection that takes the write lock and keeps it.
    let other = Db::open(&path).unwrap();
    other.with_conn(|c| c.execute_batch("BEGIN IMMEDIATE").unwrap());
    let t0 = Instant::now();
    let beat = tokio::spawn(async move {
        let mut v = Vec::with_capacity(4096);
        while t0.elapsed() < HOLD {
            let t = Instant::now();
            tokio::time::sleep(BEAT).await;
            v.push(t.elapsed().saturating_sub(BEAT));
        }
        v
    });
    // Every session asks: an event the loops must write (after the 200 ms quiet edge).
    for id in &ids {
        let _ = fake.push_output(id, b"\r\x1b[2KDo you want to run the demo step? (y/n)");
    }
    // One write on a shared worker, like a click handled by the app.
    let ui = {
        let db = db.clone();
        tokio::spawn(async move {
            tokio::time::sleep(Duration::from_millis(500)).await;
            db.track(db.ui_kv_set("bench.heartbeat", "1")).is_err()
        })
    };
    tokio::time::sleep(HOLD.saturating_sub(t0.elapsed())).await;
    let mut delays = beat.await.unwrap();
    assert!(
        ui.await.unwrap(),
        "the shared worker's write did not meet the lock"
    );
    let blocked = o.storage_errors();
    other.with_conn(|c| c.execute_batch("ROLLBACK").unwrap());
    stop.cancel();
    let _ = done.await;
    delays.sort();
    Out { delays, blocked }
}

fn main() {
    // The app's shared runtime (apps/neil-desktop/src/main.rs).
    let rt = tokio::runtime::Builder::new_multi_thread()
        .worker_threads(2)
        .max_blocking_threads(8)
        .enable_all()
        .build()
        .unwrap();
    let mut failed = false;
    for (name, isolated) in [("own thread", true), ("shared runtime", false)] {
        let o = rt.block_on(measure(isolated));
        let (p50, p99, max) = (
            pct(&o.delays, 50),
            pct(&o.delays, 99),
            o.delays[o.delays.len() - 1],
        );
        let over = isolated && p99 > P99_BUDGET;
        // No blocked write means the run measured nothing.
        let idle = o.blocked == 0;
        failed |= over || idle;
        println!(
            "heartbeat delay, write lock held {:.1} s, loops on {name:<14}: p50 {p50:>9.1?}  p99 {p99:>9.1?}  max {max:>9.1?}  ({} beats, {} blocked writes){}{}",
            HOLD.as_secs_f32(),
            o.delays.len(),
            o.blocked,
            if over { "  OVER BUDGET" } else { "" },
            if idle { "  NO WRITE MET THE LOCK" } else { "" },
        );
    }
    if failed {
        std::process::exit(1);
    }
}
