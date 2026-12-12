//! Ledger model and view (hub plan 3 S6): periods, totals, unknown rows, `$` toggle.
mod common;
use common::*;
use neil_core::ledger::{Tokens, prices};
use neil_ui::registry::ViewId;
use neil_ui::views::ledger::{
    self, Act, Data,
    model::{By, Result as Res, SessionMeta, UsageRow, Usd, report},
    period::{Period, Size},
};
use neil_ui::views::screen;
use neil_ui::{Action, Keymap, ReduceCtx, UiState, reduce};

fn tk(i: u64, o: u64, c: u64) -> Tokens {
    Tokens {
        input: i,
        output: o,
        cache_read: c,
        ..Default::default()
    }
}

fn row(owner: &str, day: &str, model: &str, t: Tokens) -> UsageRow {
    UsageRow {
        owner_kind: "session".into(),
        owner_id: owner.into(),
        day: day.into(),
        model: model.into(),
        sidechain: false,
        tokens: t,
        messages: 1,
        usd_actual: None,
    }
}

fn meta(id: &str, title: &str, loc: &str, day: &str) -> SessionMeta {
    SessionMeta {
        id: sid(id),
        title: title.into(),
        repo: Some("acme/api".into()),
        profile: "work".into(),
        location: loc.into(),
        agent: "claude".into(),
        created_day: day.into(),
        partial: false,
        result: Res::Active,
    }
}

fn data() -> Data {
    Data {
        rows: vec![
            row(
                "s1",
                "2026-12-02",
                "claude-opus-5-5",
                tk(1_000_000, 100_000, 0),
            ),
            row("s2", "2026-12-03", "mystery-model", tk(5_000, 500, 0)),
        ],
        sessions: vec![
            meta("s1", "Retry webhooks", "local", "2026-12-02"),
            meta("s2", "Odd model", "local", "2026-12-03"),
            meta("c1", "Cloud: docs refresh", "cloud", "2026-12-02"),
        ],
        show_usd: true,
        today: "2026-12-03".into(),
        ..Default::default()
    }
}

#[test]
fn week_and_month_borders() {
    // 2026-12-03 is a Thursday.
    let p = Period::new(Size::Week);
    assert_eq!(
        p.range("2026-12-03"),
        ("2026-11-30".into(), "2026-12-06".into())
    );
    let prev = p.prev("2026-12-03");
    assert_eq!(
        prev.range("2026-12-03"),
        ("2026-11-23".into(), "2026-11-29".into())
    );
    // Never past the period holding today.
    assert_eq!(
        p.next("2026-12-03").range("2026-12-03"),
        p.range("2026-12-03")
    );
    let m = Period::new(Size::Month);
    assert_eq!(
        m.range("2026-12-03"),
        ("2026-12-01".into(), "2026-12-31".into())
    );
    assert_eq!(
        m.prev("2026-12-03").range("2026-12-03"),
        ("2026-11-01".into(), "2026-11-30".into())
    );
    let jan = Period::new(Size::Month).prev("2026-12-03");
    assert_eq!(jan.prev("2026-12-03").range("2026-12-03").1, "2026-10-31");
    let d = Period::new(Size::Day);
    assert_eq!(d.prev("2026-03-01").range("2026-03-01").0, "2026-02-28");
    assert_eq!(Period::new(Size::All).label("2026-12-03"), "all time");
    assert_eq!(Size::Day.larger(), Size::Week);
    assert_eq!(Size::All.larger(), Size::Day);
    assert_eq!(Size::Day.smaller(), Size::All);
    assert_eq!(p.label("2026-12-03"), "this week");
}

#[test]
fn estimate_unknown_model_cloud_last_and_never_mixed() {
    let mut d = data();
    d.rows.push(UsageRow {
        owner_kind: "subscription".into(),
        owner_id: "sub1".into(),
        day: "2026-12-03".into(),
        model: "claude-haiku-5-5".into(),
        sidechain: false,
        tokens: Tokens::default(),
        messages: 12,
        usd_actual: Some(0.42),
    });
    d.subs.insert("sub1".into(), "api-prs".into());
    let r = report(&d, &Period::new(Size::All).range("x"), By::Session);
    // Estimate: only the priced model; actual kept apart.
    assert!(r.est > 0.0 && r.est < 100.0);
    assert!((r.actual.unwrap() - 0.42).abs() < 1e-9);
    let p = prices::lookup("claude-opus-5-5", &Default::default()).unwrap();
    let want = (1_000_000.0 * p.input + 100_000.0 * p.output) / 1e6;
    assert!(
        (r.est - want).abs() < 1e-9,
        "usd_actual must not enter the estimate"
    );
    let odd = r.lines.iter().find(|l| l.label == "Odd model").unwrap();
    assert_eq!(odd.usd, Usd::Unknown);
    assert_eq!(odd.tokens.input, 5_000, "tokens stay for an unpriced model");
    // Cloud last and counted.
    assert!(r.lines.last().unwrap().no_data);
    assert_eq!(r.lines.last().unwrap().label, "Cloud: docs refresh");
    assert_eq!(r.without_cost, 1);
}

#[test]
fn partial_renders_at_least_and_sub_agents_are_a_sub_row() {
    let mut d = data();
    d.sessions[0].partial = true;
    d.rows.push(UsageRow {
        sidechain: true,
        ..row("s1", "2026-12-02", "claude-haiku-5-5", tk(300, 10, 0))
    });
    let mut ui = UiState::default();
    ui.hub.data.ledger = d;
    ui.hub.ledger.period = Period::new(Size::All);
    ui.hub.ledger.list.mode = 1;
    let rows = ledger::rows(&ui);
    let s1 = rows.iter().find(|r| r.text == "Retry webhooks").unwrap();
    assert!(s1.detail.contains('≥'), "{}", s1.detail);
    assert!(rows.iter().any(|r| r.text.contains("sub-agents (1)")));
    assert_eq!(rows.last().unwrap().text, "TOTAL");
}

#[test]
fn usd_toggle_hides_every_usd_cell_but_keeps_tokens() {
    let mut ui = UiState::default();
    let mut d = data();
    d.rows[0].usd_actual = Some(1.5);
    ui.hub.data.ledger = d;
    ui.hub.ledger.period = Period::new(Size::All);
    for mode in 0..ledger::LEARNINGS_MODE {
        ui.hub.ledger.list.mode = mode;
        let on = ledger::rows(&ui);
        assert!(
            on.iter().any(|r| r.detail.contains('$')),
            "mode {mode} shows USD"
        );
    }
    run(&mut ui, Action::Ledger(Act::ToggleUsd));
    for mode in 0..ledger::LEARNINGS_MODE {
        ui.hub.ledger.list.mode = mode;
        let rows = ledger::rows(&ui);
        assert!(
            rows.iter()
                .all(|r| !r.detail.contains('$') && !r.text.contains('$')),
            "mode {mode}: {rows:?}"
        );
        assert!(
            rows.iter().any(|r| r.detail.contains(" in · ")),
            "tokens stay"
        );
        assert!(
            ledger::detail(&ui)
                .iter()
                .all(|l| !l.contains('$') && !l.contains('~'))
        );
        assert!(
            ledger::inspector(&ui)
                .iter()
                .all(|(a, b)| !a.contains('$') && !b.contains('$'))
        );
    }
}

#[test]
fn period_keys_move_the_range() {
    let mut ui = UiState::default();
    ui.hub.data.ledger = data();
    run(&mut ui, Action::Ledger(Act::PeriodPrev));
    assert_eq!(ui.hub.ledger.period.range("2026-12-03").0, "2026-11-23");
    run(&mut ui, Action::Ledger(Act::PeriodNext));
    assert!(ui.hub.ledger.period.is_current("2026-12-03"));
    run(&mut ui, Action::Ledger(Act::SizeLarger));
    assert_eq!(ui.hub.ledger.period.size, Size::Month);
    assert!(ledger::title(&ui).contains("this month"));
}

#[test]
fn empty_and_header_label() {
    let mut ui = UiState {
        view: ViewId::Ledger,
        ..Default::default()
    };
    let km = Keymap::defaults();
    let s = screen(&ui, ViewId::Ledger, &km);
    assert!(s.empty.unwrap().body.contains("No usage recorded yet"));
    ui.hub.data.ledger = data();
    ui.hub.ledger.period = Period::new(Size::Day);
    ui.hub.ledger.period.anchor = Some("2026-01-01".into());
    let s = screen(&ui, ViewId::Ledger, &km);
    assert!(s.empty.unwrap().body.starts_with("No usage in"));
    ui.hub.ledger.period = Period::new(Size::All);
    let s = screen(&ui, ViewId::Ledger, &km);
    assert!(
        s.detail
            .iter()
            .any(|l| l.contains("API-equivalent estimate") && l.contains(prices::AS_OF))
    );
    ui.hub.data.ledger.unreadable = vec![("work".into(), "/x/projects".into())];
    assert!(ledger::error(&ui).unwrap().contains("work"));
}

fn run(st: &mut UiState, a: Action) {
    let c = cfg();
    let ctx = ReduceCtx {
        cfg: &c,
        guard: &|_| None,
        has_decision: &|_| false,
        view: &|_| None,
        screen: &|_| None,
        now: 0,
    };
    st.view = ViewId::Ledger;
    reduce(st, a, &ctx);
}
