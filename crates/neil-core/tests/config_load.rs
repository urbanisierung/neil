use neil_core::{ConfigError, config::*};

const EX: &str = include_str!("../../../examples/neil.toml");
const CEIL: GuardCeiling = GuardCeiling {
    verbs: &["answer", "approve", "pin"],
    shapes: &["gh_pr_comment", "gh_pr_auto_merge"],
    fields: &["title", "light", "state", "repo", "pr"],
    overlay: &["pin", "mute", "note", "snooze"],
};
fn ok(_: &str) -> Result<(), String> {
    Ok(())
}
fn ctx(f: &dyn Fn(&str) -> Result<(), String>) -> ValidateCtx<'_> {
    ValidateCtx {
        ceiling: &CEIL,
        compile_expr: f,
    }
}

#[test]
fn example_loads_and_validates() {
    let c = load_str(EX).unwrap();
    validate(&c, &ctx(&ok)).unwrap();
    assert_eq!(c.repos[0].match_globs, ["acme/api*"]);
    assert_eq!(c.state.len(), 10);
}

/// A config copied from the example before the cloud hook was removed still loads: its old
/// states never match and `cloud_result` still fires on `cloud_pr` (docs/design/hub-plan-3.md §5).
#[test]
fn old_cloud_hook_states_still_validate() {
    let old = EX.replace(
        "when = 'session.state == \"cloud_pr\"'",
        "when = 'session.state == \"cloud_pr\" || session.state == \"cloud_idle\" || session.state == \"cloud_done\"'",
    );
    assert_ne!(old, EX, "example still has the cloud_result rule");
    let mut old = old;
    for (name, light, st) in [
        ("cloud_busy", "green", "busy"),
        ("cloud_idle", "blue", "idle"),
        ("cloud_done", "grey", "done"),
    ] {
        old.push_str(&format!(
            "\n[[state]]\nname = \"{name}\"\nlight = \"{light}\"\nenter = 'event.kind == \"session.cloud_status\" && event.data.state == \"{st}\"'\n"
        ));
    }
    let c = load_str(&old).unwrap();
    validate(&c, &ctx(&ok)).unwrap();
    assert_eq!(c.state.len(), 13);
}

#[test]
fn unknown_key_rejected() {
    let e = load_str("[global]\nbogus = 1\n").unwrap_err();
    assert!(matches!(e, ConfigError::Parse { line: 2, .. }), "{e:?}");
}

#[test]
fn secret_like_key_rejected() {
    for k in ["token", "slack_secret", "PASSWORD", "api_key"] {
        let e = load_str(&format!("[bridges.slack]\nenabled = false\n{k} = \"x\"\n")).unwrap_err();
        assert!(matches!(e, ConfigError::Invalid { .. }), "{k}: {e:?}");
    }
}

#[test]
fn web_surface_has_no_bind_address() {
    assert!(load_str("[surface.web]\nbind = \"0.0.0.0\"\n").is_err());
}

#[test]
fn dangling_refs() {
    let mut c = load_str(EX).unwrap();
    c.repos[0].environment = Some("nope".into());
    c.web.view[0].queue = "nope".into();
    c.wizard[0].steps[0].from = Some("nope".into());
    let errs = validate(&c, &ctx(&ok)).unwrap_err();
    assert_eq!(errs.len(), 3, "{errs:?}");
}

#[test]
fn rank_not_permutation() {
    let mut c = load_str(EX).unwrap();
    c.light.rank = vec![neil_core::Light::Red; 7];
    assert!(validate(&c, &ctx(&ok)).is_err());
}

#[test]
fn bad_cel_via_hook_and_multi_error() {
    let mut c = load_str(EX).unwrap();
    c.queue[0].filter = "BAD".into();
    c.state[0].enter = "BAD".into();
    c.repos[0].environment = Some("nope".into());
    let hook = |s: &str| {
        if s.contains("BAD") {
            Err("syntax".to_string())
        } else {
            Ok(())
        }
    };
    let errs = validate(&c, &ctx(&hook)).unwrap_err();
    assert_eq!(errs.len(), 3, "{errs:?}");
}

#[test]
fn duplicate_ids() {
    let mut c = load_str(EX).unwrap();
    c.queue.push(c.queue[0].clone());
    assert!(validate(&c, &ctx(&ok)).is_err());
}

#[test]
fn layered_missing_skipped_and_defaults() {
    let d = tempfile::tempdir().unwrap();
    let p = d.path().join("a.toml");
    std::fs::write(&p, EX).unwrap();
    let c = load_layered(&[d.path().join("missing.toml"), p]).unwrap();
    assert_eq!(c.global.max_concurrent_sessions, 4);
    // No file at all is a first run, not an error: built-in defaults (plus the built-in
    // New session wizard).
    let mut want = Config::default();
    neil_core::config::ensure_spawn_wizard(&mut want);
    assert_eq!(
        load_layered(&[d.path().join("missing.toml")]).unwrap(),
        want
    );
}
