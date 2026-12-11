//! The three lanes (docs/design/tui/05-lanes.md) on an in-memory Db with demo data.
//! Snapshots: `tests/snapshots/lanes/`.
use neil_core::project::{ActivityKind as K, NewActivity};
use neil_storage::{ActivityScope, Db};
use neil_tui::app::{App, Fleet};
use neil_tui::rt::test::TestLoop;
use neil_tui::rt::{Fx, MouseIn, Program};
use neil_tui::ui::Node;
use neil_tui::views::home::{Msg as H, store::Store};
use neil_tui::views::lanes::{self, Lane, Msg as L};
use neil_tui::{Msg, views};
use ratatui::crossterm::event::KeyEvent;
use std::sync::Arc;

/// The app with the Db behind it; store jobs and ops run inline.
struct P(App, Arc<Db>);

impl Program for P {
    type Msg = Msg;
    fn update(&mut self, m: Msg, fx: &mut Fx) {
        let loaded = |db: &Db| Msg::Home(H::Loaded(db.snapshot().map(Arc::new)));
        match m {
            Msg::Home(H::Reload) => views::update(&mut self.0, loaded(&self.1), fx),
            m => views::update(&mut self.0, m, fx),
        }
        for op in std::mem::take(&mut self.0.lanes.pending) {
            let r = op.run(self.1.as_ref());
            views::update(&mut self.0, Msg::Lanes(L::Ran(r)), fx);
            views::update(&mut self.0, loaded(&self.1), fx);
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

fn act(kind: K, key: &str, title: &str, repo: &str, parent: Option<(K, &str)>) -> NewActivity {
    NewActivity {
        kind,
        key: key.into(),
        title: title.into(),
        repo: Some(repo.into()),
        account: None,
        parent: parent.map(|(k, p)| (k, p.into())),
    }
}

/// Discovered sessions only: nothing is in a project.
fn discovered() -> Db {
    let db = Db::open_in_memory().unwrap();
    let r = "acme/billing";
    db.activities_sync(
        &[
            act(K::Cloud, "c1", "Replay webhook failures", r, None),
            act(K::Local, "l1", "Move invoices to the ledger", r, None),
            act(K::Terminal, "l1/0", "terminal 1", r, Some((K::Local, "l1"))),
            act(K::Local, "l2", "Tidy the docs index", "acme/docs", None),
        ],
        1_000,
    )
    .unwrap();
    db
}

/// "Billing" with sub-project "API" (and "Auth" under it), activities in each.
fn filed() -> Db {
    let db = discovered();
    let b = db.project_create_under("Billing", None, 1_000).unwrap();
    let api = db.project_create_under("API", Some(b), 1_000).unwrap();
    db.project_create_under("Auth", Some(api), 1_000).unwrap();
    db.project_create_under("Docs", None, 1_000).unwrap();
    let id = |k, key: &str| db.activity_by_key(k, key).unwrap().unwrap().id;
    db.activity_file(id(K::Local, "l1"), Some(b), 1_000)
        .unwrap();
    db.activity_file(id(K::Cloud, "c1"), Some(api), 1_000)
        .unwrap();
    db
}

fn at(db: Db, c: u16, r: u16) -> (TestLoop<P>, Arc<Db>) {
    let db = Arc::new(db);
    let mut app = App::with_fleet(Fleet::demo(1));
    app.home.store = Some(db.clone());
    app.lanes.on = true;
    let mut t = TestLoop::new(P(app, db.clone()), c, r);
    t.msg(Msg::Home(H::Reload));
    (t, db)
}

fn names(db: &Db) -> Vec<(String, Option<String>)> {
    let all = db.projects_all().unwrap();
    let name = |id| all.iter().find(|p| p.id == id).map(|p| p.name.clone());
    all.iter()
        .map(|p| (p.name.clone(), p.parent_id.and_then(name)))
        .collect()
}

fn lanes(t: &TestLoop<P>) -> &lanes::State {
    &t.core.app.0.lanes
}

#[test]
fn empty_start_shows_the_next_key_and_no_discovered_session() {
    for (c, r) in [(80, 24), (120, 40), (200, 60)] {
        let (t, _) = at(discovered(), c, r);
        let s = t.render();
        assert!(
            s.contains("No projects yet.") && s.contains("n  new project"),
            "{s}"
        );
        assert!(
            !s.contains("Replay webhook"),
            "discovered stays hidden:\n{s}"
        );
        assert!(s.contains("Projects") && s.contains("Activities") && s.contains("Details"));
        t.snapshot("lanes", &format!("empty_{c}x{r}"));
    }
}

#[test]
fn lanes_snapshots_with_a_tree() {
    for (c, r) in [(80, 24), (120, 40), (200, 60)] {
        let (mut t, _) = at(filed(), c, r);
        let s = t.render();
        for n in [
            "Billing",
            "API",
            "Auth",
            "Docs",
            "Move invoices",
            "terminal 1",
        ] {
            assert!(s.contains(n), "{n}:\n{s}");
        }
        t.snapshot("lanes", &format!("tree_{c}x{r}"));
        t.press("tab");
        t.snapshot("lanes", &format!("activities_{c}x{r}"));
        t.press("tab");
        t.snapshot("lanes", &format!("details_{c}x{r}"));
    }
}

#[test]
fn create_project_then_sub_project() {
    let (mut t, db) = at(discovered(), 120, 40);
    t.press("n").type_text("Billing").press("enter");
    assert_eq!(names(&db), [("Billing".into(), None)]);
    assert!(t.render().contains("No activities in this project yet."));
    t.press("shift+n").type_text("API").press("enter");
    assert_eq!(
        names(&db),
        [
            ("Billing".into(), None),
            ("API".into(), Some("Billing".into()))
        ]
    );
    // The new sub-project is selected.
    let api = db.projects_all().unwrap()[1].id;
    assert_eq!(lanes(&t).proj, Some(api));
    // Esc cancels a name; an empty name is refused.
    t.press("n").press("esc").press("n").press("enter");
    assert_eq!(db.projects_all().unwrap().len(), 2);
    assert!(t.render().contains("A name needs"));
}

#[test]
fn rename_delete_and_move() {
    let (mut t, db) = at(filed(), 120, 40);
    // Billing selected: rename.
    t.press("r");
    for _ in 0.."Billing".len() {
        t.press("backspace");
    }
    t.type_text("Payments").press("enter");
    assert!(names(&db).iter().any(|(n, _)| n == "Payments"));
    // Move Docs (last row) under Auth: select it, m, pick Auth, Enter.
    t.press("end").press("m");
    t.press("k").press("enter");
    assert!(
        names(&db).contains(&("Docs".into(), Some("Auth".into()))),
        "{:?}",
        names(&db)
    );
    // Billing under Auth would be a loop: refused.
    t.press("g").press("m").press("j").press("j").press("enter");
    assert!(lanes(&t).status.contains("cannot move into itself"));
    assert_eq!(names(&db)[0].1, None);
    // Docs back to top level with t.
    t.press("end").press("m").press("t");
    assert!(names(&db).contains(&("Docs".into(), None)));
    // Delete Payments: confirm with y; its sub-projects go, its activities stay unassigned.
    t.press("g").press("d");
    assert!(
        t.render().contains("Delete project Payments"),
        "{}",
        t.render()
    );
    t.press("esc");
    assert_eq!(db.projects_all().unwrap().len(), 4);
    assert_eq!(lanes(&t).status, lanes::CANCELLED, "V4: a cancel says so");
    t.press("d").press("y");
    assert_eq!(names(&db), [("Docs".into(), None)]);
    assert!(
        db.activities(ActivityScope::All)
            .unwrap()
            .iter()
            .all(|a| a.project_id.is_none())
    );
}

#[test]
fn fold_and_focus_by_keys_and_click() {
    let (mut t, _) = at(filed(), 120, 40);
    assert_eq!(lanes(&t).focus, Lane::Projects);
    t.press("h");
    assert_eq!(lanes(&t).folded.len(), 1);
    assert!(t.render().contains("▸ Billing"), "{}", t.render());
    t.press("l");
    assert!(lanes(&t).folded.is_empty());
    // Right at the tree's edge (Docs is a leaf) moves to Activities, Left back.
    t.press("end").press("l");
    assert_eq!(lanes(&t).focus, Lane::Activities);
    t.press("h");
    assert_eq!(lanes(&t).focus, Lane::Projects);
    t.press("tab").press("tab");
    assert_eq!(lanes(&t).focus, Lane::Details);
    t.press("shift+tab");
    assert_eq!(lanes(&t).focus, Lane::Activities);
    // A click on a project row selects it and focuses Projects.
    let s = t.render();
    let (y, l) = s
        .lines()
        .enumerate()
        .find(|(_, l)| l.contains("Billing"))
        .unwrap();
    let x = l.find("Billing").unwrap() as u16;
    t.click(x, y as u16);
    assert_eq!(lanes(&t).focus, Lane::Projects);
    assert!(t.render().contains("Move invoices"));
}

#[test]
fn picker_top_level_has_groups_then_the_start_items() {
    for (c, r) in [(80, 24), (120, 40)] {
        let (mut t, _) = at(discovered(), c, r);
        t.press("n").type_text("Billing").press("enter");
        t.press("a");
        let s = t.render();
        assert!(
            s.contains("Add to Billing")
                && s.contains("Discovered cloud sessions (1) ›")
                && s.contains("Discovered local sessions (2) ›"),
            "{s}"
        );
        assert!(
            !s.contains("Replay webhook") && !s.contains("terminal 1"),
            "the sessions are one level down:\n{s}"
        );
        t.snapshot("lanes", &format!("picker_top_{c}x{r}"));
    }
}

#[test]
fn picker_group_lists_only_its_sessions_and_filters_as_you_type() {
    for (c, r) in [(80, 24), (120, 40)] {
        let (mut t, _) = at(discovered(), c, r);
        t.press("n").type_text("Billing").press("enter");
        t.press("a").press("j").press("enter");
        let s = t.render();
        assert!(
            s.contains("Add to Billing › Discovered local sessions"),
            "breadcrumb:\n{s}"
        );
        assert!(
            s.contains("Move invoices") && s.contains("Tidy the docs"),
            "{s}"
        );
        assert!(!s.contains("Replay webhook"), "{s}");
        t.snapshot("lanes", &format!("picker_group_{c}x{r}"));
        // Filter: every word, any case, in the title or the repository.
        t.type_text("docs");
        let s = t.render();
        assert!(
            s.contains("Tidy the docs") && !s.contains("Move invoices"),
            "{s}"
        );
        assert!(s.contains("filter: docs") && s.contains("1 of 2"), "{s}");
        // Esc clears the filter, the next Esc goes up, the next closes.
        t.press("esc");
        assert!(t.render().contains("Move invoices"));
        t.press("esc");
        assert!(t.render().contains("Discovered cloud sessions (1) ›"));
        t.press("esc");
        assert!(lanes(&t).picker.is_none());
    }
}

#[test]
fn picker_right_drills_and_left_goes_back() {
    let (mut t, _) = at(discovered(), 120, 40);
    t.press("n").type_text("Billing").press("enter");
    t.press("a").press("right");
    assert!(t.render().contains("Replay webhook"), "{}", t.render());
    t.type_text("zzz");
    assert!(!t.render().contains("Replay webhook"));
    t.press("left");
    assert!(lanes(&t).picker.as_ref().unwrap().level.is_none());
    assert!(lanes(&t).picker.as_ref().unwrap().filter.is_empty());
}

#[test]
fn picker_assigns_discovered_sessions_in_scope() {
    let (mut t, db) = at(discovered(), 120, 40);
    t.press("n").type_text("Billing").press("enter");
    t.press("a");
    // Cloud group: mark its one session, back; local group (newest first): mark the second,
    // "Move invoices", which has a terminal. In a group, `j` types into its filter: arrows.
    t.press("enter").press("space").press("left");
    t.press("j")
        .press("enter")
        .press("down")
        .press("space")
        .press("enter");
    let filed = db
        .activities(ActivityScope::All)
        .unwrap()
        .into_iter()
        .filter(|a| a.project_id.is_some())
        .map(|a| a.title)
        .collect::<Vec<_>>();
    assert_eq!(
        filed.len(),
        3,
        "two sessions and the child terminal: {filed:?}"
    );
    let s = t.render();
    assert!(
        s.contains("Replay webhook") && s.contains("terminal 1"),
        "{s}"
    );
    // Assigned ones are no longer offered; an empty group is not listed.
    t.press("a");
    let s = t.render();
    assert!(s.contains("Discovered local sessions (1) ›"), "{s}");
    assert!(!s.contains("Discovered cloud sessions"), "{s}");
    t.press("esc");
    assert!(lanes(&t).picker.is_none());
}

#[test]
fn picker_enter_in_a_group_adds_the_current_one() {
    let (mut t, db) = at(discovered(), 120, 40);
    t.press("n").type_text("Billing").press("enter");
    t.press("a").press("enter").press("enter");
    let n = |db: &Db| {
        db.activities(ActivityScope::All)
            .unwrap()
            .into_iter()
            .filter(|a| a.project_id.is_some())
            .count()
    };
    assert_eq!(n(&db), 1);
}

#[test]
fn picker_starts_a_terminal_and_a_watch() {
    let (mut t, db) = at(discovered(), 120, 40);
    t.press("n").type_text("Billing").press("enter");
    let p = db.projects_all().unwrap()[0].id;
    // Down past the two groups to "New terminal" (groups, local, cloud, terminal).
    t.press("a");
    for _ in 0..4 {
        t.press("j");
    }
    t.press("enter");
    // The plain Db store cannot add activities: the error is shown, nothing written.
    assert!(
        lanes(&t).status.contains("not available"),
        "{}",
        lanes(&t).status
    );
    // Watch a PR is guided: a repository (a typed owner/name is offered), then a number.
    t.press("a");
    for _ in 0..5 {
        t.press("j");
    }
    t.press("enter");
    assert!(
        t.render().contains("choose the repository"),
        "{}",
        t.render()
    );
    t.type_text("acme/api").press("enter");
    assert!(t.render().contains("acme/api"), "{}", t.render());
    t.type_text("12").press("enter");
    assert!(lanes(&t).local.is_none());
    assert!(
        lanes(&t).status.contains("not available"),
        "{}",
        lanes(&t).status
    );
    assert!(db.activities(ActivityScope::Project(p)).unwrap().is_empty());
}

#[test]
fn unassign_hides_the_activity_again() {
    let (mut t, db) = at(filed(), 120, 40);
    t.press("tab").press("u");
    assert!(!t.render().contains("Move invoices"), "{}", t.render());
    assert!(
        db.activities(ActivityScope::Unsorted)
            .unwrap()
            .iter()
            .any(|a| a.key == "l1")
    );
}

#[test]
fn menu_commands_open_the_flows() {
    let (mut t, _) = at(filed(), 120, 40);
    let app = &mut t.core.app.0;
    let mut fx = Fx::default();
    assert!(lanes::open_cmd(app, "lanes_new_sub", &mut fx));
    assert!(matches!(
        app.lanes.mode,
        lanes::Mode::Name {
            parent: Some(_),
            ..
        }
    ));
    assert!(lanes::open_cmd(app, "lanes_classic", &mut fx));
    assert!(!app.lanes.on);
    assert!(lanes::open_cmd(app, "lanes_add", &mut fx));
    assert!(app.lanes.on && app.lanes.picker.is_some());
    assert!(!lanes::open_cmd(app, "projects", &mut fx));
}

#[test]
fn ctrl_chords_go_on_to_the_shell() {
    let (t, _) = at(filed(), 120, 40);
    let k = |c| KeyEvent::new(c, ratatui::crossterm::event::KeyModifiers::CONTROL);
    let app = &t.core.app.0;
    assert!(lanes::key(app, &k(ratatui::crossterm::event::KeyCode::Char('k'))).is_none());
}

/// Corner symbol and title style (fg, bold) of each lane's frame, left to right.
fn frames(t: &TestLoop<P>) -> Vec<(String, ratatui::style::Color, bool)> {
    use ratatui::style::Modifier;
    let b = t.buffer();
    let (pw, aw) = lanes::view::widths(b.area.width);
    let y = (0..b.area.height)
        .find(|&y| matches!(b[(0, y)].symbol(), "┌" | "┏"))
        .expect("lane frame row");
    [0, pw, pw + aw]
        .into_iter()
        .map(|x| {
            let title = &b[(x + 2, y)];
            let c = b[(x, y)].symbol().to_string();
            (c, title.fg, title.modifier.contains(Modifier::BOLD))
        })
        .collect()
}

#[test]
fn focus_frame_follows_the_lane_and_dims_under_an_overlay() {
    use neil_tui::rt::test::snapshot_theme;
    use neil_tui::ui::{ColorDepth, Role};
    let (mut t, _) = at(filed(), 80, 24);
    let th = t.core.theme.clone();
    let (acc, mu) = (th.color(Role::Accent), th.color(Role::Muted));
    for (i, chord) in ["", "tab", "tab"].into_iter().enumerate() {
        if !chord.is_empty() {
            t.press(chord);
        }
        let f = frames(&t);
        for (j, (c, fg, bold)) in f.iter().enumerate() {
            let on = i == j;
            assert_eq!(c, if on { "┏" } else { "┌" }, "lane {j} at focus {i}");
            assert_eq!((*fg, *bold), (if on { acc } else { mu }, on), "lane {j}");
        }
    }
    // The picker has the keys: every lane idle, the picker framed as focused.
    t.press("shift+tab").press("shift+tab").press("a");
    assert!(
        frames(&t)
            .iter()
            .all(|(c, fg, b)| c == "┌" && *fg == mu && !b)
    );
    assert!(t.render().contains('┏'), "{}", t.render());
    t.snapshot("lanes", "focus_picker_80x24");
    t.press("esc");
    // NO_COLOR: no colour at all, focus still shows by weight.
    t.core.theme = snapshot_theme().quantize(ColorDepth::None);
    t.resize(80, 24);
    let f = frames(&t);
    assert_eq!(f[0].0, "┏");
    assert!(f[0].2 && !f[1].2 && f[1].0 == "┌");
    assert!(f.iter().all(|x| x.1 == ratatui::style::Color::Reset));
    t.snapshot("lanes", "focus_nocolor_80x24");
    // 16 colours: the accent is a basic colour, distinct from the muted one.
    t.core.theme = snapshot_theme().quantize(ColorDepth::Ansi16);
    t.resize(80, 24);
    let f = frames(&t);
    assert!(!matches!(
        f[0].1,
        ratatui::style::Color::Rgb(..) | ratatui::style::Color::Indexed(_)
    ));
    assert_ne!(f[0].1, f[1].1);
}

#[test]
fn no_color_selection_is_reverse_video() {
    use neil_tui::rt::test::snapshot_theme;
    use neil_tui::ui::ColorDepth;
    use ratatui::style::Modifier;
    let (mut t, _) = at(filed(), 80, 24);
    t.core.theme = snapshot_theme().quantize(ColorDepth::None);
    t.resize(80, 24);
    let b = t.buffer();
    let rev = (0..b.area.height)
        .any(|y| (1..17).all(|x| b[(x, y)].modifier.contains(Modifier::REVERSED)));
    assert!(rev, "{}", t.render());
}

// --- open a cloud session on claude.ai (`o`) ---

const CSID: &str = "session_01DemoCloud0001";

/// "Billing" with the cloud session c1 and the local l1 filed in it; the board knows c1's
/// claude.ai id. The opener logs its URLs and answers `res`.
fn opening(res: Result<(), String>) -> (TestLoop<P>, Arc<std::sync::Mutex<Vec<String>>>) {
    use neil_core::project::ActivityKind;
    let db = discovered();
    let b = db.project_create_under("Billing", None, 1_000).unwrap();
    for (k, key) in [(ActivityKind::Cloud, "c1"), (ActivityKind::Local, "l1")] {
        let id = db.activity_by_key(k, key).unwrap().unwrap().id;
        db.activity_file(id, Some(b), 1_000).unwrap();
    }
    rig(db, res)
}

/// [`opening`] over any Db.
fn rig(db: Db, res: Result<(), String>) -> (TestLoop<P>, Arc<std::sync::Mutex<Vec<String>>>) {
    let (mut t, _) = at(db, 120, 40);
    let log = Arc::new(std::sync::Mutex::new(vec![]));
    let l2 = log.clone();
    let app = &mut t.core.app.0;
    app.lanes.opener = Some(lanes::open::Opener(Arc::new(move |l, _| {
        l2.lock().unwrap().push(l.url());
        res.clone()
    })));
    let view = |id: &str, csid: Option<&str>| neil_board::SessionView {
        facts: neil_rules::SessionFacts {
            id: id.parse().unwrap(),
            repo: Some("acme/billing".into()),
            status: "exited".into(),
            state: "cloud_waiting".into(),
            light: neil_core::Light::Grey,
            age_secs: 60,
            unread: 0,
            context: None,
            blocked_children: 0,
        },
        parent: None,
        title: id.into(),
        overlay: Default::default(),
        prs: vec![],
        archived: false,
        attention: vec![],
        profile: "default".into(),
        cloud_session_id: csid.map(str::to_string),
        location: neil_core::Location::Cloud,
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
    };
    let cfg = neil_core::config::load_str(include_str!("../../../examples/neil.toml")).unwrap();
    app.host = neil_tui::views::lens::host::Host::new(Arc::new(cfg));
    app.host
        .feed_views(vec![view("c1", Some(CSID)), view("l1", None)], 1_000);
    t.msg(Msg::Home(H::Reload));
    (t, log)
}

#[test]
fn o_opens_the_cloud_session_page_in_activities_and_details() {
    let (mut t, log) = opening(Ok(()));
    // Activities lane: the third row is the cloud session (after the local one and its terminal).
    t.press("tab").press("j").press("j");
    t.press("o");
    assert_eq!(
        log.lock().unwrap().clone(),
        [format!("https://claude.ai/code/{CSID}")]
    );
    assert!(
        t.render()
            .contains(&format!("Opened https://claude.ai/code/{CSID}")),
        "{}",
        t.render()
    );
    // Details lane: the same key.
    t.press("tab").press("o");
    assert_eq!(log.lock().unwrap().len(), 2);
    // Ctrl+K menu command.
    let mut fx = Fx::default();
    assert!(lanes::open_cmd(&mut t.core.app.0, "lanes_open", &mut fx));
    assert_eq!(log.lock().unwrap().len(), 3);
}

#[test]
fn o_on_a_local_session_resumes_in_its_pane_without_the_browser_or_a_warning() {
    let (mut t, log) = opening(Ok(()));
    t.press("tab").press("o");
    assert!(log.lock().unwrap().is_empty());
    let s = t.render();
    assert!(
        !s.contains("Only cloud sessions") && !s.contains("only"),
        "{s}"
    );
    assert!(s.contains("Resumed in the terminal pane"), "{s}");
}

#[test]
fn open_works_for_a_watched_pr_and_enter_opens_it_too() {
    use neil_core::project::ActivityKind;
    let db = discovered();
    db.activities_sync(
        &[act(
            K::WatchPr,
            "acme/widgets#7",
            "Merged cleanup",
            "acme/widgets",
            None,
        )],
        1_001,
    )
    .unwrap();
    let b = db.project_create_under("Billing", None, 1_000).unwrap();
    let id = db
        .activity_by_key(ActivityKind::WatchPr, "acme/widgets#7")
        .unwrap()
        .unwrap()
        .id;
    db.activity_file(id, Some(b), 1_000).unwrap();
    let (mut t, log) = rig(db, Ok(()));
    t.press("tab").press("o");
    assert_eq!(
        log.lock().unwrap().clone(),
        ["https://github.com/acme/widgets/pull/7"]
    );
    t.press("enter");
    assert_eq!(log.lock().unwrap().len(), 2);
}

#[test]
fn a_failed_open_shows_the_url_and_copies_it() {
    let (mut t, log) = opening(Err(
        "no display (DISPLAY and WAYLAND_DISPLAY are unset)".into()
    ));
    t.press("tab").press("j").press("j").press("o");
    assert_eq!(log.lock().unwrap().len(), 1);
    let s = t.render();
    assert!(
        s.contains("not opened: no display") && s.contains(CSID),
        "{s}"
    );
    // The URL went to the host clipboard (OSC 52) too.
    let mut fx = Fx::default();
    let app = &mut t.core.app.0;
    lanes::open::done(app, "https://claude.ai/code/x", Err("e".into()), &mut fx);
    assert_eq!(
        fx.emit,
        neil_tui::term::select::osc52("https://claude.ai/code/x")
    );
}

#[test]
fn ctrl_o_in_the_picker_group_opens_the_cloud_session() {
    let db = discovered();
    db.project_create_under("Billing", None, 1_000).unwrap();
    let (mut t, log) = rig(db, Ok(()));
    t.press("a").press("enter");
    assert!(t.render().contains("Replay webhook"), "{}", t.render());
    t.press("ctrl+o");
    assert_eq!(
        log.lock().unwrap().clone(),
        [format!("https://claude.ai/code/{CSID}")]
    );
}

#[test]
fn watch_command_suggests_the_commands_watched_before() {
    let db = filed();
    db.activities_sync(
        &[act(
            K::WatchCmd,
            "w1",
            "cargo test --workspace",
            "acme/billing",
            None,
        )],
        2_000,
    )
    .unwrap();
    let (mut t, _) = at(db, 120, 40);
    t.press("a");
    let n = lanes::picker::items(&t.core.app.0).len();
    // "Watch a command" is the last item.
    for _ in 0..n {
        t.press("j");
    }
    t.press("enter");
    let r = t.render();
    assert!(r.contains("cargo test --workspace"), "{r}");
    // Fuzzy filter as you type; → takes the suggestion.
    t.type_text("ctw");
    assert!(t.render().contains("cargo test --workspace"));
    t.press("right");
    let p = lanes(&t).picker.as_ref().unwrap();
    assert_eq!(
        p.input.as_ref().map(|(_, s)| s.as_str()),
        Some("cargo test --workspace")
    );
}

/// The cell where `needle` starts in the rendered screen.
fn find(t: &TestLoop<P>, needle: &str) -> (u16, u16) {
    let s = t.render();
    for (y, l) in s.lines().enumerate() {
        if let Some(b) = l.find(needle) {
            return (l[..b].chars().count() as u16, y as u16);
        }
    }
    panic!("{needle} not on screen:\n{s}");
}

#[test]
fn right_click_opens_the_entry_menu_and_esc_or_a_click_outside_closes_it() {
    for (c, r) in [(80, 24), (120, 40)] {
        let (mut t, _) = at(filed(), c, r);
        let (x, y) = find(&t, "Docs");
        t.right_click(x + 1, y);
        let m = lanes(&t).menu.as_ref().expect("menu open");
        assert_eq!(m.title, "Docs");
        assert!(m.items.iter().any(|i| i.label == "Rename…"));
        assert!(t.render().contains("New sub-project…"));
        t.snapshot("lanes", &format!("menu_project_{c}x{r}"));
        t.press("esc");
        assert!(lanes(&t).menu.is_none());
        t.right_click(x + 1, y).click(c - 2, r - 3);
        assert!(lanes(&t).menu.is_none(), "a click outside closes");
    }
}

#[test]
fn dot_or_shift_f10_opens_the_menu_and_its_keys_run_the_lane_actions() {
    let (mut t, _) = at(filed(), 120, 40);
    t.press(".");
    assert!(lanes(&t).menu.is_some());
    t.press("r");
    assert!(lanes(&t).menu.is_none());
    assert!(matches!(
        &lanes(&t).mode,
        lanes::Mode::Name {
            rename: Some(_),
            ..
        }
    ));
    t.press("esc");
    // Activities: the selected activity's menu; Enter runs the first row (details).
    t.press("tab").press("shift+f10");
    let m = lanes(&t).menu.as_ref().expect("menu open");
    assert!(m.items.iter().any(|i| i.label == "Remove from project"));
    assert!(m.items.iter().any(|i| i.label == "Archive"));
    t.snapshot("lanes", "menu_activity_120x40");
    t.press("enter");
    assert!(lanes(&t).menu.is_none());
    assert_eq!(lanes(&t).focus, Lane::Details);
}

#[test]
fn footer_keys_follow_the_focus_and_fit_80_columns() {
    let (mut t, _) = at(filed(), 80, 24);
    let last = |t: &TestLoop<P>| {
        let s = t.render();
        let l = s.lines().rfind(|l| !l.trim().is_empty());
        l.unwrap_or_default().to_string()
    };
    assert!(last(&t).contains("n new project"), "{}", last(&t));
    t.press("tab");
    assert!(last(&t).contains("Enter details"), "{}", last(&t));
    t.press(".");
    assert!(last(&t).contains("Esc close"), "{}", last(&t));
    for l in t.render().lines() {
        assert!(l.chars().count() <= 80);
    }
    assert!(last(&t).contains("Ctrl+K menu"));
}

/// V4 (tui8): a lanes confirm says its effect in words; only `y` or the commit key answers
/// it; any other key (Enter too) cancels and says "cancelled".
#[test]
fn lanes_confirms_in_words_and_commit_key() {
    let (mut t, db) = at(filed(), 120, 40);
    let n = db.projects_all().unwrap().len();
    t.press("d");
    let s = t.render();
    assert!(
        s.contains("Delete project Billing") && s.contains("deletes, any other key"),
        "{s}"
    );
    t.snapshot("lanes", "confirm_delete_120x40");
    t.press("esc");
    // A habitual key never answers.
    for k in ["enter", "n", "space", "ctrl+j"] {
        t.press("d");
        assert!(t.render().contains("Delete project"), "{k}: {}", t.render());
        t.press(k);
        assert!(
            !t.render().contains("Delete project"),
            "{k}: {}",
            t.render()
        );
        assert_eq!(db.projects_all().unwrap().len(), n, "{k} deleted");
        assert_eq!(lanes(&t).status, lanes::CANCELLED, "{k}");
    }
    t.press("x");
    assert!(
        t.render().contains("Archive project Billing"),
        "{}",
        t.render()
    );
    t.press("esc");
    assert_eq!(lanes(&t).status, lanes::CANCELLED);
    // E1: the commit key answers like `y`.
    t.press("d").press("ctrl+s");
    assert!(
        db.projects_all().unwrap().len() < n,
        "Ctrl+S deleted nothing"
    );
}

/// V8 (tui8): Esc in Activities with nothing typed moves one lane left; it never quits.
#[test]
fn esc_moves_one_lane_left() {
    let (mut t, _) = at(filed(), 120, 40);
    t.msg(Msg::Lanes(L::Focus(Lane::Details)));
    t.press("esc");
    assert_eq!(lanes(&t).focus, Lane::Activities);
    t.press("esc");
    assert_eq!(lanes(&t).focus, Lane::Projects);
    t.press("esc");
    assert_eq!(lanes(&t).focus, Lane::Projects);
}
