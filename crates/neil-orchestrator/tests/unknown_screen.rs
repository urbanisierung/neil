#![cfg(unix)]
//! Hook says "permission", the screen shows no prompt Neil can read (improve PLAN 3.4):
//! after 2 s the session is `unknown_screen` (needs you). Fixture: a permission dialog
//! with a mangled menu and footer, as a future claude might draw it.
mod common;
use common::*;
use neil_core::{
    Light, Location, SessionId,
    config::{Config, load_str},
};
use neil_orchestrator::{SpawnRequest, hooks};
use std::{
    os::unix::net::UnixDatagram,
    path::Path,
    time::{Duration, Instant},
};
use tokio_util::sync::CancellationToken;

const MANGLED: &str = include_str!("screens/perm_mangled_footer.txt");
const KNOWN: &str = include_str!("../../neil-vt/tests/screens/cc_bash_footer.txt");

fn screen(s: &str) -> Vec<u8> {
    format!("\x1b[2J\x1b[H{}", s.trim_end().replace('\n', "\r\n")).into_bytes()
}

fn cfg_with(root: &Path) -> Config {
    let src = format!(
        "{}\n[profiles.work]\nwork_dirs = [{:?}]\n",
        include_str!("../../../examples/neil.toml").replace(
            "default_environment = \"default\"",
            "default_environment = \"default\"\ndefault_profile = \"work\""
        ),
        root.to_str().unwrap()
    );
    load_str(&src).unwrap()
}

async fn wait_for(what: &str, ms: u64, mut f: impl FnMut() -> bool) -> Duration {
    let t = Instant::now();
    while !f() {
        assert!(
            t.elapsed() < Duration::from_millis(ms),
            "timed out waiting for {what}"
        );
        tokio::time::sleep(Duration::from_millis(5)).await;
    }
    t.elapsed()
}

struct Run {
    h: H,
    id: SessionId,
    stop: CancellationToken,
    hint: Box<dyn Fn() + Send>,
    _dirs: tempfile::TempDir,
}

impl Run {
    fn state(&self) -> String {
        self.h.db.get_session(&self.id).unwrap().state
    }
    fn kinds(&self) -> Vec<String> {
        let evs = self.h.db.events_since(&self.id, 0).unwrap();
        evs.into_iter().map(|e| e.kind).collect()
    }
}

/// A running orchestrator with hooks on and one local claude session showing `first`.
async fn running(first: &str) -> Run {
    let d = tempfile::tempdir().unwrap();
    let (data, work) = (d.path().join("data"), d.path().join("work"));
    std::fs::create_dir(&data).unwrap();
    std::fs::create_dir(&work).unwrap();
    let h = harness(cfg_with(d.path()), vec![screen(first)]);
    h.o.enable_hooks(&data, "/opt/demo/neil".into());
    let stop = CancellationToken::new();
    tokio::spawn(h.o.clone().run(stop.clone()));
    let sock = data.join("hooks/sock");
    wait_for("the socket", 5000, || sock.exists()).await;
    let id =
        h.o.spawn(SpawnRequest {
            task: "demo".into(),
            location: Some(Location::Local),
            dir: Some(work),
            ..Default::default()
        })
        .await
        .unwrap();
    let nonce = h.fake.spawned()[0].extra.hooks.clone().unwrap().nonce;
    let msg = hooks::datagram(id.as_str(), &nonce, "permission").unwrap();
    let tx = UnixDatagram::unbound().unwrap();
    let hint = Box::new(move || {
        tx.send_to(&msg, &sock).unwrap();
    });
    Run {
        h,
        id,
        stop,
        hint,
        _dirs: d,
    }
}

#[test]
fn the_fixture_is_a_screen_neil_cannot_read() {
    use neil_vt::{ProbePatterns, Size, Vt100Engine, VtEngine};
    let read = |s: &str| {
        let mut e = Vt100Engine::new(Size {
            rows: 40,
            cols: 120,
        });
        e.feed(&screen(s));
        let ss = neil_vt::screen_state(&e);
        (
            neil_vt::probe(&e, &ProbePatterns::default())
                .decision
                .is_some(),
            ss.blocked.is_some(),
            ss.working,
        )
    };
    assert_eq!(read(KNOWN), (true, false, false));
    assert_eq!(read(MANGLED), (false, false, false));
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn hook_without_a_readable_prompt_is_unknown_screen_after_2s() {
    let r = running(MANGLED).await;
    wait_for("the first read", 8000, || r.state() == "working").await;
    tokio::time::sleep(Duration::from_millis(900)).await;
    assert!(r.h.os.sent().is_empty());
    (r.hint)();
    let t = Instant::now();
    tokio::time::sleep(Duration::from_millis(1500)).await;
    assert_eq!(r.state(), "working", "the scrape gets 2 s");
    wait_for("unknown_screen", 2500, || r.state() == "unknown_screen").await;
    eprintln!("hint -> unknown_screen: {:?}", t.elapsed());
    assert!(t.elapsed() >= Duration::from_millis(1950));
    assert_eq!(r.h.db.get_session(&r.id).unwrap().light, Light::Red);
    wait_for("the notification", 2000, || r.h.os.sent().len() == 1).await;
    let c = r.h.o.detect_counters();
    assert_eq!((c.hook_only, c.agree, c.stale), (1, 0, 0));
    // Once: more hints and more reads over the same screen add nothing.
    (r.hint)();
    tokio::time::sleep(Duration::from_millis(2600)).await;
    let unknown = |r: &Run| {
        r.kinds()
            .iter()
            .filter(|k| *k == "detect.unknown_screen")
            .count()
    };
    assert_eq!(unknown(&r), 1);
    assert_eq!(r.h.os.sent().len(), 1);
    // The screen moves on (answered in the terminal): no longer waiting.
    r.h.fake
        .push_output(&r.id, b"\x1b[2J\x1b[Hrunning the tests")
        .unwrap();
    wait_for("working again", 2000, || r.state() == "working").await;
    r.stop.cancel();
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn hook_and_scrape_agree_on_a_known_prompt() {
    let r = running(KNOWN).await;
    wait_for("needs_me", 8000, || r.state() == "needs_me").await;
    (r.hint)();
    wait_for("the agreement", 2000, || r.h.o.detect_counters().agree == 1).await;
    tokio::time::sleep(Duration::from_millis(2600)).await;
    assert_eq!(r.state(), "needs_me");
    assert!(!r.kinds().iter().any(|k| k == "detect.unknown_screen"));
    assert_eq!(r.h.o.detect_counters().hook_only, 0);
    r.stop.cancel();
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_hint_over_a_running_turn_is_stale() {
    let r = running(
        "⏺ Running the demo tests\n\n✻ Pondering… (12s · ↑ 1.2k tokens · esc to interrupt)",
    )
    .await;
    wait_for("working", 8000, || r.state() == "working").await;
    (r.hint)();
    wait_for("the verdict", 4000, || r.h.o.detect_counters().stale == 1).await;
    assert_eq!(r.state(), "working");
    assert!(!r.kinds().iter().any(|k| k == "detect.unknown_screen"));
    assert!(r.h.os.sent().is_empty());
    r.stop.cancel();
}
