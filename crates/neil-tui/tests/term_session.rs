//! Plan 2.2-2.5 end to end: a session pane over a test engine, driven through the loop.
//! Keys, paste and the mouse reach the engine through the real feed thread; frames come
//! back through it. Snapshots: `tests/snapshots/session/`.

use neil_core::SessionId;
use neil_tui::app::{App, Fleet};
use neil_tui::rt::test::TestLoop;
use neil_tui::term::feed::{Cmd, Feed, Out};
use neil_tui::term::host::Engine;
use neil_tui::term::{Msg, Tab, TermKey};
use neil_tui::views::stage::session::SMsg;
use std::sync::Arc;
use std::sync::mpsc::{Receiver, channel};
use std::time::{Duration, Instant};

const PROMPT: &[u8] = b"\x1b[1;32mdemo@neil\x1b[0m:\x1b[1;34m~/acme/web\x1b[0m$ ls\r\n\
\x1b[1;34msrc\x1b[0m  \x1b[1;34mtests\x1b[0m  Cargo.toml  README.md  \xe6\xbc\xa2\xe5\xad\x97.txt\r\n\
\x1b[1;32mdemo@neil\x1b[0m:\x1b[1;34m~/acme/web\x1b[0m$ ";

struct Rig {
    t: TestLoop<App>,
    rx: Receiver<Out>,
    key: TermKey,
    eng: Arc<Engine>,
}

impl Rig {
    fn new(cols: u16, rows: u16) -> Self {
        let id: SessionId = "demo-session-1".parse().unwrap();
        let mut app = App::with_fleet(Fleet::demo(1));
        let (tx, rx) = channel();
        static RT: std::sync::OnceLock<tokio::runtime::Runtime> = std::sync::OnceLock::new();
        let rt = RT.get_or_init(|| {
            tokio::runtime::Builder::new_multi_thread()
                .worker_threads(2)
                .enable_time()
                .build()
                .unwrap()
        });
        app.term.feed = Some(Feed::start(rt.handle(), move |o| {
            let _ = tx.send(o);
        }));
        let mut t = TestLoop::new(app, cols, rows);
        t.msg(neil_tui::Msg::Term(Msg::Session(SMsg::Open(id.clone()))));
        let key = TermKey {
            session: id,
            tab: Tab::Agent,
        };
        assert_eq!(t.core.app.term.sessions.open.as_ref(), Some(&key.session));
        let eng = Engine::test(rows.saturating_sub(5).max(5), cols.saturating_sub(2));
        eng.feed(PROMPT);
        let h = neil_tui::term::HostRef(eng.clone());
        t.msg(neil_tui::Msg::Term(Msg::Watch(key.clone(), h)));
        let mut r = Rig { t, rx, key, eng };
        r.pump();
        r
    }

    /// Delivers what the feed thread sent until it is quiet.
    fn pump(&mut self) {
        let end = Instant::now() + Duration::from_millis(300);
        while let Ok(o) = self.rx.recv_timeout(
            end.saturating_duration_since(Instant::now())
                .min(Duration::from_millis(60)),
        ) {
            self.t.msg(neil_tui::Msg::Term(Msg::Out(o)));
        }
    }

    fn written(&self) -> Vec<u8> {
        // Writes go through the feed thread: wait until they land.
        std::thread::sleep(Duration::from_millis(30));
        self.eng.written.lock().unwrap().clone()
    }

    fn feed(&self) -> &Feed {
        self.t.core.app.term.feed.as_ref().unwrap()
    }
}

#[test]
fn session_pane_snapshots() {
    for (c, r) in [(80, 24), (120, 40), (200, 60)] {
        let rig = Rig::new(c, r);
        let s = rig.t.render();
        assert!(s.contains("demo-session-1"), "{s}");
        assert!(s.contains("README.md"), "{s}");
        assert!(s.contains(" agent "), "{s}");
        rig.t.snapshot("session", &format!("pane_{c}x{r}"));
    }
}

#[test]
fn keys_reach_the_pty_in_order_and_the_prefix_is_neils() {
    let mut r = Rig::new(120, 40);
    r.t.press("enter");
    assert!(
        r.t.core.app.term.live(&r.key),
        "Enter gives the terminal the keyboard"
    );
    r.t.type_text("ls -la")
        .press("enter")
        .press("ctrl+c")
        .press("tab");
    r.t.press("ctrl+g").press("g");
    assert_eq!(r.written(), b"ls -la\r\x03\t\x07");
    // Ctrl+g Esc leaves terminal focus; keys then are Neil's again.
    r.t.press("ctrl+g");
    assert!(r.t.render().contains("Ctrl+g:"), "the prefix hint shows");
    r.t.press("esc");
    assert!(!r.t.core.app.term.live(&r.key));
    r.t.type_text("x");
    assert_eq!(r.written(), b"ls -la\r\x03\t\x07");
}

#[test]
fn paste_is_bracketed_only_when_the_app_asked() {
    let mut r = Rig::new(120, 40);
    r.t.press("enter");
    r.t.paste("echo a\necho b");
    assert_eq!(r.written(), b"echo a echo b");
    r.eng.feed(b"\x1b[?2004h");
    r.pump();
    r.t.paste("x\ny");
    assert_eq!(&r.written()[13..], b"\x1b[200~x\ry\x1b[201~");
}

#[test]
fn full_screen_and_back_restores_the_screen() {
    let mut r = Rig::new(120, 40);
    let before = r.t.render();
    r.t.press("enter").press("ctrl+g").press("z");
    let full = r.t.render();
    assert!(
        !full.contains("Bump dependencies"),
        "no chrome in full screen:\n{full}"
    );
    assert!(full.contains("README.md"));
    r.t.press("ctrl+g").press("z").press("ctrl+g").press("esc");
    r.pump();
    assert_eq!(r.t.render(), before);
}

#[test]
fn drag_selects_and_copy_emits_osc52() {
    let mut r = Rig::new(120, 40);
    let s = r.t.render();
    // The listing row: find "src" on screen and drag over it.
    let (y, line) = s
        .lines()
        .enumerate()
        .find(|(_, l)| l.contains("src  tests"))
        .unwrap();
    let x = line[..line.find("src").unwrap()].chars().count() as u16;
    r.t.drag((x, y as u16), (x + 8, y as u16));
    r.t.press("ctrl+g").press("c");
    let out = String::from_utf8(r.t.core.emitted.clone()).unwrap();
    assert!(out.starts_with("\x1b]52;c;"), "{out:?}\n{}", r.t.render());
    // "src  test" in base64
    assert!(out.contains("c3JjICB0ZXN0"), "{out:?}");
    assert!(r.t.render().contains("Copied 9 characters"));
}

#[test]
fn wheel_scrolls_history_and_typing_goes_live() {
    let mut r = Rig::new(80, 24);
    for i in 0..200 {
        r.eng.feed(format!("out {i}\r\n").as_bytes());
    }
    r.pump();
    let s = r.t.render();
    let y = s.lines().position(|l| l.contains("out 199")).unwrap() as u16;
    r.t.wheel(10, y, -2);
    r.pump();
    assert_eq!(r.t.core.app.term.views[&r.key].back, 6);
    assert!(r.t.render().contains("Scrolled back 6"));
    r.t.press("enter").type_text("q");
    r.pump();
    assert_eq!(r.t.core.app.term.views[&r.key].back, 0);
}

#[test]
fn a_shell_tab_opens_and_cycles() {
    let mut r = Rig::new(120, 40);
    r.t.press("enter").press("ctrl+g").press("s");
    let open = &r.t.core.app.term.sessions.tabs[&r.key.session];
    assert_eq!(open.shells, vec![1]);
    assert_eq!(open.tab, Tab::Shell(1));
    assert!(r.t.render().contains(" sh 1 "));
    r.t.press("ctrl+g").press("]");
    assert_eq!(
        r.t.core.app.term.sessions.tabs[&r.key.session].tab,
        Tab::Agent
    );
    r.t.msg(neil_tui::Msg::Term(Msg::Session(SMsg::Cycle(-1))));
    assert_eq!(
        r.t.core.app.term.sessions.tabs[&r.key.session].tab,
        Tab::Shell(1)
    );
}

#[test]
fn find_scrolls_to_the_match() {
    let mut r = Rig::new(80, 24);
    r.eng.feed(b"needle here\r\n");
    for i in 0..100 {
        r.eng.feed(format!("hay {i}\r\n").as_bytes());
    }
    r.pump();
    r.t.press("/");
    r.t.type_text("needle");
    r.pump();
    let v = &r.t.core.app.term.views[&r.key];
    assert!(v.back > 0, "scrolled to the match");
    assert!(r.t.render().contains("/needle  1/1"), "{}", r.t.render());
    r.t.press("esc");
    r.pump();
    assert_eq!(r.t.core.app.term.views[&r.key].back, 0);
    let _ = r.feed();
    let _ = Cmd::Unwatch;
}

#[test]
fn outside_terminal_focus_neils_keys_pass_the_pane() {
    let mut r = Rig::new(120, 40);
    // The pane has the ring focus but not the keyboard: Esc closes it, Ctrl+Q quits.
    r.t.press("esc");
    assert!(r.t.core.app.term.sessions.open.is_none());
    r.t.press("ctrl+q");
    assert!(r.t.core.quit);
}

#[test]
fn staged_attachments_go_before_the_users_enter() {
    let mut r = Rig::new(120, 40);
    let staged = neil_ui::attach::Staged {
        path: "/tmp/demo/shot.png".into(),
        name: "shot.png".into(),
        image: true,
        bytes: 10,
        thumb: None,
    };
    let id = r.key.session.clone();
    assert!(r.t.core.app.dialogs.attach.tray.stage(&id, staged));
    r.t.press("enter");
    r.t.type_text("look").press("enter").press("enter");
    let w = String::from_utf8(r.written()).unwrap();
    // The staged path, then the user's Enter, once; the next Enter sends nothing more.
    assert!(w.starts_with("look"), "{w:?}");
    assert!(w.contains("shot.png"), "{w:?}");
    assert_eq!(w.matches("shot.png").count(), 1, "{w:?}");
    assert!(w.ends_with("\r\r"), "{w:?}");
    assert!(r.t.core.app.dialogs.attach.tray.staged_for(&id).is_empty());
}

/// The screen cell of the first `needle` on screen.
fn spot(r: &Rig, needle: &str) -> (u16, u16) {
    let s = r.t.render();
    let (y, line) = s
        .lines()
        .enumerate()
        .find(|(_, l)| l.contains(needle))
        .unwrap();
    let x = line[..line.find(needle).unwrap()].chars().count() as u16;
    (x, y as u16)
}

fn emitted(r: &Rig) -> String {
    String::from_utf8(r.t.core.emitted.clone()).unwrap()
}

#[test]
fn the_end_of_a_drag_copies_and_toasts() {
    let mut r = Rig::new(120, 40);
    let (x, y) = spot(&r, "src  tests");
    r.t.drag((x, y), (x + 8, y));
    let out = emitted(&r);
    assert!(out.contains("\x1b]52;c;c3JjICB0ZXN0"), "{out:?}");
    let s = r.t.render();
    assert!(s.contains("Copied 9 chars"), "toast:\n{s}");
    // A plain click (no drag) copies nothing.
    r.t.core.emitted.clear();
    r.t.advance(1000).click(x, y);
    assert!(r.t.core.emitted.is_empty());
}

#[test]
fn right_click_menu_runs_by_key_and_by_click() {
    let mut r = Rig::new(120, 40);
    let (x, y) = spot(&r, "src  tests");
    r.t.right_click(x, y);
    let s = r.t.render();
    for l in ["Copy", "Paste", "Select all", "Clear selection"] {
        assert!(s.contains(l), "{l}:\n{s}");
    }
    assert!(r.t.core.app.term.menu.is_some());
    // Esc closes; nothing reaches the PTY.
    r.t.press("esc");
    assert!(r.t.core.app.term.menu.is_none());
    assert!(r.written().is_empty());
    // Keyboard: down twice to "Select all", Enter copies every line.
    r.t.right_click(x, y)
        .press("down")
        .press("down")
        .press("enter");
    assert!(r.t.core.app.term.menu.is_none());
    assert!(r.t.core.app.term.views[&r.key].sel.is_some());
    let out = emitted(&r);
    assert!(out.starts_with("\x1b]52;c;"), "{out:?}");
    // Clear selection by click on its row.
    r.t.right_click(x, y);
    let at = r.t.core.app.term.menu.as_ref().unwrap().at;
    r.t.click(at.0 + 2, at.1 + 4);
    assert!(r.t.core.app.term.menu.is_none());
    assert!(r.t.core.app.term.views[&r.key].sel.is_none());
    // A press outside the box closes it.
    r.t.right_click(x, y).click(0, 0);
    assert!(r.t.core.app.term.menu.is_none());
}

#[test]
fn mouse_apps_get_the_right_click_and_shift_drag_still_selects() {
    use ratatui::crossterm::event::{KeyModifiers, MouseButton, MouseEvent, MouseEventKind};
    let mut r = Rig::new(120, 40);
    r.eng.feed(b"\x1b[?1000h\x1b[?1006h");
    r.pump();
    let (x, y) = spot(&r, "src  tests");
    r.t.press("enter").right_click(x, y);
    assert!(
        r.t.core.app.term.menu.is_none(),
        "the app asked for the mouse"
    );
    assert!(r.written().starts_with(b"\x1b[<2;"));
    let ev = |kind, col| {
        neil_tui::rt::Input::Mouse(MouseEvent {
            kind,
            column: col,
            row: y,
            modifiers: KeyModifiers::SHIFT,
        })
    };
    let now = Instant::now() + Duration::from_secs(5);
    r.t.core
        .input(ev(MouseEventKind::Down(MouseButton::Left), x), now);
    r.t.core
        .input(ev(MouseEventKind::Drag(MouseButton::Left), x + 8), now);
    r.t.core
        .input(ev(MouseEventKind::Up(MouseButton::Left), x + 8), now);
    assert!(emitted(&r).contains("c3JjICB0ZXN0"), "{:?}", emitted(&r));
}
