//! Cloud loop UI (roadmap-next 4.2 steps 3-4, 5.3): the usage pill, the local request card,
//! the local terminal tab and the result preview.
mod common;
use common::*;
use neil_core::Light;
use neil_ui::UiState;
use neil_ui::registry::ViewId;
use neil_ui::views::ledger::limits::{Level, LimitLine, LimitsView};

fn line(profile: &str, label: &str, pct: f64, level: Level) -> LimitLine {
    LimitLine {
        profile: profile.into(),
        label: label.into(),
        pct: Some(pct),
        level,
        reset: "resets 14:20 · in 1h 40m".into(),
        ..Default::default()
    }
}

fn usage_pill(st: &UiState) -> neil_ui::view::Pill {
    neil_ui::view::top_bar_for(st)
        .pills
        .into_iter()
        .find(|p| p.label.starts_with("usage") || p.label.contains('%'))
        .expect("usage pill")
}

#[test]
fn usage_pill_without_data_says_unknown_and_opens_ledger() {
    let st = UiState::default();
    let p = usage_pill(&st);
    assert_eq!(p.label, "usage: unknown");
    assert_eq!(p.light, None);
    assert_eq!(p.action, Some(neil_ui::Action::GoView(ViewId::Ledger)));
}

#[test]
fn usage_pill_shows_the_active_profile_and_its_worst_level() {
    let mut st = UiState {
        profile: "work".into(),
        ..Default::default()
    };
    st.hub.data.ledger.limits = LimitsView {
        lines: vec![
            line("home", "5h", 95.0, Level::Hot),
            line("work", "5h", 80.0, Level::Warn),
            line("work", "7d", 31.0, Level::Quiet),
        ],
        ..Default::default()
    };
    let p = usage_pill(&st);
    assert_eq!(p.label, "5h 80% · 14:20  7d 31% · 14:20");
    assert_eq!(p.light, Some(Light::Yellow));
    // red from 90 % or rejected
    st.profile = "home".into();
    let p = usage_pill(&st);
    assert_eq!(p.light, Some(Light::Red));
    assert!(p.active);
    // quiet: no colour
    st.hub.data.ledger.limits.lines = vec![line("home", "5h", 10.0, Level::Quiet)];
    assert_eq!(usage_pill(&st).light, None);
    // stale: grey
    st.hub.data.ledger.limits.stale = true;
    assert_eq!(usage_pill(&st).light, Some(Light::Grey));
}

#[test]
fn usage_pill_falls_back_to_every_profile() {
    let mut st = UiState {
        profile: "other".into(),
        ..Default::default()
    };
    st.hub.data.ledger.limits.lines = vec![line("home", "5h", 50.0, Level::Quiet)];
    assert_eq!(usage_pill(&st).label, "5h 50% · 14:20");
    let _ = cfg();
}
