//! Instances that know each other in the lanes (`tui9-instances`, docs/PROFILES.md): the
//! `I` card, the `⧉` row glyph, "live in <name>" in Details, the ask before this window
//! takes the keyboard, `schedules: run by …` and `instances: unknown`. A demo store over an
//! in-memory Db; the snapshot is sent as the heartbeat watcher would. Snapshots:
//! `tests/snapshots/lanes_instances/`.
use neil_core::instance::{Peer, Snapshot};
use neil_core::project::{ActivityKind, NewActivity};
use neil_storage::Db;
use neil_tui::app::{App, Fleet};
use neil_tui::rt::test::TestLoop;
use neil_tui::rt::{Fx, MouseIn, Program};
use neil_tui::ui::Node;
use neil_tui::views::home::Msg as H;
use neil_tui::views::home::store::{Snapshot as Snap, Store};
use neil_tui::views::lanes::{Msg as L, instances};
use neil_tui::{Msg, views};
use ratatui::crossterm::event::KeyEvent;
use std::sync::Arc;

const NOW: i64 = 1_000_000;

/// Demo data only (acme/*).
struct Demo {
    db: Db,
}

impl Store for Demo {
    fn snapshot(&self) -> Result<Snap, String> {
        self.db.snapshot()
    }
    fn file(
        &self,
        a: neil_core::project::ActivityId,
        to: Option<neil_core::project::ProjectId>,
    ) -> Result<(), String> {
        self.db.file(a, to)
    }
    fn create_project(
        &self,
        n: &str,
        note: &str,
        r: &[String],
    ) -> Result<neil_core::project::ProjectId, String> {
        self.db.create_project(n, note, r)
    }
}

struct P(App, Arc<Demo>);

impl Program for P {
    type Msg = Msg;
    fn update(&mut self, m: Msg, fx: &mut Fx) {
        let loaded = |s: &Demo| Msg::Home(H::Loaded(s.snapshot().map(Arc::new)));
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
    fn paste(&self, t: String) -> Option<Msg> {
        self.0.paste(t)
    }
    fn resize(&self, c: u16, r: u16) -> Option<Msg> {
        self.0.resize(c, r)
    }
}

fn peer(nonce: &str, name: &str, started: i64, sessions: &[&str]) -> Peer {
    Peer {
        nonce: nonce.into(),
        name: name.into(),
        profile: "work".into(),
        pid: 4242,
        started_ms: started,
        beat_ms: NOW,
        sessions: sessions.iter().map(|s| s.to_string()).collect(),
    }
}

/// This window is `demo-b`; `demo-a` started first, leads `work` and hosts `demo-s1`.
fn two(ok: bool) -> Snapshot {
    Snapshot {
        me: "b".into(),
        peers: vec![
            peer("a", "demo-a", 1, &["demo-s1"]),
            peer("b", "demo-b", 2, &[]),
        ],
        at_ms: NOW,
        ok,
    }
}

/// The board's view of a running local session (its pane can be drawn here).
fn session_view(id: &str) -> neil_board::SessionView {
    use neil_core::{Light, Location};
    use neil_rules::SessionFacts;
    neil_board::SessionView {
        facts: SessionFacts {
            id: id.parse().unwrap(),
            repo: Some("acme/widgets".into()),
            status: "running".into(),
            state: "running".into(),
            light: Light::Green,
            age_secs: 60,
            unread: 0,
            context: None,
            blocked_children: 0,
        },
        parent: None,
        title: "post release notes".into(),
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

fn at(c: u16, r: u16) -> TestLoop<P> {
    at_with(c, r, false)
}

fn at_with(c: u16, r: u16, hosted: bool) -> TestLoop<P> {
    let db = Db::open_in_memory().unwrap();
    let p = db.project_create_under("Billing", None, 1_000).unwrap();
    let acts = [
        (ActivityKind::Local, "demo-s1", "post release notes"),
        (ActivityKind::Local, "demo-s2", "triage flaky test"),
    ];
    let new: Vec<NewActivity> = acts
        .iter()
        .map(|(kind, key, title)| NewActivity {
            kind: *kind,
            key: (*key).into(),
            title: (*title).into(),
            repo: Some("acme/widgets".into()),
            account: None,
            parent: None,
        })
        .collect();
    db.activities_sync(&new, 2_000).unwrap();
    let ids: Vec<_> = db.snapshot().unwrap().acts.iter().map(|a| a.id).collect();
    db.assign(&ids, p).unwrap();
    let s = Arc::new(Demo { db });
    let mut app = App::with_fleet(Fleet::demo(1));
    app.clock = std::rc::Rc::new(|| NOW);
    app.home.store = Some(s.clone());
    app.lanes.on = true;
    if hosted {
        app.host.views = Arc::new(vec![session_view("demo-s1")]);
    }
    let mut t = TestLoop::new(P(app, s), c, r);
    t.msg(Msg::Home(H::Reload));
    t
}

fn snap(t: &mut TestLoop<P>, s: Snapshot) {
    t.msg(Msg::Lanes(L::Instances(instances::Msg::Snap(Arc::new(s)))));
}

fn status(t: &TestLoop<P>) -> String {
    t.core.app.0.lanes.status.clone()
}

/// Focus Activities and select the row titled `title`.
fn pick(t: &mut TestLoop<P>, title: &str) {
    t.press("tab");
    for _ in 0..5 {
        let app = &t.core.app.0;
        if let Some(views::lanes::rows::ASel::Act(a)) = views::lanes::selected(app)
            && app
                .home
                .snap
                .acts
                .iter()
                .any(|x| x.id == a && x.title == title)
        {
            return;
        }
        t.press("j");
    }
    panic!("no row {title}: {}", t.render());
}

#[test]
fn single_instance_shows_nothing_new() {
    let mut t = at(120, 40);
    pick(&mut t, "post release notes");
    let r = t.render();
    assert!(!r.contains(instances::GLYPH), "{r}");
    assert!(
        !r.contains("schedules:") && !r.contains("instances:"),
        "{r}"
    );
    // Enter in Details is not asked about.
    t.press("l").press("i");
    assert!(t.core.app.0.lanes.instances.ask.is_none());
    t.press("shift+i");
    assert!(t.render().contains("this Neil runs alone"));
    t.snapshot("lanes_instances", "card_alone_120x40");
    t.press("esc");
    assert!(!t.core.app.0.lanes.instances.card);
}

#[test]
fn card_lists_instances_leader_first() {
    for (c, r) in [(80, 24), (120, 40), (200, 60)] {
        let mut t = at(c, r);
        snap(&mut t, two(true));
        t.press("shift+i");
        let out = t.render();
        assert!(
            out.contains("demo-a") && out.contains("demo-b  work (this)"),
            "{out}"
        );
        assert!(out.contains("schedules: work"), "{out}");
        t.snapshot("lanes_instances", &format!("card_{c}x{r}"));
        t.press("esc");
        assert!(!t.core.app.0.lanes.instances.card);
    }
}

#[test]
fn row_glyph_details_line_and_run_by() {
    for (c, r) in [(80, 24), (120, 40), (200, 60)] {
        let mut t = at(c, r);
        snap(&mut t, two(true));
        pick(&mut t, "post release notes");
        let out = t.render();
        assert!(out.contains(instances::GLYPH), "{out}");
        assert!(out.contains("schedules: run"), "{out}");
        if c >= 120 {
            assert!(out.contains("⧉ live in demo-a"), "{out}");
        }
        t.snapshot("lanes_instances", &format!("rows_{c}x{r}"));
    }
}

#[test]
fn unknown_registry_says_so() {
    let mut t = at(120, 40);
    snap(&mut t, two(false));
    let out = t.render();
    assert!(out.contains("instances: unknown"), "{out}");
    assert!(!out.contains("run by"), "{out}");
    t.snapshot("lanes_instances", "unknown_120x40");
}

#[test]
fn enter_asks_before_taking_the_keyboard_or_says_why_not() {
    let mut t = at(120, 40);
    snap(&mut t, two(true));
    pick(&mut t, "post release notes");
    // Not hosted here: nothing to type into, so it says where.
    t.press("l").press("i");
    assert!(status(&t).contains("type in that window"), "{}", status(&t));
    assert!(t.core.app.0.lanes.instances.ask.is_none());
    // Its pane is open here: asked first; any key but y keeps it there.
    let mut t = at_with(120, 40, true);
    snap(&mut t, two(true));
    pick(&mut t, "post release notes");
    assert!(t.core.app.0.lanes.opened.is_some());
    assert!(t.render().contains("read-only here"));
    t.snapshot("lanes_instances", "pane_120x40");
    // Moving to Details keeps it read-only (a local pane takes the keyboard otherwise).
    t.press("l");
    assert!(t.core.app.0.term.focus.is_none());
    t.press("i");
    assert_eq!(t.core.app.0.lanes.instances.ask.as_deref(), Some("demo-a"));
    assert!(status(&t).contains("y takes the keyboard"));
    t.press("n");
    assert!(t.core.app.0.lanes.instances.ask.is_none());
    assert_eq!(status(&t), "Not taken: the keyboard stays in demo-a");
    assert!(t.core.app.0.term.focus.is_none());
    t.press("i").press("y");
    assert!(t.core.app.0.lanes.instances.ask.is_none());
    assert!(status(&t).starts_with("Typing here"), "{}", status(&t));
    assert!(
        t.core.app.0.term.focus.is_some(),
        "y gave this window the keyboard"
    );
    // Another session is not live elsewhere: no ask.
    let mut t = at(120, 40);
    snap(&mut t, two(true));
    pick(&mut t, "triage flaky test");
    t.press("l").press("i");
    assert!(t.core.app.0.lanes.instances.ask.is_none());
    assert!(!status(&t).contains("Live in"));
}
