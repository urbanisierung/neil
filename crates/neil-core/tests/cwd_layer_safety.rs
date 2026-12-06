//! A hostile or broken project `./neil.toml` must not stop Neil (SA-22). The working
//! directory is process-global, so everything runs in one test.
use neil_core::{
    ConfigError,
    config::{load_outcome, load_outcome_checked},
};
use std::path::PathBuf;

const USER: &str = "[thresholds]\npoll_secs = 7\nauto_archive_after_secs = 600\n";

fn paths(dir: &std::path::Path) -> Vec<PathBuf> {
    std::fs::write(dir.join("user.toml"), USER).unwrap();
    vec![dir.join("user.toml"), PathBuf::from("neil.toml")]
}

#[test]
fn broken_project_layer_is_skipped_with_a_warning() {
    let d = tempfile::tempdir().unwrap();
    std::env::set_current_dir(d.path()).unwrap();
    let p = paths(d.path());

    // Parse error.
    std::fs::write("neil.toml", "[thresholds\npoll_secs =").unwrap();
    let l = load_outcome(&p).expect("a broken project file must not fail the load");
    assert_eq!(l.cfg.thresholds.poll_secs, 7);
    assert_eq!(l.layers.len(), 1);
    assert!(
        l.warnings.iter().any(|w| w.contains("neil.toml")),
        "{:?}",
        l.warnings
    );

    // Wrong type in an allowed key.
    std::fs::write("neil.toml", "[web]\nview = 3\n").unwrap();
    let l = load_outcome(&p).unwrap();
    assert_eq!(l.warnings.len(), 1, "{:?}", l.warnings);

    // A broken user layer is still an error.
    std::fs::write("user.toml", "[thresholds\n").unwrap();
    assert!(load_outcome(&p).is_err());
    std::fs::write("user.toml", USER).unwrap();

    // Oversized file.
    let big = format!("# {}\n", "x".repeat(300 * 1024));
    std::fs::write("neil.toml", big).unwrap();
    let l = load_outcome(&p).unwrap();
    assert!(
        l.warnings.iter().any(|w| w.contains("too large")),
        "{:?}",
        l.warnings
    );
    assert_eq!(l.layers.len(), 1);

    // A directory is not a config file.
    std::fs::remove_file("neil.toml").unwrap();
    std::fs::create_dir("neil.toml").unwrap();
    let l = load_outcome(&p).unwrap();
    assert!(
        l.warnings.iter().any(|w| w.contains("not a regular file")),
        "{:?}",
        l.warnings
    );
    std::fs::remove_dir("neil.toml").unwrap();

    // A symlink to a regular file is fine; to a device it is refused.
    #[cfg(unix)]
    {
        std::fs::write("real.toml", "[web]\nview = []\n").unwrap();
        std::os::unix::fs::symlink("real.toml", "neil.toml").unwrap();
        let l = load_outcome(&p).unwrap();
        assert!(l.warnings.is_empty(), "{:?}", l.warnings);
        std::fs::remove_file("neil.toml").unwrap();
        std::os::unix::fs::symlink("/dev/zero", "neil.toml").unwrap();
        let l = load_outcome(&p).unwrap();
        assert!(l.warnings.iter().any(|w| w.contains("not a regular file")));
        std::fs::remove_file("neil.toml").unwrap();
    }

    // The project layer cannot set thresholds at all.
    std::fs::write(
        "neil.toml",
        "[thresholds]\npoll_secs = 1\nauto_archive_after_secs = 0\n",
    )
    .unwrap();
    let l = load_outcome(&p).unwrap();
    assert_eq!(l.cfg.thresholds.poll_secs, 7);
    assert_eq!(l.cfg.thresholds.auto_archive_after_secs, 600);
    assert!(l.ignored.iter().any(|k| k.starts_with("thresholds")));

    // A merged config that fails validation only because of the project layer drops it.
    std::fs::write("neil.toml", "[global]\nmax_concurrent_sessions = 2\n").unwrap();
    let check = |c: &neil_core::config::Config| {
        if c.global.max_concurrent_sessions == 2 {
            Err(vec![ConfigError::invalid(
                "global.max_concurrent_sessions",
                "no",
            )])
        } else {
            Ok(())
        }
    };
    let l = load_outcome_checked(&p, &|k| std::env::var_os(k), &check).unwrap();
    assert_ne!(l.cfg.global.max_concurrent_sessions, 2);
    assert!(
        l.warnings.iter().any(|w| w.contains("neil.toml")),
        "{:?}",
        l.warnings
    );
    assert_eq!(l.layers.len(), 1);
}
