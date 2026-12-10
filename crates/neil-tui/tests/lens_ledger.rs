//! Plan 3.5: the Ledger lens on demo data, standalone in a small host program.
//! Snapshots: `tests/snapshots/lens/ledger_*`.

use neil_core::ledger::Tokens;
use neil_tui::app::{App, Fleet};
use neil_tui::rt::test::TestLoop;
use neil_tui::rt::{Fx, MouseIn, Program};
use neil_tui::ui::Node;
use neil_tui::views::lens::{self, ledger};
use neil_tui::{Msg, views};
use neil_ui::chart::{Axis, Chart, Kind};
use neil_ui::views::ledger::model::{Result as Outcome, SessionMeta, UsageRow};
use std::sync::Arc;

struct Host(App);

impl Program for Host {
    type Msg = Msg;
    fn update(&mut self, m: Msg, fx: &mut Fx) {
        views::update(&mut self.0, m, fx);
    }
    fn view(&self) -> Node<Msg> {
        ledger::view(&self.0)
    }
    fn mouse(&self, ev: &MouseIn) -> Option<Msg> {
        ledger::mouse(ev).map(|m| Msg::Lens(lens::Msg::Ledger(m)))
    }
}

fn data() -> ledger::Data {
    let models = ["claude-sonnet-4-5", "claude-opus-4-1"];
    let ids: Vec<String> = (0..4).map(|i| format!("demo-session-{i}")).collect();
    let mut rows = vec![];
    for d in 4..=10 {
        for (i, id) in ids.iter().enumerate() {
            rows.push(UsageRow {
                owner_kind: "session".into(),
                owner_id: id.clone(),
                day: format!("2026-12-{d:02}"),
                model: models[i % 2].into(),
                sidechain: false,
                tokens: Tokens {
                    input: 12_000 * (i as u64 + 1),
                    output: 3_000 * d as u64,
                    cache_read: 90_000,
                    ..Default::default()
                },
                messages: 20,
                usd_actual: None,
            });
        }
    }
    let sessions = ids
        .iter()
        .enumerate()
        .map(|(i, id)| SessionMeta {
            id: id.parse().unwrap(),
            title: format!("demo session {i}: refactor module {i}"),
            repo: Some("acme/demo".into()),
            profile: "default".into(),
            location: "local".into(),
            agent: "claude".into(),
            created_day: "2026-12-04".into(),
            partial: false,
            result: [
                Outcome::Merged,
                Outcome::PrOpen,
                Outcome::NoPr,
                Outcome::Active,
            ][i],
        })
        .collect();
    let t0 = 1_764_806_400.0;
    let pts = (0..7)
        .map(|d| (t0 + f64::from(d) * 86_400.0, f64::from((d * 5) % 7 + 2)))
        .collect();
    ledger::Data {
        rows,
        sessions,
        show_usd: true,
        today: "2026-12-10".into(),
        charts: vec![
            Chart::new("spend", "Spend per day", Kind::Bar, Axis::Time, "$").series("usd", pts),
        ],
        ..Default::default()
    }
}

fn host(c: u16, r: u16) -> TestLoop<Host> {
    let mut t = TestLoop::new(Host(App::with_fleet(Fleet::default())), c, r);
    t.core.focus.set(ledger::ID);
    t.msg(Msg::Lens(lens::Msg::Ledger(ledger::Msg::Loaded(Arc::new(
        data(),
    )))));
    t
}

fn title(t: &TestLoop<Host>) -> String {
    t.core.app.0.lenses.ledger.0.screen().title.clone()
}

#[test]
fn snapshots_at_three_sizes() {
    for (c, r) in [(80, 24), (120, 40), (200, 60)] {
        let mut t = host(c, r);
        t.press("j");
        let s = t.render();
        assert!(s.contains("Ledger"), "{c}x{r}:\n{s}");
        t.snapshot("lens", &format!("ledger_{c}x{r}"));
    }
    assert!(host(200, 60).render().contains("Spend per day"));
}

#[test]
fn keys_cycle_mode_period_and_reload() {
    let mut t = host(120, 40);
    assert!(title(&t).contains("by day"), "{}", title(&t));
    t.press("v");
    assert!(title(&t).contains("by session"), "{}", title(&t));
    t.press("v");
    assert!(title(&t).contains("by model"), "{}", title(&t));
    t.press(",");
    let earlier = title(&t);
    t.press(".");
    assert_ne!(earlier, title(&t));
    t.press("/").type_text("opus").press("enter");
    assert!(t.render().contains("/ opus"));
    t.press("esc");
    assert!(!t.core.app.0.lenses.ledger.0.reload);
    t.press("r");
    assert!(t.core.app.0.lenses.ledger.0.reload);
}

#[test]
fn click_selects_and_empty_says_so() {
    let mut t = host(120, 40);
    t.click(10, 5);
    assert!(
        t.core
            .app
            .0
            .lenses
            .ledger
            .0
            .screen()
            .rows
            .iter()
            .any(|r| r.selected)
    );
    t.msg(Msg::Lens(lens::Msg::Ledger(ledger::Msg::Loaded(Arc::new(
        Default::default(),
    )))));
    assert!(t.render().contains("No usage"), "{}", t.render());
}
