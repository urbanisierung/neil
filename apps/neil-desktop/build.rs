//! Bake the git short hash (+ `-dirty`) into `NEIL_BUILD_ID`. Order: `NEIL_GIT_HASH` env
//! (CI / packagers without .git), then `git rev-parse` (works in cargo's git checkouts),
//! else "unknown".
use std::process::Command;

fn git(args: &[&str]) -> Option<String> {
    let o = Command::new("git").args(args).output().ok()?;
    o.status
        .success()
        .then(|| String::from_utf8_lossy(&o.stdout).trim().to_string())
}

fn main() {
    println!("cargo:rerun-if-env-changed=NEIL_GIT_HASH");
    println!("cargo:rerun-if-changed=../../.git/HEAD");
    println!("cargo:rerun-if-changed=../../.git/index");
    let id = std::env::var("NEIL_GIT_HASH")
        .ok()
        .filter(|s| !s.trim().is_empty())
        .or_else(|| {
            let h = git(&["rev-parse", "--short=7", "HEAD"]).filter(|h| !h.is_empty())?;
            let dirty = git(&["status", "--porcelain", "--untracked-files=no"])
                .is_some_and(|s| !s.is_empty());
            Some(if dirty { format!("{h}-dirty") } else { h })
        })
        .unwrap_or_else(|| "unknown".into());
    println!("cargo:rustc-env=NEIL_BUILD_ID={id}");
    // Identical code folding: -174 KB on the TUI binary (docs/design/size-2026-12.md, "TUI
    // headroom"). Rust makes no promise that two functions have distinct addresses. Only lld
    // knows --icf: rustup's x86_64 Linux GNU rustc links with its bundled lld, distro rustc
    // packages often with ld.bfd. So each flag is used only if a test link with the same
    // rustc, linker and RUSTFLAGS accepts it. NEIL_NO_ICF=1 skips both.
    println!("cargo:rerun-if-env-changed=NEIL_NO_ICF");
    if std::env::var("TARGET").as_deref() == Ok("x86_64-unknown-linux-gnu")
        && std::env::var_os("NEIL_NO_ICF").is_none()
    {
        for flag in ["-Wl,--icf=all", "-Wl,-z,pack-relative-relocs"] {
            if links_with(flag) {
                println!("cargo:rustc-link-arg-bins={flag}");
            } else {
                println!("cargo:warning=linker does not accept {flag}; binary is a bit larger");
            }
        }
    }
}

/// Link an empty program with `flag`, the way cargo links this crate's binary.
fn links_with(flag: &str) -> bool {
    let (Some(rustc), Some(out)) = (std::env::var_os("RUSTC"), std::env::var_os("OUT_DIR")) else {
        return false;
    };
    let dir = std::path::Path::new(&out).join("link-probe");
    let src = dir.join("probe.rs");
    if std::fs::create_dir_all(&dir).is_err() || std::fs::write(&src, "fn main() {}\n").is_err() {
        return false;
    }
    let mut cmd = Command::new(rustc);
    cmd.arg("--crate-type=bin")
        .arg("--target=x86_64-unknown-linux-gnu")
        .arg("-o")
        .arg(dir.join("probe"))
        .arg(format!("-Clink-arg={flag}"));
    if let Some(linker) = std::env::var_os("RUSTC_LINKER") {
        cmd.arg("-C").arg({
            let mut a = std::ffi::OsString::from("linker=");
            a.push(linker);
            a
        });
    }
    if let Ok(f) = std::env::var("CARGO_ENCODED_RUSTFLAGS") {
        cmd.args(f.split('\x1f').filter(|a| !a.is_empty()));
    }
    cmd.arg(&src)
        .stdout(std::process::Stdio::null())
        .stderr(std::process::Stdio::null())
        .status()
        .is_ok_and(|s| s.success())
}
