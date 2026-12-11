//! The usage strip, the `%` card and the preflight line in the lanes (docs/design/tui/
//! 11-strategy-r3-plan.md §2.1). Demo data only. Snapshots: `tests/snapshots/lanes_usage/`.
use neil_core::project::{ActivityKind as K, NewActivity};
use neil_storage::{ActivityScope, Db};
use neil_tui::app::{App, Fleet};
use neil_tui::rt::test::TestLoop;
use neil_tui::rt::{Fx, MouseIn, Program};
use neil_tui::ui::{ColorDepth, Node};
use neil_tui::views::home::{Msg as H, store::Store};
use neil_tui::views::lanes::Msg as L;
use neil_tui::{Msg, views};
use neil_ui::views::ledger::limits::{Level, LimitLine, LimitsView};
use ratatui::crossterm::event::KeyEvent;
use std::sync::Arc;

struct P(App, Arc<Db>);

impl Program for P {
    type Msg = Msg;
    fn update(&mut self, m: Msg, fx: &mut Fx) {
        let loaded = |db: &Db| Msg::Home(H::Loaded(db.snapshot().map(Arc::new)));
        match m {
            Msg::Home(H::Reload) => views::update(&mut self.0, loaded(&self.1), fx),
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

fn db() -> Db {
    let db = Db::open_in_memory().unwrap();
    let a = |key: &str, title: &str| NewActivity {
        kind: K::Local,
        key: key.into(),
        title: title.into(),
        repo: Some("acme/widgets".into()),
        account: None,
        parent: None,
    };
    db.activities_sync(
        &[
            a("s1", "Fix flaky upload test"),
            a("s2", "Trim the web bundle"),
        ],
        1_000,
    )
    .unwrap();
    let p = db.project_create_under("Widgets", None, 1_000).unwrap();
    for x in db.activities(ActivityScope::All).unwrap() {
        db.activity_file(x.id, Some(p), 1_000).unwrap();
    }
    db
}

// 13:05 and 15:00 UTC (the strip prints UTC in tests).
const T1305: i64 = 13 * 3600 + 5 * 60;
const T1500: i64 = 15 * 3600;

fn line(label: &str, pct: f64, reach: Option<i64>) -> LimitLine {
    LimitLine {
        profile: String::new(),
        label: label.into(),
        pct: Some(pct),
        level: Level::of(Some(pct), false, false),
        reset: "resets 15:00 · in 1h 40m".into(),
        forecast: reach
            .map(|_| "estimate: at this rate the 5h limit is reached at 13:05".into())
            .unwrap_or_default(),
        info: String::new(),
        resets_at: Some(T1500),
        reach_at: reach,
        burn: Some(12_340.0),
        reach_after: reach.map(|r| r - 1500),
        reliable: reach.is_some(),
    }
}

fn view(lines: Vec<LimitLine>, stale: bool) -> LimitsView {
    LimitsView {
        lines,
        as_of: "as of 1 min ago".into(),
        stale,
        burners: vec![
            ("s1".into(), 9_000),
            ("s2".into(), 400),
            ("gone".into(), 12),
        ],
    }
}

fn at(c: u16, r: u16, v: Option<LimitsView>) -> TestLoop<P> {
    let db = Arc::new(db());
    let mut app = App::with_fleet(Fleet::demo(1));
    app.home.store = Some(db.clone());
    app.lanes.on = true;
    let mut t = TestLoop::new(P(app, db), c, r);
    t.msg(Msg::Home(H::Reload));
    if let Some(v) = v {
        t.msg(Msg::Lanes(L::UsageRead(Some(Arc::new(v)))));
    } else {
        t.msg(Msg::Lanes(L::UsageRead(None)));
    }
    t
}

fn last_line(t: &TestLoop<P>) -> String {
    t.render().lines().last().unwrap_or_default().to_string()
}

const SIZES: [(u16, u16); 3] = [(80, 24), (120, 40), (200, 60)];

#[test]
fn strip_normal_rising_hot_unknown_stale() {
    use neil_ui::views::ledger::limits::strip_text;
    // (name, data, the wide text, the narrow text at 80 columns: a third of the row)
    let cases: [(&str, Option<LimitsView>, &str, &str); 5] = [
        (
            "normal",
            Some(view(
                vec![line("5h", 62.0, None), line("7d", 31.0, None)],
                false,
            )),
            "5h 62% · 7d 31%",
            "5h 62% · 7d 31%",
        ),
        (
            "rising",
            Some(view(
                vec![line("5h", 62.0, Some(T1305)), line("7d", 31.0, None)],
                false,
            )),
            "5h 62% ▲ limit 13:05 · 7d 31%",
            "5h 62%▲ →15:00 · 7d 31%",
        ),
        (
            "hot",
            Some(view(vec![line("5h", 92.0, None)], false)),
            "5h !92%",
            "5h !92%",
        ),
        ("unknown", None, "usage: unknown", "usage: unknown"),
        (
            "stale",
            Some(view(vec![line("5h", 62.0, None)], true)),
            "5h 62% old",
            "5h 62% old",
        ),
    ];
    for (name, v, wide, narrow) in cases {
        for (c, r) in SIZES {
            let t = at(c, r, v.clone());
            let last = last_line(&t);
            let want = if c >= 120 { wide } else { narrow };
            assert!(
                last.contains(want),
                "{name} {c}x{r}: {last}\n{}",
                t.render()
            );
            if name != "unknown" {
                assert_eq!(
                    strip_text(v.as_ref().unwrap(), 0, usize::from(c) / 3).text,
                    want
                );
            }
            t.snapshot("lanes_usage", &format!("{name}_{c}x{r}"));
        }
    }
}

#[test]
fn no_data_never_says_zero_percent() {
    let t = at(120, 40, None);
    let last = last_line(&t);
    assert!(last.contains("usage: unknown"), "{last}");
    assert!(!last.contains('%'), "{last}");
}

#[test]
fn the_strip_is_hidden_under_60_columns() {
    // The app needs 80 columns; the rule is the function's.
    let t = at(80, 24, Some(view(vec![line("5h", 62.0, None)], false)));
    let app = &t.core.app.0;
    assert!(neil_tui::views::lanes::usage::strip(app, 59).is_none());
    assert!(neil_tui::views::lanes::usage::strip(app, 60).is_some());
}

#[test]
fn no_color_keeps_words_and_glyphs() {
    let mut t = at(
        80,
        24,
        Some(view(vec![line("5h", 62.0, Some(T1305))], false)),
    );
    t.core.theme = t.core.theme.quantize(ColorDepth::None);
    t.input(neil_tui::rt::Input::Resize(80, 24));
    assert!(last_line(&t).contains("▲"), "{}", t.render());
    t.snapshot("lanes_usage", "rising_nocolor_80x24");
    let mut t = at(80, 24, Some(view(vec![line("5h", 92.0, None)], false)));
    t.core.theme = t.core.theme.quantize(ColorDepth::None);
    t.input(neil_tui::rt::Input::Resize(80, 24));
    assert!(last_line(&t).contains("!92%"), "{}", t.render());
    t.snapshot("lanes_usage", "hot_nocolor_80x24");
}

#[test]
fn percent_opens_the_card_and_esc_closes_it() {
    for (c, r) in SIZES {
        let mut t = at(
            c,
            r,
            Some(view(
                vec![line("5h", 62.0, Some(T1305)), line("7d", 31.0, None)],
                false,
            )),
        );
        t.press("%");
        let s = t.render();
        for w in [
            "Usage",
            "62%",
            "resets 15:00",
            "burn",
            "12.3k tokens this hour",
            "Fix flaky upload test",
            "session gone",
            "one more session: limit about 12:40",
        ] {
            assert!(s.contains(w), "{c}x{r}: {w}\n{s}");
        }
        t.snapshot("lanes_usage", &format!("card_{c}x{r}"));
        t.press("esc");
        assert!(!t.render().contains("Most use this hour"), "{}", t.render());
    }
}

#[test]
fn the_card_says_unknown_for_no_data() {
    let mut t = at(120, 40, None);
    t.press("%");
    let s = t.render();
    assert!(s.contains("usage: unknown"), "{s}");
    t.snapshot("lanes_usage", "card_unknown_120x40");
}

#[test]
fn the_preflight_line_shows_under_the_cloud_start_form_only_when_reliable() {
    let reliable = view(vec![line("5h", 62.0, Some(T1305))], false);
    let mut t = at(120, 40, Some(reliable));
    t.press("a").press("c");
    let s = t.render();
    assert!(
        s.contains("after start: 5h limit about 12:40 (now 13:05)"),
        "{s}"
    );
    t.snapshot("lanes_usage", "preflight_120x40");
    // A thin history says nothing.
    let mut thin = line("5h", 62.0, None);
    thin.reliable = false;
    let mut t = at(120, 40, Some(view(vec![thin], false)));
    t.press("a").press("c");
    assert!(!t.render().contains("after start:"), "{}", t.render());
}

#[test]
fn a_queued_session_reads_limit_forecast_when_the_forecast_holds() {
    let t = at(
        120,
        40,
        Some(view(vec![line("5h", 62.0, Some(T1305))], false)),
    );
    assert_eq!(
        neil_tui::views::lanes::usage::queued_word(&t.core.app.0),
        "queued: limit forecast"
    );
    let t = at(120, 40, Some(view(vec![line("5h", 62.0, None)], false)));
    assert_eq!(
        neil_tui::views::lanes::usage::queued_word(&t.core.app.0),
        "queued"
    );
    let b = neil_tui::views::status::queued("queued: limit forecast");
    assert!(!b.needs, "waiting for a slot is not waiting for you");
    assert_eq!(b.facts[0], ("State", "queued: limit forecast".to_string()));
}

/// The strip reads data already loaded; a read is asked for at most every 20 s and only
/// when the snapshot loads (no timer here, see the source test in `usage.rs`).
#[test]
fn a_read_is_not_asked_twice_inside_the_period() {
    let mut t = at(120, 40, Some(view(vec![line("5h", 62.0, None)], false)));
    let app = &mut t.core.app.0;
    assert!(!app.lanes.usage.busy);
    neil_tui::views::lanes::usage::refresh(app);
    assert!(
        !app.lanes.usage.busy,
        "no jobs in the test: nothing is asked"
    );
    assert!(app.lanes.usage.view.is_some());
}
