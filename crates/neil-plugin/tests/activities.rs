//! Capability `activities` through the real host, with the demo plugin `acme-tracker`:
//! `list-items`, item events in `poll`, and the refusals without the grant.
#![cfg(feature = "compile")]
use neil_plugin::{
    PluginManifest, Registry,
    capability::parse_list,
    host::{HostConfig, HostError, PluginHost},
};
use std::{fs, path::Path, time::Duration};

const WASM: &[u8] = include_bytes!("fixtures/acme-tracker.wasm");
const MANIFEST: &str = include_str!("../../../examples/plugins/acme-tracker/plugin.toml");
const KIND: &str = "acme-tracker.ticket";

fn host(dir: &Path, grant: &str) -> PluginHost {
    let src = dir.join("src");
    fs::create_dir_all(&src).unwrap();
    fs::write(src.join("plugin.toml"), MANIFEST).unwrap();
    fs::write(src.join("plugin.wasm"), WASM).unwrap();
    let r = Registry::open(dir.join("plugins"));
    r.install(&src).unwrap();
    r.enable("acme-tracker", &parse_list(grant).unwrap())
        .unwrap();
    let (ok, errs) = r.loadable();
    assert!(errs.is_empty(), "{errs:?}");
    let cfg = HostConfig {
        min_poll_interval: Duration::ZERO,
        redact: std::sync::Arc::new(|s: &str| s.replace("crash", "[masked]")),
        ..HostConfig::default()
    };
    let (h, _rx, errs) = PluginHost::start(ok, cfg);
    assert!(errs.is_empty(), "{errs:?}");
    h
}

fn wait<T>(rx: tokio::sync::oneshot::Receiver<T>) -> T {
    // The host's own budget (poll_budget) bounds the wait.
    rx.blocking_recv().expect("reply sent")
}

#[test]
fn granted_plugin_lists_items_and_reports_them_in_poll() {
    let t = tempfile::tempdir().unwrap();
    let h = host(t.path(), "poll,emit-events,kv,activities");
    let kinds = h.activity_kinds();
    assert_eq!(kinds.len(), 1);
    assert_eq!(kinds[0].1.kind, KIND);
    assert_eq!(kinds[0].2, vec!["tracker.example".to_string()]);

    let all = wait(h.list_items("acme-tracker", KIND, "").unwrap()).unwrap();
    let states: Vec<&str> = all.iter().map(|i| i.state.as_str()).collect();
    assert_eq!(states, ["open", "waiting", "open", "done"]);
    assert!(all[1].needs && !all[0].needs);
    // Strings are redacted on the way out.
    assert!(all[2].title.contains("[masked]"), "{:?}", all[2]);

    let some = wait(h.list_items("acme-tracker", KIND, "dark").unwrap()).unwrap();
    assert_eq!(some.len(), 1);
    assert_eq!(some[0].id, "T-4");

    // An undeclared kind is refused before the plugin runs.
    assert!(matches!(
        h.list_items("acme-tracker", "acme-tracker.other", ""),
        Err(HostError::NoItems(_))
    ));

    let out = wait(h.poll("acme-tracker", None).unwrap()).unwrap();
    let items = out.events.iter().filter(|(k, _)| k == KIND).count();
    assert_eq!(items, 4, "{:?}", out.events);
}

#[test]
fn without_the_capability_no_items_and_no_item_events() {
    let t = tempfile::tempdir().unwrap();
    let h = host(t.path(), "poll,emit-events,kv");
    assert!(h.activity_kinds().is_empty());
    assert!(matches!(
        h.list_items("acme-tracker", KIND, ""),
        Err(HostError::NoItems(_))
    ));
    // Its item events are refused (the plugin goes on): only Feed events arrive.
    let out = wait(h.poll("acme-tracker", None).unwrap()).unwrap();
    assert!(!out.events.is_empty());
    assert!(
        out.events.iter().all(|(k, _)| k != KIND),
        "{:?}",
        out.events
    );
}

#[test]
fn the_manifest_ties_activity_to_its_capability() {
    let base = "name = \"p\"\nversion = \"1\"\napi = 2\n";
    let decl = "[[activity]]\nkind = \"p.ticket\"\nlabel = \"Ticket\"\n";
    let ok = format!("{base}capabilities = [\"activities\"]\n{decl}");
    assert!(PluginManifest::from_toml(&ok).is_ok());
    // A section without the capability, the capability without a section, api 1.
    assert!(PluginManifest::from_toml(&format!("{base}{decl}")).is_err());
    assert!(
        PluginManifest::from_toml(&format!("{base}capabilities = [\"activities\"]\n")).is_err()
    );
    let v1 = ok.replace("api = 2", "api = 1");
    assert!(PluginManifest::from_toml(&v1).is_err());
    // The kind must carry the plugin's name; hosts are exact names.
    let other = ok.replace("p.ticket", "q.ticket");
    assert!(PluginManifest::from_toml(&other).is_err());
    let ip = format!("{ok}hosts = [\"10.0.0.1\"]\n");
    assert!(PluginManifest::from_toml(&ip).is_err());
}

/// With no plugin installed nothing starts: no plugin thread, no epoch ticker, and a
/// `list-items` is refused at once.
#[test]
fn no_plugin_costs_nothing_at_start() {
    let (h, _rx, errs) = PluginHost::start(vec![], HostConfig::default());
    assert!(errs.is_empty() && h.is_empty());
    assert!(h.activity_kinds().is_empty());
    assert!(matches!(
        h.list_items("acme-tracker", KIND, ""),
        Err(HostError::NoItems(_))
    ));
}

/// Item events in a poll are redacted like any plugin text.
#[test]
fn item_events_are_redacted() {
    let t = tempfile::tempdir().unwrap();
    let h = host(t.path(), "poll,emit-events,kv,activities");
    let out = wait(h.poll("acme-tracker", None).unwrap()).unwrap();
    let t3 = out
        .events
        .iter()
        .find(|(k, d)| k == KIND && d.contains("T-3"))
        .unwrap();
    assert!(
        t3.1.contains("[masked]") && !t3.1.contains("crash"),
        "{}",
        t3.1
    );
}
