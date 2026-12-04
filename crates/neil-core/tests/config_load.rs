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
    assert_eq!(c.state.len(), 17);
}

/// The cloud discovery states of the example follow `session.discovered` / `session.cloud_activity`.
#[test]
fn example_has_the_cloud_discovery_states() {
    let c = load_str(EX).unwrap();
    for (name, ev) in [
        ("discovered", "session.discovered"),
        ("cloud_active", "session.cloud_activity"),
        ("cloud_quiet", "session.cloud_activity"),
        ("cloud_stale", "session.cloud_activity"),
        ("cloud_done", "session.cloud_activity"),
    ] {
        let s = c.state.iter().find(|s| s.name == name).unwrap();
        assert!(
            s.enter.contains(ev) && (name == "discovered" || s.enter.contains(name)),
            "{name}"
        );
    }
    for name in ["cloud_busy", "cloud_idle"] {
        let s = c.state.iter().find(|s| s.name == name).unwrap();
        assert!(s.enter.contains("session.cloud_status") && s.enter.contains(name));
    }
    let d = c.state.iter().find(|s| s.name == "cloud_done").unwrap();
    assert!(d.enter.contains("session.cloud_status"));
    assert!(c.source.iter().any(|s| s.kind == "cloud_discovery"));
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

#[test]
fn cloud_discovery_source_defaults_and_validation() {
    let c = load_str("[[source]]\nid = \"c\"\nkind = \"cloud_discovery\"\n").unwrap();
    let s = &c.source[0];
    assert!(s.repos.is_empty() && s.scan_account && !s.all_branches);
    assert_eq!(s.adopt_max_age_days, 3);
    assert!(!s.status_ref, "status ref is opt-in");
    let on = load_str(
        "[[source]]\nid = \"c\"\nkind = \"cloud_discovery\"\nstatus_ref = true\nscan_account = false\n\n[profiles.work]\ngh_config_dir = \"~/.config/gh-work\"\n",
    )
    .unwrap();
    assert!(on.source[0].status_ref && !on.source[0].scan_account);
    assert_eq!(
        on.profiles["work"].gh_config_dir.as_deref(),
        Some("~/.config/gh-work")
    );
    assert!(validate(&on, &ctx(&ok)).is_ok());
    let rel = load_str("[profiles.work]\ngh_config_dir = \"relative/dir\"\n").unwrap();
    assert!(validate(&rel, &ctx(&ok)).is_err());
    let bad = load_str(
        "[[source]]\nid = \"c\"\nkind = \"cloud_discovery\"\nrepos = [\"nope\"]\nadopt_max_age_days = 0\n",
    )
    .unwrap();
    let errs = validate(&bad, &ctx(&ok)).unwrap_err();
    assert_eq!(errs.len(), 2, "{errs:?}");
}

#[test]
fn cloud_scope_is_validated() {
    let good = load_str("[profiles.work]\ncloud_scope = [\"camunda/*\", \"me/neil\"]\n").unwrap();
    assert_eq!(good.profiles["work"].cloud_scope.as_ref().unwrap().len(), 2);
    let bad = load_str("[profiles.work]\ncloud_scope = [\"camunda\"]\n").unwrap();
    let errs = validate(&bad, &ctx(&ok)).unwrap_err();
    assert!(
        errs.iter()
            .any(|e| e.to_string().contains("profiles.work.cloud_scope[0]")),
        "{errs:?}"
    );
}
