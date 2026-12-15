//! Session profiles (docs/design/tui/05-lanes.md L14): the profiles view, a quick session
//! in no project ("Loose sessions"), moving it into a project, the Profile step of the new
//! local session flow. A demo store over an in-memory Db; jobs run inline.
//! Snapshots: `tests/snapshots/lanes_profiles/`.
use neil_core::project::{ActivityId, ActivityKind, NewActivity, ProjectId};
use neil_storage::Db;
use neil_tui::app::{App, Fleet};
use neil_tui::rt::test::TestLoop;
use neil_tui::rt::{Fx, MouseIn, Program};
use neil_tui::ui::Node;
use neil_tui::views::dialogs::memory::Editor;
use neil_tui::views::home::Msg as H;
use neil_tui::views::home::store::{
    LocalStart, RepoCand, RepoKind, SessionProfile, Snapshot, Store,
};
use neil_tui::views::lanes::rows::LOOSE;
use neil_tui::views::lanes::{Msg as L, local, profiles};
use neil_tui::{Msg, views};
use ratatui::crossterm::event::KeyEvent;
use std::path::PathBuf;
use std::rc::Rc;
use std::sync::{Arc, Mutex};

/// Demo data only (acme/*).
struct Demo {
    db: Db,
    profiles: Mutex<Vec<SessionProfile>>,
    /// Keys of the sessions started as quick sessions (listed as loose).
    quick: Mutex<Vec<String>>,
    started: Mutex<Vec<LocalStart>>,
    log: Mutex<Vec<String>>,
}

fn prof(name: &str, first: &str) -> SessionProfile {
    SessionProfile {
        name: name.into(),
        instructions: first.into(),
        ..Default::default()
    }
}

impl Store for Demo {
    fn snapshot(&self) -> Result<Snapshot, String> {
        let mut s = self.db.snapshot()?;
        let q = self.quick.lock().unwrap();
        s.loose = (s.acts.iter())
            .filter(|a| a.project_id.is_none() && q.contains(&a.key))
            .map(|a| a.id)
            .collect();
        Ok(s)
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
    fn assign(&self, acts: &[ActivityId], p: ProjectId) -> Result<usize, String> {
        self.db.assign(acts, p)
    }
    fn local_repos(&self, _p: ProjectId) -> Vec<RepoCand> {
        vec![RepoCand::new("acme/widgets", RepoKind::Checkout)]
    }
    fn start_local(
        &self,
        s: &LocalStart,
        _progress: &(dyn Fn(String) + Sync),
    ) -> Result<String, String> {
        self.started.lock().unwrap().push(s.clone());
        Ok("started".into())
    }
    fn session_profiles(&self) -> Result<Vec<SessionProfile>, String> {
        Ok(self.profiles.lock().unwrap().clone())
    }
    fn session_profile_file(&self, name: &str, create: bool) -> Result<PathBuf, String> {
        let mut v = self.profiles.lock().unwrap();
        if create {
            v.push(prof(name, "Instructions for this kind of session."));
        }
        self.log
            .lock()
            .unwrap()
            .push(format!("file {name} {create}"));
        Ok(PathBuf::from(format!("/demo/session-profiles/{name}.md")))
    }
    fn session_profile_rename(&self, from: &str, to: &str) -> Result<(), String> {
        let mut v = self.profiles.lock().unwrap();
        let p = v.iter_mut().find(|p| p.name == from).ok_or("gone")?;
        p.name = to.into();
        Ok(())
    }
    fn session_profile_remove(&self, name: &str) -> Result<(), String> {
        self.profiles.lock().unwrap().retain(|p| p.name != name);
        Ok(())
    }
    fn start_quick(&self, name: &str) -> Result<String, String> {
        let key = format!("q{}", self.quick.lock().unwrap().len() + 1);
        self.db
            .activities_sync(
                &[NewActivity {
                    kind: ActivityKind::Local,
                    key: key.clone(),
                    title: format!("{name} session"),
                    repo: None,
                    account: None,
                    parent: None,
                }],
                2_000,
            )
            .map_err(|e| e.to_string())?;
        self.quick.lock().unwrap().push(key);
        Ok(format!(
            "Quick session ({name}) started — under Loose sessions"
        ))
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
        let jobs = (self.0.lanes.profiles.as_mut()).map(|s| std::mem::take(&mut s.pending));
        for j in jobs.unwrap_or_default() {
            let out = Mutex::new(vec![]);
            profiles::run(j, self.1.as_ref(), &|m| out.lock().unwrap().push(m));
            for m in out.into_inner().unwrap() {
                self.update(profiles::wrap(m), fx);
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
    db.project_create_under("Billing", None, 1_000).unwrap();
    let s = Arc::new(Demo {
        db,
        profiles: Mutex::new(vec![
            prof("investigate", "You are helping with an investigation."),
            prof("triage", "Sort acme/widgets issues by impact."),
        ]),
        quick: Mutex::default(),
        started: Mutex::default(),
        log: Mutex::default(),
    });
    let mut app = App::with_fleet(Fleet::demo(1));
    app.home.store = Some(s.clone());
    app.lanes.on = true;
    let mut t = TestLoop::new(P(app, s.clone()), c, r);
    t.msg(Msg::Home(H::Reload));
    (t, s)
}

fn lanes(t: &TestLoop<P>) -> &neil_tui::views::lanes::State {
    &t.core.app.0.lanes
}

#[test]
fn quick_session_is_two_keys_and_lands_in_loose_sessions() {
    let (mut t, _) = at(120, 40);
    t.press("shift+q");
    t.snapshot("lanes_profiles", "list_120x40");
    t.press("enter");
    let l = lanes(&t);
    assert!(l.profiles.is_none(), "closed after the start");
    assert!(
        l.status.contains("Quick session (investigate)"),
        "{}",
        l.status
    );
    assert_eq!(l.proj, Some(LOOSE), "Loose sessions is selected");
    let s = t.render();
    assert!(
        s.contains("Loose sessions") && s.contains("investigate session"),
        "{s}"
    );
    t.snapshot("lanes_profiles", "loose_120x40");
    // project keys do not apply to the pseudo-project
    t.press("d");
    assert!(lanes(&t).status.contains("not a project"));
    // m on the session: pick Billing, Enter moves it there; Loose sessions goes away
    t.press("tab").press("m");
    let r = t.render();
    assert!(r.contains("Move investigate session"), "{r}");
    t.press("j").press("enter");
    let snap = t.core.app.0.home.snap.clone();
    assert!(snap.loose.is_empty());
    let a = snap.acts.iter().find(|a| a.key == "q1").unwrap();
    assert!(a.project_id.is_some());
    assert!(!t.render().contains("Loose sessions"));
}

#[test]
fn profiles_are_created_renamed_and_deleted() {
    let (mut t, s) = at(120, 40);
    t.press("shift+q");
    let edited = Rc::new(std::cell::RefCell::new(vec![]));
    let e2 = edited.clone();
    t.core.app.0.lanes.profiles.as_mut().unwrap().editor = Editor(Rc::new(move |p| {
        e2.borrow_mut().push(p.display().to_string());
        Ok(())
    }));
    // a bad name is refused in place
    t.press("n").type_text("Bad Name").press("enter");
    let r = t.render();
    assert!(
        r.contains("A name is 1-64"),
        "{:?}\n{r}",
        lanes(&t).profiles
    );
    for _ in 0.."Bad Name".len() {
        t.press("backspace");
    }
    t.type_text("acme-notes").press("enter");
    assert_eq!(*edited.borrow(), ["/demo/session-profiles/acme-notes.md"]);
    assert_eq!(s.profiles.lock().unwrap().len(), 3);
    // e edits the selected one
    t.press("e");
    assert_eq!(edited.borrow().len(), 2);
    // r renames the selected (the first)
    t.press("r");
    for _ in 0.."investigate".len() {
        t.press("backspace");
    }
    t.type_text("look").press("enter");
    let names = |s: &Demo| -> Vec<String> {
        s.profiles
            .lock()
            .unwrap()
            .iter()
            .map(|p| p.name.clone())
            .collect()
    };
    assert_eq!(names(&s), ["look", "triage", "acme-notes"]);
    t.snapshot("lanes_profiles", "renamed_120x40");
    // d asks, y deletes
    t.press("j").press("d");
    assert!(t.render().contains("Delete profile triage?"));
    t.press("y");
    assert_eq!(names(&s), ["look", "acme-notes"]);
    t.press("esc");
    assert!(lanes(&t).profiles.is_none());
    assert!(
        s.log
            .lock()
            .unwrap()
            .contains(&"file acme-notes true".to_string())
    );
}

#[test]
fn new_local_session_asks_for_the_profile() {
    let (mut t, s) = at(120, 40);
    t.press("shift+l");
    t.type_text("wid").press("enter");
    t.press("enter"); // model: claude's default
    assert!(t.render().contains("Choose a session profile · Billing"));
    t.snapshot("lanes_profiles", "local_profile_120x40");
    // the second row: triage
    t.press("down").press("enter");
    assert!(t.render().contains("Profile: triage"));
    t.type_text("look at the failures").press("enter");
    let got = s.started.lock().unwrap().clone();
    assert_eq!(got.len(), 1);
    assert_eq!(got[0].profile.as_deref(), Some("triage"));
    assert_eq!(got[0].prompt, "look at the failures");
}

#[test]
fn ctrl_k_entries_open_the_profiles_view() {
    let (mut t, _) = at(120, 40);
    let mut fx = Fx::default();
    assert!(views::lanes::open_cmd(
        &mut t.core.app.0,
        "lanes_quick",
        &mut fx
    ));
    assert!(lanes(&t).profiles.is_some());
}
