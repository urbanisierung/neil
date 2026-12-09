//! The first-run card (stage-spec §9.7, `ui.stage_intro`) through the reducer: `Esc` closes
//! it once, nothing else closes it, and the pref written after that is false.
use neil_core::config::{Config, load_str};
use neil_ui::{
    KeyChord, ReduceCtx,
    model::UiState,
    prefs::Prefs,
    stage::{self, Input, clear},
};

fn cfg() -> Config {
    load_str(include_str!("../../../examples/neil.toml")).unwrap()
}

fn key(st: &mut UiState, cfg: &Config, chord: &str) {
    let chord: KeyChord = chord.parse().unwrap();
    let ctx = ReduceCtx {
        cfg,
        guard: &|_| None,
        has_decision: &|_| false,
        view: &|_| None,
        screen: &|_| None,
        now: 1_765_200_000,
    };
    stage::event(
        st,
        Input::Key {
            chord: &chord,
            typed: None,
            repeat: false,
        },
        &ctx,
        1_765_200_000_000,
    );
}

#[test]
fn esc_closes_the_first_run_card_once() {
    let cfg = cfg();
    let mut st = UiState::default();
    st.stage_vm.intro = true;
    assert!(clear::intro_vm(&st).is_some());

    key(&mut st, &cfg, "ctrl+z");
    assert!(
        st.stage_vm.intro,
        "a key that is not Esc leaves the card open"
    );
    key(&mut st, &cfg, "esc");
    assert!(!st.stage_vm.intro, "Esc closes it");
    assert!(clear::intro_vm(&st).is_none());

    let stored = Prefs::of(&st);
    assert!(!stored.stage_intro, "the pref is written false");
    assert_eq!(Prefs::parse(&stored.to_toml()), Some(stored));
}
