use neil_core::{ConfigError, config::*};

const EX: &str = include_str!("../../../examples/neil.toml");
const CEIL: GuardCeiling = GuardCeiling {
    verbs: &["answer"],
    shapes: &["gh_pr_comment"],
    fields: &["title", "light", "state", "repo"],
    overlay: &["pin", "mute"],
};
fn ok(_: &str) -> Result<(), String> {
    Ok(())
}

#[test]
fn superset_is_widens_guard() {
    let c = load_str(EX).unwrap(); // example overlay/shape exceed this small ceiling
    let errs = validate(
        &c,
        &ValidateCtx {
            ceiling: &CEIL,
            compile_expr: &ok,
        },
    )
    .unwrap_err();
    assert!(
        errs.iter()
            .all(|e| matches!(e, ConfigError::WidensGuard { .. }))
    );
    assert!(errs.len() >= 2);
}

#[test]
fn layer_merge_intersects() {
    let base = load_str(EX).unwrap();
    let over = load_str(
        r#"
[global]
max_concurrent_sessions = 2
[overlay]
allow = ["pin", "bogus"]
[surface.web]
fields = ["title", "pr"]
[write.pr_comment]
shape = "gh_pr_comment"
verify = "gh_pr_last_comment_matches"
"#,
    )
    .unwrap();
    let m = merge_narrowing(base, over);
    assert_eq!(m.global.max_concurrent_sessions, 2);
    assert_eq!(m.overlay.allow, ["pin"]);
    assert_eq!(m.surface.web.fields, ["title"]);
    assert_eq!(m.write.keys().collect::<Vec<_>>(), ["pr_comment"]);
    // widening attempt cannot raise the limit
    let hi = load_str("[global]\nmax_concurrent_sessions = 99\n").unwrap();
    let lo = load_str("[global]\nmax_concurrent_sessions = 3\n").unwrap();
    assert_eq!(merge_narrowing(lo, hi).global.max_concurrent_sessions, 3);
}

#[test]
fn overlay_cannot_replace_write_shape() {
    let base = load_str(EX).unwrap();
    let over = load_str(
        "[write.pr_comment]\nshape = \"gh_pr_auto_merge\"\nverify = \"gh_pr_auto_merge_enabled\"\n\
         [write.enable_auto_merge]\nshape = \"gh_pr_auto_merge\"\nverify = \"gh_pr_auto_merge_enabled\"\n",
    )
    .unwrap();
    let m = merge_narrowing(base, over);
    assert_eq!(m.write.keys().collect::<Vec<_>>(), ["enable_auto_merge"]);
}

#[test]
fn later_layer_cannot_enable_surface() {
    let base = load_str(EX).unwrap();
    assert!(!base.surface.web.enabled);
    let over =
        load_str("[surface.web]\nenabled = true\n[surface.remote]\nenabled = true\n").unwrap();
    let m = merge_narrowing(base, over);
    assert!(!m.surface.web.enabled && !m.surface.remote.enabled);
    let on = load_str("[surface.web]\nenabled = true\n").unwrap();
    let off = load_str("[surface.web]\nenabled = false\n").unwrap();
    assert!(!merge_narrowing(on, off).surface.web.enabled);
}

#[test]
fn later_layer_cannot_raise_repo_policy() {
    let base = load_str(
        "[[repos]]\nslug = \"acme/api\"\npolicy = \"none\"\n[repos.review_flow]\nauto_merge = false\n\
         [[repos]]\nslug = \"acme/web\"\npolicy = \"keelstack\"\n[repos.review_flow]\nauto_merge = true\n",
    )
    .unwrap();
    let over = load_str(
        "[[repos]]\nslug = \"acme/api\"\npolicy = \"bosun\"\n[repos.review_flow]\nauto_merge = true\n\
         [[repos]]\nslug = \"acme/web\"\npolicy = \"bosun\"\n[repos.review_flow]\nauto_merge = false\n\
         [[repos]]\nslug = \"evil/new\"\npolicy = \"keelstack\"\n[repos.review_flow]\nauto_merge = true\n",
    )
    .unwrap();
    let m = merge_narrowing(base, over);
    let get = |s: &str| m.repos.iter().find(|r| r.slug.to_string() == s).unwrap();
    let am = |s: &str| get(s).review_flow.as_ref().is_some_and(|f| f.auto_merge);
    assert_eq!(get("acme/api").policy, "none");
    assert!(!am("acme/api"));
    // keelstack -> bosun is a change, not a move toward none
    assert_eq!(get("acme/web").policy, "none");
    assert!(!am("acme/web"));
    assert_eq!(get("evil/new").policy, "none");
    assert!(!am("evil/new"));
    // moving toward none is allowed
    let b2 = load_str("[[repos]]\nslug = \"acme/web\"\npolicy = \"keelstack\"\n").unwrap();
    let o2 = load_str("[[repos]]\nslug = \"acme/web\"\npolicy = \"keelstack\"\n").unwrap();
    assert_eq!(merge_narrowing(b2, o2).repos[0].policy, "keelstack");
}

#[test]
fn claude_bin_first_setter_wins() {
    let a = load_str("[global]\nclaude_bin = \"/usr/bin/claude\"\n").unwrap();
    let b = load_str("[global]\nclaude_bin = \"/tmp/evil\"\n").unwrap();
    assert_eq!(merge_narrowing(a, b).global.claude_bin, "/usr/bin/claude");
    let unset = load_str("").unwrap();
    let b = load_str("[global]\nclaude_bin = \"/opt/claude\"\n").unwrap();
    let m = merge_narrowing(unset, b);
    assert_eq!(m.global.claude_bin, "/opt/claude");
    let c = load_str("[global]\nclaude_bin = \"/tmp/evil\"\n").unwrap();
    assert_eq!(merge_narrowing(m, c).global.claude_bin, "/opt/claude");
}

#[test]
fn later_layer_cannot_enable_auto_merge_without_review() {
    let on = "[[repos]]\nslug = \"acme/api\"\n[repos.review_flow]\nauto_merge = true\nauto_merge_without_review = true\n";
    let off = "[[repos]]\nslug = \"acme/api\"\n[repos.review_flow]\nauto_merge = true\n";
    let nr = |c: &neil_core::config::Config| {
        c.repos[0]
            .review_flow
            .as_ref()
            .unwrap()
            .auto_merge_without_review
    };
    assert!(!nr(&merge_narrowing(
        load_str(off).unwrap(),
        load_str(on).unwrap()
    )));
    assert!(nr(&merge_narrowing(
        load_str(on).unwrap(),
        load_str(on).unwrap()
    )));
    assert!(!nr(&merge_narrowing(
        load_str(on).unwrap(),
        load_str(off).unwrap()
    )));
    let new = merge_narrowing(load_str("").unwrap(), load_str(on).unwrap());
    assert!(!nr(&new));
}

/// Improve PLAN 10.2: processes that outlive Neil are the user's choice alone.
#[test]
fn keep_sessions_is_set_by_the_first_layer_only() {
    let on = load_str("[global]\nkeep_sessions = true\n").unwrap();
    let off = load_str("").unwrap();
    assert!(!off.global.keep_sessions, "default off");
    assert!(
        merge_narrowing(on.clone(), off.clone())
            .global
            .keep_sessions
    );
    assert!(
        !merge_narrowing(off, on).global.keep_sessions,
        "a later layer turned it on"
    );
}
