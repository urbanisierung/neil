use neil_plugin::{Capability, ManifestError, PluginManifest};

const OK: &str = r#"
name = "fleet-digest"
version = "0.1.0"
description = "Counts state changes"
api = 1
capabilities = ["events", "palette", "notify"]
events = ["state_changed", "pty.*"]

[[command]]
id = "digest"
title = "Fleet digest"
"#;

#[test]
fn parses_valid_manifest() {
    let m = PluginManifest::from_toml(OK).unwrap();
    assert_eq!(m.name, "fleet-digest");
    assert_eq!(m.component, "plugin.wasm");
    assert!(m.capabilities.contains(&Capability::Notify));
    assert_eq!(m.commands[0].id, "digest");
    assert!(m.wants_event("state_changed"));
    assert!(m.wants_event("pty.exit"));
    assert!(!m.wants_event("other"));
}

#[test]
fn rejects_unknown_keys_and_capabilities() {
    let e = PluginManifest::from_toml(&format!("{OK}\nextra = 1")).unwrap_err();
    assert!(matches!(e, ManifestError::Parse(_)));
    let bad = OK.replace("\"notify\"]", "\"notify\", \"root\"]");
    assert!(PluginManifest::from_toml(&bad).is_err());
}

#[test]
fn rejects_bad_names_and_paths() {
    for n in ["", "Up", "a b", "../x", &"x".repeat(65)] {
        let s = OK.replace("fleet-digest", n);
        assert!(PluginManifest::from_toml(&s).is_err(), "{n:?}");
    }
    for c in [
        "../plugin.wasm",
        "/abs.wasm",
        "dir/../../x.wasm",
        "C:\\x.wasm",
        "x.txt",
    ] {
        let s = format!("component = {c:?}\n{OK}");
        assert!(PluginManifest::from_toml(&s).is_err(), "{c:?}");
    }
}

#[test]
fn declarations_need_their_capability() {
    let s = OK.replace("\"palette\", ", "");
    assert!(matches!(
        PluginManifest::from_toml(&s),
        Err(ManifestError::Missing { .. })
    ));
    let s = format!("{OK}\n[[step]]\nkind = \"lint\"\n");
    assert!(PluginManifest::from_toml(&s).is_err());
    let s = OK.replace("\"events\", ", "");
    assert!(
        PluginManifest::from_toml(&s).is_err(),
        "events without capability"
    );
}

#[test]
fn secret_like_keys_rejected() {
    let s = format!("{OK}\n[[rule]]\nname = \"api_token\"\nwhen = \"true\"\n");
    let s = s.replace("\"notify\"]", "\"notify\", \"rules\"]");
    assert!(PluginManifest::from_toml(&s).is_err());
}

#[test]
fn unsupported_api_version() {
    let s = OK.replace("api = 1", "api = 2");
    assert!(matches!(
        PluginManifest::from_toml(&s),
        Err(ManifestError::Api(2))
    ));
}

#[test]
fn example_plugin_manifest_is_valid() {
    let p = concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/../../examples/plugins/fleet-digest/plugin.toml"
    );
    let m = PluginManifest::from_toml(&std::fs::read_to_string(p).unwrap()).unwrap();
    assert_eq!(m.name, "fleet-digest");
    assert!(m.wants_event("session.failed"));
}
