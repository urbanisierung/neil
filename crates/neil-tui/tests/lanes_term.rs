//! The Details lane's terminal (docs/design/tui/05-lanes.md): a terminal activity runs a
//! shell of its own and a session activity shows its agent terminal; focusing Details (or
//! Enter) gives it the keyboard, `Ctrl+g Esc` gives it back. Keys reach the PTY through the
//! real feed thread; one test runs a real shell on a real PTY.
use neil_core::SessionId;
use neil_core::project::{ActivityKind as K, NewActivity};
use neil_storage::Db;
use neil_tui::app::{App, Fleet};
use neil_tui::rt::test::TestLoop;
use neil_tui::rt::{Fx, MouseIn, Program};
use neil_tui::term::feed::{Feed, Out};
use neil_tui::term::host::Engine;
use neil_tui::term::{HostRef, Msg as T, TermKey};
use neil_tui::ui::Node;
use neil_tui::views::home::{Msg as H, store::Store};
use neil_tui::views::lanes::{self, Lane, Msg as L};
use neil_tui::{Msg, views};
use ratatui::crossterm::event::KeyEvent;
use std::sync::Arc;
use std::sync::mpsc::{Receiver, channel};
use std::time::{Duration, Instant};

/// The app with the Db behind it (as tests/lanes.rs); store ops run inline.
struct P(App, Arc<Db>);

impl Program for P {
    type Msg = Msg;
    fn update(&mut self, m: Msg, fx: &mut Fx) {
        let loaded = |db: &Db| Msg::Home(H::Loaded(db.snapshot().map(Arc::new)));
        match m {
            Msg::Home(H::Reload) => views::update(&mut self.0, loaded(&self.1), fx),
            m => views::update(&mut self.0, m, fx),
        }
    }
    fn view(&self) -> Node<Msg> {
        self.0.view()
    }
    fn key(&self, k: &KeyEvent, kitty: bool) -> Option<Msg> {
        self.0.key(k, kitty)
    }
    fn intercept(&self, k: &KeyEvent, kitty: bool, f: Option<&str>) -> Option<Msg> {
        self.0.intercept(k, kitty, f)
    }
    fn text_key(&self, k: &KeyEvent) -> Option<Msg> {
        self.0.text_key(k)
    }
    fn typing(&self) -> bool {
        self.0.typing()
    }
    fn mouse(&self, ev: &MouseIn) -> Option<Msg> {
        self.0.mouse(ev)
    }
    fn raw_mouse(
        &self,
        ev: &ratatui::crossterm::event::MouseEvent,
        under: Option<&neil_tui::rt::Target>,
        now: Instant,
    ) -> Option<Msg> {
        self.0.raw_mouse(ev, under, now)
    }
    fn paste(&self, t: String) -> Option<Msg> {
        self.0.paste(t)
    }
    fn resize(&self, c: u16, r: u16) -> Option<Msg> {
        self.0.resize(c, r)
    }
}

fn rt() -> &'static tokio::runtime::Runtime {
    static RT: std::sync::OnceLock<tokio::runtime::Runtime> = std::sync::OnceLock::new();
    RT.get_or_init(|| {
        tokio::runtime::Builder::new_multi_thread()
            .worker_threads(2)
            .enable_all()
            .build()
            .unwrap()
    })
}

struct Rig {
    t: TestLoop<P>,
    rx: Receiver<Out>,
}

impl Rig {
    /// Project "Billing" holding a terminal activity and the local session `l1`.
    fn new(with_session: bool) -> Self {
        let db = Db::open_in_memory().unwrap();
        let act = |kind, key: &str, title: &str| NewActivity {
            kind,
            key: key.into(),
            title: title.into(),
            repo: Some("acme/billing".into()),
            account: None,
            parent: None,
        };
        db.activities_sync(
            &[
                act(K::Terminal, "plan-1-1-terminal", "terminal in acme/billing"),
                act(K::Local, "l1", "Move invoices to the ledger"),
            ],
            1_000,
        )
        .unwrap();
        let b = db.project_create_under("Billing", None, 1_000).unwrap();
        for (k, key) in [(K::Terminal, "plan-1-1-terminal"), (K::Local, "l1")] {
            let id = db.activity_by_key(k, key).unwrap().unwrap().id;
            db.activity_file(id, Some(b), 1_000).unwrap();
        }
        let db = Arc::new(db);
        let mut app = App::with_fleet(Fleet::demo(1));
        app.home.store = Some(db.clone());
        app.lanes.on = true;
        if with_session {
            app.host.views = Arc::new(vec![session_view("l1")]);
        }
        let (tx, rx) = channel();
        app.term.feed = Some(Feed::start(rt().handle(), move |o| {
            let _ = tx.send(o);
        }));
        let mut t = TestLoop::new(P(app, db), 120, 40);
        t.msg(Msg::Home(H::Reload));
        let mut r = Rig { t, rx };
        r.pump(Duration::from_millis(100));
        r
    }

    fn app(&self) -> &App {
        &self.t.core.app.0
    }

    /// Delivers what the feed thread sent for `d`.
    fn pump(&mut self, d: Duration) {
        let end = Instant::now() + d;
        while let Ok(o) = self
            .rx
            .recv_timeout(end.saturating_duration_since(Instant::now()))
        {
            self.t.msg(Msg::Term(T::Out(o)));
        }
    }

    /// Selects Activities row `i` (the terminal sorts first, then the session).
    fn select(&mut self, i: usize) {
        self.t.msg(Msg::Lanes(L::SelAct(i)));
    }

    /// The test engine behind terminal `k` (it replaces whatever runs there).
    fn engine(&mut self, k: &TermKey) -> Arc<Engine> {
        let e = Engine::test(30, 80);
        e.feed(b"$ ");
        self.t
            .msg(Msg::Term(T::Watch(k.clone(), HostRef(e.clone()))));
        self.pump(Duration::from_millis(100));
        e
    }
}

fn session_view(id: &str) -> neil_board::SessionView {
    use neil_core::{Light, Location};
    use neil_rules::SessionFacts;
    neil_board::SessionView {
        facts: SessionFacts {
            id: id.parse().unwrap(),
            repo: Some("acme/billing".into()),
            status: "running".into(),
            state: "running".into(),
            light: Light::Green,
            age_secs: 60,
            unread: 0,
            context: None,
            blocked_children: 0,
        },
        parent: None,
        title: "Move invoices to the ledger".into(),
        overlay: Default::default(),
        prs: vec![],
        archived: false,
        attention: vec![],
        profile: "default".into(),
        cloud_session_id: None,
        location: Location::Local,
        agent: Default::default(),
        discovered: true,
        subagents: vec![],
        branch: None,
        status_child: false,
        last_change: 0,
        last_seen: None,
        work_dir: None,
        checkout: None,
        clone_plan: None,
    }
}

fn written(e: &Engine) -> Vec<u8> {
    std::thread::sleep(Duration::from_millis(40));
    e.written.lock().unwrap().clone()
}

fn row_of(app: &App, kind: K) -> usize {
    let (rows, _) = lanes::act_rows(app);
    let snap = &app.home.snap;
    rows.iter()
        .position(|r| match r.sel() {
            lanes::rows::ASel::Act(a) => snap.acts.iter().any(|x| x.id == a && x.kind == kind),
            _ => false,
        })
        .expect("the activity is listed")
}

#[test]
fn a_terminal_activity_runs_a_shell_in_details() {
    let mut r = Rig::new(false);
    let i = row_of(r.app(), K::Terminal);
    r.select(i);
    let k = r
        .app()
        .lanes
        .term
        .clone()
        .expect("Details shows the terminal");
    assert!(lanes::is_term_id(&k.session));
    assert!(
        r.app().term.views.contains_key(&k),
        "its shell started and is shown"
    );
    let e = r.engine(&k);
    let s = r.t.render();
    assert!(
        s.contains("Enter or a click types into the terminal"),
        "{s}"
    );
    assert!(!r.app().term.live(&k), "selecting alone types nowhere");

    // Focusing Details gives the shell the keyboard: every key is the program's.
    r.t.press("tab");
    assert_eq!(r.app().lanes.focus, Lane::Details);
    assert!(
        r.app().term.live(&k),
        "focusing Details enters the terminal"
    );
    assert!(r.t.render().contains("Ctrl+g Esc leave the terminal"));
    r.t.type_text("echo hi")
        .press("enter")
        .press("ctrl+c")
        .press("up")
        .press("esc")
        .press("tab")
        .press("h");
    assert_eq!(written(&e), b"echo hi\r\x03\x1b[A\x1b\th");

    // The prefix leaves; Details keeps the focus and its keys are Neil's again.
    r.t.press("ctrl+g").press("esc");
    assert!(!r.app().term.live(&k));
    assert_eq!(r.app().lanes.focus, Lane::Details);
    assert!(r.t.render().contains("Enter/i type"));
    r.t.press("enter");
    assert!(r.app().term.live(&k), "Enter types into it again");
    r.t.press("ctrl+g").press("esc").press("h");
    assert_eq!(r.app().lanes.focus, Lane::Activities);
    r.t.type_text("z");
    assert_eq!(written(&e), b"echo hi\r\x03\x1b[A\x1b\th", "nothing typed");

    // Right at the edge of Activities enters again; `Ctrl+g g` sends Ctrl+g.
    r.t.press("l");
    assert!(r.app().term.live(&k));
    r.t.press("ctrl+g").press("g");
    assert!(written(&e).ends_with(b"\x07"));
    r.t.press("ctrl+g").press("esc");

    // A click in the pane types into it too; a click on another lane leaves.
    let a = r.app().term.views.get(&k).unwrap().pane.area.get();
    assert!(a.width > 0, "the pane was drawn");
    r.t.click(a.x + 2, a.y + 1);
    assert!(r.app().term.live(&k), "a click enters the terminal");
    r.t.click(2, 3);
    assert!(!r.app().term.live(&k), "a click elsewhere leaves it");
}

#[test]
fn details_pane_keys_scroll_and_find_outside_terminal_focus() {
    let mut r = Rig::new(false);
    let i = row_of(r.app(), K::Terminal);
    r.select(i);
    let k = r.app().lanes.term.clone().unwrap();
    let e = r.engine(&k);
    for n in 0..200 {
        e.feed(format!("line {n}\r\n").as_bytes());
    }
    r.pump(Duration::from_millis(150));
    r.t.press("tab").press("ctrl+g").press("esc");
    r.t.press("pageup");
    r.pump(Duration::from_millis(100));
    assert!(r.app().term.views.get(&k).unwrap().back > 0, "history");
    r.t.press("end");
    assert_eq!(r.app().term.views.get(&k).unwrap().back, 0, "live again");
    r.t.press("/");
    assert!(r.t.render().contains("Esc clears"), "find opens");
    r.t.type_text("line 7");
    r.t.press("esc");
    assert_eq!(
        r.app().lanes.focus,
        Lane::Details,
        "Esc closed the find only"
    );
    assert!(written(&e).is_empty(), "nothing reached the shell");
}

#[test]
fn a_local_session_activity_takes_keys_in_details() {
    let mut r = Rig::new(true);
    let i = row_of(r.app(), K::Local);
    r.select(i);
    let id: SessionId = "l1".parse().unwrap();
    assert_eq!(r.app().lanes.opened.as_ref(), Some(&id));
    let k = lanes::shown_term(r.app()).unwrap();
    assert_eq!(k.session, id);
    let e = r.engine(&k);
    // Esc in Activities is the lanes' (it no longer closes the pane under them).
    r.t.press("esc");
    assert_eq!(r.app().term.sessions.open.as_ref(), Some(&id));
    // V8: Esc there moves one lane left; Enter comes back.
    assert_eq!(r.app().lanes.focus, Lane::Projects);
    r.t.press("enter");
    assert_eq!(r.app().lanes.focus, Lane::Activities);
    r.t.press("enter");
    assert_eq!(r.app().lanes.focus, Lane::Details);
    assert!(
        r.app().term.live(&k),
        "Enter on the session enters its terminal"
    );
    r.t.type_text("/help").press("enter");
    assert_eq!(written(&e), b"/help\r");
    r.t.press("ctrl+g").press("esc");
    assert!(!r.app().term.live(&k));
}

/// Regression: after a restart a local session is `failed` (no process). Enter in Details
/// did nothing (it entered a dead pane); it now asks the orchestrator to resume it.
#[test]
fn enter_resumes_a_local_session_left_by_a_restart() {
    let mut r = Rig::new(false);
    let mut v = session_view("l1");
    v.facts.status = "failed".into();
    r.t.core.app.0.host.views = Arc::new(vec![v]);
    r.t.msg(Msg::Home(H::Reload));
    let i = row_of(r.app(), K::Local);
    r.select(i);
    r.t.press("enter");
    let id: SessionId = "l1".parse().unwrap();
    assert!(
        r.app()
            .host
            .unrun
            .iter()
            .any(|c| matches!(c, neil_ui::Cmd::Resume(x) if *x == id)),
        "Enter resumes: {:?}",
        r.app().host.unrun
    );
}

/// A real shell on a real PTY: the Details lane types into it and shows its answer.
#[test]
fn a_real_shell_answers_in_details() {
    let mut r = Rig::new(false);
    let i = row_of(r.app(), K::Terminal);
    r.select(i);
    let k = r.app().lanes.term.clone().unwrap();
    let dir = std::env::temp_dir();
    let e = Engine::shell(rt().handle(), &k.session, &dir, 30, 80, None).expect("a shell");
    r.t.msg(Msg::Lanes(L::TermUp(k.clone(), HostRef(e))));
    r.t.press("tab");
    assert!(r.app().term.live(&k));
    r.pump(Duration::from_millis(300));
    r.t.type_text("echo neil-$((40+2))").press("enter");
    let end = Instant::now() + Duration::from_secs(10);
    loop {
        r.pump(Duration::from_millis(100));
        let s = r.t.render();
        if s.lines()
            .any(|l| l.contains("neil-42") && !l.contains("$(("))
        {
            break;
        }
        assert!(Instant::now() < end, "the shell never answered:\n{s}");
    }
    r.t.press("ctrl+c").press("ctrl+g").press("esc");
    assert!(!r.app().term.live(&k));
}
