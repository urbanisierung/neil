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
    let s = OK.replace("api = 1", "api = 3");
    assert!(matches!(
        PluginManifest::from_toml(&s),
        Err(ManifestError::Api(3))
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

const V2: &str = r#"
name = "linear"
version = "0.1.0"
api = 2
capabilities = ["http", "poll", "emit-events", "kv", "palette"]

[http]
hosts = ["api.linear.app"]

[[secret]]
name = "linear"
header = "Authorization"
keychain = "linear-api-key"

[poll]
every_secs = 120

[[emits]]
kind = "linear.issue_assigned"
label = "Issue assigned"
url_field = "url"

[[action]]
id = "start-session"
title = "Start a session on this issue"
"#;

#[test]
fn parses_v2_manifest_and_roundtrips() {
    let m = PluginManifest::from_toml(V2).unwrap();
    assert_eq!(m.api, 2);
    assert_eq!(m.http.as_ref().unwrap().hosts, ["api.linear.app"]);
    assert_eq!(m.secrets[0].keychain, "linear-api-key");
    assert_eq!(m.poll.as_ref().unwrap().every_secs, 120);
    assert_eq!(m.emits[0].url_field.as_deref(), Some("url"));
    // The registry writes the manifest back as TOML at install; it must survive that.
    let again = PluginManifest::from_toml(&toml::to_string(&m).unwrap()).unwrap();
    assert_eq!(again, m);
    // What the user approves at `neil plugin enable`.
    let s = m.network_summary().join("\n");
    assert!(
        s.contains("api.linear.app") && s.contains("linear-api-key") && s.contains("Authorization"),
        "{s}"
    );
    assert!(!m.surface_digest().is_empty());
}

#[test]
fn v1_manifest_has_no_network_surface() {
    let m = PluginManifest::from_toml(OK).unwrap();
    assert!(m.network_summary().is_empty());
    assert_eq!(m.surface_digest(), "");
}

#[test]
fn surface_digest_follows_hosts_secrets_and_post() {
    let d = |s: &str| PluginManifest::from_toml(s).unwrap().surface_digest();
    let base = d(V2);
    assert_eq!(
        base,
        d(&V2.replace("every_secs = 120", "every_secs = 300")),
        "poll pace is not part of it"
    );
    assert_ne!(
        base,
        d(&V2.replace(
            "hosts = [\"api.linear.app\"]",
            "hosts = [\"api.linear.app\", \"uploads.linear.app\"]"
        ))
    );
    assert_ne!(
        base,
        d(&V2.replace(
            "hosts = [\"api.linear.app\"]",
            "hosts = [\"api.linear.app\"]\npost = true"
        ))
    );
    assert_ne!(base, d(&V2.replace("linear-api-key", "other-key")));
    assert_ne!(
        base,
        d(&V2.replace("header = \"Authorization\"", "header = \"X-Api-Key\""))
    );
}

#[test]
fn rejects_bad_v2_manifests() {
    let bad = |from: &str, to: &str| {
        let s = V2.replace(from, to);
        assert!(
            PluginManifest::from_toml(&s).is_err(),
            "should reject: {from} -> {to}"
        );
    };
    bad("api = 2", "api = 1"); // v2 features need api 2
    bad(
        "capabilities = [\"http\", \"poll\", \"emit-events\", \"kv\", \"palette\"]",
        "capabilities = [\"poll\", \"emit-events\", \"palette\"]",
    ); // [http] needs http
    bad(
        "capabilities = [\"http\", \"poll\", \"emit-events\", \"kv\", \"palette\"]",
        "capabilities = [\"http\", \"emit-events\", \"palette\"]",
    ); // [poll] needs poll
    bad(
        "capabilities = [\"http\", \"poll\", \"emit-events\", \"kv\", \"palette\"]",
        "capabilities = [\"http\", \"poll\", \"kv\", \"palette\"]",
    ); // emits need emit-events
    bad(
        "capabilities = [\"http\", \"poll\", \"emit-events\", \"kv\", \"palette\"]",
        "capabilities = [\"http\", \"poll\", \"emit-events\", \"kv\"]",
    ); // actions need palette
    bad("every_secs = 120", "every_secs = 30"); // host minimum is 60
    bad("every_secs = 120", "every_secs = 100000");
    bad(
        "kind = \"linear.issue_assigned\"",
        "kind = \"issue_assigned\"",
    ); // must be prefixed
    bad("kind = \"linear.issue_assigned\"", "kind = \"other.issue\"");
    bad("kind = \"linear.issue_assigned\"", "kind = \"linear.\"");
    bad("api.linear.app", "*.linear.app");
    bad("api.linear.app", "127.0.0.1");
    bad("api.linear.app", "localhost");
    bad("api.linear.app", "api.linear.app:8443");
    bad("api.linear.app", "https://api.linear.app");
    bad("api.linear.app", "API.LINEAR.APP");
    bad("api.linear.app", "foo.local");
    bad("api.linear.app", "10.0.0.1");
    bad("header = \"Authorization\"", "header = \"Host\"");
    bad("header = \"Authorization\"", "header = \"X Bad\"");
    bad("keychain = \"linear-api-key\"", "keychain = \"../x\"");
    bad(
        "name = \"linear\"\nheader",
        "name = \"linear\"\nhosts = [\"evil.example.com\"]\nheader",
    ); // secret host not declared
    assert!(
        PluginManifest::from_toml(&format!(
            "{V2}\n[[secret]]\nname = \"linear\"\nheader = \"X\"\nkeychain = \"k\"\n"
        ))
        .is_err(),
        "duplicate secret name"
    );
    assert!(PluginManifest::from_toml(&format!("{V2}\nbogus = 1")).is_err());
    assert!(PluginManifest::from_toml(&V2.replace("[http]", "[http]\nverbs = 1")).is_err());
}

#[test]
fn v1_cannot_ask_for_v2_capabilities() {
    let s = OK.replace("\"notify\"", "\"notify\", \"kv\"");
    assert!(PluginManifest::from_toml(&s).is_err());
}

#[test]
fn tsuga_metrics_example_manifest_is_valid() {
    let p = concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/../../examples/plugins/tsuga-metrics/plugin.toml"
    );
    let m = PluginManifest::from_toml(&std::fs::read_to_string(p).unwrap()).unwrap();
    assert_eq!((m.name.as_str(), m.api), ("tsuga-metrics", 2));
    assert_eq!(m.emits[0].kind, "tsuga-metrics.metric");
    assert_eq!(m.poll.unwrap().every_secs, 300);
}

/// SA-32: `[[emits]]` / `[[action]]` counts are capped before each entry is checked
/// against the earlier ones (quadratic), like the other declaration lists.
#[test]
fn emits_and_actions_are_capped_before_per_entry_checks() {
    let declared = |section: &str, n: usize| {
        let mut s = V2.to_string();
        for _ in 0..n {
            s.push_str(section);
        }
        PluginManifest::from_toml(&s)
    };
    let emit = "\n[[emits]]\nkind = \"linear.issue_assigned\"\nlabel = \"x\"\n";
    let action = "\n[[action]]\nid = \"start-session\"\ntitle = \"x\"\n";
    for section in [emit, action] {
        match declared(section, 200) {
            Err(ManifestError::Invalid { field, .. }) => assert_eq!(field, "declarations"),
            r => panic!("{r:?}"),
        }
    }
}

/// SA-32: a manifest larger than the cap is refused before it is parsed.
#[test]
fn oversized_manifest_is_refused() {
    let s = format!(
        "{V2}\n#{}\n",
        "x".repeat(neil_plugin::manifest::MAX_TOML_BYTES)
    );
    assert!(PluginManifest::from_toml(&s).is_err());
}

/// The declarations a grant is bound to besides the network surface: events, steps
/// and rules. Order does not matter.
#[test]
fn declarations_digest_follows_events_steps_and_rules() {
    let m = PluginManifest::from_toml(OK).unwrap();
    let d = m.decls_digest();
    assert_eq!(d.len(), 64);
    let with = |f: fn(&mut PluginManifest)| {
        let mut m2 = m.clone();
        f(&mut m2);
        m2.decls_digest()
    };
    assert_ne!(with(|m| m.events.push("extra".into())), d);
    assert_ne!(
        with(|m| m.steps.push(neil_plugin::manifest::StepDecl {
            kind: "extra".into(),
            description: String::new(),
        })),
        d
    );
    assert_ne!(
        with(|m| m.rules.push(neil_plugin::manifest::RuleDecl {
            name: "extra".into(),
            when: "true".into(),
        })),
        d
    );
    assert_eq!(with(|m| m.events.reverse()), d);
    assert_eq!(with(|m| m.version = "9.9.9".into()), d);
}
