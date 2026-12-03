#![allow(dead_code)]
use neil_backend::FakeBackend;
use neil_board::Gate;
use neil_bridge::MockBridge;
use neil_core::{
    EventBus,
    config::{Config, GuardCeiling, load_str},
};
use neil_orchestrator::{Deps, Orchestrator, SpawnRequest, TestClock};
use neil_rules::Rules;
use neil_runner::Redactor;
use neil_storage::Db;
use std::sync::Arc;

pub const CEIL: GuardCeiling = GuardCeiling {
    verbs: &[
        "view",
        "answer",
        "send_line",
        "compact",
        "archive",
        "spawn",
        "terminate",
    ],
    shapes: &[],
    fields: &["id", "title", "light", "state", "repo", "unread", "pinned"],
    overlay: &["pin", "mute", "note", "snooze"],
};

pub struct H {
    pub o: Arc<Orchestrator>,
    pub fake: FakeBackend,
    pub db: Db,
    pub clock: Arc<TestClock>,
    pub bridge: MockBridge,
    /// Local (desktop) notifications.
    pub os: MockBridge,
}

pub fn cfg() -> Config {
    // The tests' remote bridge is a mock named "slack" (the bridge trait is generic).
    load_str(
        &include_str!("../../../../examples/neil.toml")
            .replace("notify = [\"os\"]", "notify = [\"slack\", \"os\"]"),
    )
    .unwrap()
}

pub fn harness(cfg: Config, script: Vec<Vec<u8>>) -> H {
    let fake = FakeBackend::new(script);
    harness_with(cfg, fake.clone(), Arc::new(fake))
}

/// Like [`harness`] but sessions run on `backend` (e.g. a real PTY backend); `fake` is unused.
#[allow(dead_code)]
pub fn harness_backend(cfg: Config, backend: Arc<dyn neil_backend::SessionBackend>) -> H {
    harness_with(cfg, FakeBackend::new(vec![]), backend)
}

fn harness_with(
    cfg: Config,
    fake: FakeBackend,
    backend: Arc<dyn neil_backend::SessionBackend>,
) -> H {
    let db = Db::open_in_memory().unwrap();
    let clock = Arc::new(TestClock::new(1_000_000));
    let bridge = MockBridge::new("slack");
    let os = MockBridge::local("os");
    let gate = Gate::from_config(&cfg, &CEIL).unwrap();
    let rules = Arc::new(Rules::compile(&cfg).unwrap());
    let profile = neil_core::config::active_profile_name(&cfg, None, None).unwrap();
    let o = Orchestrator::new(Deps {
        profile,
        cfg: Arc::new(cfg),
        db: db.clone(),
        bus: EventBus::new(64),
        backend,
        rules,
        gate,
        bridges: vec![Arc::new(bridge.clone()), Arc::new(os.clone())],
        clock: clock.clone(),
        redactor: Arc::new(Redactor::default()),
    });
    H {
        o,
        fake,
        db,
        clock,
        bridge,
        os,
    }
}

pub fn req(task: &str) -> SpawnRequest {
    SpawnRequest {
        task: task.into(),
        ..Default::default()
    }
}

/// An orchestrator over a real backend (PTY child processes), for tests that run a fake
/// `claude` script.
pub fn harness_backend(
    cfg: Config,
    backend: Arc<dyn neil_backend::SessionBackend>,
) -> (Arc<Orchestrator>, Db) {
    let db = Db::open_in_memory().unwrap();
    let gate = Gate::from_config(&cfg, &CEIL).unwrap();
    let rules = Arc::new(Rules::compile(&cfg).unwrap());
    let profile = neil_core::config::active_profile_name(&cfg, None, None).unwrap();
    let o = Orchestrator::new(Deps {
        profile,
        cfg: Arc::new(cfg),
        db: db.clone(),
        bus: EventBus::new(64),
        backend,
        rules,
        gate,
        bridges: vec![],
        clock: Arc::new(TestClock::new(1_000_000)),
        redactor: Arc::new(Redactor::default()),
    });
    (o, db)
}
