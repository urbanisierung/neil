use neil_core::config::load_str;
use neil_github::*;

const CFG: &str = r#"
[[environments]]
id = "default"
cloud_env_id = "env_x"

[[repos]]
slug = "acme/api-legacy"
match = ["acme/api-legacy*"]

[[repos]]
slug = "acme/api"
match = ["acme/api*", "*/api"]

[[repos]]
slug = "other/web"
match = ["other/?eb"]
"#;

#[test]
fn routing_precedence_and_no_match() {
    let c = load_str(CFG).unwrap();
    let r = |s: &str| route_repo(&c, s).map(|r| r.slug.to_string());
    assert_eq!(r("acme/api-legacy").as_deref(), Some("acme/api-legacy"));
    assert_eq!(
        r("acme/api-legacy-2").as_deref(),
        Some("acme/api-legacy"),
        "first in config order wins"
    );
    assert_eq!(r("acme/api").as_deref(), Some("acme/api"));
    assert_eq!(r("acme/api-v2").as_deref(), Some("acme/api"));
    assert_eq!(r("fork/api").as_deref(), Some("acme/api"));
    assert_eq!(r("/home/me/src/acme/api/").as_deref(), Some("acme/api"));
    assert_eq!(r("other/web").as_deref(), Some("other/web"));
    assert_eq!(r("other/website"), None);
    assert_eq!(r("nobody/nothing"), None);
    assert_eq!(r(""), None);
}

#[test]
fn glob_basics() {
    assert!(glob_match("a*", "abc/def"));
    assert!(glob_match("*", ""));
    assert!(glob_match("a?c", "abc"));
    assert!(!glob_match("a?c", "ac"));
    assert!(glob_match("*b*d", "xxbyyd"));
    assert!(!glob_match("abc", "abcd"));
}
