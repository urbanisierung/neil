//! Item actions (`[[action]]` with `kind`): the manifest rules, and through the real host
//! the run on an item, the `request-write` gate and the deadline of a hung action.
use neil_plugin::{Capability, ManifestError, PluginManifest};

const BASE: &str = r#"
name = "p"
version = "1"
api = 2
capabilities = ["activities", "request-write"]

[[activity]]
kind = "p.ticket"
label = "Ticket"
"#;

fn with(action: &str) -> Result<PluginManifest, ManifestError> {
    PluginManifest::from_toml(&format!("{BASE}\n[[action]]\n{action}"))
}

#[test]
fn an_item_action_parses_with_label_key_and_write() {
    let m =
        with("id = \"close\"\nlabel = \"Close\"\nkind = \"p.ticket\"\nkey = \"C\"\nwrite = true\n")
            .unwrap();
    let a = &m.actions[0];
    assert_eq!(
        (
            a.id.as_str(),
            a.title.as_str(),
            a.kind.as_deref(),
            a.key,
            a.write
        ),
        ("close", "Close", Some("p.ticket"), Some('C'), true)
    );
    // An item action needs `activities`, not `palette`; `key` and `write` are optional.
    assert!(with("id = \"look\"\ntitle = \"Look\"\nkind = \"p.ticket\"\n").is_ok());
}

#[test]
fn bad_item_actions_are_refused() {
    let bad = [
        // Unknown kind, a lower-case or long key, key or write without kind.
        "id = \"a\"\nlabel = \"A\"\nkind = \"p.other\"\n",
        "id = \"a\"\nlabel = \"A\"\nkind = \"p.ticket\"\nkey = \"c\"\n",
        "id = \"a\"\nlabel = \"A\"\nkind = \"p.ticket\"\nkey = \"CC\"\n",
        "id = \"a\"\nlabel = \"A\"\nkey = \"C\"\n",
        // A command line is not an action field: Neil runs no shell.
        "id = \"a\"\nlabel = \"A\"\nkind = \"p.ticket\"\nargv = [\"sh\", \"-c\", \"x\"]\n",
    ];
    for b in bad {
        assert!(with(b).is_err(), "{b}");
    }
    // Two actions with one key, or one id twice.
    let two = "id = \"a\"\nlabel = \"A\"\nkind = \"p.ticket\"\nkey = \"C\"\n\n[[action]]\nid = \"b\"\nlabel = \"B\"\nkind = \"p.ticket\"\nkey = \"C\"\n";
    assert!(with(two).is_err());
    let twice = "id = \"a\"\nlabel = \"A\"\nkind = \"p.ticket\"\n\n[[action]]\nid = \"a\"\nlabel = \"B\"\nkind = \"p.ticket\"\n";
    assert!(with(twice).is_err());
    // A write without `request-write` in the manifest.
    let no_rw = BASE.replace(", \"request-write\"", "");
    let e = PluginManifest::from_toml(&format!(
        "{no_rw}\n[[action]]\nid = \"a\"\nlabel = \"A\"\nkind = \"p.ticket\"\nwrite = true\n"
    ))
    .unwrap_err();
    assert!(
        matches!(
            e,
            ManifestError::Missing {
                cap: Capability::RequestWrite,
                ..
            }
        ),
        "{e}"
    );
    // A palette action (no kind) still needs `palette`.
    assert!(with("id = \"a\"\nlabel = \"A\"\n").is_err());
}

#[cfg(feature = "compile")]
mod host {
    use neil_plugin::{
        Registry,
        capability::parse_list,
        host::{HostConfig, HostError, PluginHost},
    };
    use std::{
        fs,
        path::Path,
        time::{Duration, Instant},
    };

    const ACME: &[u8] = include_bytes!("fixtures/acme-tracker.wasm");
    const ACME_TOML: &str = include_str!("../../../examples/plugins/acme-tracker/plugin.toml");
    const FX2: &[u8] = include_bytes!("fixtures/test-plugin-v2.wasm");
    const FX2_TOML: &str = r#"
name = "fx2"
version = "1"
api = 2
capabilities = ["activities"]

[[activity]]
kind = "fx2.thing"
label = "Thing"

[[action]]
id = "spin"
label = "Spin"
kind = "fx2.thing"

[[action]]
id = "echo"
label = "Echo"
kind = "fx2.thing"
"#;
    const KIND: &str = "acme-tracker.ticket";

    fn host(
        dir: &Path,
        name: &str,
        toml: &str,
        wasm: &[u8],
        grant: &str,
        cfg: HostConfig,
    ) -> PluginHost {
        let src = dir.join("src");
        fs::create_dir_all(&src).unwrap();
        fs::write(src.join("plugin.toml"), toml).unwrap();
        fs::write(src.join("plugin.wasm"), wasm).unwrap();
        let r = Registry::open(dir.join("plugins"));
        r.install(&src).unwrap();
        r.enable(name, &parse_list(grant).unwrap()).unwrap();
        let (ok, errs) = r.loadable();
        assert!(errs.is_empty(), "{errs:?}");
        let (h, _rx, errs) = PluginHost::start(ok, cfg);
        assert!(errs.is_empty(), "{errs:?}");
        h
    }

    fn wait<T>(rx: tokio::sync::oneshot::Receiver<T>) -> T {
        rx.blocking_recv().expect("reply sent")
    }

    #[test]
    fn a_granted_write_action_changes_the_item_and_answers_its_state() {
        let t = tempfile::tempdir().unwrap();
        let grant = "poll,emit-events,kv,activities,request-write";
        let h = host(
            t.path(),
            "acme-tracker",
            ACME_TOML,
            ACME,
            grant,
            HostConfig::default(),
        );
        let acts = h.item_actions();
        let ids: Vec<(&str, Option<char>, bool)> = (acts.iter())
            .map(|(_, a, ok)| (a.id.as_str(), a.key, *ok))
            .collect();
        assert_eq!(
            ids,
            [("close", Some('C'), true), ("assign-me", Some('A'), true)]
        );
        // Item actions are not palette actions.
        assert!(h.actions().is_empty());

        let out = wait(
            h.run_item_action("acme-tracker", "close", KIND, "T-1")
                .unwrap(),
        )
        .unwrap();
        assert!(
            out.contains("\"id\":\"T-1\"") && out.contains("\"state\":\"done\""),
            "{out}"
        );
        // The change holds: the next list (and poll) reports it.
        let all = wait(h.list_items("acme-tracker", KIND, "T-1").unwrap()).unwrap();
        assert_eq!(all[0].state, "done");
        let out = wait(
            h.run_item_action("acme-tracker", "assign-me", KIND, "T-3")
                .unwrap(),
        )
        .unwrap();
        assert!(out.contains("assigned to you"), "{out}");
        // An unknown item is the plugin's error, not a crash.
        assert!(
            wait(
                h.run_item_action("acme-tracker", "close", KIND, "T-99")
                    .unwrap()
            )
            .is_err()
        );
        // An undeclared action, or one of another kind, never reaches the plugin.
        assert!(matches!(
            h.run_item_action("acme-tracker", "nope", KIND, "T-1"),
            Err(HostError::NoCommand(_))
        ));
        assert!(
            h.run_item_action("acme-tracker", "close", "acme-tracker.x", "T-1")
                .is_err()
        );
    }

    #[test]
    fn a_write_action_without_the_grant_is_refused_before_the_plugin_runs() {
        let t = tempfile::tempdir().unwrap();
        let h = host(
            t.path(),
            "acme-tracker",
            ACME_TOML,
            ACME,
            "poll,emit-events,kv,activities",
            HostConfig::default(),
        );
        // Listed (so the menu can say why), marked as not allowed.
        assert!(h.item_actions().iter().all(|(_, _, ok)| !ok));
        assert!(matches!(
            h.run_item_action("acme-tracker", "close", KIND, "T-1"),
            Err(HostError::NoWrite(_))
        ));
        // Nothing changed.
        let all = wait(h.list_items("acme-tracker", KIND, "T-1").unwrap()).unwrap();
        assert_eq!(all[0].state, "open");
        // Without `activities` there are no item actions at all.
        let t2 = tempfile::tempdir().unwrap();
        let h2 = host(
            t2.path(),
            "acme-tracker",
            ACME_TOML,
            ACME,
            "poll,kv,request-write",
            HostConfig::default(),
        );
        assert!(h2.item_actions().is_empty());
        assert!(
            h2.run_item_action("acme-tracker", "close", KIND, "T-1")
                .is_err()
        );
    }

    #[test]
    fn a_hung_action_is_stopped_at_the_deadline() {
        let t = tempfile::tempdir().unwrap();
        let cfg = HostConfig {
            poll_budget: Duration::from_millis(300),
            ..HostConfig::default()
        };
        let h = host(t.path(), "fx2", FX2_TOML, FX2, "activities", cfg);
        let t0 = Instant::now();
        let r = wait(
            h.run_item_action("fx2", "spin", "fx2.thing", "T-1")
                .unwrap(),
        );
        assert!(r.is_err(), "{r:?}");
        assert!(t0.elapsed() < Duration::from_secs(5), "{:?}", t0.elapsed());
        // The plugin is still served: the args are the kind and the id, as JSON.
        let out = wait(
            h.run_item_action("fx2", "echo", "fx2.thing", "T-1")
                .unwrap(),
        )
        .unwrap();
        let v: serde_json::Value = serde_json::from_str(&out).unwrap();
        assert_eq!(v, serde_json::json!({ "kind": "fx2.thing", "id": "T-1" }));
    }
}
