//! Local session helpers: working-directory validation and locating `claude`.
use neil_core::local::{
    fallback_bin_dirs, local_roots, locate_program, locate_program_in, resolve_local_dir,
};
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
    let e = locate_program_in(
        "claude",
        Some(std::ffi::OsStr::new("/nonexistent")),
        None,
        &[],
    )
    .unwrap_err();
    assert!(e.contains("not found") && e.contains("claude_bin"), "{e}");
    // not executable ⇒ not found
    std::fs::set_permissions(&bin, std::fs::Permissions::from_mode(0o644)).unwrap();
    assert!(locate_program_in("claude", Some(&path), None, &[]).is_err());
    // relative PATH entries are never searched
    assert!(locate_program_in("claude", Some(std::ffi::OsStr::new(".")), None, &[]).is_err());
}

#[cfg(unix)]
fn exe(p: &std::path::Path) {
    use std::os::unix::fs::PermissionsExt;
    std::fs::create_dir_all(p.parent().unwrap()).unwrap();
    std::fs::write(p, "#!/bin/sh\n").unwrap();
    std::fs::set_permissions(p, std::fs::Permissions::from_mode(0o755)).unwrap();
}

/// A Finder/Dock-launched app has PATH=/usr/bin:/bin:/usr/sbin:/sbin; setup finds
/// `~/.local/bin/claude` through the fallback folders, so spawning must find it too.
#[cfg(unix)]
#[test]
fn locate_falls_back_to_the_install_folders_setup_searches() {
    let home = tempfile::tempdir().unwrap();
    let bin = home.path().join(".local/bin/claude");
    exe(&bin);
    let dirs = fallback_bin_dirs(Some(home.path()), &|_| None, &|d| {
        std::fs::read_dir(d)
            .map(|r| {
                r.flatten()
                    .filter_map(|e| e.file_name().into_string().ok())
                    .collect()
            })
            .unwrap_or_default()
    });
    let path = std::ffi::OsStr::new("/usr/bin:/bin:/usr/sbin:/sbin");
    assert_eq!(
        locate_program_in("claude", Some(path), Some(home.path()), &dirs).unwrap(),
        bin
    );
    // No PATH at all still finds it.
    assert_eq!(
        locate_program_in("claude", None, Some(home.path()), &dirs).unwrap(),
        bin
    );
    // PATH wins over the fallback folders.
    let other = tempfile::tempdir().unwrap();
    let first = other.path().join("claude");
    exe(&first);
    assert_eq!(
        locate_program_in(
            "claude",
            Some(other.path().as_os_str()),
            Some(home.path()),
            &dirs
        )
        .unwrap(),
        first
    );
}

#[test]
fn fallback_dirs_are_the_known_install_places_newest_nvm_first() {
    let home = std::path::Path::new("/h");
    let dirs = fallback_bin_dirs(Some(home), &|_| None, &|d| {
        if d == std::path::Path::new("/h/.nvm/versions/node") {
            vec!["v9.1.0".into(), "v20.11.1".into(), "v18.0.0".into()]
        } else {
            vec![]
        }
    });
    let want: Vec<PathBuf> = [
        "/h/.local/bin",
        "/h/.claude/local",
        "/opt/homebrew/bin",
        "/usr/local/bin",
        "/h/.volta/bin",
        "/h/.bun/bin",
        "/h/.npm-global/bin",
        "/h/.nvm/versions/node/v20.11.1/bin",
        "/h/.nvm/versions/node/v18.0.0/bin",
        "/h/.nvm/versions/node/v9.1.0/bin",
    ]
    .iter()
    .map(PathBuf::from)
    .collect();
    assert_eq!(dirs, want);
    let with_appdata = fallback_bin_dirs(
        Some(home),
        &|k| (k == "APPDATA").then(|| "/appdata".to_string()),
        &|_| vec![],
    );
    assert!(with_appdata.contains(&PathBuf::from("/appdata/npm")));
}

/// `claude_bin = "~/bin/claude"`: doctor expanded `~`, spawning did not.
#[cfg(unix)]
#[test]
fn locate_expands_tilde_in_a_configured_path() {
    let home = tempfile::tempdir().unwrap();
    let bin = home.path().join("bin/claude");
    exe(&bin);
    assert_eq!(
        locate_program_in("~/bin/claude", None, Some(home.path()), &[]).unwrap(),
        bin
    );
    assert!(locate_program_in("~/bin/nope", None, Some(home.path()), &[]).is_err());
}
