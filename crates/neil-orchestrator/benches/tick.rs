//! Cost of one watchdog tick with 1 / 10 / 50 live sessions, and the detection latency
//! "last PTY byte -> `notify.sent`" on the fake backend (the quiet-edge probe's budget).
//! `cargo bench -p neil-orchestrator --bench tick` exits non-zero when a budget is exceeded
//! (see docs/PERFORMANCE.md). `NEIL_LATENCY_SAMPLES` sets the number of asks (default 20).
#[path = "../tests/common/mod.rs"]
mod common;
use common::{CEIL, cfg, req};
use neil_backend::FakeBackend;
use neil_board::Gate;
use neil_bridge::MockBridge;
use neil_core::{EventBus, config::Config};
use neil_orchestrator::{Deps, Orchestrator, SystemClock};
use neil_rules::Rules;
use neil_runner::Redactor;
use neil_storage::Db;
use std::{
    sync::Arc,
    time::{Duration, Instant},
};
use tokio_util::sync::CancellationToken;

/// Budget for one tick over 50 quiet sessions (measured ~1/10 of it; shared CI runners).
const TICK_50_BUDGET: Duration = Duration::from_millis(100);
/// Budget for the p95 of "last PTY byte -> notify.sent" (PLAN 2.2).
const LATENCY_P95_BUDGET: Duration = Duration::from_millis(500);

struct B {
    o: Arc<Orchestrator>,
    fake: FakeBackend,
    db: Db,
    os: MockBridge,
}

fn build(mut cfg: Config, script: Vec<Vec<u8>>) -> B {
    cfg.global.max_concurrent_sessions = 64;
    let fake = FakeBackend::new(script);
    let db = Db::open_in_memory().unwrap();
    let os = MockBridge::local("os");
    let o = Orchestrator::new(Deps {
        profile: neil_core::config::active_profile_name(&cfg, None, None).unwrap(),
        gate: Gate::from_config(&cfg, &CEIL).unwrap(),
        rules: Arc::new(Rules::compile(&cfg).unwrap()),
        cfg: Arc::new(cfg),
        db: db.clone(),
        bus: EventBus::new(64),
        backend: Arc::new(fake.clone()),
        bridges: vec![Arc::new(os.clone())],
        clock: Arc::new(SystemClock),
        redactor: Arc::new(Redactor::default()),
    });
    B { o, fake, db, os }
}

/// A full 24-row screen of plain output (demo text).
fn screen() -> Vec<u8> {
    (0..23)
        .map(|i| format!("line {i}: cargo check --workspace finished, 0 warnings\r\n"))
        .collect::<String>()
        .into_bytes()
}

fn pct(v: &[Duration], p: usize) -> Duration {
    v[((v.len() * p).div_ceil(100)).clamp(1, v.len()) - 1]
}

async fn tick_cost(n: usize) -> (Duration, Duration) {
    let b = build(cfg(), vec![screen()]);
    let mut ids = vec![];
    for i in 0..n {
        ids.push(b.o.spawn(req(&format!("demo task {i}"))).await.unwrap());
    }
    b.o.tick().await;
    let mut quiet = vec![];
    let mut busy = vec![];
    for round in 0..30 {
        let t = Instant::now();
        b.o.tick().await;
        quiet.push(t.elapsed());
        for id in &ids {
            let line = format!("\r\noutput line {round}");
            b.fake.push_output(id, line.as_bytes()).unwrap();
        }
        let t = Instant::now();
        b.o.tick().await;
        busy.push(t.elapsed());
    }
    quiet.sort();
    busy.sort();
    (pct(&quiet, 50), pct(&busy, 50))
}

async fn wait(what: &str, mut f: impl FnMut() -> bool) {
    let end = Instant::now() + Duration::from_secs(30);
    while !f() {
        assert!(Instant::now() < end, "timed out waiting for {what}");
        tokio::time::sleep(Duration::from_millis(2)).await;
    }
}

/// One session asks `samples` different questions; each time from the push of the prompt's
/// last byte to the desktop bridge taking the notification (`notify.sent`).
async fn latency(samples: usize) -> Vec<Duration> {
    let b = build(cfg(), vec![b"working".to_vec()]);
    let stop = CancellationToken::new();
    let run = tokio::spawn(b.o.clone().run(stop.clone()));
    let id = b.o.spawn(req("demo ask")).await.unwrap();
    wait("first read", || {
        b.db.get_session(&id).is_ok_and(|r| r.state == "working")
    })
    .await;
    let mut v = vec![];
    for i in 0..samples {
        // Not in step with the 5 s tick.
        tokio::time::sleep(Duration::from_millis(137 + (i as u64 * 613) % 1900)).await;
        let sent = b.os.sent().len();
        let ask = format!("\r\x1b[2KDo you want to run demo step {i}? (y/n)");
        b.fake.push_output(&id, ask.as_bytes()).unwrap();
        let t = Instant::now();
        wait("notify.sent", || b.os.sent().len() > sent).await;
        v.push(t.elapsed());
        let back = format!("\r\x1b[2Kstep {i} running\r\n");
        b.fake.push_output(&id, back.as_bytes()).unwrap();
        wait("the ask to clear", || {
            b.db.get_session(&id).is_ok_and(|r| r.state != "needs_me")
        })
        .await;
    }
    stop.cancel();
    let _ = run.await;
    v.sort();
    v
}

fn main() {
    let rt = tokio::runtime::Builder::new_multi_thread()
        .worker_threads(2)
        .enable_all()
        .build()
        .unwrap();
    let mut failed = false;
    for n in [1, 10, 50] {
        let (quiet, busy) = rt.block_on(tick_cost(n));
        let over = n == 50 && quiet.max(busy) > TICK_50_BUDGET;
        failed |= over;
        println!(
            "tick, {n:>2} sessions: quiet {quiet:>10.1?}  with new output {busy:>10.1?}{}",
            if over { "  OVER BUDGET" } else { "" }
        );
    }
    let samples = std::env::var("NEIL_LATENCY_SAMPLES")
        .ok()
        .and_then(|s| s.parse().ok())
        .unwrap_or(20);
    let v = rt.block_on(latency(samples));
    let (p50, p95) = (pct(&v, 50), pct(&v, 95));
    let over = p95 > LATENCY_P95_BUDGET;
    failed |= over && std::env::var_os("NEIL_LATENCY_BASELINE").is_none();
    println!(
        "last PTY byte -> notify.sent ({samples} asks): p50 {} ms  p95 {} ms  max {} ms{}",
        p50.as_millis(),
        p95.as_millis(),
        v[v.len() - 1].as_millis(),
        if over { "  OVER BUDGET" } else { "" }
    );
    if failed {
        std::process::exit(1);
    }
}
