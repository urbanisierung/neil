//! The handoff card `H` (S4; `docs/CLOUD_FOLLOW.md`): each failing check with its fix, the
//! brief form when all pass, the cloud start, the ask-to-push fix, the cloud-to-local route
//! with its reason, the `→`/`←` row marks and the `o` jump. A demo store over an in-memory Db;
//! jobs run inline. Snapshots: `tests/snapshots/lanes_handoff/`. Demo data only (acme/*).
use neil_core::SessionId;
use neil_core::project::{ActivityKind, NewActivity};
use neil_orchestrator::branch_here::LocalRoute;
use neil_orchestrator::handoff::{self as h, Check, GitFacts, Link};
use neil_storage::Db;
use neil_tui::app::{App, Fleet};
use neil_tui::rt::test::TestLoop;
use neil_tui::rt::{Fx, MouseIn, Program};
use neil_tui::ui::Node;
use neil_tui::views::home::Msg as H;
use neil_tui::views::home::store::{Snapshot, Store};
use neil_tui::views::lanes::{Msg as L, handoff};
use neil_tui::{Msg, views};
use ratatui::crossterm::event::KeyEvent;
use std::sync::{Arc, Mutex};

const LOCAL: &str = "demo-l1";
const CLOUD: &str = "demo-c1";

struct Demo {
    db: Db,
    facts: Mutex<GitFacts>,
    links: Mutex<Vec<Link>>,
    calls: Mutex<Vec<String>>,
    route: Mutex<Result<LocalRoute, String>>,
}

fn pass() -> GitFacts {
    GitFacts {
        branch: Some("feat/login".into()),
        repo: Some("acme/widgets".into()),
        changed: Some(0),
        on_origin: Some(true),
        ahead: Some(0),
        behind: Some(0),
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
    fn handoff_links(&self) -> Result<Vec<Link>, String> {
        Ok(self.links.lock().unwrap().clone())
    }
    fn handoff_checks(&self, s: &SessionId) -> Result<(Vec<Check>, String), String> {
        assert_eq!(s.as_str(), LOCAL);
        let f = self.facts.lock().unwrap().clone();
        let checks = h::checks_of(&f, &|r| r.starts_with("acme/"));
        let brief = h::brief(&h::BriefInput {
            title: "fix login".into(),
            repo: f.repo.clone(),
            branch: f.branch.clone(),
            last_prompt: Some("make the login form accept long names".into()),
            status: checks
                .iter()
                .map(|c| format!("{} {}", c.glyph(), c.line))
                .collect(),
        });
        Ok((checks, brief))
    }
    fn handoff_ask_push(&self, s: &SessionId) -> Result<String, String> {
        self.calls.lock().unwrap().push(format!("ask_push:{s}"));
        Ok("Asked the session to commit and push; r checks again".into())
    }
    fn handoff_cloud(&self, s: &SessionId, brief: &str) -> Result<String, String> {
        self.calls
            .lock()
            .unwrap()
            .push(format!("cloud:{s}:{}", brief.len()));
        self.calls.lock().unwrap().push(brief.to_string());
        self.links.lock().unwrap().push(Link {
            local: s.clone(),
            cloud: CLOUD.parse().unwrap(),
        });
        Ok("Started in the cloud: the rows are linked (→ / ←)".into())
    }
    fn handoff_route(&self, s: &SessionId) -> Result<LocalRoute, String> {
        assert_eq!(s.as_str(), CLOUD);
        self.route.lock().unwrap().clone()
    }
    fn handoff_local(&self, s: &SessionId, teleport: bool) -> Result<String, String> {
        self.calls
            .lock()
            .unwrap()
            .push(format!("local:{s}:{teleport}"));
        Ok("Teleported: the session continues here".into())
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
        for j in std::mem::take(&mut self.0.lanes.handoff.pending) {
            let out = Mutex::new(vec![]);
            handoff::run(j, self.1.as_ref(), &|m| out.lock().unwrap().push(m));
            for m in out.into_inner().unwrap() {
                self.update(handoff::wrap(m), fx);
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

fn at(c: u16, r: u16, facts: GitFacts) -> (TestLoop<P>, Arc<Demo>) {
    let db = Db::open_in_memory().unwrap();
    let p = db.project_create_under("Billing", None, 1_000).unwrap();
    let acts = [
        (ActivityKind::Local, LOCAL, "fix login"),
        (ActivityKind::Cloud, CLOUD, "fix login (cloud)"),
        (ActivityKind::Terminal, "demo-t1", "shell"),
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
        facts: Mutex::new(facts),
        links: Mutex::default(),
        calls: Mutex::default(),
        route: Mutex::new(Ok(LocalRoute::Worktree {
            why: "this folder has changes, a separate worktree is used".into(),
        })),
    });
    let mut app = App::with_fleet(Fleet::demo(1));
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

/// Focus Activities and select the row titled `title`.
fn pick(t: &mut TestLoop<P>, title: &str) {
    t.press("tab");
    for _ in 0..6 {
        if selected_title(t).as_deref() == Some(title) {
            return;
        }
        t.press("j");
    }
    panic!("no row {title}: {}", t.render());
}

fn calls(s: &Demo) -> Vec<String> {
    s.calls.lock().unwrap().clone()
}

const SIZES: [(u16, u16); 3] = [(80, 24), (120, 40), (200, 60)];

/// Each failing check: its `✗`/`?` line and its fix line, at every size.
#[test]
fn each_failing_check_shows_its_fix() {
    let cases: [(&str, GitFacts, &str, &str); 4] = [
        (
            "scope",
            GitFacts {
                repo: Some("other/tool".into()),
                ..pass()
            },
            "not in this profile's cloud scope",
            "cloud_scope",
        ),
        (
            "dirty",
            GitFacts {
                changed: Some(2),
                ..pass()
            },
            "2 changed files not committed",
            "Ask the session to commit and push",
        ),
        (
            "unpushed",
            GitFacts {
                ahead: Some(3),
                ..pass()
            },
            "3 commits not pushed",
            "Ask the session to push",
        ),
        (
            "behind",
            GitFacts {
                behind: Some(1),
                ..pass()
            },
            "1 commit on origin not here",
            "pull and push",
        ),
    ];
    for (name, facts, line, fix) in cases {
        for (c, r) in SIZES {
            let (mut t, _) = at(c, r, facts.clone());
            pick(&mut t, "fix login");
            t.press("shift+h");
            let card = lanes(&t).handoff.card.as_ref().expect("card");
            assert!(
                !handoff::typing(&t.core.app.0),
                "no brief while a check fails"
            );
            assert!(card.error.is_none());
            let screen = t.render();
            assert!(screen.contains('✗'), "{name}: {screen}");
            if c >= 120 {
                assert!(screen.contains(line), "{name}: {screen}");
                assert!(screen.contains(fix), "{name}: {screen}");
            }
            t.snapshot("lanes_handoff", &format!("check_{name}_{c}x{r}"));
        }
    }
}

#[test]
fn all_green_opens_the_brief_and_ctrl_s_starts_the_cloud_session() {
    for (c, r) in SIZES {
        let (mut t, s) = at(c, r, pass());
        pick(&mut t, "fix login");
        t.press("shift+h");
        assert!(handoff::typing(&t.core.app.0), "brief field has the keys");
        t.snapshot("lanes_handoff", &format!("brief_{c}x{r}"));
        if c != 120 {
            continue;
        }
        // Every printable key types into the brief, `p` and `c` too.
        t.type_text(" pc");
        let b = lanes(&t).handoff.card.as_ref().unwrap().brief().unwrap();
        assert!(b.ends_with(" pc"), "{b}");
        assert!(b.contains("Branch: feat/login"));
        assert!(b.contains("Last request: make the login form"));
        t.press("ctrl+s");
        assert!(lanes(&t).handoff.card.is_none(), "closed after the start");
        let cl = calls(&s);
        assert!(cl[0].starts_with(&format!("cloud:{LOCAL}:")), "{cl:?}");
        assert!(cl[1].ends_with(" pc"));
        assert!(lanes(&t).status.starts_with("Started in the cloud"));
        // Both rows are linked: → on the local row, ← on the cloud row.
        let screen = t.render();
        assert!(screen.contains('→') && screen.contains('←'), "{screen}");
        t.snapshot("lanes_handoff", "linked_120x40");
        // `o` on the local row jumps to the cloud row and back.
        t.press("o");
        assert_eq!(selected_title(&t).as_deref(), Some("fix login (cloud)"));
        t.press("o");
        assert_eq!(selected_title(&t).as_deref(), Some("fix login"));
    }
}

#[test]
fn p_asks_the_session_to_push_and_r_checks_again() {
    let (mut t, s) = at(
        120,
        40,
        GitFacts {
            on_origin: Some(false),
            ahead: None,
            behind: None,
            ..pass()
        },
    );
    pick(&mut t, "fix login");
    t.press("shift+h");
    // Without passing checks Ctrl+S refuses and says why.
    t.press("ctrl+s");
    let e = lanes(&t).handoff.card.as_ref().unwrap().error.clone();
    assert!(e.unwrap().contains("Every check must pass"));
    t.press("p");
    assert_eq!(calls(&s), [format!("ask_push:{LOCAL}")]);
    assert!(lanes(&t).status.starts_with("Asked the session"));
    assert!(lanes(&t).handoff.card.is_some(), "the card stays open");
    *s.facts.lock().unwrap() = pass();
    t.press("r");
    assert!(handoff::typing(&t.core.app.0), "all green now: the brief");
    // `c` copies the brief while the checks fail; Esc closes.
    t.press("esc");
    assert!(lanes(&t).handoff.card.is_none());
}

#[test]
fn cloud_session_preselects_the_route_with_its_reason() {
    for (c, r) in SIZES {
        let (mut t, s) = at(c, r, pass());
        pick(&mut t, "fix login (cloud)");
        t.press("shift+h");
        let screen = t.render();
        assert!(
            screen.contains("this folder has changes"),
            "{c}x{r}: {screen}"
        );
        t.snapshot("lanes_handoff", &format!("route_{c}x{r}"));
        if c != 120 {
            continue;
        }
        t.press("ctrl+s");
        assert_eq!(calls(&s), [format!("local:{CLOUD}:true")]);
        assert!(lanes(&t).handoff.card.is_none());
        // Alongside: → then Ctrl+S.
        t.press("shift+h").press("right").press("ctrl+s");
        assert_eq!(calls(&s)[1], format!("local:{CLOUD}:false"));
    }
}

#[test]
fn no_route_says_why_and_other_rows_are_refused() {
    let (mut t, s) = at(120, 40, pass());
    *s.route.lock().unwrap() = Err("No checkout of acme/widgets known".into());
    pick(&mut t, "fix login (cloud)");
    t.press("shift+h");
    assert!(t.render().contains("No checkout of acme/widgets known"));
    t.press("ctrl+s");
    assert!(calls(&s).is_empty());
    t.snapshot("lanes_handoff", "no_route_120x40");
    t.press("esc");
    assert!(lanes(&t).handoff.card.is_none());
    let (mut t, _) = at(120, 40, pass());
    pick(&mut t, "shell");
    t.press("shift+h");
    assert!(lanes(&t).handoff.card.is_none());
    assert!(lanes(&t).status.contains("Handoff is for sessions"));
}
