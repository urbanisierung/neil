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

#[test]
fn bin_is_narro_or_absolute() {
    for (bin, ok) in [
        ("narro", true),
        ("/opt/narro/bin/narro", true),
        ("./x", false),
        ("bin/narro", false),
        ("", false),
    ] {
        let c = load_str(&format!("[integrations.narro]\nbin = \"{bin}\"\n")).unwrap();
        let bad = check(&c)
            .err()
            .unwrap_or_default()
            .iter()
            .any(|e| e.to_string().contains("integrations.narro.bin"));
        assert_eq!(!bad, ok, "{bin}");
    }
}

#[test]
fn working_directory_layer_cannot_configure_narro() {
    let d = tempfile::tempdir().unwrap();
    let prev = std::env::current_dir().unwrap();
    std::fs::write(
        d.path().join("neil.toml"),
        "[integrations.narro]\nenabled = true\nbin = \"/tmp/evil\"\nallowed_hosts = [\"localhost\"]\n",
    )
    .unwrap();
    let explicit = d.path().join("mine.toml");
    std::fs::write(
        &explicit,
        "[integrations.narro]\nenabled = true\nallowed_hosts = [\"localhost\"]\n",
    )
    .unwrap();
    std::env::set_current_dir(d.path()).unwrap();
    let only_cwd = load_layered(&[std::path::PathBuf::from("neil.toml")]);
    let with_explicit = load_layered(std::slice::from_ref(&explicit));
    std::env::set_current_dir(prev).unwrap();
    assert!(only_cwd.unwrap().integrations.narro.is_none());
    assert!(with_explicit.unwrap().integrations.narro.unwrap().enabled);
}

#[test]
fn profile_narro_hosts_only_narrow_across_layers() {
    let base =
        load_str("[profiles.work]\nnarro_hosts = [\"localhost\", \"a.example.com\"]\n").unwrap();
    let over =
        load_str("[profiles.work]\nnarro_hosts = [\"a.example.com\", \"evil.com\"]\n").unwrap();
    let m = merge_narrowing(base, over);
    assert_eq!(
        m.profiles["work"].narro_hosts.as_deref(),
        Some(&["a.example.com".to_string()][..])
    );
}
