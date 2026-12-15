//! Session grants in the lanes (TUI round 3, E9; `docs/GRANTS.md`): `G` on a waiting local
//! session, pins, duration, use limit, `Ctrl+S`, the row glyph, Details, `d` revoke, revoke
//! all, and why not for cloud and opencode sessions. A demo store over an in-memory Db; jobs
//! run inline. Snapshots: `tests/snapshots/lanes_grants/`.
use neil_core::SessionId;
use neil_core::project::{ActivityKind, NewActivity};
use neil_orchestrator::grants::{self as g, Grant, Pending, Spec};
use neil_storage::Db;
use neil_tui::app::{App, Fleet};
use neil_tui::rt::test::TestLoop;
use neil_tui::rt::{Fx, MouseIn, Program};
use neil_tui::ui::Node;
use neil_tui::views::home::Msg as H;
use neil_tui::views::home::store::{Snapshot, Store};
use neil_tui::views::lanes::{Msg as L, grants};
use neil_tui::{Msg, views};
use ratatui::crossterm::event::KeyEvent;
use serde_json::json;
use std::sync::{Arc, Mutex};

const LOCAL: &str = "demo-s1";
const OPENCODE: &str = "demo-s2";

/// Demo data only (acme/*).
struct Demo {
    db: Db,
    live: Mutex<Vec<Grant>>,
    created: Mutex<Vec<Spec>>,
}

fn pending() -> Pending {
    let input = json!({"channel": "C123", "text": "Release notes for acme/widgets",
        "thread": {"ts": "1712.42"}, "count": 3});
    Pending {
        tool: "mcp__slack__post_message".into(),
        args: g::args_of(&input, |v| v.starts_with("ghp_")),
        at_ms: 0,
    }
}

impl Store for Demo {
    fn snapshot(&self) -> Result<Snapshot, String> {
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
    fn grants(&self) -> Result<Vec<Grant>, String> {
        Ok(self.live.lock().unwrap().clone())
    }
    fn grant_call(&self, s: &SessionId) -> Result<Pending, String> {
        match s.as_str() {
            LOCAL => Ok(pending()),
            OPENCODE => Err("grants need claude: opencode has no hook layer".into()),
            _ => Err("no MCP tool prompt is waiting in this session".into()),
        }
    }
    fn grant_create(&self, spec: Spec) -> Result<String, String> {
        self.created.lock().unwrap().push(spec.clone());
        let g = spec
            .build(
                format!("g{}", self.created.lock().unwrap().len()),
                0,
                480,
                |_| false,
            )
            .map_err(|e| e.to_string())?;
        let line = format!("Granted {}", g.sentence(0));
        self.live.lock().unwrap().push(g);
        Ok(line)
    }
    fn grant_revoke(&self, id: Option<&str>) -> Result<usize, String> {
        let mut v = self.live.lock().unwrap();
        let before = v.len();
        v.retain(|g| id.is_some_and(|id| g.id != id));
        Ok(before - v.len())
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
        for op in std::mem::take(&mut self.0.lanes.pending) {
            let r = op.run(self.1.as_ref());
            views::update(&mut self.0, Msg::Lanes(L::Ran(r)), fx);
            views::update(&mut self.0, loaded(&self.1), fx);
        }
        for j in std::mem::take(&mut self.0.lanes.grants.pending) {
            let out = Mutex::new(vec![]);
            grants::run(j, self.1.as_ref(), &|m| out.lock().unwrap().push(m));
            for m in out.into_inner().unwrap() {
                self.update(grants::wrap(m), fx);
            }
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

fn at(c: u16, r: u16) -> (TestLoop<P>, Arc<Demo>) {
    let db = Db::open_in_memory().unwrap();
    let p = db.project_create_under("Billing", None, 1_000).unwrap();
    let acts = [
        (ActivityKind::Local, LOCAL, "post release notes"),
        (ActivityKind::Local, OPENCODE, "opencode triage"),
        (ActivityKind::Cloud, "demo-c1", "cloud review"),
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
    let s = Arc::new(Demo {
        db,
        live: Mutex::default(),
        created: Mutex::default(),
    });
    let mut app = App::with_fleet(Fleet::demo(1));
    // Grants are made at 0 by the demo store: the clock stands there (stable times left).
    app.clock = std::rc::Rc::new(|| 0);
    app.home.store = Some(s.clone());
    app.lanes.on = true;
    let mut t = TestLoop::new(P(app, s.clone()), c, r);
    t.msg(Msg::Home(H::Reload));
    (t, s)
}

fn lanes(t: &TestLoop<P>) -> &neil_tui::views::lanes::State {
    &t.core.app.0.lanes
}

/// Focus Activities and select the row titled `title`.
fn pick(t: &mut TestLoop<P>, title: &str) {
    t.press("tab");
    for _ in 0..5 {
        if t.render()
            .lines()
            .any(|l| l.contains(&format!("▶ {title}")))
            || selected_title(t).as_deref() == Some(title)
        {
            return;
        }
        t.press("j");
    }
    panic!("no row {title}: {}", t.render());
}

fn selected_title(t: &TestLoop<P>) -> Option<String> {
    let app = &t.core.app.0;
    match views::lanes::selected(app)? {
        views::lanes::rows::ASel::Act(a) => app
            .home
            .snap
            .acts
            .iter()
            .find(|x| x.id == a)
            .map(|x| x.title.clone()),
        _ => None,
    }
}

#[test]
fn g_opens_the_dialog_pins_ids_and_creates_a_grant() {
    for (c, r) in [(80, 24), (120, 40), (200, 60)] {
        let (mut t, s) = at(c, r);
        pick(&mut t, "post release notes");
        t.press("shift+g");
        let d = lanes(&t).grants.dialog.as_ref().expect("dialog");
        // Rows in key order: channel, count, text, thread.ts. channel and thread.ts are
        // pre-checked; count is not an id; the text never is.
        assert_eq!(d.pins, [true, false, false, true], "{:?}", d.call);
        t.snapshot("lanes_grants", &format!("dialog_{c}x{r}"));
        if c != 120 {
            continue;
        }
        // Space unpins the thread, → makes it 4 h, ↓ → a use limit of 1.
        t.press("j").press("j").press("j").press("space");
        t.press("j").press("right");
        t.press("j").press("right");
        let d = lanes(&t).grants.dialog.as_ref().unwrap();
        assert_eq!(
            grants::sentence(&d.spec().unwrap()),
            "Allow slack · post_message with channel C123, in this session, for 4 h, once"
        );
        t.press("ctrl+s");
        assert!(lanes(&t).grants.dialog.is_none(), "closed after create");
        assert!(
            lanes(&t).status.starts_with("Granted"),
            "{}",
            lanes(&t).status
        );
        let spec = s.created.lock().unwrap()[0].clone();
        assert_eq!(spec.pins.len(), 1);
        assert_eq!(spec.pins[0].pointer, "/channel");
        assert_eq!((spec.minutes, spec.max_uses), (Some(240), Some(1)));
        // The row carries the glyph; the Details lane lists the grant in words.
        let r = t.render();
        assert!(r.contains(grants::GLYPH), "{r}");
        t.snapshot("lanes_grants", "granted_120x40");
    }
}

#[test]
fn d_revokes_in_the_dialog_and_revoke_all_clears() {
    let (mut t, s) = at(120, 40);
    pick(&mut t, "post release notes");
    t.press("shift+g").press("ctrl+s");
    assert_eq!(s.live.lock().unwrap().len(), 1);
    t.press("shift+g");
    // The grant row is after the 4 arguments, duration and use limit.
    for _ in 0..6 {
        t.press("j");
    }
    t.snapshot("lanes_grants", "revoke_120x40");
    t.press("d");
    assert!(s.live.lock().unwrap().is_empty());
    assert!(lanes(&t).grants.live.is_empty());
    t.press("esc");
    t.press("shift+g").press("ctrl+s").press("esc");
    assert_eq!(s.live.lock().unwrap().len(), 1);
    t.msg(Msg::Lanes(L::Grants(grants::Msg::RevokeAll)));
    assert!(s.live.lock().unwrap().is_empty());
    assert_eq!(lanes(&t).status, "Revoked 1 grant");
    assert!(!t.render().contains(grants::GLYPH));
}

#[test]
fn nothing_pinned_is_refused() {
    let (mut t, s) = at(120, 40);
    pick(&mut t, "post release notes");
    t.press("shift+g").press("space");
    t.press("j").press("j").press("j").press("space");
    t.press("ctrl+s");
    let d = lanes(&t).grants.dialog.as_ref().expect("still open");
    assert!(d.error.as_deref().unwrap().contains("Pin at least one"));
    assert!(s.created.lock().unwrap().is_empty());
    // Short text can be pinned by hand but is never suggested.
    let a = &d.call.as_ref().unwrap().as_ref().unwrap().args[2];
    assert_eq!(a.pin.pointer, "/text");
    assert!(a.ok && !a.suggested);
}

#[test]
fn cloud_and_opencode_sessions_say_why_not() {
    let (mut t, _) = at(120, 40);
    pick(&mut t, "cloud review");
    t.press("shift+g");
    assert!(lanes(&t).grants.dialog.is_none());
    assert!(
        lanes(&t).status.contains("claude.ai"),
        "{}",
        lanes(&t).status
    );
    let (mut t, _) = at(120, 40);
    pick(&mut t, "opencode triage");
    t.press("shift+g");
    let r = t.render();
    assert!(r.contains("opencode has no hook layer"), "{r}");
    t.snapshot("lanes_grants", "opencode_120x40");
    t.press("ctrl+s");
    assert!(lanes(&t).grants.dialog.as_ref().unwrap().error.is_some());
}
