//! Local session helpers: working-directory validation and locating `claude`.
use neil_core::local::{local_roots, locate_program, resolve_local_dir};
use std::path::PathBuf;

#[test]
fn dir_inside_root_is_canonical() {
    let root = tempfile::tempdir().unwrap();
    let sub = root.path().join("proj");
    std::fs::create_dir(&sub).unwrap();
    let got = resolve_local_dir(&sub, &[root.path().to_path_buf()], None).unwrap();
    assert_eq!(got, std::fs::canonicalize(&sub).unwrap());
}

#[test]
fn dotdot_outside_root_relative_and_missing_are_refused() {
    let root = tempfile::tempdir().unwrap();
    let roots = [root.path().join("a")];
    std::fs::create_dir(&roots[0]).unwrap();
    let up = roots[0].join("..");
    assert!(resolve_local_dir(&up, &roots, None).is_err());
    assert!(resolve_local_dir(&PathBuf::from("rel/dir"), &roots, None).is_err());
    assert!(resolve_local_dir(&roots[0].join("nope"), &roots, None).is_err());
    assert!(resolve_local_dir(&roots[0], &[], None).is_err());
    // a file is not a directory
    let f = roots[0].join("f");
    std::fs::write(&f, "").unwrap();
    assert!(resolve_local_dir(&f, &roots, None).is_err());
}

#[cfg(unix)]
#[test]
fn symlink_escaping_the_root_is_refused() {
    let root = tempfile::tempdir().unwrap();
    let outside = tempfile::tempdir().unwrap();
    let link = root.path().join("escape");
    std::os::unix::fs::symlink(outside.path(), &link).unwrap();
    let e = resolve_local_dir(&link, &[root.path().to_path_buf()], None).unwrap_err();
    assert!(e.contains("outside"), "{e}");
    // a symlink staying inside is fine
    let inner = root.path().join("in");
    std::fs::create_dir(&inner).unwrap();
    let l2 = root.path().join("l2");
    std::os::unix::fs::symlink(&inner, &l2).unwrap();
    assert!(resolve_local_dir(&l2, &[root.path().to_path_buf()], None).is_ok());
}

#[test]
fn tilde_and_roots_default_to_home() {
    let home = tempfile::tempdir().unwrap();
    std::fs::create_dir(home.path().join("src")).unwrap();
    let roots = local_roots(&[], Some(home.path()));
    assert_eq!(roots, vec![home.path().to_path_buf()]);
    assert!(resolve_local_dir(&PathBuf::from("~/src"), &roots, Some(home.path())).is_ok());
    let r2 = local_roots(&["~/src".into()], Some(home.path()));
    assert_eq!(r2, vec![home.path().join("src")]);
}

#[cfg(unix)]
#[test]
fn locate_on_path_and_by_path() {
    use std::os::unix::fs::PermissionsExt;
    let d = tempfile::tempdir().unwrap();
    let bin = d.path().join("claude");
    std::fs::write(&bin, "#!/bin/sh\n").unwrap();
    std::fs::set_permissions(&bin, std::fs::Permissions::from_mode(0o755)).unwrap();
    let path =
        std::env::join_paths([PathBuf::from("/nonexistent"), d.path().to_path_buf()]).unwrap();
    assert_eq!(locate_program("claude", Some(&path)).unwrap(), bin);
    assert_eq!(locate_program(bin.to_str().unwrap(), None).unwrap(), bin);
    let e = locate_program("claude", Some(std::ffi::OsStr::new("/nonexistent"))).unwrap_err();
    assert!(e.contains("not found") && e.contains("claude_bin"), "{e}");
    // not executable ⇒ not found
    std::fs::set_permissions(&bin, std::fs::Permissions::from_mode(0o644)).unwrap();
    assert!(locate_program("claude", Some(&path)).is_err());
    // relative PATH entries are never searched
    assert!(locate_program("claude", Some(std::ffi::OsStr::new("."))).is_err());
}
