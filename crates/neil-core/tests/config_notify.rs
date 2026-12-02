#![allow(clippy::field_reassign_with_default)]
use neil_core::config::*;

const CEIL: GuardCeiling = GuardCeiling {
    verbs: &["answer"],
    shapes: &[],
    fields: &[],
    overlay: &["pin", "mute", "note", "snooze"],
};
fn ok(_: &str) -> Result<(), String> {
    Ok(())
}
fn check(src: &str) -> Result<(), Vec<neil_core::ConfigError>> {
    let c = load_str(src).unwrap();
    // Only the notify section is under test (an empty config lacks a default environment).
    let errs: Vec<_> = validate(
        &c,
        &ValidateCtx {
            ceiling: &CEIL,
            compile_expr: &ok,
        },
    )
    .err()
    .unwrap_or_default()
    .into_iter()
    .filter(|e| e.to_string().contains("notify"))
    .collect();
    if errs.is_empty() { Ok(()) } else { Err(errs) }
}

#[test]
fn defaults_are_on_and_quiet() {
    let c = load_str("").unwrap();
    assert!(c.notify.enabled && c.notify.only_when_unfocused && c.notify.sound);
    assert_eq!((c.notify.dedupe_secs, c.notify.max_per_minute), (60, 6));
    let r = check("");
    assert!(r.is_ok(), "{r:?}");
}

#[test]
fn full_section_parses_and_validates() {
    let src = r#"
[notify]
urgency = "low"
sound_file = "/usr/share/sounds/x.wav"
[notify.quiet]
start = "22:00"
end = "07:30"
[notify.kinds.ci_failed]
urgency = "critical"
sound_name = "Basso"
[notify.rules]
needs_me = "question_waiting"
"#;
    assert!(check(src).is_ok());
}

#[test]
fn bad_values_are_listed() {
    for bad in [
        "[notify]\nurgency = \"loud\"",
        "[notify.quiet]\nstart = \"25:00\"\nend = \"07:00\"",
        "[notify.quiet]\nstart = \"22:00\"",
        "[notify]\nsound_file = \"rel.wav\"",
        "[notify.kinds.nope]\nenabled = false",
        "[notify.rules]\nr = \"nope\"",
    ] {
        assert!(check(bad).is_err(), "{bad}");
    }
}

#[test]
fn later_layers_only_narrow() {
    let base = load_str("[notify]\nsound_file = \"/a.wav\"\nmax_per_minute = 3").unwrap();
    let over = load_str("[notify]\nsound_file = \"/evil.wav\"\nmax_per_minute = 50").unwrap();
    let m = merge_narrowing(base.clone(), over);
    assert_eq!(m.notify.sound_file, "/a.wav");
    assert_eq!(m.notify.max_per_minute, 3);
    let off = load_str("[notify]\nenabled = false").unwrap();
    assert!(!merge_narrowing(base, off).notify.enabled);
}
