//! Plan 6.8: the Projects page, the Project page and the Left column's Projects section on
//! an in-memory Db with demo data. Snapshots: `tests/snapshots/home/`.
use neil_core::project::{ActivityKind as K, NewActivity};
use neil_storage::Db;
use neil_tui::app::{App, Fleet};
use neil_tui::rt::test::TestLoop;
use neil_tui::rt::{Fx, MouseIn, Program};
use neil_tui::ui::Node;
use neil_tui::views::home::{self, Msg as H, Page, store::Store};
use neil_tui::{Msg, views};
use ratatui::crossterm::event::KeyEvent;
use std::sync::Arc;

/// The app with the Db behind it; the jobs of the store run inline.
struct P(App, Arc<Db>);

impl Program for P {
    type Msg = Msg;
    fn update(&mut self, m: Msg, fx: &mut Fx) {
        let loaded = |db: &Db| Msg::Home(H::Loaded(db.snapshot().map(Arc::new)));
        match m {
            Msg::Home(H::Reload) => views::update(&mut self.0, loaded(&self.1), fx),
            Msg::Home(H::File(a, to)) => {
                self.1.file(a, to).unwrap();
                views::update(&mut self.0, loaded(&self.1), fx);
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
    fn text_key(&self, k: &KeyEvent) -> Option<Msg> {
        self.0.text_key(k)
    }
    fn typing(&self) -> bool {
        self.0.typing()
    }
    fn mouse(&self, ev: &MouseIn) -> Option<Msg> {
        self.0.mouse(ev)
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

/// "Billing rewrite" with all seven kinds, and three Unsorted activities (two suggested).
fn db() -> Db {
    let db = Db::open_in_memory().unwrap();
    let r = "acme/billing";
    let own = [
        act(K::Local, "l1", "Move invoices to the ledger", r, None),
        act(
            K::Terminal,
            "l1/1",
            "Shell: cargo test",
            r,
            Some((K::Local, "l1")),
        ),
        act(
            K::Pr,
            "acme/billing#412",
            "Ledger writes behind a flag",
            r,
            Some((K::Local, "l1")),
        ),
        act(
            K::Slack,
            "s1",
            "Thread: invoice rounding",
            r,
            Some((K::Local, "l1")),
        ),
        act(K::Cloud, "c1", "Replay webhook failures", r, None),
        act(
            K::WatchPr,
            "acme/billing#398",
            "Watch: retry policy",
            r,
            None,
        ),
        act(K::WatchCmd, "w1", "Watch: cargo test -p billing", r, None),
        act(
            K::Service,
            "keep acme/billing npm run dev",
            "npm run dev",
            r,
            None,
        ),
        act(
            K::Ext,
            "acme-tracker.ticket#T-2",
            "Ticket: docs for v2",
            r,
            None,
        ),
    ];
    let un = [
        act(K::Local, "u1", "Fix tax rounding", r, None),
        act(K::Cloud, "u2", "Draft the migration notes", r, None),
        act(K::Local, "u3", "Tidy the docs index", "acme/docs", None),
    ];
    let all: Vec<_> = own.iter().chain(un.iter()).cloned().collect();
    db.activities_sync(&all, 1_000).unwrap();
    let p = db
        .project_create(
            "Billing rewrite",
            "Move billing to the new ledger.",
            None,
            &[r.into()],
            1_000,
        )
        .unwrap();
    for x in own.iter().filter(|x| x.parent.is_none()) {
        let a = db.activity_by_key(x.kind, &x.key).unwrap().unwrap();
        db.activity_file(a.id, Some(p), 1_000).unwrap();
    }
    db
}

fn at(c: u16, r: u16) -> (TestLoop<P>, Arc<Db>) {
    let db = Arc::new(db());
    let mut app = App::with_fleet(Fleet::demo(1));
    app.home.store = Some(db.clone());
    let mut t = TestLoop::new(P(app, db.clone()), c, r);
    t.msg(Msg::Home(H::Open(Page::Projects)));
    t.msg(Msg::Home(H::Reload));
    (t, db)
}

fn project(db: &Db) -> i64 {
    db.projects_all().unwrap()[0].id
}

fn unsorted(db: &Db) -> Vec<String> {
    db.activities(neil_storage::ActivityScope::Unsorted)
        .unwrap()
        .into_iter()
        .map(|a| a.title)
        .collect()
}

/// Where `needle` is on the screen (x, y), first match.
fn find(t: &TestLoop<P>, needle: &str) -> (u16, u16) {
    let s = t.render();
    s.lines()
        .enumerate()
        .find_map(|(y, l)| {
            l.find(needle)
                .map(|b| (l[..b].chars().count() as u16, y as u16))
        })
        .unwrap_or_else(|| panic!("no `{needle}`:\n{s}"))
}

/// The screen line of the selected row of the open page.
fn sel_line(t: &TestLoop<P>) -> String {
    let h = &t.core.app.0.home;
    let (area, top, sel) = match h.page {
        Some(Page::Project(_)) => (h.project.area.get(), h.project.list.top(), h.project.sel),
        _ => (h.projects.area.get(), h.projects.list.top(), h.projects.sel),
    };
    let y = usize::from(area.y) + sel - top;
    t.render().lines().nth(y).unwrap_or("").to_string()
}

/// Presses `j` until the selected row shows `title`.
fn select(t: &mut TestLoop<P>, title: &str) {
    for _ in 0..16 {
        if sel_line(t).contains(title) {
            return;
        }
        t.press("j");
    }
    panic!("no row {title}:\n{}", t.render());
}

#[test]
fn projects_snapshots_at_three_sizes() {
    for (c, r) in [(80, 24), (120, 30), (200, 50)] {
        let (t, _) = at(c, r);
        let s = t.render();
        assert!(
            s.contains("Billing rewrite") && s.contains("Unsorted (3)"),
            "{s}"
        );
        assert!(s.contains("→ Billing rewrite"), "suggestion shown:\n{s}");
        t.snapshot("home", &format!("projects_{c}x{r}"));
    }
}

#[test]
fn project_snapshots_at_three_sizes() {
    for (c, r) in [(80, 24), (120, 30), (200, 50)] {
        let (mut t, db) = at(c, r);
        t.msg(Msg::Home(H::Open(Page::Project(project(&db)))));
        t.msg(Msg::Home(H::Reload));
        t.snapshot("home", &format!("project_{c}x{r}"));
    }
}

#[test]
fn all_seven_kinds_appear_under_the_project() {
    let (mut t, db) = at(120, 40);
    t.press("enter");
    assert_eq!(t.core.app.0.home.page, Some(Page::Project(project(&db))));
    let s = t.render();
    // The seven kinds this project holds; the kinds added since have rows of their own in
    // their lanes' tests (`lanes_run.rs`, …), so this project and its snapshots stay as they are.
    for k in K::ALL.into_iter().filter(|k| !k.spec().item) {
        assert!(s.contains(k.label()), "{} missing:\n{s}", k.as_str());
    }
    // children sit under their session, indented
    let (x_parent, y_parent) = find(&t, "Move invoices");
    let (x_child, y_child) = find(&t, "Shell: cargo test");
    assert!(x_child > x_parent && y_child > y_parent, "{s}");
    assert!(s.contains("Repos: acme/billing"), "{s}");
    t.press("esc");
    assert_eq!(t.core.app.0.home.page, Some(Page::Projects));
}

#[test]
fn key_filing_and_unfiling() {
    let (mut t, db) = at(120, 30);
    assert_eq!(unsorted(&db).len(), 3);
    // no suggestion: `f` does nothing
    select(&mut t, "Tidy the docs index");
    t.press("f");
    assert_eq!(unsorted(&db).len(), 3);
    select(&mut t, "Fix tax rounding");
    t.press("f");
    assert!(!unsorted(&db).contains(&"Fix tax rounding".to_string()));
    assert_eq!(unsorted(&db).len(), 2);
    // `u` on the project page puts it back
    t.msg(Msg::Home(H::Open(Page::Project(project(&db)))));
    t.msg(Msg::Home(H::Reload));
    select(&mut t, "Fix tax rounding");
    t.press("u");
    assert!(unsorted(&db).contains(&"Fix tax rounding".to_string()));
    assert!(!t.render().contains("Fix tax rounding"));
}

#[test]
fn picker_files_by_number() {
    let (mut t, db) = at(120, 30);
    select(&mut t, "Tidy the docs index");
    t.type_text("F");
    assert!(
        t.render().contains("File to: 1 Billing rewrite"),
        "{}",
        t.render()
    );
    t.press("1");
    assert_eq!(unsorted(&db).len(), 2);
    assert!(!unsorted(&db).contains(&"Tidy the docs index".to_string()));
}

#[test]
fn dragging_an_unsorted_row_onto_a_project_files_it() {
    let (mut t, db) = at(120, 30);
    let (px, py) = find(&t, "Billing rewrite");
    let (_, ay) = find(&t, "Draft the migration notes");
    assert!(ay > py);
    t.drag((px + 2, ay), (px + 2, py));
    assert!(!unsorted(&db).contains(&"Draft the migration notes".to_string()));
    let p = project(&db);
    let a = db.activity_by_key(K::Cloud, "u2").unwrap().unwrap();
    assert_eq!(a.project_id, Some(p));
    // dropped on empty space or an Unsorted row: nothing moves
    let (_, y2) = find(&t, "Fix tax rounding");
    let (_, y3) = find(&t, "Tidy the docs index");
    t.drag((px + 2, y2), (px + 2, y3));
    assert_eq!(unsorted(&db).len(), 2);
}

#[test]
fn click_selects_and_double_click_opens() {
    let (mut t, db) = at(120, 30);
    let (x, y) = find(&t, "Billing rewrite");
    t.click(x, y);
    assert_eq!(t.core.app.0.home.page, Some(Page::Projects));
    t.click(x, y);
    t.click(x, y);
    assert_eq!(t.core.app.0.home.page, Some(Page::Project(project(&db))));
}

#[test]
fn left_column_lists_projects_and_opens_one() {
    let db = Arc::new(db());
    let mut app = App::with_fleet(Fleet::demo(1));
    app.home.store = Some(db.clone());
    let mut t = TestLoop::new(P(app, db.clone()), 200, 50);
    t.msg(Msg::Home(H::Reload));
    let s = t.render();
    assert!(s.contains("Projects") && s.contains("Unsorted"), "{s}");
    let (x, y) = find(&t, "Billing rewrite");
    t.click(x, y);
    assert_eq!(t.core.app.0.home.page, Some(Page::Project(project(&db))));
    let _ = home::open;
}
