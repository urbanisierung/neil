//! Scannable rows (docs/design/tui/11-strategy-r2.md S2, lane tui9-rows): title groups, the
//! two-column rule (H17) and the catch-up card `w`. Demo data only (acme/widgets).
//! Snapshots: `tests/snapshots/lanes_rows/`, `tests/snapshots/lanes_catchup/`.
use neil_core::project::{ActivityId, ActivityKind as K, NewActivity};
use neil_storage::{ActivityScope, Db};
use neil_tui::app::{App, Fleet};
use neil_tui::rt::test::TestLoop;
use neil_tui::rt::{Fx, MouseIn, Program};
use neil_tui::ui::Node;
use neil_tui::views::home::{Msg as H, store::Store};
use neil_tui::views::lanes::{Msg as L, rows::ASel};
use neil_tui::views::stage::{self, drive};
use neil_tui::{Msg, views};
use ratatui::crossterm::event::KeyEvent;
use std::cell::Cell;
use std::rc::Rc;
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

/// The test clock, in unix seconds.
const T0: i64 = 1_797_000_000;

/// The flaky-test command watches: what each tests.
const FLAKY: [&str; 12] = [
    "parser", "lexer", "cache", "router", "auth", "billing", "search", "upload", "export",
    "import", "layout", "theme",
];

fn cmd(key: &str, title: &str) -> NewActivity {
    NewActivity {
        kind: K::WatchCmd,
        key: key.into(),
        title: title.into(),
        repo: Some("acme/widgets".into()),
        account: None,
        parent: None,
    }
}

/// Widgets with 12 `fix flaky test in …` watches (all passed, but "lexer" failed), `Add
/// retries` and `build green`.
fn db() -> Db {
    let db = Db::open_in_memory().unwrap();
    let mut new: Vec<NewActivity> = FLAKY
        .iter()
        .map(|w| cmd(&format!("flaky-{w}"), &format!("fix flaky test in {w}")))
        .collect();
    new.push(cmd("retries", "Add retries"));
    new.push(cmd("build", "build green"));
    db.activities_sync(&new, 1_000).unwrap();
    let p = db.project_create_under("Widgets", None, 1_000).unwrap();
    for a in db.activities(ActivityScope::All).unwrap() {
        db.activity_file(a.id, Some(p), 1_000).unwrap();
        db.activity_log_add(a.id, T0 - 300, "start", "").unwrap();
        let exit = if a.key == "flaky-lexer" {
            "exit 1"
        } else {
            "exit 0"
        };
        db.activity_log_add(a.id, T0 - 290, "exit", exit).unwrap();
    }
    db
}

fn id(db: &Db, key: &str) -> ActivityId {
    (db.activities(ActivityScope::All).unwrap().into_iter())
        .find(|a| a.key == key)
        .unwrap()
        .id
}

struct Rig {
    t: TestLoop<P>,
    clock: Rc<Cell<i64>>,
}

fn rig(c: u16, r: u16) -> Rig {
    // SAFETY: every test in this binary sets the same value.
    unsafe { std::env::set_var("NEIL_TEST_NOW", T0.to_string()) };
    let db = Arc::new(db());
    let mut app = App::with_fleet(Fleet::demo(1));
    let (clock, at) = drive::fixed(T0 * 1000);
    app.clock = clock;
    app.home.store = Some(db.clone());
    app.lanes.on = true;
    let mut t = TestLoop::new(P(app, db), c, r);
    t.msg(Msg::Home(H::Reload));
    t.press("tab");
    Rig { t, clock: at }
}

impl Rig {
    fn sel(&self) -> Option<ASel> {
        neil_tui::views::lanes::selected(&self.t.core.app.0)
    }
    /// The terminal loses (`false`) or gets back focus at `s` seconds after [`T0`].
    fn focus(&mut self, gained: bool, s: i64) {
        self.clock.set((T0 + s) * 1000);
        let ev = drive::In::Focus(gained);
        self.t.msg(Msg::Stage(stage::Msg::In(ev, (T0 + s) * 1000)));
    }
    fn db(&self) -> Arc<Db> {
        self.t.core.app.1.clone()
    }
}

/// The Activities lane's rows of a render: the text between its heavy borders.
fn lane_rows(s: &str) -> Vec<String> {
    s.lines()
        .filter_map(|l| {
            let a = l.find('┃')?;
            let rest = &l[a + '┃'.len_utf8()..];
            let b = rest.find('┃')?;
            Some(rest[..b].to_string())
        })
        .filter(|x| !x.trim().is_empty())
        .collect()
}

#[test]
fn twelve_similar_titles_are_one_group_at_all_three_sizes() {
    for (c, r) in [(80, 24), (120, 40), (200, 60)] {
        let mut x = rig(c, r);
        let s = x.t.render();
        let rows = lane_rows(&s);
        // The label is cut in the narrow lane; the group is one row all the same.
        let full = if c > 120 {
            "fix flaky test in … (12)"
        } else {
            "fix flaky"
        };
        assert!(rows.iter().any(|l| l.contains(full)), "{s}");
        // Only the member that needs you is out of the closed group, by its rest.
        assert!(rows.iter().any(|l| l.contains("lexer")), "{s}");
        assert!(!rows.iter().any(|l| l.contains("parser")), "{s}");
        assert_eq!(rows.len(), 4, "group, lexer, two others: {rows:?}");
        // The group row starts with `!` (a member needs you) and tallies the states.
        let g = rows.iter().find(|l| l.contains("fix flaky")).unwrap();
        assert!(g.contains("! fix flaky") && g.contains("✗1"), "{g}");
        if c > 80 {
            assert!(g.contains("✗1 ✓11"), "{g}");
        }
        x.t.snapshot("lanes_rows", &format!("group_{c}x{r}"));
        x.t.press("j");
    }
}

#[test]
fn no_lane_row_has_more_than_two_columns() {
    use neil_tui::views::lanes::rows::columns;
    for (c, r) in [(80, 24), (120, 40), (200, 60)] {
        let mut x = rig(c, r);
        let check = |t: &TestLoop<P>| {
            for l in lane_rows(&t.render()) {
                assert!(columns(&l) <= 2, "more than two columns: {l:?}");
            }
        };
        check(&x.t);
        x.t.press("l");
        check(&x.t);
    }
}

#[test]
fn l_opens_a_group_its_members_show_their_rest_and_h_closes_it() {
    let mut x = rig(120, 40);
    assert!(matches!(x.sel(), Some(ASel::Title(_))), "{:?}", x.sel());
    x.t.press("l");
    let s = x.t.render();
    let rows = lane_rows(&s);
    assert_eq!(rows.len(), 15, "{rows:?}");
    assert!(
        rows.iter()
            .any(|l| l.trim_start().starts_with("▾ ! fix flaky")),
        "{s}"
    );
    assert!(
        rows.iter()
            .any(|l| l.contains("⟳ parser") && !l.contains("flaky")),
        "{s}"
    );
    x.t.snapshot("lanes_rows", "open_120x40");
    // The fold state is kept by key (per project).
    let k = match x.sel() {
        Some(ASel::Title(k)) => k,
        o => panic!("{o:?}"),
    };
    assert!(x.t.core.app.0.lanes.open_titles.contains(&k));
    // Into a member, then `h` steps back to the group and `h` closes it.
    x.t.press("j");
    x.t.press("j");
    assert!(matches!(x.sel(), Some(ASel::Act(_))));
    x.t.press("h");
    assert_eq!(x.sel(), Some(ASel::Title(k)));
    x.t.press("h");
    assert_eq!(lane_rows(&x.t.render()).len(), 4);
    assert!(!x.t.core.app.0.lanes.open_titles.contains(&k));
    // Details of the group lists its members.
    x.t.press("tab");
    let s = x.t.render();
    assert!(s.contains("Title group: 12 activities"), "{s}");
    x.t.snapshot("lanes_rows", "details_120x40");
}

#[test]
fn closing_a_group_moves_the_selection_from_a_hidden_member_to_it() {
    let mut x = rig(120, 40);
    x.t.press("l");
    x.t.press("j");
    x.t.press("j");
    x.t.press("j");
    let Some(ASel::Act(_)) = x.sel() else {
        panic!("{:?}", x.sel())
    };
    let i = 0;
    x.t.msg(Msg::Lanes(L::Fold(
        neil_tui::views::lanes::Lane::Activities,
        i,
        false,
    )));
    assert!(matches!(x.sel(), Some(ASel::Title(_))), "{:?}", x.sel());
}

#[test]
fn find_reaches_a_member_of_a_closed_group_and_opens_it() {
    let mut x = rig(120, 40);
    let want = id(&x.db(), "flaky-cache");
    x.t.press("/");
    x.t.type_text("in cache");
    x.t.press("enter");
    assert_eq!(x.sel(), Some(ASel::Act(want)));
    let s = x.t.render();
    assert!(lane_rows(&s).len() > 4, "the group opened: {s}");
    assert!(s.contains("▾ ! fix flaky"), "{s}");
}

#[test]
fn g_reaches_the_member_that_needs_you_and_opens_its_group() {
    let mut x = rig(120, 40);
    let lexer = id(&x.db(), "flaky-lexer");
    x.t.press("g");
    assert_eq!(x.sel(), Some(ASel::Act(lexer)));
    assert!(x.t.render().contains("▾ ! fix flaky"));
}

/// A run of `key` ends with `exit` at `s` seconds after [`T0`].
fn ran(x: &mut Rig, key: &str, s: i64, exit: &str) {
    let db = x.db();
    let a = id(&db, key);
    db.activity_log_add(a, T0 + s - 5, "start", "").unwrap();
    db.activity_log_add(a, T0 + s, "exit", exit).unwrap();
    x.t.msg(Msg::Home(H::Reload));
}

#[test]
fn catch_up_opens_after_ten_minutes_away_with_only_what_changed() {
    for (c, r) in [(80, 24), (120, 40), (200, 60)] {
        let mut x = rig(c, r);
        x.focus(false, 0);
        ran(&mut x, "build", 120, "exit 2");
        ran(&mut x, "flaky-lexer", 200, "exit 0");
        ran(&mut x, "flaky-cache", 300, "exit 0");
        x.focus(true, 720);
        let s = x.t.render();
        assert!(s.contains("Catch-up"), "{s}");
        assert!(s.contains("✓ done 1 · ✗ failed 1"), "{s}");
        assert!(s.contains("✗ build green"), "{s}");
        assert!(s.contains("✓ fix flaky test in lexer"), "{s}");
        assert!(!s.contains("in cache"), "unchanged: {s}");
        x.t.snapshot("lanes_catchup", &format!("card_{c}x{r}"));
        // `Enter` jumps to the line (done first, then failed); the card closes.
        x.t.press("j");
        x.t.press("enter");
        assert_eq!(x.sel(), Some(ASel::Act(id(&x.db(), "build"))));
        assert!(!x.t.render().contains("Catch-up"));
    }
}

#[test]
fn catch_up_stays_closed_when_nothing_changed_or_the_pause_was_short() {
    let mut x = rig(120, 40);
    x.focus(false, 0);
    x.focus(true, 900);
    assert!(x.t.core.app.0.lanes.catchup.card.is_none());
    x.t.press("w");
    assert!(x.t.core.app.0.lanes.catchup.card.is_none());
    assert_eq!(
        x.t.core.app.0.lanes.status,
        "Nothing changed since 15 min ago"
    );
    // A short pause: no card, but `w` shows what changed.
    x.focus(false, 1000);
    ran(&mut x, "build", 1100, "exit 2");
    x.focus(true, 1200);
    assert!(x.t.core.app.0.lanes.catchup.card.is_none());
    x.t.press("w");
    assert!(x.t.render().contains("✗ build green"));
    x.t.press("esc");
    assert!(x.t.core.app.0.lanes.catchup.card.is_none());
}

#[test]
fn ui_catch_up_false_keeps_it_from_opening_by_itself() {
    let mut x = rig(120, 40);
    x.t.core.app.0.lanes.catchup.off = true;
    x.focus(false, 0);
    ran(&mut x, "build", 120, "exit 2");
    x.focus(true, 720);
    assert!(x.t.core.app.0.lanes.catchup.card.is_none());
    x.t.press("w");
    assert!(x.t.core.app.0.lanes.catchup.card.is_some());
}

/// What the last run kept comes back after a restart: the card says what changed while
/// Neil was closed, and opens by itself when that was long ago.
#[test]
fn catch_up_state_kept_by_the_last_run_is_used_after_a_restart() {
    use neil_ui::catchup_keep::Kept;
    use views::lanes::{Msg as L, catchup};
    let mut x = rig(120, 40);
    ran(&mut x, "build", 120, "exit 2");
    x.clock.set((T0 + 1200) * 1000);
    // The last run saw every activity with nothing to catch up on, 20 minutes ago.
    let before = (x.t.core.app.0.home.snap.acts.iter())
        .map(|a| (a.id, None))
        .collect();
    let kept = Kept { since: T0, before };
    let c = &mut x.t.core.app.0.lanes.catchup;
    c.restored = false;
    c.card = None;
    x.t.msg(Msg::Lanes(L::CatchUp(catchup::Msg::Kept(Some(kept)))));
    let s = x.t.render();
    assert!(s.contains("Catch-up") && s.contains("✗ build green"), "{s}");
    assert!(x.t.core.app.0.lanes.catchup.restored);
}
