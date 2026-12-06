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
}
