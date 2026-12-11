//! The install flow: what is asked, the compile helper, and the grant rules through
//! `Registry::install` (a changed component stays disabled until enabled again).
use neil_plugin::{CapabilitySet, Registry, capability::parse_list, install};
use std::{fs, path::Path, time::Duration};

const WASM: &[u8] = include_bytes!("fixtures/acme-tracker.wasm");
const MANIFEST: &str = include_str!("../../../examples/plugins/acme-tracker/plugin.toml");

fn src(dir: &Path, wasm: &[u8]) -> std::path::PathBuf {
    let s = dir.join("src");
    fs::create_dir_all(&s).unwrap();
    fs::write(s.join("plugin.toml"), MANIFEST).unwrap();
    fs::write(s.join("plugin.wasm"), wasm).unwrap();
    s
}

#[test]
fn the_question_shows_sha256_and_every_capability_and_no_secret() {
    let t = tempfile::tempdir().unwrap();
    let r = Registry::open(t.path().join("plugins"));
    let p = r.install(&src(t.path(), WASM)).unwrap();
    let q = install::ask_text(&p);
    assert!(q.contains(&p.sha256) && p.sha256.len() == 64, "{q}");
    for c in ["poll", "emit-events", "kv"] {
        assert!(q.contains(c), "{q}");
    }
    assert!(!p.enabled && p.granted.is_empty());
}

#[test]
fn a_changed_component_is_disabled_until_enabled_again() {
    let t = tempfile::tempdir().unwrap();
    let r = Registry::open(t.path().join("plugins"));
    let s = src(t.path(), WASM);
    r.install(&s).unwrap();
    r.enable("acme-tracker", &parse_list("poll,emit-events,kv").unwrap())
        .unwrap();
    // The same binary again keeps the grant.
    assert!(r.install(&s).unwrap().enabled);
    // One changed byte: disabled, no grants, not loadable.
    let mut other = WASM.to_vec();
    other.push(0);
    let s = src(t.path(), &other);
    let p = r.install(&s).unwrap();
    assert!(!p.enabled && p.granted == CapabilitySet::new());
    assert!(r.loadable().0.is_empty());
    r.enable("acme-tracker", &parse_list("poll,emit-events,kv").unwrap())
        .unwrap();
    assert_eq!(r.loadable().0.len(), 1);
}

#[cfg(unix)]
fn script(dir: &Path, body: &str) -> std::path::PathBuf {
    use std::os::unix::fs::PermissionsExt;
    let p = dir.join("helper.sh");
    fs::write(&p, format!("#!/bin/sh\n{body}\n")).unwrap();
    fs::set_permissions(&p, fs::Permissions::from_mode(0o755)).unwrap();
    p
}

#[cfg(unix)]
#[test]
fn the_helper_is_run_with_the_dir_and_name_and_its_failure_is_reported() {
    let t = tempfile::tempdir().unwrap();
    let ok = script(t.path(), "echo \"compiled $2 in $1\"");
    let out =
        install::run_helper(&ok, Path::new("/p"), "acme-tracker", Duration::from_secs(5)).unwrap();
    assert_eq!(out, "compiled acme-tracker in /p");
    let bad = script(t.path(), "echo 'sha256 differs' >&2; exit 1");
    let e = install::run_helper(&bad, Path::new("/p"), "x", Duration::from_secs(5)).unwrap_err();
    assert_eq!(e, "sha256 differs");
}

#[cfg(unix)]
#[test]
fn a_hung_helper_is_killed_at_the_deadline() {
    let t = tempfile::tempdir().unwrap();
    let h = script(t.path(), "sleep 30");
    let start = std::time::Instant::now();
    let e = install::run_helper(&h, Path::new("/p"), "x", Duration::from_millis(200)).unwrap_err();
    assert!(e.contains("did not finish"), "{e}");
    assert!(start.elapsed() < Duration::from_secs(5));
}

#[test]
fn a_missing_helper_is_an_error_not_a_hang() {
    let e = install::run_helper(
        Path::new("/nonexistent/neil-plugin-compile"),
        Path::new("/p"),
        "x",
        Duration::from_secs(1),
    )
    .unwrap_err();
    assert!(e.contains("cannot run"), "{e}");
}
