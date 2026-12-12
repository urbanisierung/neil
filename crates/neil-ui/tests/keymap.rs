mod common;
use common::*;
use neil_core::config::{Bind, Wizard};
use neil_ui::{Action::*, *};

fn k(s: &str) -> KeyChord {
    s.parse().unwrap()
}

#[test]
fn defaults() {
    let m = Keymap::defaults();
    let n = Mode::Normal;
    for (c, a) in [
        ("ctrl+k", OpenWizard("spawn".into())),
        ("ctrl+o", OpenWizard("spawn".into())),
        ("g", NextNeedsMe),
        ("u", ToggleUnread),
        ("y", AnswerYes),
        ("n", AnswerNo),
        ("enter", AnswerEnter),
        ("i", LineInput),
        ("ctrl+shift+m", Compact),
        ("ctrl+shift+a", ToggleArchived),
        ("j", SelectDown),
        ("k", SelectUp),
        ("down", SelectDown),
        ("up", SelectUp),
        ("esc", Cancel),
    ] {
        assert_eq!(m.resolve(&k(c), &n), Some(a), "{c}");
    }
    let c = k("Ctrl+Shift+M");
    assert!(c.ctrl && c.shift && !c.alt && c.key == "m");
    assert!("ctrl+".parse::<KeyChord>().is_err());
}

#[test]
fn config_override_and_errors() {
    let b = |key: &str, action: &str| Bind {
        key: key.into(),
        action: action.into(),
        view: None,
    };
    let m = Keymap::defaults()
        .with_config(&[b("x", "compact")], &[])
        .unwrap();
    assert_eq!(m.resolve(&k("x"), &Mode::Normal), Some(Compact));
    let m = Keymap::defaults()
        .with_config(&[b("y", "answer_no")], &[])
        .unwrap();
    assert_eq!(m.resolve(&k("y"), &Mode::Normal), Some(AnswerNo));
    assert!(
        Keymap::defaults()
            .with_config(&[b("x", "nope")], &[])
            .is_err()
    );
    assert!(
        Keymap::defaults()
            .with_config(&[b("x", "compact"), b("x", "cancel")], &[])
            .is_err()
    );
    let w = Wizard {
        id: "w".into(),
        key: "x".into(),
        steps: vec![],
        run: "spawn".into(),
    };
    assert!(
        Keymap::defaults()
            .with_config(&[b("x", "compact")], &[w])
            .is_err()
    );
    let c = cfg();
    assert!(Keymap::defaults().with_config(&c.bind, &c.wizard).is_ok());
}

#[test]
fn text_modes_swallow_keys() {
    let m = Keymap::defaults();
    let g = neil_runner::PtyGuard {
        session_id: sid("a"),
        pid: 1,
        state: "s".into(),
        generation: 0,
        fingerprint: None,
        issued_at: std::time::Instant::now(),
    };
    let li = Mode::LineInput {
        buf: Default::default(),
        id: g.session_id.clone(),
    };
    for mode in [&li, &Mode::Wizard] {
        assert_eq!(m.resolve(&k("y"), mode), None);
        assert_eq!(m.resolve(&k("g"), mode), None);
        assert_eq!(m.resolve(&k("ctrl+k"), mode), None);
        assert_eq!(m.resolve(&k("enter"), mode), Some(Submit));
        assert_eq!(m.resolve(&k("esc"), mode), Some(Cancel));
    }
}

#[test]
fn key_names_normalize_to_chords() {
    use neil_ui::{Action, KeyChord, Keymap, Mode};
    let km = Keymap::defaults();
    let r = |n: &str, ctrl, shift| {
        km.resolve(
            &KeyChord::from_key_name(n, ctrl, shift, false),
            &Mode::Normal,
        )
    };
    // `?` arrives as shift+`?`; shift is part of the symbol, not the chord
    assert_eq!(r("?", false, true), Some(Action::ToggleHelp));
    assert_eq!(r("ArrowDown", false, false), Some(Action::SelectDown));
    assert_eq!(r("Escape", false, false), Some(Action::Cancel));
    assert_eq!(
        r("K", true, false),
        Some(Action::OpenWizard("spawn".into()))
    );
    assert_eq!(r("M", true, true), Some(Action::Compact));
    assert_eq!(r("J", false, true), Some(Action::MarkDown));
    assert_eq!(r("Q", false, true), None);
    assert_eq!(
        KeyChord::from_key_name("Backspace", false, false, false).key,
        "backspace"
    );
}

#[test]
fn key_for_prefers_simplest_chord_and_labels_it() {
    use neil_ui::{Action, Keymap};
    let km = Keymap::defaults();
    assert_eq!(km.key_for(&Action::SelectDown).as_deref(), Some("j"));
    assert_eq!(
        km.key_for(&Action::Compact).as_deref(),
        Some("Ctrl+Shift+M")
    );
    assert_eq!(km.key_for(&Action::Cancel).as_deref(), Some("Esc"));
    assert_eq!(km.key_for(&Action::Submit), None);
    assert_eq!(Action::parse("toggle_help"), Some(Action::ToggleHelp));
}

#[test]
fn wizard_arrows_move_the_choice_and_slash_filters() {
    let m = Keymap::defaults();
    let k = |s: &str| KeyChord::from_key_name(s, false, false, false);
    assert_eq!(
        m.resolve(&k("ArrowDown"), &Mode::Wizard),
        Some(Action::ChoiceNext)
    );
    assert_eq!(
        m.resolve(&k("Tab"), &Mode::Wizard),
        Some(Action::ChoiceNext)
    );
    assert_eq!(
        m.resolve(&k("ArrowUp"), &Mode::Wizard),
        Some(Action::ChoicePrev)
    );
    assert_eq!(m.resolve(&k("ArrowDown"), &Mode::Filter), None); // text mode: not an action
    assert_eq!(m.resolve(&k("/"), &Mode::Normal), Some(Action::Filter));
    assert_eq!(m.resolve(&k("/"), &Mode::Filter), None);
    assert_eq!(Action::parse("filter"), Some(Action::Filter));
}
