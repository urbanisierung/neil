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
verify = "v"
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
