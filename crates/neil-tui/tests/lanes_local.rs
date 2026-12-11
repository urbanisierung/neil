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
use neil_tui::views::home::store::{LocalStart, PrLine, RepoCand, RepoKind, Snapshot, Store};
use neil_tui::views::lanes::{Msg as L, local};
use neil_tui::{Msg, views};
use ratatui::crossterm::event::KeyEvent;
use std::sync::{Arc, Mutex};

/// Demo data only (acme/*).
struct Demo {
    db: Db,
    gh: Option<Vec<String>>,
    local: Vec<String>,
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
    fn local_repos(&self, _p: ProjectId) -> Vec<RepoCand> {
        (self.local.iter())
            .map(|s| RepoCand::new(s.clone(), RepoKind::Checkout))
            .collect()
    }
    fn gh_repos(&self) -> Option<Vec<String>> {
        self.gh.clone()
    }
    fn open_prs(&self, repo: &str) -> Result<Vec<PrLine>, String> {
        let pr = |number, t: &str| PrLine {
            number,
            title: t.into(),
        };
        match repo {
            "acme/widgets" => Ok(vec![pr(12, "Fix the build"), pr(31, "Add docs")]),
            _ => Err("gh is not installed".into()),
        }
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

fn at(gh: Option<Vec<String>>, fail: Option<&str>, c: u16, r: u16) -> (TestLoop<P>, Arc<Demo>) {
    let local = vec!["acme/widgets".into(), "acme/api".into()];
    at_with(local, gh, fail, c, r)
}

fn at_with(
    local: Vec<String>,
    gh: Option<Vec<String>>,
    fail: Option<&str>,
    c: u16,
    r: u16,
) -> (TestLoop<P>, Arc<Demo>) {
    let db = Db::open_in_memory().unwrap();
    db.project_create_under("Billing", None, 1_000).unwrap();
    let s = Arc::new(Demo {
        db,
        gh,
        local,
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
    assert!(s.contains("Choose repositories · Billing"), "{s}");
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
    t.snapshot("lanes_local", "model_120x40");
    t.press("enter");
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
            model: None,
            profile: None,
        }]
    );
    let l = &t.core.app.0.lanes;
    assert!(l.local.is_none(), "closed after the start");
    assert_eq!(l.status, "session started in acme/widgets");
}

#[test]
fn a_picked_model_is_passed_and_typing_names_another() {
    let (mut t, s) = at(gh(), None, 120, 40);
    t.press("shift+l");
    t.type_text("wid").press("enter");
    // rows: default, opus, sonnet, haiku; Down three times = haiku
    t.press("down").press("down").press("down").press("enter");
    t.type_text("go").press("enter");
    assert_eq!(s.started.lock().unwrap()[0].model.as_deref(), Some("haiku"));
    // A typed name that is not a suggestion is a row of its own.
    let (mut t, s) = at(gh(), None, 120, 40);
    t.press("shift+l");
    t.type_text("wid").press("enter");
    t.type_text("claude-x-1").press("enter");
    t.type_text("go").press("enter");
    assert_eq!(
        s.started.lock().unwrap()[0].model.as_deref(),
        Some("claude-x-1")
    );
}

#[test]
fn several_repos_pick_the_working_folder() {
    let (mut t, s) = at(gh(), None, 120, 40);
    t.press("shift+l");
    // rows: the checkouts acme/widgets, acme/api, then GitHub's acme/docs
    t.press("space").press("down").press("space").press("enter");
    t.snapshot("lanes_local", "cwd_120x40");
    t.press("down")
        .press("enter")
        .press("enter")
        .type_text("go")
        .press("enter");
    let got = s.started.lock().unwrap().clone();
    assert_eq!(got[0].repos, ["acme/widgets", "acme/api"]);
    assert_eq!(got[0].cwd, "acme/api");
}

#[test]
fn a_failed_start_returns_to_the_prompt_with_the_reason() {
    let (mut t, _) = at(None, Some("acme/api exists and is not a checkout"), 80, 24);
    t.press("shift+l");
    let r = t.render();
    assert!(r.contains("gh not signed in"), "{r}");
    t.snapshot("lanes_local", "repos_no_gh_80x24");
    t.press("enter")
        .press("enter")
        .type_text("x")
        .press("enter");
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

/// No scope, no `[[repos]]`, no checkouts, no gh: the list says what to do, and a typed
/// `owner/name` is a candidate that Space marks.
#[test]
fn empty_list_explains_and_takes_a_typed_repo() {
    let (mut t, s) = at_with(vec![], None, None, 80, 24);
    t.press("shift+l");
    let r = t.render();
    assert!(r.contains("Choose repositories"), "{r}");
    assert!(r.contains("No repositories found"), "{r}");
    assert!(r.contains("type owner/name"), "{r}");
    t.snapshot("lanes_local", "empty_80x24");
    t.resize(120, 40);
    t.snapshot("lanes_local", "empty_120x40");
    t.type_text("acme/widgets").press("space");
    let st = t.core.app.0.lanes.local.as_ref().unwrap();
    assert_eq!(st.marked, ["acme/widgets"]);
    let r = t.render();
    assert!(
        r.contains("[x] acme/widgets") && r.contains("1 marked"),
        "{r}"
    );
    t.press("enter")
        .press("enter")
        .type_text("go")
        .press("enter");
    assert_eq!(s.started.lock().unwrap()[0].repos, ["acme/widgets"]);
}

/// The reads not answered yet: a loading line, not an empty list.
#[test]
fn loading_is_said_in_the_list() {
    let (mut t, _) = at(gh(), None, 80, 24);
    let mut st = local::State::new(1);
    st.pending.clear(); // the reads stay unanswered
    t.core.app.0.lanes.local = Some(st);
    t.msg(local::wrap(local::Msg::Sel(0)));
    let r = t.render();
    assert!(r.contains("Loading repositories"), "{r}");
}

/// The list has the focus, but every letter goes to the filter (`g` in "widgets" once
/// jumped to the top instead).
#[test]
fn letters_type_into_the_filter_not_the_list() {
    let (mut t, _) = at(gh(), None, 80, 24);
    t.press("shift+l").type_text("acme/widgets");
    let st = t.core.app.0.lanes.local.as_ref().unwrap();
    assert_eq!(st.filter, "acme/widgets");
    assert_eq!(st.rows(), ["acme/widgets"]);
    t.press("esc").type_text("gkj");
    assert_eq!(t.core.app.0.lanes.local.as_ref().unwrap().filter, "gkj");
}

/// Space marks the highlighted row (never the filter), `[x]` and the count show it; ↑↓ move
/// the highlight; Enter with nothing marked takes the highlighted one.
#[test]
fn space_marks_and_arrows_move() {
    let (mut t, _) = at(gh(), None, 80, 24);
    t.press("shift+l").press("down").press("space");
    let st = t.core.app.0.lanes.local.as_ref().unwrap();
    assert_eq!((st.sel, st.filter.as_str()), (1, ""));
    assert_eq!(st.marked, ["acme/api"]);
    t.press("down").press("space").press("up");
    let st = t.core.app.0.lanes.local.as_ref().unwrap();
    assert_eq!(st.sel, 1);
    assert_eq!(st.marked, ["acme/api", "acme/docs"]);
    let r = t.render();
    assert!(
        r.contains("[x] acme/api") && r.contains("[ ] acme/widgets"),
        "{r}"
    );
    assert!(r.contains("2 marked"), "{r}");
    t.snapshot("lanes_local", "marked_80x24");
    t.resize(120, 40);
    t.snapshot("lanes_local", "marked_120x40");
    // a pasted space does not reach the filter either
    t.paste("acme/ api");
    assert_eq!(
        t.core.app.0.lanes.local.as_ref().unwrap().filter,
        "acme/api"
    );
    // nothing marked: Enter takes the highlighted row
    let (mut t, _) = at(gh(), None, 80, 24);
    t.press("shift+l")
        .press("down")
        .press("down")
        .press("enter");
    let st = t.core.app.0.lanes.local.as_ref().unwrap();
    assert_eq!(
        (st.step, st.marked.clone()),
        (local::Step::Model, vec!["acme/docs".into()])
    );
}

#[test]
fn watch_pr_picks_a_repository_then_an_open_pull_request() {
    let (mut t, _) = at(gh(), None, 120, 40);
    // the picker: "Watch a pull request" is the fourth start item
    t.press("a");
    for _ in 0..3 {
        t.press("down");
    }
    t.press("enter");
    t.snapshot("lanes_local", "watch_repos_120x40");
    t.press("enter");
    t.snapshot("lanes_local", "watch_prs_120x40");
    let l = &t.core.app.0.lanes;
    assert_eq!(
        l.local.as_ref().map(|s| s.repo.as_str()),
        Some("acme/widgets")
    );
    // Filter by title, then pick: the plain demo cannot add activities, the flow closes.
    t.type_text("docs").press("enter");
    let l = &t.core.app.0.lanes;
    assert!(l.local.is_none());
    assert!(l.status.contains("not available"), "{}", l.status);
}
