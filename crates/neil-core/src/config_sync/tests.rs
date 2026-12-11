use super::engine::{self, Keep, Problem};
use super::worker::{DEBOUNCE_SECS, PERIOD_SECS, RETRY_SECS, Timer};
use super::*;
use std::path::Path;

fn sh(dir: &Path, args: &[&str]) -> String {
    let o = git::git(dir, args);
    assert!(o.ok, "git {args:?}: {}", o.err);
    o.out
}

/// A bare remote plus two machines' config folders.
struct World {
    _t: tempfile::TempDir,
    bare: std::path::PathBuf,
    a: std::path::PathBuf,
    b: std::path::PathBuf,
}

fn world() -> World {
    let t = tempfile::tempdir().unwrap();
    let bare = t.path().join("remote.git");
    std::fs::create_dir_all(&bare).unwrap();
    sh(&bare, &["init", "-q", "--bare", "-b", "main"]);
    let a = t.path().join("a");
    let b = t.path().join("b");
    World {
        bare,
        a,
        b,
        _t: t,
    }
}

fn write(dir: &Path, rel: &str, text: &str) {
    let p = dir.join(rel);
    std::fs::create_dir_all(p.parent().unwrap()).unwrap();
    std::fs::write(p, text).unwrap();
}

fn read(dir: &Path, rel: &str) -> String {
    std::fs::read_to_string(dir.join(rel)).unwrap_or_default()
}

fn remote_files(bare: &Path) -> Vec<String> {
    sh(bare, &["ls-tree", "-r", "--name-only", "main"])
        .lines()
        .map(String::from)
        .collect()
}

fn url(w: &World) -> String {
    w.bare.to_string_lossy().to_string()
}

#[test]
fn allowlist() {
    for ok in [
        "neil.toml",
        ".gitignore",
        "prompts/review.md",
        "profiles/acme.md",
    ] {
        assert!(engine::allowed(ok), "{ok}");
    }
    for no in [
        "neil.db",
        "token",
        "prompts/x.txt",
        "prompts/a/b.md",
        "prompts/.md",
        "prompts/.hidden.md",
        "keys/x.md",
        "neil.toml.remote",
        "prompts/x.md.local",
    ] {
        assert!(!engine::allowed(no), "{no}");
    }
}

#[test]
fn enable_pushes_only_the_allowlist() {
    let w = world();
    write(&w.a, "neil.toml", "default_profile = \"acme\"\n");
    write(&w.a, "prompts/review.md", "Review acme/widgets\n");
    write(&w.a, "secrets.toml", "token = \"x\"\n");
    write(&w.a, "neil.db", "db");
    write(&w.a, "cache/x.md", "c");
    let r = engine::enable(&w.a, &url(&w), 100);
    assert_eq!(r.problem, None, "{r:?}");
    assert!(r.committed);
    assert_eq!((r.ahead, r.behind), (0, 0));
    assert!(engine::enabled(&w.a));
    assert_eq!(engine::last_ok(&w.a), Some(100));
    assert_eq!(
        remote_files(&w.bare),
        [".gitignore", "neil.toml", "prompts/review.md"]
    );
    assert_eq!(read(&w.a, ".gitignore"), engine::GITIGNORE);
    let msg = sh(&w.bare, &["log", "-1", "--format=%s", "main"]);
    assert_eq!(msg.trim(), engine::MESSAGE);
}

#[test]
fn second_machine_gets_the_config_and_both_converge() {
    let w = world();
    write(&w.a, "neil.toml", "x = 1\n");
    assert_eq!(engine::enable(&w.a, &url(&w), 1).problem, None);
    // A fresh machine: nothing local yet.
    let r = engine::enable(&w.b, &url(&w), 2);
    assert_eq!(r.problem, None, "{r:?}");
    assert_eq!(read(&w.b, "neil.toml"), "x = 1\n");
    // Different files on both machines at once: a merge commit, no conflict.
    write(&w.a, "prompts/a.md", "from a\n");
    write(&w.b, "profiles/b.md", "from b\n");
    assert_eq!(engine::sync(&w.a, 3).problem, None);
    let r = engine::sync(&w.b, 4);
    assert_eq!(r.problem, None, "{r:?}");
    assert_eq!(engine::sync(&w.a, 5).problem, None);
    for d in [&w.a, &w.b] {
        assert_eq!(read(d, "prompts/a.md"), "from a\n");
        assert_eq!(read(d, "profiles/b.md"), "from b\n");
    }
    let ha = sh(&w.a, &["rev-parse", "HEAD"]);
    let hb = sh(&w.b, &["rev-parse", "HEAD"]);
    assert_eq!(ha, hb);
    // A deleted prompt goes away everywhere.
    std::fs::remove_file(w.a.join("prompts/a.md")).unwrap();
    assert_eq!(engine::sync(&w.a, 6).problem, None);
    assert_eq!(engine::sync(&w.b, 7).problem, None);
    assert!(!w.b.join("prompts/a.md").exists());
}

fn conflicted(w: &World) {
    write(&w.a, "neil.toml", "x = 1\n");
    assert_eq!(engine::enable(&w.a, &url(w), 1).problem, None);
    assert_eq!(engine::enable(&w.b, &url(w), 2).problem, None);
    write(&w.a, "neil.toml", "x = \"a\"\n");
    write(&w.b, "neil.toml", "x = \"b\"\n");
    assert_eq!(engine::sync(&w.a, 3).problem, None);
    let r = engine::sync(&w.b, 4);
    assert_eq!(r.problem, Some(Problem::Conflict(vec!["neil.toml".into()])));
    // Both kept: mine untouched, theirs next to it; nothing pushed; paused.
    assert_eq!(read(&w.b, "neil.toml"), "x = \"b\"\n");
    assert_eq!(read(&w.b, "neil.toml.remote"), "x = \"a\"\n");
    assert_eq!(
        sh(&w.bare, &["show", "main:neil.toml"]),
        "x = \"a\"\n",
        "never force-pushed"
    );
    assert!(matches!(
        engine::sync(&w.b, 5).problem,
        Some(Problem::Conflict(_))
    ));
    assert_eq!(
        engine::conflict(&w.b),
        Some(vec!["neil.toml".to_string()])
    );
}

#[test]
fn conflict_keep_mine() {
    let w = world();
    conflicted(&w);
    let r = engine::resolve(&w.b, Keep::Mine, 6);
    assert_eq!(r.problem, None, "{r:?}");
    assert_eq!(read(&w.b, "neil.toml"), "x = \"b\"\n");
    assert_eq!(engine::conflict(&w.b), None);
    assert_eq!(engine::sync(&w.a, 7).problem, None);
    assert_eq!(read(&w.a, "neil.toml"), "x = \"b\"\n");
}

#[test]
fn conflict_take_theirs_keeps_mine_aside() {
    let w = world();
    conflicted(&w);
    let r = engine::resolve(&w.b, Keep::Theirs, 6);
    assert_eq!(r.problem, None, "{r:?}");
    assert_eq!(read(&w.b, "neil.toml"), "x = \"a\"\n");
    assert_eq!(read(&w.b, "neil.toml.local"), "x = \"b\"\n");
    assert_eq!(engine::sync(&w.a, 7).problem, None);
    assert_eq!(read(&w.a, "neil.toml"), "x = \"a\"\n");
    assert!(!remote_files(&w.bare).iter().any(|f| f.ends_with(".local")));
}

#[test]
fn offline_commits_locally_and_reports() {
    let w = world();
    write(&w.a, "neil.toml", "x = 1\n");
    let r = engine::enable(&w.a, "/nonexistent/acme/widgets.git", 1);
    assert!(matches!(r.problem, Some(Problem::Offline(_))), "{r:?}");
    assert!(r.committed);
    assert_eq!(engine::last_ok(&w.a), None);
    // Back online: the waiting commit goes up.
    let r = engine::enable(&w.a, &url(&w), 2);
    assert_eq!(r.problem, None, "{r:?}");
    assert_eq!(remote_files(&w.bare), [".gitignore", "neil.toml"]);
}

#[test]
fn disable_keeps_the_repository() {
    let w = world();
    write(&w.a, "neil.toml", "x = 1\n");
    engine::enable(&w.a, &url(&w), 1);
    engine::disable(&w.a).unwrap();
    assert!(!engine::enabled(&w.a));
    assert!(engine::is_repo(&w.a));
    assert_eq!(engine::remote(&w.a), Some(url(&w)));
}

#[test]
fn bad_input_is_refused() {
    let t = tempfile::tempdir().unwrap();
    for u in ["", "  ", "--upload-pack=x"] {
        assert!(matches!(
            engine::enable(t.path(), u, 1).problem,
            Some(Problem::Error(_))
        ));
    }
}

#[test]
fn timer_debounces_and_pulls() {
    let mut t = Timer::default();
    assert!(t.due(1, 0), "first look pulls");
    t.ran(1, 0, &Report::default());
    assert!(!t.due(1, 5));
    assert!(!t.due(2, 6), "a change waits");
    assert!(t.pending());
    assert!(!t.due(2, 6 + DEBOUNCE_SECS - 1));
    assert!(!t.due(3, 10), "another change restarts the wait");
    assert!(t.due(3, 10 + DEBOUNCE_SECS));
    t.ran(3, 20, &Report::default());
    assert!(!t.pending());
    assert!(!t.due(3, 20 + PERIOD_SECS - 1));
    assert!(t.due(3, 20 + PERIOD_SECS));
    let off = Report {
        problem: Some(Problem::Offline("x".into())),
        ..Report::default()
    };
    t.ran(3, 1000, &off);
    assert!(t.due(3, 1000 + RETRY_SECS));
}

#[test]
fn urls() {
    assert_eq!(url_of(" acme/widgets "), "https://github.com/acme/widgets.git");
    assert_eq!(
        url_of("git@github.com:acme/widgets.git"),
        "git@github.com:acme/widgets.git"
    );
    assert_eq!(url_of("/tmp/x.git"), "/tmp/x.git");
    assert_eq!(short("https://github.com/acme/widgets.git"), "acme/widgets");
    assert_eq!(short("git@github.com:acme/widgets.git"), "acme/widgets");
    assert!(valid_name("neil-config"));
    assert!(!valid_name("-x") && !valid_name("a b") && !valid_name(""));
}
