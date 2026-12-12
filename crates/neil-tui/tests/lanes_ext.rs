//! External items (`a e`, lane `tui10-ext`, docs/design/tui/12-activities-r2.md S6): the add
//! flow (no plugin, one kind, two kinds, search, add), the rows and their Details (state,
//! link, a plugin that cannot answer), `o` and `s`, and a slow plugin that never delays a
//! frame. Demo data only (acme/widgets). Snapshots: `tests/snapshots/lanes_ext/`.
use neil_core::kind::{ItemState, State};
use neil_core::plan::Step;
use neil_core::project::{ActivityId, ActivityKind as K, NewActivity, ProjectId};
use neil_storage::{ActivityScope, Db};
use neil_tui::app::{App, Fleet};
use neil_tui::rt::test::TestLoop;
use neil_tui::rt::{Fx, MouseIn, Program};
use neil_tui::ui::Node;
use neil_tui::views::home::Msg as H;
use neil_tui::views::home::store::{ItemActionLine, ItemKindLine, ListedItem, Snapshot, Store};
use neil_tui::views::lanes::kinds;
use neil_tui::views::lanes::kinds::ext::{self, Found, Pick};
use neil_tui::views::lanes::{Msg as L, open::Target};
use neil_tui::{Msg, views};
use ratatui::crossterm::event::KeyEvent;
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

const KIND: &str = "acme-tracker.ticket";

/// Demo data only (acme/widgets).
struct Demo {
    db: Db,
    kinds: Vec<ItemKindLine>,
    /// How long `list_items` takes (a slow plugin).
    delay: Duration,
    added: Mutex<Vec<Step>>,
    /// The reason the "app" marks every item row down for (a suspended plugin).
    down: Option<String>,
    /// The plugin's item actions, and the ones run (`action id`).
    acts: Vec<ItemActionLine>,
    ran: Mutex<Vec<(String, String)>>,
}

fn ticket(id: &str, title: &str, state: State, needs: bool) -> ListedItem {
    ListedItem {
        id: id.into(),
        title: title.into(),
        state: ItemState {
            state,
            needs,
            text: String::new(),
            url: Some(format!("https://tracker.example/acme/widgets/{id}")),
            facts: vec![],
            read_at: 0,
        },
    }
}

fn tickets() -> Vec<ListedItem> {
    vec![
        ticket("T-1", "Flaky export test", State::Open, false),
        ticket("T-2", "Docs for v2", State::Waiting, true),
        ticket("T-4", "Dark theme", State::Done, false),
    ]
}

fn kind_line(kind: &str, label: &str) -> ItemKindLine {
    ItemKindLine {
        plugin: "acme-tracker".into(),
        kind: kind.into(),
        label: label.into(),
    }
}

impl Store for Demo {
    fn snapshot(&self) -> Result<Snapshot, String> {
        let mut s = self.db.snapshot()?;
        if let Some(why) = &self.down {
            for (_, st) in &mut s.states {
                st.state = State::Unknown;
                st.needs = false;
                st.facts.push(("Plugin".into(), why.clone()));
            }
        }
        Ok(s)
    }
    fn file(&self, a: ActivityId, to: Option<ProjectId>) -> Result<(), String> {
        self.db.file(a, to)
    }
    fn create_project(&self, n: &str, note: &str, r: &[String]) -> Result<ProjectId, String> {
        self.db.create_project(n, note, r)
    }
    fn add_activity(&self, _p: ProjectId, step: &Step) -> Result<String, String> {
        self.added.lock().unwrap().push(step.clone());
        Ok("external item added".into())
    }
    fn item_kinds(&self) -> Vec<ItemKindLine> {
        self.kinds.clone()
    }
    fn activity_state_put(&self, a: ActivityId, st: &ItemState) -> Result<(), String> {
        self.db.activity_state_put(a, st).map_err(|e| e.to_string())
    }
    fn item_actions(&self) -> Vec<ItemActionLine> {
        self.acts.clone()
    }
    fn run_item_action(
        &self,
        _plugin: &str,
        _kind: &str,
        id: &str,
        action: &str,
    ) -> Result<Option<ItemState>, String> {
        self.ran.lock().unwrap().push((action.into(), id.into()));
        match action {
            "close" => Ok(Some(ItemState {
                state: State::Done,
                text: "closed by you".into(),
                ..ItemState::default()
            })),
            _ => Err(ext::NO_ANSWER.into()),
        }
    }
    fn list_items(&self, _p: &str, kind: &str, q: &str) -> Result<Vec<ListedItem>, String> {
        std::thread::sleep(self.delay);
        if kind != KIND {
            return Err(ext::NO_ANSWER.into());
        }
        let q = q.to_lowercase();
        Ok(tickets()
            .into_iter()
            .filter(|t| q.is_empty() || t.title.to_lowercase().contains(&q))
            .collect())
    }
}

/// The app with the store behind it; store jobs and ops run inline.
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

fn row(key: &str, title: &str) -> NewActivity {
    NewActivity {
        kind: K::Ext,
        key: key.into(),
        title: title.into(),
        repo: None,
        account: None,
        parent: None,
    }
}

fn demo(kinds: Vec<ItemKindLine>, rows: bool, down: Option<&str>) -> Demo {
    let db = Db::open_in_memory().unwrap();
    let p = db.project_create_under("Widgets", None, 1_000).unwrap();
    if rows {
        db.activities_sync(
            &[
                row("acme-tracker.ticket#T-1", "Flaky export test"),
                row("acme-tracker.ticket#T-2", "Docs for v2"),
                row("acme-tracker.ticket#T-4", "Dark theme"),
                row("acme-tracker.ticket#T-9", "Not reported yet"),
            ],
            1_000,
        )
        .unwrap();
        let all = db.activities(ActivityScope::All).unwrap();
        for a in &all {
            db.activity_file(a.id, Some(p), 1_000).unwrap();
        }
        let id = |k: &str| all.iter().find(|a| a.key.ends_with(k)).unwrap().id;
        for t in tickets() {
            let mut st = t.state.clone();
            st.text = match st.state {
                State::Waiting => "waiting for your answer".into(),
                State::Done => "closed by acme/widgets".into(),
                _ => "open in acme/widgets".into(),
            };
            db.activity_state_put(id(&format!("#{}", t.id)), &st)
                .unwrap();
        }
    }
    Demo {
        db,
        kinds,
        delay: Duration::ZERO,
        added: Mutex::default(),
        down: down.map(str::to_string),
        acts: vec![
            action("close", "Close ticket", Some('C'), true),
            action("assign-me", "Assign to me", Some('A'), false),
            action("hang", "Hang", Some('H'), true),
        ],
        ran: Mutex::default(),
    }
}

fn action(id: &str, label: &str, key: Option<char>, granted: bool) -> ItemActionLine {
    ItemActionLine {
        plugin: "acme-tracker".into(),
        kind: KIND.into(),
        id: id.into(),
        label: label.into(),
        key,
        write: true,
        granted,
    }
}

fn at(d: Demo, c: u16, r: u16) -> TestLoop<P> {
    let d = Arc::new(d);
    let mut app = App::with_fleet(Fleet::demo(1));
    app.home.store = Some(d.clone());
    app.lanes.on = true;
    let mut t = TestLoop::new(P(app, d), c, r);
    t.msg(Msg::Home(H::Reload));
    t
}

fn nocolor(t: &mut TestLoop<P>, c: u16, r: u16) {
    t.core.theme = t.core.theme.quantize(neil_tui::ui::ColorDepth::None);
    t.input(neil_tui::rt::Input::Resize(c, r));
}

fn pick(t: &TestLoop<P>) -> Option<&Pick> {
    t.core.app.0.lanes.ext.as_ref()
}

fn select(t: &mut TestLoop<P>, title: &str) {
    t.press("tab");
    for _ in 0..8 {
        // Details lead with the selected row's title.
        if t.render().contains(&format!("│{title}")) {
            return;
        }
        t.press("down");
    }
    panic!("no row {title}: {}", t.render());
}

#[test]
fn with_no_plugin_the_flow_names_the_docs() {
    let mut t = at(demo(vec![], false, None), 120, 40);
    t.press("a").press("e");
    let s = t.render();
    assert!(s.contains("docs/PLUGINS.md"), "{s}");
    t.press("esc");
    assert!(pick(&t).is_none());
}

#[test]
fn one_kind_goes_straight_to_its_items_and_adds_one() {
    let mut t = at(demo(vec![kind_line(KIND, "Ticket")], false, None), 120, 40);
    t.press("a").press("e");
    let s = t.render();
    assert!(s.contains("Add a Ticket (acme-tracker)"), "{s}");
    assert!(s.contains("Docs for v2"), "{s}");
    t.snapshot("lanes_ext", "search_120x40");
    // A new query searches again; Enter on the result adds it.
    t.type_text("dark").press("enter");
    assert_eq!(pick(&t).map(|p| p.asked.as_str()), Some("dark"));
    t.press("enter");
    assert!(pick(&t).is_none(), "closes after the add");
    let added = t.core.app.1.added.lock().unwrap().clone();
    let Some(Step::AddItem {
        item, key, spec, ..
    }) = added.first()
    else {
        panic!("{added:?}");
    };
    assert_eq!(item, "ext");
    assert_eq!(key, "acme-tracker.ticket#T-4");
    let spec = spec.as_ref().unwrap();
    assert_eq!(spec["plugin"], "acme-tracker");
    assert_eq!(spec["url"], "https://tracker.example/acme/widgets/T-4");
    // The step passes the planner's own checks (kind allow-list, spec filter).
    let plan = neil_core::plan::Plan {
        title: "t".into(),
        summary: String::new(),
        steps: added,
    };
    neil_core::plan::validate(&plan, &Default::default()).unwrap();
}

#[test]
fn two_kinds_ask_which_first_and_a_failed_search_retries() {
    let kinds = vec![
        kind_line(KIND, "Ticket"),
        kind_line("acme-tracker.incident", "Incident"),
    ];
    let mut t = at(demo(kinds, false, None), 120, 40);
    t.press("a").press("e");
    assert!(t.render().contains("Which kind of item?"));
    assert_eq!(pick(&t).and_then(|p| p.kind), None);
    t.press("down").press("enter");
    // The second kind's plugin does not answer; Enter asks again.
    assert!(t.render().contains(ext::NO_ANSWER), "{}", t.render());
    let n = pick(&t).unwrap().asks;
    t.press("enter");
    assert!(pick(&t).unwrap().asks > n, "searched again");
    t.press("esc");
    assert_eq!(pick(&t).and_then(|p| p.kind), None, "back to the kinds");
}

/// A plugin that takes 5 s to list never delays a frame: the list shows `…` until the
/// answer arrives as a message, then the items.
#[test]
fn a_slow_plugin_never_delays_a_frame() {
    let mut d = demo(vec![kind_line(KIND, "Ticket")], false, None);
    d.delay = Duration::from_secs(5);
    let d = Arc::new(d);
    let mut app = App::with_fleet(Fleet::demo(1));
    app.lanes.on = true;
    // The flow as `a e` leaves it while the search runs on a job.
    app.lanes.ext = Some(Pick {
        project: 1,
        kinds: Some(d.kinds.clone()),
        kind: Some(0),
        found: Found::Wait,
        asks: 7,
        ..Pick::default()
    });
    let mut t = TestLoop::new(P(app, d.clone()), 120, 40);
    let job = std::thread::spawn(move || {
        L::Ext(ext::Msg::Found(7, d.list_items("acme-tracker", KIND, "")))
    });
    let mut v: Vec<Duration> = (0..50)
        .map(|_| {
            let s = Instant::now();
            t.press("down");
            let r = t.render();
            assert!(r.contains('…'), "{r}");
            s.elapsed()
        })
        .collect();
    v.sort();
    assert!(
        v[49] < Duration::from_millis(250),
        "slowest frame {:?}",
        v[49]
    );
    t.msg(Msg::Lanes(job.join().unwrap()));
    assert!(t.render().contains("Dark theme"));
    // An answer to another search (an older one, or one of a closed flow) is dropped.
    t.msg(Msg::Lanes(L::Ext(ext::Msg::Found(6, Ok(vec![])))));
    assert!(t.render().contains("Dark theme"));
}

#[test]
fn rows_show_the_state_glyphs_and_needs_you() {
    for (c, r) in [(80, 24), (120, 40), (200, 60)] {
        let mut t = at(demo(vec![], true, None), c, r);
        nocolor(&mut t, c, r);
        t.press("tab");
        let s = t.render();
        let line = |n: &str| {
            s.lines()
                .find(|l| l.contains(n))
                .unwrap_or_else(|| panic!("{n}:\n{s}"))
                .to_string()
        };
        assert!(line("Docs for").contains("!?"), "waiting needs you: {s}");
        assert!(line("Dark the").contains('●'), "done: {s}");
        assert!(line("Flaky exp").contains('○'), "open: {s}");
        assert!(line("Not repo").contains('…'), "unknown until read: {s}");
        assert!(line("Flaky exp").contains('⊞'), "the kind's mark: {s}");
        // H17/H22: title and status, two columns at most.
        use neil_tui::views::lanes::rows::columns;
        for l in s.lines() {
            let Some(a) = l.find('┃') else { continue };
            let rest = &l[a + '┃'.len_utf8()..];
            let Some(b) = rest.find('┃') else { continue };
            assert!(columns(&rest[..b]) <= 2, "{c}x{r}: {:?}", &rest[..b]);
        }
        t.snapshot("lanes_ext", &format!("rows_nocolor_{c}x{r}"));
    }
}

#[test]
fn details_show_plugin_state_and_link_and_o_opens_it() {
    let mut t = at(demo(vec![], true, None), 120, 40);
    select(&mut t, "Docs for v2");
    t.press("enter");
    let s = t.render();
    for want in [
        "Plugin",
        "acme-tracker",
        "waiting",
        "https://tracker.example/acme/widgets/T-2",
    ] {
        assert!(s.contains(want), "{want}: {s}");
    }
    t.snapshot("lanes_ext", "details_120x40");
    let x = (t.core.app.0.home.snap.acts.iter())
        .find(|x| x.key.ends_with("#T-2"))
        .unwrap()
        .clone();
    match kinds::view_of(K::Ext).target(&t.core.app.0, &x) {
        Ok(Target::Link(l)) => {
            assert_eq!(
                l.checked_url().unwrap(),
                "https://tracker.example/acme/widgets/T-2"
            )
        }
        other => panic!("{other:?}"),
    }
}

#[test]
fn a_plugin_that_cannot_answer_keeps_its_rows_and_says_why() {
    let why = "plugin acme-tracker is suspended";
    let mut t = at(demo(vec![], true, Some(why)), 120, 40);
    select(&mut t, "Docs for v2");
    t.press("enter");
    let s = t.render();
    assert!(s.contains("Docs for v2"), "the row stays: {s}");
    assert!(s.contains("suspended"), "Details name the reason: {s}");
    assert!(!s.contains("!?"), "nothing needs you while it is down: {s}");
}

#[test]
fn s_opens_the_brief_form_with_the_brief() {
    let mut t = at(demo(vec![], true, None), 120, 40);
    select(&mut t, "Docs for v2");
    t.press("s");
    // The shared brief form (kinds/brief.rs): the session files under the row.
    let b = t.core.app.0.lanes.brief.as_ref().expect("the brief form");
    assert_eq!(b.req.key, "acme-tracker.ticket#T-2");
    let p = b.text().expect("the brief");
    assert!(p.contains("acme-tracker.ticket#T-2"), "{p}");
    assert!(p.contains("State: waiting"), "{p}");
    assert!(p.chars().count() <= 600);
}

#[test]
fn the_brief_drops_control_characters() {
    let d = demo(vec![], false, None);
    d.db.activities_sync(&[row("acme-tracker.ticket#T-7", "a\u{1b}[2Jb")], 1)
        .unwrap();
    let t = at(d, 120, 40);
    let x = t.core.app.0.home.snap.acts[0].clone();
    let b = ext::brief(&t.core.app.0, &x);
    assert!(!b.contains('\u{1b}'), "{b:?}");
}

fn menu_labels(t: &TestLoop<P>) -> Vec<(String, String)> {
    let m = t.core.app.0.lanes.menu.as_ref().expect("menu open");
    (m.items.iter())
        .map(|i| (i.label.clone(), i.key.to_string()))
        .collect()
}

#[test]
fn the_menu_of_an_item_row_lists_its_plugin_actions() {
    let mut t = at(demo(vec![], true, None), 120, 40);
    select(&mut t, "Flaky export test");
    t.press(".");
    let items = menu_labels(&t);
    for want in [
        ("Close ticket", "C"),
        ("Assign to me (not granted)", "A"),
        ("Hang", "H"),
    ] {
        assert!(
            items.contains(&(want.0.into(), want.1.into())),
            "{want:?}: {items:?}"
        );
    }
    t.snapshot("lanes_ext", "menu_actions_120x40");
}

#[test]
fn an_action_without_the_grant_runs_nothing_and_says_why() {
    let mut t = at(demo(vec![], true, None), 120, 40);
    select(&mut t, "Flaky export test");
    t.press(".");
    t.type_text("A");
    assert!(t.core.app.0.lanes.menu.is_none());
    let st = &t.core.app.0.lanes.status;
    assert!(st.contains("not granted `request-write`"), "{st}");
    assert!(t.core.app.0.lanes.status_err.is_some());
    let P(_, d) = &t.core.app;
    assert!(
        d.ran.lock().unwrap().is_empty(),
        "the plugin was not called"
    );
}

#[test]
fn a_run_updates_the_row_and_a_failure_shows_inline() {
    let mut t = at(demo(vec![], true, None), 120, 40);
    select(&mut t, "Flaky export test");
    t.press(".");
    t.type_text("C");
    let app = &t.core.app.0;
    assert_eq!(app.lanes.status, "Close ticket: done");
    let x = (app.home.snap.acts.iter())
        .find(|x| x.key.ends_with("#T-1"))
        .unwrap()
        .clone();
    let shown = kinds::state(app, &x).unwrap();
    assert_eq!(
        (shown.state, shown.text.as_str()),
        (State::Done, "closed by you")
    );
    // Stored: a reload keeps it.
    t.msg(Msg::Home(H::Reload));
    let app = &t.core.app.0;
    assert_eq!(kinds::state(app, &x).unwrap().state, State::Done);
    {
        let P(_, d) = &t.core.app;
        assert_eq!(
            *d.ran.lock().unwrap(),
            [("close".to_string(), "T-1".to_string())]
        );
    }
    // A plugin that does not answer: the status line and a Details fact.
    t.press(".");
    t.type_text("H");
    let app = &t.core.app.0;
    assert!(app.lanes.status_err.is_some(), "{}", app.lanes.status);
    assert!(
        app.lanes.status.contains("Hang failed"),
        "{}",
        app.lanes.status
    );
    t.press("enter");
    let s = t.render();
    assert!(s.contains("Action") && s.contains("Hang failed"), "{s}");
}
