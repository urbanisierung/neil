//! Session branches and PRs under their activity in the Activities lane
//! (docs/design/tui/05-lanes.md L14). Snapshots: `tests/snapshots/lanes/refs_*`.
use neil_core::project::{ActivityKind as K, NewActivity};
use neil_storage::{Db, PrMatch};
use neil_tui::app::{App, Fleet};
use neil_tui::rt::test::TestLoop;
use neil_tui::rt::{Fx, Program};
use neil_tui::ui::Node;
use neil_tui::views::home::Msg as H;
use neil_tui::views::home::store::{BranchLine, PrRef, Store};
use neil_tui::views::lanes::{self, Msg as L, rows::ASel};
use neil_tui::{Msg, views};
use ratatui::crossterm::event::KeyEvent;
use std::sync::{Arc, Mutex};

struct P(App, Arc<Db>);

impl Program for P {
    type Msg = Msg;
    fn update(&mut self, m: Msg, fx: &mut Fx) {
        match m {
            Msg::Home(H::Reload) => {
                let s = Msg::Home(H::Loaded(self.1.snapshot().map(Arc::new)));
                views::update(&mut self.0, s, fx)
            }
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
    fn resize(&self, c: u16, r: u16) -> Option<Msg> {
        self.0.resize(c, r)
    }
}

const REPO: &str = "acme/widgets";

fn act(kind: K, key: &str, title: &str) -> NewActivity {
    NewActivity {
        kind,
        key: key.into(),
        title: title.into(),
        repo: Some(REPO.into()),
        account: None,
        parent: None,
    }
}

fn pr(n: u64, title: &str, state: &str) -> PrRef {
    PrRef {
        pr: PrMatch {
            number: n,
            title: title.into(),
            ..Default::default()
        },
        state: state.into(),
    }
}

fn br(name: &str, sync: &str, prs: Vec<PrRef>) -> BranchLine {
    BranchLine {
        name: name.into(),
        repo: Some(REPO.into()),
        sync: sync.into(),
        prs,
    }
}

/// "Widgets" with a cloud and a local session; their branches read; the opener logs URLs.
fn rig() -> (TestLoop<P>, Arc<Mutex<Vec<String>>>, i64, i64) {
    let db = Db::open_in_memory().unwrap();
    db.activities_sync(
        &[
            act(K::Cloud, "c1", "Speed up the parser"),
            act(K::Local, "l1", "Fix the widget layout"),
        ],
        1_000,
    )
    .unwrap();
    let p = db.project_create_under("Widgets", None, 1_000).unwrap();
    let id = |k, key: &str| db.activity_by_key(k, key).unwrap().unwrap().id;
    let (c1, l1) = (id(K::Cloud, "c1"), id(K::Local, "l1"));
    db.activity_file(c1, Some(p), 1_000).unwrap();
    db.activity_file(l1, Some(p), 1_000).unwrap();
    let db = Arc::new(db);
    let mut app = App::with_fleet(Fleet::demo(1));
    app.home.store = Some(db.clone());
    app.lanes.on = true;
    let log = Arc::new(Mutex::new(vec![]));
    let l2 = log.clone();
    app.lanes.opener = Some(lanes::open::Opener(Arc::new(move |l, _| {
        l2.lock().unwrap().push(l.url());
        Ok(())
    })));
    let mut t = TestLoop::new(P(app, db), 160, 30);
    t.msg(Msg::Home(H::Reload));
    t.msg(Msg::Lanes(L::Refs(
        c1,
        0,
        Ok(vec![br(
            "claude/speed-parser",
            "",
            vec![pr(41, "Speed up the parser", "open")],
        )]),
    )));
    t.msg(Msg::Lanes(L::Refs(
        l1,
        0,
        Ok(vec![
            br(
                "fix/layout",
                "↑2 ↓1",
                vec![
                    pr(38, "Fix the widget layout", "draft"),
                    pr(35, "Layout tweaks", "merged"),
                ],
            ),
            br("main", "pushed", vec![]),
        ]),
    )));
    (t, log, c1, l1)
}

fn sel(t: &TestLoop<P>) -> Option<ASel> {
    lanes::selected(&t.core.app.0)
}

#[test]
fn session_branches_and_prs_are_rows_under_the_session() {
    let (mut t, log, c1, l1) = rig();
    let s = t.render();
    // Two columns (H17): the title, then the status glyphs; the words are in Details.
    let row = |a: &str| {
        s.lines()
            .find(|l| l.contains(a))
            .unwrap_or_else(|| panic!("{a}:\n{s}"))
            .to_string()
    };
    for (title, status) in [
        ("claude/speed-parser", ""),
        ("#41 Speed up the parser", "○"),
        ("fix/layout", "↑2↓1"),
        ("#38 Fix the widget layout", "◌"),
        ("#35 Layout tweaks", "●"),
        ("⎇  main", "✓"),
    ] {
        assert!(row(title).contains(status), "{title}: {status}\n{s}");
    }
    t.press("tab");
    t.snapshot("lanes", "refs_activities_160x30");
    // Newest first: the local session, its branch, then its PRs.
    t.press("down");
    assert_eq!(sel(&t), Some(ASel::Branch(l1, 0)));
    let s = t.render();
    assert!(s.contains("Upstream") && s.contains("↑2 ↓1"), "{s}");
    t.press("o");
    assert_eq!(
        log.lock().unwrap().as_slice(),
        ["https://github.com/acme/widgets/compare/fix/layout?expand=1"]
    );
    // The cloud session's PR: details, then Enter opens it.
    for _ in 0..6 {
        t.press("down");
    }
    assert_eq!(sel(&t), Some(ASel::Pr(c1, 0, 0)));
    t.snapshot("lanes", "refs_pr_details_160x30");
    t.press("enter");
    assert_eq!(
        log.lock().unwrap().last().map(String::as_str),
        Some("https://github.com/acme/widgets/pull/41")
    );
}

#[test]
fn folding_a_session_hides_its_refs_and_menu_copies_the_branch() {
    let (mut t, _, _, l1) = rig();
    t.press("tab");
    let n = lanes::act_rows(&t.core.app.0).0.len();
    t.press("left");
    assert_eq!(lanes::act_rows(&t.core.app.0).0.len(), n - 4);
    t.press("right");
    t.press("down");
    assert_eq!(sel(&t), Some(ASel::Branch(l1, 0)));
    t.press(".");
    let s = t.render();
    assert!(
        s.contains("Open on GitHub") && s.contains("Copy branch name"),
        "{s}"
    );
    t.snapshot("lanes", "refs_menu_160x30");
    t.press("c");
    assert!(t.core.app.0.lanes.menu.is_none());
}

#[test]
fn session_details_list_branches_and_prs() {
    let (mut t, _, _, l1) = rig();
    t.press("tab");
    while sel(&t) != Some(ASel::Act(l1)) {
        t.press("down");
    }
    let s = t.render();
    assert!(
        s.contains("Branches and PRs") && s.contains("⎇ main pushed"),
        "{s}"
    );
}
