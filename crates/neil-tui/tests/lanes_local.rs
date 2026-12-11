//! New local session: repositories, working folder, prompt
//! (docs/design/tui/08-local-repos.md). A demo store over an in-memory Db lists repositories
//! and records the start; jobs run inline. Snapshots: `tests/snapshots/lanes_local/`.
use neil_core::project::{ActivityId, ProjectId};
use neil_storage::Db;
use neil_tui::app::{App, Fleet};
use neil_tui::rt::test::TestLoop;
use neil_tui::rt::{Fx, MouseIn, Program};
use neil_tui::ui::Node;
use neil_tui::views::home::Msg as H;
use neil_tui::views::home::store::{LocalStart, Snapshot, Store};
use neil_tui::views::lanes::{Msg as L, local};
use neil_tui::{Msg, views};
use ratatui::crossterm::event::KeyEvent;
use std::sync::{Arc, Mutex};

/// Demo data only (acme/*).
struct Demo {
    db: Db,
    gh: Option<Vec<String>>,
    started: Mutex<Vec<LocalStart>>,
    fail: Option<String>,
}

impl Store for Demo {
    fn snapshot(&self) -> Result<Snapshot, String> {
        self.db.snapshot()
    }
    fn file(&self, a: ActivityId, to: Option<ProjectId>) -> Result<(), String> {
        self.db.file(a, to)
    }
    fn create_project(&self, n: &str, note: &str, r: &[String]) -> Result<ProjectId, String> {
        self.db.create_project(n, note, r)
    }
    fn create_project_under(&self, n: &str, p: Option<ProjectId>) -> Result<ProjectId, String> {
        self.db.create_project_under(n, p)
    }
    fn local_repos(&self, _p: ProjectId) -> Vec<String> {
        vec!["acme/widgets".into(), "acme/api".into()]
    }
    fn gh_repos(&self) -> Option<Vec<String>> {
        self.gh.clone()
    }
    fn start_local(
        &self,
        s: &LocalStart,
        progress: &(dyn Fn(String) + Sync),
    ) -> Result<String, String> {
        progress("acme/api: Receiving objects: 50%".into());
        if let Some(e) = &self.fail {
            return Err(e.clone());
        }
        self.started.lock().unwrap().push(s.clone());
        Ok(format!("session started in {}", s.cwd))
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
        let jobs = (self.0.lanes.local.as_mut()).map(|s| std::mem::take(&mut s.pending));
        for j in jobs.unwrap_or_default() {
            let out = Mutex::new(vec![]);
            local::run(j, self.1.as_ref(), &|m| out.lock().unwrap().push(m));
            for m in out.into_inner().unwrap() {
                self.update(local::wrap(m), fx);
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

fn at(gh: Option<Vec<String>>, fail: Option<&str>, c: u16, r: u16) -> (TestLoop<P>, Arc<Demo>) {
    let db = Db::open_in_memory().unwrap();
    db.project_create_under("Billing", None, 1_000).unwrap();
    let s = Arc::new(Demo {
        db,
        gh,
        started: Mutex::default(),
        fail: fail.map(String::from),
    });
    let mut app = App::with_fleet(Fleet::demo(1));
    app.home.store = Some(s.clone());
    app.lanes.on = true;
    let mut t = TestLoop::new(P(app, s.clone()), c, r);
    t.msg(Msg::Home(H::Reload));
    (t, s)
}

fn gh() -> Option<Vec<String>> {
    Some(vec!["acme/docs".into(), "Acme/API".into()])
}

#[test]
fn picker_local_item_opens_the_repo_step() {
    let (mut t, _) = at(gh(), None, 120, 40);
    // the picker: no sessions, so the first row is "New local Claude session"
    t.press("a").press("enter");
    let s = t.render();
    assert!(s.contains("New local session in Billing"), "{s}");
    assert!(
        t.core.app.0.lanes.picker.is_none(),
        "the picker gives way to the flow"
    );
    assert!(s.contains("acme/docs") && s.contains("acme/widgets"), "{s}");
}

#[test]
fn one_repo_starts_in_its_checkout() {
    let (mut t, s) = at(gh(), None, 120, 40);
    t.press("shift+l");
    t.snapshot("lanes_local", "repos_120x40");
    t.type_text("wid").press("enter");
    t.snapshot("lanes_local", "prompt_120x40");
    t.type_text("fix the build").press("enter");
    let got = s.started.lock().unwrap().clone();
    assert_eq!(
        got,
        [LocalStart {
            project: got[0].project,
            repos: vec!["acme/widgets".into()],
            cwd: "acme/widgets".into(),
            prompt: "fix the build".into(),
        }]
    );
    let l = &t.core.app.0.lanes;
    assert!(l.local.is_none(), "closed after the start");
    assert_eq!(l.status, "session started in acme/widgets");
}

#[test]
fn several_repos_pick_the_working_folder() {
    let (mut t, s) = at(gh(), None, 120, 40);
    t.press("shift+l");
    // rows: acme/api, acme/docs, acme/widgets
    t.press("space")
        .press("down")
        .press("down")
        .press("space")
        .press("enter");
    t.snapshot("lanes_local", "cwd_120x40");
    t.press("down")
        .press("enter")
        .type_text("go")
        .press("enter");
    let got = s.started.lock().unwrap().clone();
    assert_eq!(got[0].repos, ["acme/api", "acme/widgets"]);
    assert_eq!(got[0].cwd, "acme/widgets");
}

#[test]
fn a_failed_start_returns_to_the_prompt_with_the_reason() {
    let (mut t, _) = at(None, Some("acme/api exists and is not a checkout"), 80, 24);
    t.press("shift+l");
    let r = t.render();
    assert!(r.contains("gh not signed in"), "{r}");
    t.snapshot("lanes_local", "repos_no_gh_80x24");
    t.press("enter").type_text("x").press("enter");
    let l = &t.core.app.0.lanes;
    let st = l.local.as_ref().expect("still open");
    assert_eq!(st.step, local::Step::Prompt);
    let r = t.render();
    assert!(r.contains("not a checkout"), "{r}");
    t.snapshot("lanes_local", "error_80x24");
}

#[test]
fn ctrl_k_entry_and_esc_close() {
    let (mut t, _) = at(gh(), None, 120, 40);
    let mut fx = Fx::default();
    assert!(views::lanes::open_cmd(
        &mut t.core.app.0,
        "lanes_local",
        &mut fx
    ));
    assert!(t.core.app.0.lanes.local.is_some());
    t.type_text("zz").press("esc");
    assert!(
        t.core.app.0.lanes.local.is_some(),
        "Esc clears the filter first"
    );
    t.press("esc");
    assert!(t.core.app.0.lanes.local.is_none());
}
