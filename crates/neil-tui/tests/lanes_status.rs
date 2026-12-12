//! Status at a glance in the Activities lane (docs/design/tui/05-lanes.md L13): PR, session
//! and command-watch rows show their state and what needs the user. Demo data only.
//! Snapshots: `tests/snapshots/lanes_status/`.
use neil_core::pr_status::{Ci, Merge, PrState, PrStatus, Review};
use neil_core::project::{ActivityKind as K, NewActivity};
use neil_storage::{ActivityScope, Db};
use neil_tui::app::{App, Fleet};
use neil_tui::rt::test::TestLoop;
use neil_tui::rt::{Fx, MouseIn, Program};
use neil_tui::ui::Node;
use neil_tui::views::home::{Msg as H, store::Store};
use neil_tui::views::lanes::{Lane, Msg as L};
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

fn act(kind: K, key: &str, title: &str) -> NewActivity {
    NewActivity {
        kind,
        key: key.into(),
        title: title.into(),
        repo: Some("acme/widgets".into()),
        account: None,
        parent: None,
    }
}

fn prs() -> Db {
    let db = Db::open_in_memory().unwrap();
    db.activities_sync(
        &[
            act(K::WatchPr, "acme/widgets#7", "Merged cleanup"),
            act(K::WatchPr, "acme/widgets#9", "Add retries"),
            act(K::WatchPr, "acme/widgets#12", "Fix the cache"),
            act(K::WatchPr, "acme/widgets#15", "Not read yet"),
            act(K::WatchCmd, "build", "build green"),
            act(K::WatchCmd, "lint", "lint clean"),
        ],
        1_000,
    )
    .unwrap();
    let p = db.project_create_under("Widgets", None, 1_000).unwrap();
    let all = db.activities(ActivityScope::All).unwrap();
    for a in &all {
        db.activity_file(a.id, Some(p), 1_000).unwrap();
    }
    let id = |key: &str| all.iter().find(|a| a.key == key).unwrap().id;
    // Pinned clock: the log header prints the wall time of each run.
    const NOW: i64 = 1_797_000_000;
    // SAFETY: every test in this binary sets the same value.
    unsafe { std::env::set_var("NEIL_TEST_NOW", NOW.to_string()) };
    let now = NOW - 125;
    db.activity_log_add(id("build"), now, "start", "").unwrap();
    db.activity_log_add(id("build"), now, "exit", "exit 2")
        .unwrap();
    db.activity_log_add(id("lint"), now, "start", "").unwrap();
    db.activity_log_add(id("lint"), now, "exit", "exit 0")
        .unwrap();
    db
}

fn st(f: impl FnOnce(&mut PrStatus)) -> Option<PrStatus> {
    let mut s = PrStatus {
        updated: "2026-01-01T00:00:00Z".into(),
        ..Default::default()
    };
    f(&mut s);
    Some(s)
}

fn at(c: u16, r: u16) -> TestLoop<P> {
    let db = Arc::new(prs());
    let mut app = App::with_fleet(Fleet::demo(1));
    app.home.store = Some(db.clone());
    app.lanes.on = true;
    let mut t = TestLoop::new(P(app, db), c, r);
    t.msg(Msg::Home(H::Reload));
    // What `gh` answered (read off the loop in the real app).
    let got = [
        ("acme/widgets#7", st(|s| s.state = PrState::Merged)),
        (
            "acme/widgets#9",
            st(|s| {
                s.ci = Ci::Pass;
                s.review = Review::Approved;
                s.merge = Merge::Clean;
            }),
        ),
        (
            "acme/widgets#12",
            st(|s| {
                s.ci = Ci::Fail;
                s.review = Review::Changes;
                s.merge = Merge::Conflicts;
            }),
        ),
    ];
    for (k, v) in got {
        t.msg(Msg::Lanes(L::PrStatus(k.into(), v)));
    }
    t.press("tab");
    t
}

#[test]
fn rows_show_state_glyphs_and_needs_you_rows_come_first() {
    for (c, r) in [(80, 24), (120, 40), (200, 60)] {
        let t = at(c, r);
        let s = t.render();
        let line = |needle: &str| {
            s.lines()
                .find(|l| l.contains(needle))
                .unwrap_or_else(|| panic!("{needle}:\n{s}"))
                .to_string()
        };
        // A narrow lane keeps the first glyphs only (the label keeps its room).
        let full = c >= 120;
        let g = |full_s: &'static str, short: &'static str| if full { full_s } else { short };
        assert!(line("Fix the").contains(g("!○✗↺≠", "!○")), "{s}");
        assert!(
            line("Add retr").contains(g("!○✓✔=", "!○")),
            "ready to merge: {s}"
        );
        assert!(line("Merged c").contains(g("●···", " ●")), "{s}");
        assert!(line("Not read").contains('…'), "{s}");
        assert!(line("build green").contains("!✗"), "{s}");
        assert!(line("lint clean").contains("✓"), "{s}");
        // Needs-you rows lead; quiet ones follow in their order.
        let at = |n: &str| s.find(n).unwrap();
        assert!(at("build green") < at("Merged c"), "{s}");
        assert!(at("Fix the") < at("lint clean"), "{s}");
        t.snapshot("lanes_status", &format!("activities_{c}x{r}"));
    }
}

#[test]
fn details_name_each_state_in_words() {
    let mut t = at(120, 40);
    // The first row needs the user; find the failing PR and select it.
    for _ in 0..6 {
        if t.render().contains("Fix the cache") && t.core.app.0.lanes.act.is_some() {
            let s = t.render();
            if s.lines()
                .any(|l| l.contains("CI") && l.contains("CI failing"))
            {
                break;
            }
        }
        t.press("j");
    }
    let s = t.render();
    assert!(
        s.contains("CI failing")
            && s.contains("changes requested")
            && s.contains("conflicts")
            && s.contains("yes: CI is failing"),
        "{s}"
    );
    t.snapshot("lanes_status", "details_pr_120x40");
}

#[test]
fn a_change_after_the_first_read_is_unread_until_looked_at() {
    let mut t = at(120, 40);
    let key = "acme/widgets#9";
    let seen = |t: &TestLoop<P>| t.core.app.0.lanes.status_cache.seen.get(key).cloned();
    assert_eq!(
        seen(&t).as_deref(),
        Some("2026-01-01T00:00:00Z"),
        "first sight is the baseline"
    );
    // Look elsewhere (Projects lane), then it changes on GitHub.
    t.press("shift+tab");
    let newer = st(|s| {
        s.ci = Ci::Pass;
        s.updated = "2026-01-02T00:00:00Z".into();
    });
    t.msg(Msg::Lanes(L::PrStatus(key.into(), newer)));
    t.press("tab");
    assert!(t.render().contains('•'), "{}", t.render());
    let _ = Lane::Activities;
}

fn themed(depth: neil_tui::ui::ColorDepth) -> TestLoop<P> {
    let mut t = at(80, 24);
    t.core.theme = neil_tui::ui::theme::app_colors(t.core.theme.clone(), depth).quantize(depth);
    t.input(neil_tui::rt::Input::Resize(80, 24));
    t
}

/// E4: under `NO_COLOR` the glyphs alone tell the states apart (merged `●`, open `○`, draft
/// `◌`, closed `⊘`), and 16 colours keep the same rows.
#[test]
fn status_survives_no_color_and_16_colours() {
    use neil_tui::ui::ColorDepth;
    let t = themed(ColorDepth::None);
    let s = t.render();
    assert!(s.contains("●"), "merged keeps its glyph: {s}");
    assert!(s.contains("!○"), "open keeps its glyph: {s}");
    assert!(s.contains("✗"), "failing keeps its glyph: {s}");
    t.snapshot("lanes_status", "status_nocolor_80x24");
    let t = themed(ColorDepth::Ansi16);
    assert_eq!(t.render(), s, "the same text at 16 colours");
    t.snapshot("lanes_status", "status_16_80x24");
}

/// V7: the first line of a pull request's Details says what blocks it, or that it is ready.
#[test]
fn a_pr_says_what_blocks_it_first() {
    let mut t = at(120, 40);
    let mut seen = vec![];
    for _ in 0..6 {
        let s = t.render();
        for w in [
            "Blocked by: CI failing, changes requested, conflicts",
            "Ready to merge",
        ] {
            if s.contains(w) && !seen.contains(&w) {
                seen.push(w);
            }
        }
        t.press("j");
    }
    assert_eq!(seen.len(), 2, "{seen:?}\n{}", t.render());
}

/// V6: `z` gives the focused lane the whole width; `z` or Esc returns.
#[test]
fn z_zooms_the_focused_lane() {
    let mut t = at(120, 40);
    assert!(t.render().contains("Projects"), "{}", t.render());
    t.press("z");
    let s = t.render();
    assert!(s.contains("Activities") && !s.contains("Projects"), "{s}");
    assert!(t.core.app.0.lanes.zoom);
    t.snapshot("lanes_status", "zoom_120x40");
    t.press("z");
    assert!(t.render().contains("Projects"));
    t.press("z").press("esc");
    assert!(!t.core.app.0.lanes.zoom);
}

/// V5: an error in the status row is `danger`, a result is `muted`.
#[test]
fn an_error_is_danger_and_a_result_is_muted() {
    let mut t = at(120, 40);
    t.core.app.0.lanes.fail("Demo failure");
    t.input(neil_tui::rt::Input::Resize(120, 40));
    let snap = t.snapshot_text();
    let row = snap
        .lines()
        .position(|l| l.contains("Demo failure"))
        .expect("the error shows");
    let fg = snap
        .split("-- fg")
        .nth(1)
        .unwrap()
        .lines()
        .skip(1)
        .nth(row - 1)
        .unwrap();
    let line = snap.lines().nth(row).unwrap();
    let ix = line[..line.find("Demo failure").unwrap()].chars().count();
    // `danger` is the letter the legend gives to the Danger role.
    let legend = snap
        .split("-- fg (")
        .nth(1)
        .unwrap()
        .lines()
        .next()
        .unwrap();
    let letter = legend
        .split(' ')
        .find_map(|w| w.strip_suffix("=danger"))
        .unwrap();
    assert!(
        fg.chars().nth(ix + 1).map(|c| c.to_string()).as_deref() == Some(letter),
        "{snap}"
    );
}

/// H17: every Activities row is title and status, two columns at most, at all three sizes
/// (PR rows have the most status cells).
#[test]
fn every_status_row_has_two_columns_at_most() {
    use neil_tui::views::lanes::rows::columns;
    for (c, r) in [(80, 24), (120, 40), (200, 60)] {
        let s = at(c, r).render();
        for l in s.lines() {
            let Some(a) = l.find('┃') else { continue };
            let rest = &l[a + '┃'.len_utf8()..];
            let Some(b) = rest.find('┃') else { continue };
            assert!(columns(&rest[..b]) <= 2, "{c}x{r}: {:?}", &rest[..b]);
        }
    }
}
