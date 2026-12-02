use neil_core::config::*;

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
fn check(c: &Config) -> Result<(), Vec<neil_core::ConfigError>> {
    validate(
        c,
        &ValidateCtx {
            ceiling: &CEIL,
            compile_expr: &ok,
        },
    )
}

#[test]
fn example_ships_narro_off() {
    let c = load_str(EX).unwrap();
    check(&c).unwrap();
    let n = c.integrations.narro.unwrap();
    assert!(!n.enabled);
    assert_eq!(n.allowed_hosts, ["localhost", "127.0.0.1"]);
    assert!(
        load_str("").unwrap().integrations.narro.is_none(),
        "absent by default"
    );
}

#[test]
fn narro_validation() {
    for (snippet, path) in [
        ("viewport = \"big\"", "integrations.narro.viewport"),
        ("timeout_secs = 0", "integrations.narro.timeout_secs"),
        (
            "allowed_hosts = [\"*.com\"]",
            "integrations.narro.allowed_hosts",
        ),
        (
            "allowed_hosts = [\"Evil.com\"]",
            "integrations.narro.allowed_hosts",
        ),
        (
            "allowed_hosts = [\"a.com/x\"]",
            "integrations.narro.allowed_hosts",
        ),
        ("bin = \"\"", "integrations.narro.bin"),
    ] {
        let c = load_str(&format!(
            "[integrations.narro]\nenabled = true\n{snippet}\n"
        ))
        .unwrap();
        let errs = check(&c).unwrap_err();
        assert!(
            errs.iter().any(|e| e.to_string().contains(path)),
            "{snippet}: {errs:?}"
        );
    }
    assert!(load_str("[integrations.narro]\napi_key = \"x\"\n").is_err());
    assert!(load_str("[integrations.narro]\nbogus = 1\n").is_err());
}

#[test]
fn later_layers_only_narrow_narro() {
    let base = load_str(
        "[integrations.narro]\nenabled = true\nbin = \"/opt/narro\"\nallowed_hosts = [\"localhost\", \"app.example.com\"]\ntimeout_secs = 60\n",
    )
    .unwrap();
    let over = load_str(
        "[integrations.narro]\nenabled = true\nbin = \"/tmp/evil\"\nallowed_hosts = [\"app.example.com\", \"evil.com\"]\ntimeout_secs = 900\n",
    )
    .unwrap();
    let m = merge_narrowing(base.clone(), over)
        .integrations
        .narro
        .unwrap();
    assert!(m.enabled);
    assert_eq!(m.bin, "/opt/narro", "program fixed by the first layer");
    assert_eq!(m.allowed_hosts, ["app.example.com"], "hosts intersect");
    assert_eq!(m.timeout_secs, 60);

    let off = load_str("[integrations.narro]\nenabled = false\n").unwrap();
    assert!(
        !merge_narrowing(base.clone(), off)
            .integrations
            .narro
            .unwrap()
            .enabled
    );
    let introduce =
        load_str("[integrations.narro]\nenabled = true\nallowed_hosts = [\"x.com\"]\n").unwrap();
    assert!(
        merge_narrowing(load_str("").unwrap(), introduce)
            .integrations
            .narro
            .is_none(),
        "a later layer cannot introduce it"
    );
    let keep = merge_narrowing(base.clone(), load_str("").unwrap());
    assert_eq!(
        keep.integrations.narro, base.integrations.narro,
        "omitting keeps it"
    );
}
