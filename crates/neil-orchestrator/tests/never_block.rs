//! "Nothing in Neil may block any other process" (blocking audit B1, B2, B3, B8): a hung
//! notifier and a flooding session must not stall other sessions or the UI's calls.
#![cfg(unix)]
mod common;
use async_trait::async_trait;
use common::*;
use neil_backend::CloudCliBackend;
use neil_board::{Gate, Surface};
use neil_bridge::{
    BridgeError, CommBridge, Inbound, Notifier, OsNotifyBridge, Outbound, Toast, ToastBackend,
};
use neil_core::{EventBus, config::Config, ids::SessionId};
use neil_orchestrator::{Deps, Orchestrator, TestClock};
use neil_rules::Rules;
use neil_runner::Redactor;
use neil_storage::Db;
use std::{
    os::unix::fs::PermissionsExt,
    path::Path,
    sync::{
        Arc,
        atomic::{AtomicUsize, Ordering},
    },
    time::{Duration, Instant},
};
use tokio_util::sync::CancellationToken;

fn script(dir: &Path, name: &str, body: &str) -> String {
    let bin = dir.join(name);
    std::fs::write(&bin, format!("#!/bin/sh\n{body}")).unwrap();
    std::fs::set_permissions(&bin, std::fs::Permissions::from_mode(0o755)).unwrap();
    bin.to_str().unwrap().to_string()
}

fn cfg_bin(bin: &str) -> Config {
    let mut c = neil_core::config::load_str(
        &include_str!("../../../examples/neil.toml")
            .replace("notify = [\"os\"]", "notify = [\"slack\", \"os\"]")
            .replace("claude_bin = \"claude\"", &format!("claude_bin = {bin:?}")),
    )
    .unwrap();
    c.global.max_concurrent_sessions = 8;
    c
}

/// A remote bridge whose `notify` never returns (a hung HTTP call with no timeout).
#[derive(Clone, Default)]
struct HungRemote(Arc<AtomicUsize>);
#[async_trait]
impl CommBridge for HungRemote {
    fn name(&self) -> &'static str {
        "slack"
    }
    async fn notify(&self, _: &Outbound) -> Result<Option<String>, BridgeError> {
        self.0.fetch_add(1, Ordering::SeqCst);
        std::future::pending().await
    }
    async fn inbound(&self) -> Option<tokio::sync::mpsc::Receiver<Inbound>> {
        None
    }
}

/// A desktop notification daemon that never answers (a hung D-Bus call).
#[derive(Default)]
struct HungToast(AtomicUsize);
impl ToastBackend for HungToast {
    fn show(&self, _: &Toast, _: Box<dyn FnOnce() + Send>) -> Result<(), BridgeError> {
        self.0.fetch_add(1, Ordering::SeqCst);
        std::thread::sleep(Duration::from_secs(3600));
        Ok(())
    }
}

fn orch(cfg: Config, bridges: Vec<Arc<dyn CommBridge>>) -> Arc<Orchestrator> {
    orch_db(cfg, bridges, Db::open_in_memory().unwrap())
}

fn orch_db(cfg: Config, bridges: Vec<Arc<dyn CommBridge>>, db: Db) -> Arc<Orchestrator> {
    let gate = Gate::from_config(&cfg, &CEIL).unwrap();
    let rules = Arc::new(Rules::compile(&cfg).unwrap());
    let profile = neil_core::config::active_profile_name(&cfg, None, None).unwrap();
    Orchestrator::new(Deps {
        profile,
        cfg: Arc::new(cfg),
        db,
        bus: EventBus::new(64),
        backend: Arc::new(CloudCliBackend::new()),
        rules,
        gate,
        bridges,
        clock: Arc::new(TestClock::new(1_000_000)),
        redactor: Arc::new(Redactor::default()),
    })
}

/// The program each session runs is picked by the task text (`$*` holds the prompt).
const DISPATCH: &str = r#"
case "$*" in
  *ASK*) printf 'Do you want to proceed? (y/n) '; sleep 600 ;;
  *BULK*) head -c 8388608 /dev/zero | tr '\0' z; touch "$NEIL_TEST_MARK"; sleep 600 ;;
  *FLOOD*) yes 'flood flood flood flood flood flood flood flood' ;;
  *ECHO*) stty -echo; while read l; do echo "got:$l"; done ;;
esac
"#;

fn bin(d: &Path) -> String {
    let mark = d.join("bulk-done");
    script(
        d,
        "fake-claude",
        &format!("NEIL_TEST_MARK='{}'\n{DISPATCH}", mark.display()),
    )
}

async fn wait_for(what: &str, secs: u64, mut f: impl FnMut() -> bool) {
    let end = Instant::now() + Duration::from_secs(secs);
    while !f() {
        assert!(Instant::now() < end, "timed out waiting for {what}");
        tokio::time::sleep(Duration::from_millis(50)).await;
    }
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_hung_notifier_does_not_stall_other_sessions() {
    let d = tempfile::tempdir().unwrap();
    let remote = HungRemote::default();
    let toast = Arc::new(HungToast::default());
    let os = OsNotifyBridge::with_notifier(Arc::new(Notifier::new(
        Default::default(),
        Redactor::default(),
        toast.clone(),
    )));
    let o = orch(
        cfg_bin(&bin(d.path())),
        vec![Arc::new(remote.clone()), Arc::new(os)],
    );
    let stop = CancellationToken::new();
    let run = tokio::spawn(o.clone().run(stop.clone()));

    // A session asks a question: the tick notifies and the remote bridge hangs.
    let ask = o.spawn(req("ASK")).await.unwrap();
    wait_for("the hung notification", 20, || {
        remote.0.load(Ordering::SeqCst) > 0
    })
    .await;
    let _ = ask;

    // While the tick waits on the bridge, another session writes 8 MB (far beyond every
    // buffer between it and Neil) and must finish.
    let t = Instant::now();
    let bulk = o.spawn(req("BULK")).await.unwrap();
    wait_for("the bulk writer to finish", 60, || {
        d.path().join("bulk-done").exists()
    })
    .await;
    eprintln!("8 MB beside a hung notifier: {:?}", t.elapsed());
    // Its screen is readable at once.
    let t = Instant::now();
    assert!(o.screen_text(&bulk).is_some());
    assert!(t.elapsed() < Duration::from_secs(1), "{:?}", t.elapsed());

    stop.cancel();
    let _ = tokio::time::timeout(Duration::from_secs(15), run).await;
    for id in [ask, bulk] {
        let _ = o.terminate(&id).await;
    }
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_flooding_session_does_not_stall_others_or_the_ui() {
    let d = tempfile::tempdir().unwrap();
    let o = orch(cfg_bin(&bin(d.path())), vec![]);
    let stop = CancellationToken::new();
    let run = tokio::spawn(o.clone().run(stop.clone()));
    let flood = o.spawn(req("FLOOD")).await.unwrap();
    let echo = o.spawn(req("ECHO")).await.unwrap();
    tokio::time::sleep(Duration::from_millis(1000)).await;

    // The UI's calls, from another thread, while the flood runs.
    let ui = {
        let (o, flood, echo) = (o.clone(), flood.clone(), echo.clone());
        tokio::task::spawn_blocking(move || {
            // Worst time of each call, so a failure names the call that stalled.
            let mut worst = [
                ("is_live", Duration::ZERO),
                ("input_modes", Duration::ZERO),
                ("screen_text", Duration::ZERO),
                ("vt_html", Duration::ZERO),
                ("cursor_place", Duration::ZERO),
                ("screen_generation", Duration::ZERO),
            ];
            let end = Instant::now() + Duration::from_secs(2);
            let mut calls = 0;
            let mut time = |i: usize, f: &mut dyn FnMut()| {
                let t = Instant::now();
                f();
                worst[i].1 = worst[i].1.max(t.elapsed());
            };
            while Instant::now() < end {
                time(0, &mut || {
                    let _ = o.is_live(&flood);
                });
                time(1, &mut || {
                    let _ = o.input_modes(&flood);
                });
                time(2, &mut || {
                    let _ = o.screen_text(&echo);
                });
                time(3, &mut || {
                    let _ = o.vt_html(&flood);
                });
                time(4, &mut || {
                    let _ = o.cursor_place(&flood);
                });
                time(5, &mut || {
                    let _ = o.screen_generation(&flood);
                });
                calls += 1;
                std::thread::sleep(Duration::from_millis(10));
            }
            (worst, calls)
        })
    };
    // Another session's round trip beside the flood.
    let t = Instant::now();
    o.send_keys(&echo, b"ping\r", Surface::Local).await.unwrap();
    let id: SessionId = echo.clone();
    wait_for("the echo beside the flood", 10, || {
        o.screen_text(&id).is_some_and(|s| s.contains("got:ping"))
    })
    .await;
    let round_trip = t.elapsed();
    let (worst, calls) = ui.await.unwrap();
    eprintln!("beside a flood: round trip {round_trip:?}, worst UI calls {worst:?} of {calls}");
    assert!(round_trip < Duration::from_secs(3), "{round_trip:?}");
    for (call, w) in worst {
        assert!(
            w < Duration::from_millis(250),
            "{call} took {w:?} ({worst:?})"
        );
    }

    stop.cancel();
    let _ = tokio::time::timeout(Duration::from_secs(15), run).await;
    for id in [flood, echo] {
        let _ = o.terminate(&id).await;
    }
}

/// The tick and the quiet-edge prober run side by side: while one waits on a bridge that
/// does not answer (up to `BRIDGE_TIMEOUT`, 10 s), the other still sees a new ask.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_hung_notifier_does_not_hold_back_the_next_ask() {
    let d = tempfile::tempdir().unwrap();
    let remote = HungRemote::default();
    let db = Db::open_in_memory().unwrap();
    let o = orch_db(
        cfg_bin(&bin(d.path())),
        vec![Arc::new(remote.clone())],
        db.clone(),
    );
    let stop = CancellationToken::new();
    let run = tokio::spawn(o.clone().run(stop.clone()));
    let first = o.spawn(req("ASK one")).await.unwrap();
    wait_for("the hung notification", 20, || {
        remote.0.load(Ordering::SeqCst) > 0
    })
    .await;
    let t = Instant::now();
    let second = o.spawn(req("ASK two")).await.unwrap();
    wait_for("the second ask beside a hung notifier", 7, || {
        db.get_session(&second).is_ok_and(|r| r.state == "needs_me")
    })
    .await;
    eprintln!("second ask seen beside a hung notifier: {:?}", t.elapsed());
    stop.cancel();
    let _ = tokio::time::timeout(Duration::from_secs(15), run).await;
    for id in [first, second] {
        let _ = o.terminate(&id).await;
    }
}

/// Improve PLAN 10.2/10.3: sockets of kept sessions whose holder is dead, or alive and
/// silent, cost start-up recovery a bounded wait and the tick nothing.
#[tokio::test(flavor = "multi_thread")]
async fn dead_holder_sockets_never_stall_the_tick() {
    use neil_backend::{HolderLayer, holder};
    use neil_storage::{SessionRow, SessionStatus};
    let d = tempfile::tempdir().unwrap();
    let dir = HolderLayer::dir_in(d.path());
    std::fs::create_dir_all(&dir).unwrap();
    let db = Db::open_in_memory().unwrap();
    let o = orch_db(cfg_bin("claude"), vec![], db.clone());
    let left = |silent: bool| {
        let id = SessionId::new();
        db.insert_session(&SessionRow {
            id: id.clone(),
            parent_id: None,
            env_id: "default".into(),
            repo: None,
            title: "demo".into(),
            status: SessionStatus::Running,
            state: "unknown".into(),
            light: neil_core::Light::Unknown,
            pid: Some(1),
            cloud_session_id: None,
            prompt_sha: "x".into(),
            created_at: 1,
            updated_at: 1,
            archived_at: None,
            profile: "default".into(),
            location: "local".into(),
            work_dir: Some(d.path().to_string_lossy().into_owned()),
            agent: "claude".into(),
        })
        .unwrap();
        std::fs::write(
            holder::key_path(&dir, &id),
            "0123456789abcdef0123456789abcdef",
        )
        .unwrap();
        let l = std::os::unix::net::UnixListener::bind(holder::sock_path(&dir, &id)).unwrap();
        // Dead: the file stays, nobody listens. Silent: it listens and never answers.
        (id, silent.then_some(l))
    };
    let dead: Vec<_> = (0..4).map(|_| left(false).0).collect();
    let (silent, _listening) = left(true);
    o.enable_keep(d.path(), Some("/opt/demo/neil".into()));

    let t = Instant::now();
    let rec = {
        let o = o.clone();
        tokio::spawn(async move { o.recover().await })
    };
    // While recovery waits for the silent holder, the tick is not held up.
    let mut worst = Duration::ZERO;
    while !rec.is_finished() {
        let s = Instant::now();
        o.tick().await;
        worst = worst.max(s.elapsed());
        tokio::time::sleep(Duration::from_millis(20)).await;
    }
    rec.await.unwrap().unwrap();
    assert!(worst < Duration::from_millis(500), "a tick took {worst:?}");
    assert!(
        t.elapsed() < holder::IO_TIMEOUT * 2 + Duration::from_secs(2),
        "recovery took {:?}",
        t.elapsed()
    );
    for id in dead.iter().chain([&silent]) {
        assert_eq!(db.get_session(id).unwrap().status, SessionStatus::Failed);
    }
    // Dead sockets are cleaned up; the silent holder's is left (it may only be busy).
    assert!(dead.iter().all(|id| !holder::sock_path(&dir, id).exists()));
    assert!(holder::sock_path(&dir, &silent).exists());
}
