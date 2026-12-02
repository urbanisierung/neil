use neil_plugin::{Capability, Registry, RegistryError, capability::parse_list};
use std::{fs, path::Path};

const MANIFEST: &str = r#"
name = "demo"
version = "0.1.0"
api = 1
capabilities = ["events", "notify"]
events = ["*"]
"#;

fn src(dir: &Path, wasm: &[u8]) {
    fs::create_dir_all(dir).unwrap();
    fs::write(dir.join("plugin.toml"), MANIFEST).unwrap();
    fs::write(dir.join("plugin.wasm"), wasm).unwrap();
}

#[test]
fn install_is_disabled_without_grants() {
    let t = tempfile::tempdir().unwrap();
    src(&t.path().join("src"), b"\0asm-one");
    let r = Registry::open(t.path().join("plugins"));
    let p = r.install(&t.path().join("src")).unwrap();
    assert!(!p.enabled && p.granted.is_empty());
    assert_eq!(p.sha256.len(), 64);
    assert_eq!(r.list().unwrap().len(), 1);
    assert!(r.loadable().0.is_empty());
}

#[test]
fn enable_needs_requested_grants_and_survives_reopen() {
    let t = tempfile::tempdir().unwrap();
    src(&t.path().join("src"), b"\0asm-one");
    let r = Registry::open(t.path().join("plugins"));
    r.install(&t.path().join("src")).unwrap();
    // A capability the plugin did not ask for cannot be granted.
    let e = r.enable("demo", &parse_list("events,palette").unwrap());
    assert!(matches!(e, Err(RegistryError::NotRequested(_))));
    // Granting a subset is fine.
    let p = r.enable("demo", &parse_list("events").unwrap()).unwrap();
    assert!(p.enabled && p.granted.contains(&Capability::Events));
    let r = Registry::open(t.path().join("plugins"));
    let (ok, errs) = r.loadable();
    assert_eq!(ok.len(), 1);
    assert!(errs.is_empty());
    r.disable("demo").unwrap();
    assert!(r.loadable().0.is_empty());
}

#[test]
fn tampered_component_fails_closed() {
    let t = tempfile::tempdir().unwrap();
    src(&t.path().join("src"), b"\0asm-one");
    let r = Registry::open(t.path().join("plugins"));
    r.install(&t.path().join("src")).unwrap();
    r.enable("demo", &parse_list("events,notify").unwrap())
        .unwrap();
    fs::write(t.path().join("plugins/demo/plugin.wasm"), b"\0asm-evil").unwrap();
    let (ok, errs) = r.loadable();
    assert!(ok.is_empty());
    assert!(matches!(errs[0], RegistryError::Tampered(_)));
}

#[test]
fn reinstall_with_new_binary_drops_grants() {
    let t = tempfile::tempdir().unwrap();
    src(&t.path().join("src"), b"\0asm-one");
    let r = Registry::open(t.path().join("plugins"));
    r.install(&t.path().join("src")).unwrap();
    r.enable("demo", &parse_list("events").unwrap()).unwrap();
    // Same binary: grants kept.
    assert!(r.install(&t.path().join("src")).unwrap().enabled);
    src(&t.path().join("src"), b"\0asm-two");
    let p = r.install(&t.path().join("src")).unwrap();
    assert!(!p.enabled && p.granted.is_empty());
}

#[test]
fn remove_and_unknown() {
    let t = tempfile::tempdir().unwrap();
    src(&t.path().join("src"), b"\0asm-one");
    let r = Registry::open(t.path().join("plugins"));
    r.install(&t.path().join("src")).unwrap();
    r.remove("demo").unwrap();
    assert!(r.list().unwrap().is_empty());
    assert!(!t.path().join("plugins/demo").exists());
    assert!(matches!(r.remove("demo"), Err(RegistryError::Unknown(_))));
    assert!(matches!(r.disable("../x"), Err(RegistryError::Unknown(_))));
}

#[test]
fn install_rejects_missing_component() {
    let t = tempfile::tempdir().unwrap();
    let d = t.path().join("src");
    fs::create_dir_all(&d).unwrap();
    fs::write(d.join("plugin.toml"), MANIFEST).unwrap();
    let r = Registry::open(t.path().join("plugins"));
    assert!(r.install(&d).is_err());
    assert!(r.list().unwrap().is_empty());
}
