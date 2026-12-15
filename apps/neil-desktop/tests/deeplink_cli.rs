#![cfg(unix)]
//! `neil open` end to end: the link lands in the inbox of the instance it names, a clash or a
//! link that is not navigation is refused and leaves nothing behind. The tests have no
//! terminal, so no app starts either way (`--no-start` also says so).
use assert_cmd::Command;
use std::path::{Path, PathBuf};

fn neil(home: &Path, args: &[&str]) -> (i32, String) {
    let o = Command::cargo_bin("neil")
        .unwrap()
        .args(args)
        .env("HOME", home)
        .env_remove("XDG_CONFIG_HOME")
        .env_remove("XDG_DATA_HOME")
        .env_remove("NEIL_CONFIG")
        .env_remove("NEIL_PROFILE")
        .env_remove("NEIL_INSTANCE")
        .env("NEIL_NO_UPDATE_CHECK", "1")
        .output()
        .unwrap();
    let s = format!(
        "{}{}",
        String::from_utf8_lossy(&o.stdout),
        String::from_utf8_lossy(&o.stderr)
    );
    (o.status.code().unwrap_or(-1), s)
}

fn inbox(home: &Path, instance: Option<&str>) -> Vec<String> {
    let base: PathBuf = home.join(".local/share/neil");
    let dir = match instance {
        Some(n) => base.join("instances").join(n),
        None => base,
    }
    .join("open-requests");
    std::fs::read_dir(dir)
        .map(|rd| {
            rd.flatten()
                .map(|e| std::fs::read_to_string(e.path()).unwrap())
                .collect()
        })
        .unwrap_or_default()
}

#[test]
fn a_link_waits_in_the_inbox_of_its_instance() {
    let d = tempfile::tempdir().unwrap();
    let (code, out) = neil(d.path(), &["open", "--no-start", "neil://view/prs"]);
    assert_eq!(code, 1, "{out}");
    assert!(out.contains("not running"), "{out}");
    assert_eq!(inbox(d.path(), None), ["neil://view/prs"]);

    // The link's own instance name picks the data dir; no flag needed.
    let (code, out) = neil(
        d.path(),
        &["open", "--no-start", "neil://pr/acme/api/12?instance=work"],
    );
    assert_eq!(code, 1, "{out}");
    assert_eq!(
        inbox(d.path(), Some("work")),
        ["neil://pr/acme/api/12?instance=work"]
    );
    assert_eq!(
        inbox(d.path(), None).len(),
        1,
        "the default instance got nothing more"
    );

    // The flag picks it for a link that names none.
    let (_, out) = neil(
        d.path(),
        &[
            "--instance",
            "home",
            "open",
            "--no-start",
            "neil://view/feed",
        ],
    );
    assert!(out.contains("\"home\""), "{out}");
    assert_eq!(inbox(d.path(), Some("home")), ["neil://view/feed"]);
}

#[test]
fn a_clash_and_a_non_navigation_link_are_refused_and_leave_nothing() {
    let d = tempfile::tempdir().unwrap();
    let (code, out) = neil(
        d.path(),
        &[
            "--instance",
            "home",
            "open",
            "--no-start",
            "neil://view/prs?instance=work",
        ],
    );
    assert_ne!(code, 0);
    assert!(out.contains("work") && out.contains("home"), "{out}");
    for bad in [
        "neil://session/0193a1b2-c3d4/archive",
        "neil://terminate/0193a1b2",
        "rm -rf /",
    ] {
        let (code, out) = neil(d.path(), &["open", "--no-start", bad]);
        assert_ne!(code, 0, "{bad}: {out}");
    }
    assert!(inbox(d.path(), None).is_empty() && inbox(d.path(), Some("work")).is_empty());
    assert!(inbox(d.path(), Some("home")).is_empty());
}

#[test]
fn without_a_terminal_nothing_is_started_and_the_link_waits() {
    // assert_cmd gives the child pipes, never a terminal: `neil open` must not start the TUI.
    let d = tempfile::tempdir().unwrap();
    let (code, out) = neil(d.path(), &["open", "neil://view/prs"]);
    assert_eq!(code, 1, "{out}");
    assert!(
        out.contains("not running") && out.contains("not a terminal"),
        "{out}"
    );
    assert_eq!(inbox(d.path(), None), ["neil://view/prs"]);

    let (code, out) = neil(d.path(), &["open", "--no-start", "neil://view/feed"]);
    assert_eq!(code, 1, "{out}");
    assert!(out.contains("--no-start"), "{out}");
}

#[test]
fn open_json_says_whether_it_was_delivered_and_takes_project_links() {
    let d = tempfile::tempdir().unwrap();
    let (code, out) = neil(
        d.path(),
        &["open", "--no-start", "--json", "neil://project/3"],
    );
    assert_eq!(code, 1, "{out}");
    let v: serde_json::Value = serde_json::from_str(out.lines().next().unwrap()).unwrap();
    assert_eq!(v, serde_json::json!({"delivered": false, "running": false}));
    assert_eq!(inbox(d.path(), None), ["neil://project/3"]);
}
