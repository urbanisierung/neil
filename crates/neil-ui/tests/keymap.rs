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
        ("ctrl+shift+c", Compact),
        ("ctrl+shift+a", ToggleArchived),
        ("j", SelectDown),
        ("k", SelectUp),
        ("down", SelectDown),
        ("up", SelectUp),
        ("esc", Cancel),
    ] {
        assert_eq!(m.resolve(&k(c), &n), Some(a), "{c}");
    }
    let c = k("Ctrl+Shift+C");
    assert!(c.ctrl && c.shift && !c.alt && c.key == "c");
    assert!("ctrl+".parse::<KeyChord>().is_err());
}

#[test]
fn config_override_and_errors() {
    let b = |key: &str, action: &str| Bind {
        key: key.into(),
        action: action.into(),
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
        buf: String::new(),
        guard: g,
    };
    for mode in [&li, &Mode::Wizard] {
        assert_eq!(m.resolve(&k("y"), mode), None);
        assert_eq!(m.resolve(&k("g"), mode), None);
        assert_eq!(m.resolve(&k("ctrl+k"), mode), None);
        assert_eq!(m.resolve(&k("enter"), mode), Some(Submit));
        assert_eq!(m.resolve(&k("esc"), mode), Some(Cancel));
    }
}
