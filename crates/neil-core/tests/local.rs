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

// ---------- login-shell PATH (a Finder/Dock-launched app) ----------

#[test]
fn login_path_is_parsed_between_the_markers() {
    use neil_core::local::parse_login_path;
    // rc files may print anything before (and around) the marker; the last marker wins.
    let out =
        "Welcome!\n__NEIL_PATH__fake__END__\n\n__NEIL_PATH__/opt/homebrew/bin:/usr/bin__END__";
    assert_eq!(
        parse_login_path(out).as_deref(),
        Some("/opt/homebrew/bin:/usr/bin")
    );
    assert_eq!(parse_login_path("no markers"), None);
    assert_eq!(parse_login_path("__NEIL_PATH__/a:/b"), None, "unterminated");
    assert_eq!(parse_login_path("__NEIL_PATH____END__"), None, "empty");
}

#[cfg(unix)]
#[test]
fn login_path_entries_come_first_without_duplicates() {
    use neil_core::local::merge_paths;
    use std::ffi::OsStr;
    let m = merge_paths(
        OsStr::new("/opt/homebrew/bin:/usr/bin::/Users/u/.nvm/versions/node/v22/bin"),
        Some(OsStr::new("/usr/bin:/bin:/usr/sbin:/sbin")),
    );
    assert_eq!(
        m,
        "/opt/homebrew/bin:/usr/bin:/Users/u/.nvm/versions/node/v22/bin:/bin:/usr/sbin:/sbin"
    );
    assert_eq!(merge_paths(OsStr::new("/a"), None), "/a");
}

/// Only a launch that looks like Finder/Dock (no terminal, only the system folders on PATH)
/// pays for a login shell; a terminal or a script with a real PATH does not.
#[test]
fn login_path_import_rule() {
    use neil_core::local::needs_login_path;
    use std::ffi::OsStr;
    let launchd = OsStr::new("/usr/bin:/bin:/usr/sbin:/sbin");
    assert!(needs_login_path(Some(launchd), false));
    assert!(needs_login_path(None, false));
    assert!(needs_login_path(Some(OsStr::new("")), false));
    assert!(
        !needs_login_path(Some(launchd), true),
        "started from a terminal"
    );
    assert!(!needs_login_path(
        Some(OsStr::new("/opt/homebrew/bin:/usr/bin:/bin")),
        false
    ));
}

#[cfg(unix)]
#[test]
fn login_shell_path_is_read_and_a_hung_shell_is_killed() {
    use neil_core::local::read_login_shell_path;
    use std::time::{Duration, Instant};
    let d = tempfile::tempdir().unwrap();
    let ok = d.path().join("okshell");
    std::fs::write(
        &ok,
        "#!/bin/sh\n# called as: okshell -ilc '<script>'\n[ \"$1\" = -ilc ] || exit 9\necho noise\neval \"$2\"\n",
    )
    .unwrap();
    let hung = d.path().join("hung");
    std::fs::write(&hung, "#!/bin/sh\nsleep 30\n").unwrap();
    for f in [&ok, &hung] {
        use std::os::unix::fs::PermissionsExt;
        std::fs::set_permissions(f, std::fs::Permissions::from_mode(0o755)).unwrap();
    }
    // The script prints the shell's own $PATH between the markers.
    let got = read_login_shell_path(&ok, Duration::from_secs(5)).unwrap();
    assert_eq!(Some(got), std::env::var("PATH").ok());
    let t = Instant::now();
    assert_eq!(
        read_login_shell_path(&hung, Duration::from_millis(300)),
        None
    );
    assert!(t.elapsed() < Duration::from_secs(5), "{:?}", t.elapsed());
}

// ---------- PLAN 6.4: the login-shell PATH cache ----------

#[cfg(unix)]
#[test]
fn path_cache_holds_path_only() {
    use neil_core::local::{read_login_path_cache, write_login_path_cache};
    use std::os::unix::fs::PermissionsExt;
    let d = tempfile::tempdir().unwrap();
    let dir = d.path().join("neil");
    let path = "/opt/homebrew/bin:/usr/bin:/bin";
    write_login_path_cache(&dir, "k1", path).unwrap();
    let files: Vec<_> = std::fs::read_dir(&dir)
        .unwrap()
        .map(|e| e.unwrap().path())
        .collect();
    assert_eq!(files.len(), 1, "{files:?}");
    let f = &files[0];
    // the PATH value and nothing else; owner-only
    assert_eq!(std::fs::read(f).unwrap(), path.as_bytes());
    assert_eq!(
        std::fs::metadata(f).unwrap().permissions().mode() & 0o777,
        0o600
    );
    assert_eq!(read_login_path_cache(&dir, "k1").as_deref(), Some(path));
    // another key (an rc file changed): a miss, and its write drops the old file
    assert_eq!(read_login_path_cache(&dir, "k2"), None);
    write_login_path_cache(&dir, "k2", "/usr/bin").unwrap();
    assert_eq!(std::fs::read_dir(&dir).unwrap().count(), 1);
    assert_eq!(read_login_path_cache(&dir, "k1"), None);
    // readable by others: not trusted
    let f = std::fs::read_dir(&dir)
        .unwrap()
        .next()
        .unwrap()
        .unwrap()
        .path();
    std::fs::set_permissions(&f, std::fs::Permissions::from_mode(0o644)).unwrap();
    assert_eq!(read_login_path_cache(&dir, "k2"), None);
    // not a PATH: more than one line, a relative entry, a control character, empty
    for bad in [
        "/usr/bin\nTOKEN=x",
        "bin:/usr/bin",
        "/usr/bin\u{1b}[0m",
        "",
        " ",
    ] {
        std::fs::remove_file(&f).unwrap();
        std::fs::write(&f, bad).unwrap();
        std::fs::set_permissions(&f, std::fs::Permissions::from_mode(0o600)).unwrap();
        assert_eq!(read_login_path_cache(&dir, "k2"), None, "{bad:?}");
    }
    // a link is never followed
    let real = d.path().join("real");
    std::fs::write(&real, "/usr/bin").unwrap();
    std::fs::set_permissions(&real, std::fs::Permissions::from_mode(0o600)).unwrap();
    std::fs::remove_file(&f).unwrap();
    std::os::unix::fs::symlink(&real, &f).unwrap();
    assert_eq!(read_login_path_cache(&dir, "k2"), None);
    // ... and a write replaces the link, not its target
    write_login_path_cache(&dir, "k2", "/bin").unwrap();
    assert_eq!(std::fs::read_to_string(&real).unwrap(), "/usr/bin");
    assert_eq!(read_login_path_cache(&dir, "k2").as_deref(), Some("/bin"));
    // a value that is not a PATH is never written
    assert!(write_login_path_cache(&dir, "k3", "/a\nSECRET=1").is_err());
}

/// Warm start: the shell is not run. A changed rc file or an unusable cache: it is.
#[cfg(unix)]
#[test]
fn login_path_cache_skips_the_shell_until_an_rc_file_changes() {
    use neil_core::local::{login_path_cached, login_path_key};
    use std::os::unix::fs::PermissionsExt;
    use std::time::Duration;
    let d = tempfile::tempdir().unwrap();
    let (cache, rc, count) = (
        d.path().join("cache"),
        d.path().join(".zshrc"),
        d.path().join("count"),
    );
    let shell = d.path().join("sh");
    std::fs::write(
        &shell,
        format!(
            "#!/bin/sh\n[ \"$1\" = -ilc ] || exit 9\necho x >> {}\nPATH=/from/login:/usr/bin:/bin\neval \"$2\"\n",
            count.display()
        ),
    )
    .unwrap();
    std::fs::set_permissions(&shell, std::fs::Permissions::from_mode(0o755)).unwrap();
    std::fs::write(&rc, "# v1\n").unwrap();
    let runs = || std::fs::read_to_string(&count).map_or(0, |s| s.lines().count());
    let rcs = [rc.clone(), d.path().join(".absent")];
    let get = || login_path_cached(&cache, &shell, &rcs, Duration::from_secs(5));
    let want = Some(("/from/login:/usr/bin:/bin".to_string(), false));
    assert_eq!(get(), want);
    assert_eq!(runs(), 1);
    assert_eq!(get(), Some((want.clone().unwrap().0, true)), "cache hit");
    assert_eq!(runs(), 1, "warm start runs no shell");
    // the rc file changes (size and mtime): stale
    let k1 = login_path_key(&shell, &rcs);
    std::fs::write(&rc, "# v2 longer\n").unwrap();
    assert_ne!(login_path_key(&shell, &rcs), k1);
    assert_eq!(get(), want);
    assert_eq!(runs(), 2);
    // unreadable cache (not text): run the shell, and repair it
    for e in std::fs::read_dir(&cache).unwrap() {
        std::fs::write(e.unwrap().path(), [0xff, 0xfe, 0x00]).unwrap();
    }
    assert_eq!(get(), want);
    assert_eq!(runs(), 3);
    assert_eq!(get().map(|g| g.1), Some(true));
    assert_eq!(runs(), 3);
}
