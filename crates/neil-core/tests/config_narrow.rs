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
fn slack_allowed_users_intersect() {
    let a = load_str("[bridges.slack]\nallowed_user_ids = [\"U1\", \"U2\"]\n").unwrap();
    let b = load_str("[bridges.slack]\nallowed_user_ids = [\"U2\", \"U3\"]\n").unwrap();
    let m = merge_narrowing(a, b);
    assert_eq!(m.bridges.slack.unwrap().allowed_user_ids, ["U2"]);
}

fn slack(src: &str) -> Config {
    load_str(&format!("[bridges.slack]\n{src}")).unwrap()
}

#[test]
fn slack_later_layer_cannot_enable_or_upgrade_mode() {
    let base = slack("enabled = false\nmode = \"webhook\"\nchannel = \"#neil\"\n");
    let over = slack("enabled = true\nmode = \"socket\"\nchannel = \"#neil\"\n");
    let s = merge_narrowing(base, over).bridges.slack.unwrap();
    assert!(!s.enabled);
    assert_eq!(s.mode, "webhook");
    // socket -> webhook is a narrowing and is allowed; enabled stays only if both enable
    let base = slack("enabled = true\nmode = \"socket\"\n");
    let over = slack("enabled = true\nmode = \"webhook\"\n");
    let s = merge_narrowing(base, over).bridges.slack.unwrap();
    assert!(s.enabled);
    assert_eq!(s.mode, "webhook");
    // omitting mode keeps the earlier value (never an invalid empty mode)
    let base = slack("enabled = true\nmode = \"socket\"\n");
    let s = merge_narrowing(base, slack("enabled = true\n"))
        .bridges
        .slack
        .unwrap();
    assert_eq!(s.mode, "socket");
}

#[test]
fn slack_channel_fixed_by_first_setter() {
    let base = slack("channel = \"#neil\"\n");
    let over = slack("channel = \"#attacker\"\n");
    assert_eq!(
        merge_narrowing(base, over).bridges.slack.unwrap().channel,
        "#neil"
    );
    let base = slack("enabled = true\n");
    let over = slack("enabled = true\nchannel = \"#ops\"\n");
    assert_eq!(
        merge_narrowing(base, over).bridges.slack.unwrap().channel,
        "#ops"
    );
}

#[test]
fn slack_cannot_be_introduced_by_later_layer() {
    let base = load_str("").unwrap();
    let over = slack("enabled = true\nmode = \"socket\"\nallowed_user_ids = [\"U1\"]\n");
    assert!(merge_narrowing(base, over).bridges.slack.is_none());
    // a later layer that omits the section keeps the earlier one
    let base = slack("enabled = true\nchannel = \"#neil\"\n");
    let s = merge_narrowing(base, load_str("").unwrap())
        .bridges
        .slack
        .unwrap();
    assert!(s.enabled);
    assert_eq!(s.channel, "#neil");
}
