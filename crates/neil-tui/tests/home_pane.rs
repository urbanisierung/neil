//! Plan 6.7/6.10 with a real terminal pane: Ctrl+P pastes into the focused pane, and the
//! account login runs in a pane that keeps no log or history of its output.

#[path = "support/home_rig.rs"]
mod rig;

use neil_core::SessionId;
use neil_tui::Msg as Root;
use neil_tui::term::feed::{Feed, Out};
use neil_tui::term::host::Engine;
use neil_tui::term::{HostRef, Msg as TMsg, Tab, TermKey};
use neil_tui::views::home::accounts::{Msg as AMsg, Spawner};
use neil_tui::views::home::store::{AccountLine, PromptLine};
use neil_tui::views::home::{Msg as Home, Page};
use rig::{Fake, Rig, rig as mk};
use std::sync::mpsc::{Receiver, channel};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

fn rt() -> &'static tokio::runtime::Runtime {
    static RT: std::sync::OnceLock<tokio::runtime::Runtime> = std::sync::OnceLock::new();
    RT.get_or_init(|| {
        tokio::runtime::Builder::new_multi_thread()
            .worker_threads(2)
            .enable_time()
            .build()
            .unwrap()
    })
}

fn with_feed(g: &mut Rig) -> Receiver<Out> {
    let (tx, rx) = channel();
    g.t.core.app.term.feed = Some(Feed::start(rt().handle(), move |o| {
        let _ = tx.send(o);
    }));
    rx
}

/// Delivers what the feed thread sent until it is quiet.
fn frames(g: &mut Rig, rx: &Receiver<Out>) {
    while let Ok(o) = rx.recv_timeout(Duration::from_millis(150)) {
        g.t.msg(Root::Term(TMsg::Out(o)));
    }
}

fn until(mut f: impl FnMut() -> bool) -> bool {
    let end = Instant::now() + Duration::from_secs(3);
    while Instant::now() < end {
        if f() {
            return true;
        }
        std::thread::sleep(Duration::from_millis(10));
    }
    false
}

fn key() -> TermKey {
    TermKey {
        session: SessionId::new(),
        tab: Tab::Shell(0),
    }
}

fn prompts() -> Fake {
    Fake {
        prompts: vec![PromptLine {
            name: "review".into(),
            body: "Review the diff.\nBe brief.\n".into(),
            vars: vec![],
        }],
        ..Default::default()
    }
}

#[test]
fn ctrl_p_pastes_into_the_focused_pane_and_never_presses_enter() {
    for bracketed in [false, true] {
        let mut g = mk(prompts(), 120, 30);
        let rx = with_feed(&mut g);
        let (k, eng) = (key(), Engine::test(20, 80));
        if bracketed {
            eng.feed(b"\x1b[?2004h");
        }
        g.t.msg(Root::Term(TMsg::Watch(k.clone(), HostRef(eng.clone()))));
        g.t.msg(Root::Term(TMsg::Enter(k.clone())));
        frames(&mut g, &rx);
        g.press("ctrl+p");
        assert!(g.screen().contains("Saved prompts"), "{}", g.screen());
        g.press("enter");
        assert!(until(|| !eng.written.lock().unwrap().is_empty()));
        std::thread::sleep(Duration::from_millis(50));
        let b = eng.written.lock().unwrap().clone();
        let s = String::from_utf8_lossy(&b).to_string();
        assert!(!matches!(b.last(), Some(b'\r' | b'\n')), "{b:?}");
        assert!(s.contains("Review the diff."), "{s:?}");
        let marked = s.starts_with("\x1b[200~") && s.ends_with("\x1b[201~");
        assert_eq!(marked, bracketed, "{s:?}");
        assert_eq!(s.contains("200~"), bracketed, "{s:?}");
        // Nothing but the paste was sent: no Enter.
        let want =
            neil_tui::views::home::paste::pane_bytes("Review the diff.\nBe brief.", bracketed);
        assert_eq!(b, want);
    }
}

fn accounts() -> Fake {
    Fake {
        accounts: vec![AccountLine {
            name: "work".into(),
            label: "Work".into(),
            login: None,
            dir: Some("/home/demo/.claude-work".into()),
            repos: vec![],
        }],
        ..Default::default()
    }
}

#[test]
fn login_runs_in_a_pane_keeps_no_log_and_rereads_the_accounts_at_exit() {
    let mut g = mk(accounts(), 120, 30);
    let rx = with_feed(&mut g);
    let eng = Engine::test(20, 100);
    let e2 = eng.clone();
    let started: Arc<Mutex<Vec<Vec<String>>>> = Arc::default();
    let st = started.clone();
    g.t.core.app.home.accounts.spawn = Some(Spawner(Arc::new(move |l| {
        st.lock().unwrap().push(l.argv.clone());
        Ok(HostRef(e2.clone()))
    })));
    g.open(Page::Accounts);
    g.press("l");
    // argv only, no shell.
    assert_eq!(
        started.lock().unwrap().as_slice(),
        [["claude", "auth", "login"]]
    );
    let k = g.t.core.app.home.accounts.pane.clone().expect("pane");
    assert!(g.t.core.app.term.live(&k), "the pane has the keyboard");
    // The program prints a URL and a code: they reach the grid and nothing else.
    let secret = "https://example.test/oauth?code=DEMO-SECRET-123";
    eng.feed(format!("Open {secret}\r\n").as_bytes());
    frames(&mut g, &rx);
    assert!(g.screen().contains("DEMO-SECRET-123"), "{}", g.screen());
    let app = &g.t.core.app;
    let kept = format!(
        "{:?} {:?} {:?} {:?}",
        app.home.status, app.home.accounts.note, app.home.accounts.lines, app.home.accounts.request
    );
    assert!(!kept.contains("DEMO-SECRET"), "{kept}");
    assert!(g.store.calls().iter().all(|c| !c.contains("DEMO-SECRET")));
    assert!(eng.written.lock().unwrap().is_empty());
    // No log sink exists in the pane's path (the hook counter is the source itself).
    for (name, src) in [
        ("host.rs", include_str!("../src/term/host.rs")),
        ("accounts.rs", include_str!("../src/views/home/accounts.rs")),
    ] {
        for m in ["tracing::", "log::", "println!", "eprintln!", "dbg!"] {
            assert!(!src.contains(m), "{name} uses {m}");
        }
    }
    // The program ends: accounts are read and their state asked again.
    let before = g
        .store
        .calls()
        .iter()
        .filter(|c| c.starts_with("auth_status"))
        .count();
    g.t.msg(Root::Home(Home::Accounts(AMsg::Ended)));
    g.pump();
    let after = g
        .store
        .calls()
        .iter()
        .filter(|c| c.starts_with("auth_status"))
        .count();
    assert_eq!(after, before + 1);
    // Ctrl+g Esc leaves the pane; Esc then ends it and drops the pane.
    g.press("ctrl+g");
    g.press("esc");
    assert!(!g.t.core.app.term.live(&k));
    g.press("esc");
    assert!(g.t.core.app.home.accounts.pane.is_none());
    assert!(g.t.core.app.home.page.is_some());
}
