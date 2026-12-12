//! The note kind (`tui10-note`, docs/design/tui/12-activities-r3-plan.md §2.5, spec S5):
//! `a n` writes a multi-line note, the row tallies its checklist, Details tick lines and open
//! the link of a line on `o` only, `e` edits, Find reads the text, nothing needs you.
//! Demo data only (acme/widgets). Snapshots: `tests/snapshots/lanes_note/`.
use neil_core::plan::Step;
use neil_core::project::{ActivityKind as K, NewActivity, ProjectId};
use neil_storage::{ActivityScope, Db};
use neil_tui::app::{App, Fleet};
use neil_tui::rt::test::TestLoop;
use neil_tui::rt::{Fx, MouseIn, Program};
use neil_tui::ui::{ColorDepth, Node};
use neil_tui::views::home::Msg as H;
use neil_tui::views::home::store::{Snapshot, Store};
use neil_tui::views::lanes::rows::{ASel, columns};
use neil_tui::views::lanes::{self, Lane, Msg as L};
use neil_tui::{Msg, views};
use ratatui::crossterm::event::KeyEvent;
use std::sync::{Arc, Mutex};

/// A Db that applies `add_item` as the desktop executor does (the plain Db store has no
/// `add_activity`).
struct S(Db);

impl Store for S {
    fn snapshot(&self) -> Result<Snapshot, String> {
        Store::snapshot(&self.0)
    }
    fn create_project(&self, _: &str, _: &str, _: &[String]) -> Result<i64, String> {
        Err("not in this test".into())
    }
    fn file(&self, a: i64, to: Option<ProjectId>) -> Result<(), String> {
        Store::file(&self.0, a, to)
    }
    fn add_activity(&self, p: ProjectId, step: &Step) -> Result<String, String> {
        let plan = neil_core::plan::Plan {
            title: "activity".into(),
            summary: String::new(),
            steps: vec![step.clone()],
        };
        neil_core::plan::validate(&plan, &Default::default()).map_err(|e| e.to_string())?;
        let Step::AddItem {
            item,
            key,
            title,
            spec,
            ..
        } = step
        else {
            return Err("only items here".into());
        };
        let kind = K::parse(item).ok_or("no such kind")?;
        let a = NewActivity {
            kind,
            key: key.clone(),
            title: title.clone(),
            repo: None,
            account: None,
            parent: None,
        };
        self.0
            .activities_sync(&[a], 1_000)
            .map_err(|e| e.to_string())?;
        let row = (self.0.activity_by_key(kind, key))
            .map_err(|e| e.to_string())?
            .ok_or("not stored")?;
        self.0
            .activity_file(row.id, Some(p), 1_000)
            .map_err(|e| e.to_string())?;
        if let Some(v) = spec {
            self.0
                .activity_spec_put(row.id, &v.to_string())
                .map_err(|e| e.to_string())?;
        }
        Ok("note added".into())
    }
}

struct P(App, Arc<S>);

impl Program for P {
    type Msg = Msg;
    fn update(&mut self, m: Msg, fx: &mut Fx) {
        let loaded = |s: &S| Msg::Home(H::Loaded(Store::snapshot(s).map(Arc::new)));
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

const CHECKLIST: &str = "Release checklist\n- [x] bump version\n- [ ] changelog https://acme.example/widgets/changelog\n- [ ] tag v2\nplain line";
const PLAIN: &str = "Ideas\nsplit the widget cache";

fn seed() -> Db {
    let db = Db::open_in_memory().unwrap();
    let note = |key: &str, text: &str| {
        let title = neil_ui::checklist::title_of(text);
        (key.to_string(), title, text.to_string())
    };
    let p = db.project_create_under("Widgets", None, 1_000).unwrap();
    for (key, title, text) in [note("n-1", CHECKLIST), note("n-2", PLAIN)] {
        db.activities_sync(
            &[NewActivity {
                kind: K::Note,
                key,
                title: title.clone(),
                repo: None,
                account: None,
                parent: None,
            }],
            1_000,
        )
        .unwrap();
        let row = (db.activities(ActivityScope::All).unwrap())
            .into_iter()
            .find(|a| a.title == title)
            .unwrap();
        db.activity_file(row.id, Some(p), 1_000).unwrap();
        let spec = serde_json::json!({ "text": text }).to_string();
        db.activity_spec_put(row.id, &spec).unwrap();
    }
    db
}

fn at(c: u16, r: u16) -> TestLoop<P> {
    let db = Arc::new(S(seed()));
    let mut app = App::with_fleet(Fleet::demo(1));
    app.home.store = Some(db.clone());
    app.lanes.on = true;
    let mut t = TestLoop::new(P(app, db), c, r);
    t.msg(Msg::Home(H::Reload));
    t.press("tab");
    t
}

fn app(t: &TestLoop<P>) -> &App {
    &t.core.app.0
}

/// The stored text of the note titled `title`.
fn stored(t: &TestLoop<P>, title: &str) -> String {
    let db = &t.core.app.1.0;
    let row = (db.activities(ActivityScope::All).unwrap())
        .into_iter()
        .find(|a| a.title == title)
        .unwrap_or_else(|| panic!("no note {title}"));
    neil_tui::views::lanes::kinds::note::text_of(&db.activity_spec(row.id).unwrap().unwrap())
}

/// Selects the Activities row titled `title`.
fn select(t: &mut TestLoop<P>, title: &str) {
    for _ in 0..5 {
        t.press("k");
    }
    for _ in 0..10 {
        let sel = lanes::selected(app(t));
        if let Some(ASel::Act(a)) = sel
            && app(t)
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
    panic!("no row {title}:\n{}", t.render());
}

fn opener(t: &mut TestLoop<P>) -> Arc<Mutex<Vec<String>>> {
    let log = Arc::new(Mutex::new(vec![]));
    let l2 = log.clone();
    t.core.app.0.lanes.opener = Some(lanes::open::Opener(Arc::new(move |l, _| {
        l2.lock().unwrap().push(l.url());
        Ok(())
    })));
    log
}

#[test]
fn rows_tally_the_checklist_and_plain_notes_show_nothing() {
    for (c, r) in [(80, 24), (120, 40), (200, 60)] {
        let mut t = at(c, r);
        t.core.theme = t.core.theme.quantize(ColorDepth::None);
        t.input(neil_tui::rt::Input::Resize(c, r));
        let s = t.render();
        let line = |n: &str| {
            s.lines()
                .find(|l| l.contains(n))
                .unwrap_or_else(|| panic!("{n}:\n{s}"))
                .to_string()
        };
        // The tally is whole at every width: a narrow lane cuts the title instead.
        assert!(line("Release").contains("1/3"), "{c}x{r}\n{s}");
        assert!(line("Release").contains('✎'));
        let plain = line("Ideas");
        assert!(
            !plain.contains('/') && !plain.contains('✓') && !plain.contains('!'),
            "{plain}"
        );
        // Two columns (title, status) and nothing that needs the user.
        for l in s.lines() {
            let Some(a) = l.find('┃') else { continue };
            let rest = &l[a + '┃'.len_utf8()..];
            let Some(b) = rest.find('┃') else { continue };
            assert!(columns(&rest[..b]) <= 2, "{c}x{r}: {:?}", &rest[..b]);
        }
        assert!(!s.contains("!1/3"), "{s}");
        t.snapshot("lanes_note", &format!("activities_{c}x{r}"));
    }
}

/// At 80 columns the lane is narrow: the count `1/3` stays whole and the title is cut.
#[test]
fn the_count_survives_80_columns_and_the_title_is_cut() {
    let mut t = at(80, 24);
    t.core.theme = t.core.theme.quantize(ColorDepth::None);
    t.input(neil_tui::rt::Input::Resize(80, 24));
    let s = t.render();
    let l = s
        .lines()
        .find(|l| l.contains("Release"))
        .unwrap_or_else(|| panic!("{s}"));
    assert!(l.contains("1/3"), "{s}");
    assert!(!l.contains("Release checklist"), "title is cut:\n{s}");
    t.snapshot("lanes_note", "count_80x24");
}

#[test]
fn a_note_never_needs_you() {
    let mut t = at(120, 40);
    for _ in 0..3 {
        t.press("j");
    }
    t.press("g");
    // Nothing needs the user: the jump finds no row and says so.
    assert!(
        app(&t).home.snap.acts.iter().all(|x| x.kind == K::Note),
        "only notes seeded"
    );
    let b = neil_tui::views::lanes::status::badge(app(&t), &app(&t).home.snap.acts[0].clone());
    assert!(!b.needs);
}

#[test]
fn details_show_the_text_and_the_keys() {
    let mut t = at(120, 40);
    select(&mut t, "Release checklist");
    let s = t.render();
    assert!(
        s.contains("1 of 3 done") && s.contains("bump version"),
        "{s}"
    );
    t.press("tab");
    let s = t.render();
    assert!(s.contains("› Release checklist"), "cursor on line 0:\n{s}");
    assert!(s.contains("Space tick"), "{s}");
    t.snapshot("lanes_note", "details_120x40");
}

#[test]
fn space_ticks_the_box_of_the_cursor_line_and_only_that_one() {
    let mut t = at(120, 40);
    select(&mut t, "Release checklist");
    t.press("tab");
    // Line 0 is plain: nothing changes, a hint says why.
    t.press("space");
    assert_eq!(stored(&t, "Release checklist"), CHECKLIST);
    assert!(
        app(&t).lanes.status.contains("checklist line"),
        "{}",
        app(&t).lanes.status
    );
    // Line 1 is ticked: Space unticks it.
    t.press("j").press("space");
    assert_eq!(
        stored(&t, "Release checklist"),
        CHECKLIST.replace("- [x] bump", "- [ ] bump")
    );
    assert!(t.render().contains("0 of 3 done"), "{}", t.render());
    // Two ticks in a row, before any reload, both land.
    t.press("j").press("space").press("j").press("space");
    let s = stored(&t, "Release checklist");
    assert_eq!(neil_ui::checklist::parse(&s).0, 2, "{s}");
    // All ticked: the row shows the check.
    t.press("k").press("k").press("space");
    assert_eq!(
        neil_ui::checklist::parse(&stored(&t, "Release checklist")).0,
        3
    );
    t.press("shift+tab");
    assert!(
        t.render()
            .lines()
            .any(|l| l.contains("Release check") && l.contains('✓')),
        "{}",
        t.render()
    );
}

#[test]
fn o_opens_the_link_of_the_line_only_in_details() {
    let mut t = at(120, 40);
    let log = opener(&mut t);
    select(&mut t, "Release checklist");
    // `o` in the Activities lane opens nothing; it shows the note in Details.
    t.press("o");
    assert!(log.lock().unwrap().is_empty());
    assert_eq!(app(&t).lanes.focus, Lane::Details);
    // Line 1 has no link: it falls back to the first link of the note, never to free text.
    t.press("j").press("j");
    t.press("o");
    assert_eq!(
        *log.lock().unwrap(),
        vec!["https://acme.example/widgets/changelog".to_string()]
    );
    // A note without any link opens nothing.
    t.press("shift+tab");
    select(&mut t, "Ideas");
    t.press("tab").press("o");
    assert_eq!(log.lock().unwrap().len(), 1);
}

#[test]
fn a_new_note_is_written_in_a_multi_line_field_and_saved_with_ctrl_s() {
    let mut t = at(120, 40);
    t.press("shift+tab").press("a").press("n");
    assert!(app(&t).lanes.note.editor.is_some());
    assert!(t.render().contains("New note"), "{}", t.render());
    // Every printable key types, `n`, `a`, `j` and space included.
    t.type_text("Plan a j").press("enter");
    t.type_text("- [ ] one").press("enter");
    t.type_text("- [x] two");
    t.snapshot("lanes_note", "editor_120x40");
    t.press("ctrl+s");
    assert!(app(&t).lanes.note.editor.is_none());
    assert_eq!(stored(&t, "Plan a j"), "Plan a j\n- [ ] one\n- [x] two");
    assert!(t.render().contains("1/2"), "{}", t.render());
}

#[test]
fn esc_leaves_the_editor_without_a_row_and_empty_text_is_refused() {
    let mut t = at(120, 40);
    let n = app(&t).home.snap.acts.len();
    t.press("shift+tab").press("a").press("n");
    t.press("ctrl+s");
    assert!(t.render().contains("Type a note first"), "{}", t.render());
    t.type_text("draft").press("esc");
    assert!(app(&t).lanes.note.editor.is_none());
    assert_eq!(app(&t).home.snap.acts.len(), n);
}

#[test]
fn a_note_over_4_kib_or_holding_a_secret_is_refused_in_words() {
    let mut t = at(120, 40);
    t.press("shift+tab").press("a").press("n");
    t.msg(Msg::Lanes(L::Note(lanes::kinds::note::Msg::Paste(
        "word ".repeat(1000),
    ))));
    t.press("ctrl+s");
    assert!(t.render().contains("at most 4 KiB"), "{}", t.render());
    assert!(app(&t).lanes.note.editor.is_some(), "the text is kept");
    t.press("esc");
    t.press("a").press("n");
    t.type_text("deploy with password=hunter2 ok");
    t.press("ctrl+s");
    assert!(t.render().contains("Not saved"), "{}", t.render());
    assert!(
        app(&t)
            .home
            .snap
            .acts
            .iter()
            .all(|x| !x.title.contains("deploy"))
    );
}

#[test]
fn e_edits_the_text_and_the_title_follows() {
    let mut t = at(120, 40);
    select(&mut t, "Ideas");
    t.press("e");
    assert!(t.render().contains("Edit note"), "{}", t.render());
    t.press("ctrl+a").type_text("Better ideas").press("ctrl+s");
    assert_eq!(stored(&t, "Better ideas"), "Better ideas");
    assert_eq!(
        app(&t)
            .home
            .snap
            .acts
            .iter()
            .filter(|x| x.kind == K::Note)
            .count(),
        2,
        "edited in place, not added"
    );
}

#[test]
fn find_reads_the_text_of_a_note() {
    let mut t = at(120, 40);
    t.press("/").type_text("bump version");
    let s = t.render();
    assert!(
        s.contains("Find (1)") && s.contains("Release checklist · text"),
        "{s}"
    );
}

/// Screen cell of the first character of `needle` in the rendered screen.
fn find_cell(t: &TestLoop<P>, needle: &str) -> (u16, u16) {
    let s = t.render();
    for (y, l) in s.lines().enumerate() {
        if let Some(b) = l.find(needle) {
            return (l[..b].chars().count() as u16, y as u16);
        }
    }
    panic!("no {needle:?} on screen:\n{s}");
}

fn field_text(t: &TestLoop<P>) -> String {
    app(t).lanes.note.editor.as_ref().unwrap().area.text()
}

fn caret(t: &TestLoop<P>) -> usize {
    app(t)
        .lanes
        .note
        .editor
        .as_ref()
        .unwrap()
        .area
        .edit
        .borrow()
        .cursor
}

#[test]
fn a_click_in_the_editor_places_the_caret() {
    let mut t = at(120, 40);
    t.press("shift+tab").press("a").press("n");
    t.type_text("alpha")
        .press("enter")
        .type_text("beta")
        .press("enter");
    t.type_text("gamma");
    let (x, y) = find_cell(&t, "beta");
    t.click(x + 2, y);
    assert_eq!(caret(&t), "alpha\nbe".len());
    // Typing goes in at the caret.
    t.type_text("X");
    assert_eq!(field_text(&t), "alpha\nbeXta\ngamma");
    // A click past the end of a line puts the caret at its end.
    let (x, y) = find_cell(&t, "gamma");
    t.click(x + 20, y);
    assert_eq!(caret(&t), field_text(&t).len());
    // A click outside the field (the title bar of the modal) changes nothing.
    let before = field_text(&t);
    let (x, y) = find_cell(&t, "New note");
    t.click(x, y);
    assert_eq!(field_text(&t), before);
    assert!(app(&t).lanes.note.editor.is_some());
}

#[test]
fn a_click_on_a_box_toggles_it_and_only_there() {
    let mut t = at(120, 40);
    t.press("shift+tab").press("a").press("n");
    t.type_text("Plan").press("enter");
    t.type_text("- [ ] one").press("enter");
    t.type_text("- [x] two").press("enter");
    t.type_text("- [ ] three https://acme.example/widgets");
    let (x, y) = find_cell(&t, "- [ ] one");
    // On the `[`, the mark and the `]` of line 2: ticks it.
    t.click(x + 2, y);
    assert_eq!(
        field_text(&t),
        "Plan\n- [x] one\n- [x] two\n- [ ] three https://acme.example/widgets"
    );
    // On the mark of a ticked box: unticks it.
    let (x, y) = find_cell(&t, "- [x] two");
    t.click(x + 3, y);
    assert!(field_text(&t).contains("- [ ] two"), "{}", field_text(&t));
    t.click(x + 4, y);
    assert!(field_text(&t).contains("- [x] two"), "{}", field_text(&t));
    // On the dash, the item text or a plain line: only the caret moves.
    let before = field_text(&t);
    t.click(x, y).click(x + 8, y);
    let (px, py) = find_cell(&t, "Plan");
    t.click(px + 1, py);
    assert_eq!(field_text(&t), before);
    // The tick is one edit: Ctrl+Z puts it back.
    let (x, y) = find_cell(&t, "- [ ] three");
    t.click(x + 3, y);
    assert!(field_text(&t).contains("- [x] three"));
    t.press("ctrl+z");
    assert!(field_text(&t).contains("- [ ] three"), "{}", field_text(&t));
    // Saved with the new ticks.
    t.press("ctrl+s");
    let s = stored(&t, "Plan");
    assert_eq!(neil_ui::checklist::parse(&s).0, 2, "{s}");
}

#[test]
fn the_wheel_scrolls_the_editor_and_clicks_follow_the_scroll() {
    let mut t = at(120, 40);
    t.press("shift+tab").press("a").press("n");
    let text: String = (1..=40).map(|i| format!("- [ ] item {i}\n")).collect();
    t.msg(Msg::Lanes(L::Note(lanes::kinds::note::Msg::Paste(text))));
    let scroll = |t: &TestLoop<P>| {
        app(t)
            .lanes
            .note
            .editor
            .as_ref()
            .unwrap()
            .area
            .edit
            .borrow()
            .scroll
    };
    let (x, y) = find_cell(&t, "- [ ] item 40");
    let top = scroll(&t);
    assert!(top > 0, "the caret at the end scrolled the field");
    t.wheel(x + 4, y, -1);
    assert_eq!(scroll(&t), top - 3);
    t.wheel(x + 4, y, 1);
    assert_eq!(scroll(&t), top);
    // Past the top and the bottom it stops.
    t.wheel(x + 4, y, -30);
    assert_eq!(scroll(&t), 0);
    t.wheel(x + 4, y, 30);
    assert_eq!(scroll(&t), top);
    // Scrolled up by two notches: a click ticks the item that is shown there.
    t.wheel(x + 4, y, -2);
    let (bx, by) = find_cell(&t, "- [ ] item 30");
    t.click(bx + 3, by);
    assert!(
        field_text(&t).contains("- [x] item 30\n"),
        "{}",
        field_text(&t)
    );
    assert!(field_text(&t).contains("- [ ] item 29\n"));
    assert!(field_text(&t).contains("- [ ] item 31\n"));
}
