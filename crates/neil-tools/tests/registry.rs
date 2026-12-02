use neil_tools::{EnvRef, Expose, Registry, ToolDef, ToolEnv, Verdict};

const SAMPLE: &str = r#"
[[tool]]
name = "gh"
bin = "gh"
purpose = "GitHub: read pull requests and CI runs."
allow = ["pr view *", "pr list *"]
deny = ["pr view * --web"]
test = ["auth", "status"]

[[tool.env]]
name = "GH_TOKEN"
from = "keychain:gh-token"

[[tool.env]]
name = "GH_TOKEN"
from = "keychain:gh-token-work"
profile = "work"

[[tool]]
name = "kctl"
bin = "/usr/local/bin/kubectl"
purpose = "Inspect the staging cluster."
allow = ["get *"]
expose = "bash"
pass_env = ["KUBECONFIG"]
profiles = ["work"]
"#;

#[test]
fn parses_and_roundtrips() {
    let r = Registry::parse(SAMPLE).unwrap();
    assert_eq!(r.tools.len(), 2);
    assert_eq!(r.tools[0].expose, Expose::Mcp);
    assert_eq!(r.tools[0].timeout_secs, 60);
    assert_eq!(r.tools[1].expose, Expose::Bash);
    let again = Registry::parse(&r.to_toml().unwrap()).unwrap();
    assert_eq!(r, again);
}

#[test]
fn literal_secret_rejected() {
    let s = SAMPLE.replace("keychain:gh-token\"", "ghp_abcdef123456\"");
    assert!(Registry::parse(&s).is_err());
}

#[test]
fn unknown_keys_and_dupes_rejected() {
    assert!(
        Registry::parse(&format!(
            "{SAMPLE}\n[[tool]]\nname=\"gh\"\nbin=\"x\"\npurpose=\"p\"\n"
        ))
        .is_err()
    );
    assert!(
        Registry::parse("[[tool]]\nname=\"a\"\nbin=\"a\"\npurpose=\"p\"\ntoken=\"x\"\n").is_err()
    );
}

#[test]
fn bad_fields_rejected() {
    for t in [
        ToolDef::new("Bad Name", "x", "p"),
        ToolDef::new("ok", "", "p"),
        ToolDef::new("ok", "-x", "p"),
        ToolDef::new("ok", "x", " "),
    ] {
        assert!(t.validate().is_err(), "{t:?}");
    }
    let mut t = ToolDef::new("ok", "x", "p");
    t.allow = vec!["a;b".into()];
    assert!(t.validate().is_err());
    let mut t = ToolDef::new("ok", "x", "p");
    t.timeout_secs = 0;
    assert!(t.validate().is_err());
    let mut t = ToolDef::new("ok", "x", "p");
    t.env = vec![ToolEnv {
        name: "lower".into(),
        from: "env:X".into(),
        profile: None,
    }];
    assert!(t.validate().is_err());
}

#[test]
fn profile_env_overrides_generic() {
    let r = Registry::parse(SAMPLE).unwrap();
    let gh = r.get("gh").unwrap();
    assert_eq!(
        gh.env_for(None),
        vec![("GH_TOKEN".into(), EnvRef::Keychain("gh-token".into()))]
    );
    assert_eq!(
        gh.env_for(Some("work")),
        vec![("GH_TOKEN".into(), EnvRef::Keychain("gh-token-work".into()))]
    );
    assert_eq!(r.for_profile(None).len(), 1);
    assert_eq!(r.for_profile(Some("work")).len(), 2);
}

#[test]
fn check_uses_patterns() {
    let r = Registry::parse(SAMPLE).unwrap();
    let gh = r.get("gh").unwrap();
    let a = |s: &str| s.split_whitespace().map(String::from).collect::<Vec<_>>();
    assert_eq!(gh.check(&a("pr view 3")), Verdict::Allowed);
    assert!(matches!(
        gh.check(&a("pr view 3 --web")),
        Verdict::Denied(_)
    ));
    assert!(matches!(gh.check(&a("pr merge 3")), Verdict::Denied(_)));
}

#[test]
fn save_load_upsert_remove() {
    let d = tempfile::tempdir().unwrap();
    let p = d.path().join("sub/tools.toml");
    assert_eq!(Registry::load(&p).unwrap(), Registry::default());
    let mut r = Registry::default();
    r.upsert(ToolDef::new("a", "a", "p")).unwrap();
    let mut b = ToolDef::new("a", "b", "p");
    b.allow = vec!["x *".into()];
    r.upsert(b).unwrap();
    assert_eq!(r.tools.len(), 1);
    r.save(&p).unwrap();
    let mut l = Registry::load(&p).unwrap();
    assert_eq!(l.get("a").unwrap().bin, "b");
    l.remove("a").unwrap();
    assert!(l.remove("a").is_err());
}

#[test]
fn env_ref_parse() {
    assert_eq!(
        EnvRef::parse("env:AWS_PROFILE").unwrap(),
        EnvRef::Env("AWS_PROFILE".into())
    );
    for bad in [
        "",
        "abc",
        "keychain:",
        "env:lower",
        "file:/x",
        "keychain:a b",
    ] {
        assert!(EnvRef::parse(bad).is_err(), "{bad}");
    }
}

#[test]
fn reserved_env_names_rejected() {
    for n in [
        "HOME",
        "PATH",
        "CLAUDE_CONFIG_DIR",
        "ANTHROPIC_API_KEY",
        "NEIL_SESSION_ID",
    ] {
        let mut t = ToolDef::new("ok", "x", "p");
        t.env = vec![ToolEnv {
            name: n.into(),
            from: "keychain:x".into(),
            profile: None,
        }];
        assert!(t.validate().unwrap_err().contains("reserved"), "{n}");
    }
}

#[test]
fn env_refs_only_for_bash_only_tools() {
    // The MCP server runs inside the session: an `env:` value would have to be in the
    // Claude process env, so MCP-exposed tools take keychain refs only.
    for (expose, ok) in [
        (Expose::Mcp, false),
        (Expose::Both, false),
        (Expose::Bash, true),
    ] {
        let mut t = ToolDef::new("ok", "x", "p");
        t.expose = expose;
        t.env = vec![ToolEnv {
            name: "TOK".into(),
            from: "env:SRC".into(),
            profile: Some("work".into()),
        }];
        match t.validate() {
            Ok(()) => assert!(ok, "{expose:?}"),
            Err(e) => assert!(!ok && e.contains("keychain:"), "{expose:?}: {e}"),
        }
        t.env[0].from = "keychain:tok".into();
        assert!(t.validate().is_ok());
    }
}
