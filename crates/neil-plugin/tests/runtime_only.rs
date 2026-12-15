//! A runtime-only build (no `compile` feature) refuses a raw `.wasm` with an error that
//! names `neil-plugin-compile` and the exact command.
#![cfg(feature = "runtime")]

#[test]
fn raw_wasm_error_names_helper_and_command() {
    let e = neil_plugin::host::raw_wasm_error(std::path::Path::new("/p/plugins/fx"));
    assert!(e.contains("neil-plugin-compile /p/plugins fx"), "{e}");
    assert!(e.contains("plugin.cwasm"), "{e}");
}

#[cfg(not(feature = "compile"))]
#[test]
fn runtime_only_refuses_raw_wasm_without_cwasm() {
    use sha2::{Digest, Sha256};
    let t = tempfile::tempdir().unwrap();
    let d = t.path().join("plugins/fx");
    std::fs::create_dir_all(&d).unwrap();
    let wasm = b"\0asm\x0d\0\x01\0";
    std::fs::write(d.join("plugin.wasm"), wasm).unwrap();
    let sha = hex::encode(Sha256::digest(wasm));
    let e = neil_plugin::host::engine().unwrap();
    let Err(err) = neil_plugin::host::load_component(&e, &d, &sha, true) else {
        panic!("raw wasm must be refused");
    };
    let cmd = format!("neil-plugin-compile {} fx", d.parent().unwrap().display());
    assert!(err.contains(&cmd), "{err}");
}
