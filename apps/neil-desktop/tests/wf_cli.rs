use assert_cmd::Command;
use std::path::Path;

fn neil(home: &Path, cwd: &Path) -> Command {
    let cfg = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../examples/neil.toml");
    let mut c = Command::cargo_bin("neil").unwrap();
    c.current_dir(cwd)
        .env("HOME", home)
        .env("USERPROFILE", home)
        .env("XDG_CONFIG_HOME", home.join("xdg"))
        .env_remove("NEIL_PROFILE")
        .arg("--config")
        .arg(cfg);
    c
}

fn out(c: &mut Command) -> (i32, String) {
    let o = c.output().unwrap();
    let mut s = String::from_utf8_lossy(&o.stdout).into_owned();
    s.push_str(&String::from_utf8_lossy(&o.stderr));
    (o.status.code().unwrap_or(-1), s)
}

#[test]
fn list_trust_run_history() {
    let d = tempfile::tempdir().unwrap();
    let (home, repo) = (d.path(), d.path().join("repo"));
    std::fs::create_dir_all(repo.join(".git")).unwrap();
    std::fs::create_dir_all(repo.join(".neil/workflows")).unwrap();
    std::fs::create_dir_all(home.join(".neil/workflows")).unwrap();
    let ex = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../examples/workflows");
    for f in ["fix-ci.toml", "morning-triage.toml", "update-deps.toml"] {
        std::fs::copy(ex.join(f), home.join(".neil/workflows").join(f)).unwrap();
    }
    let wf = repo.join(".neil/workflows/v.toml");
    std::fs::write(
        &wf,
        "name = \"v\"\n[[step]]\nid = \"a\"\nkind = \"run\"\nargv = [\"cargo\", \"--version\"]\n",
    )
    .unwrap();

    // The repository file is not loaded: absent from the list, named in a warning.
    let (code, s) = out(neil(home, &repo).args(["wf", "list"]));
    assert_eq!(code, 0, "{s}");
    assert!(
        s.contains("morning-triage") && !s.contains("UNTRUSTED"),
        "{s}"
    );
    assert!(
        s.contains("v.toml") && s.contains("no longer loaded") && s.contains("copy to"),
        "{s}"
    );
    let (code, s) = out(neil(home, &repo).args(["wf", "run", "v"]));
    assert_ne!(code, 0);
    assert!(s.contains("no workflow"), "{s}");

    // `trust` is gone (non-zero, says why); `untrust` still cleans up.
    let (code, s) = out(neil(home, &repo).args(["wf", "trust"]).arg(&wf));
    assert_ne!(code, 0, "{s}");
    assert!(s.contains("no longer loaded"), "{s}");
    let (code, _) = out(neil(home, &repo).args(["wf", "untrust"]).arg(&wf));
    assert_eq!(code, 0);

    // The same file in your own dir does load and run.
    std::fs::copy(&wf, home.join(".neil/workflows/v.toml")).unwrap();
    let (code, s) = out(neil(home, &repo).args(["wf", "run", "v", "--dry-run"]));
    assert_eq!(code, 0, "{s}");
    assert!(s.contains("would run") && !s.contains("cargo 1."), "{s}");
    let (code, s) = out(neil(home, &repo).args(["wf", "run", "v"]));
    assert_eq!(code, 0, "{s}");
    assert!(s.contains("cargo ") && s.contains(" ok"), "{s}");
    let (code, s) = out(neil(home, &repo).args(["wf", "history", "v"]));
    assert_eq!(code, 0);
    let rows: Vec<&str> = s.lines().filter(|l| !l.starts_with("warning:")).collect();
    assert_eq!(rows.len(), 2, "{s}");
    let run_id = rows
        .last()
        .unwrap()
        .split_whitespace()
        .next()
        .unwrap()
        .to_string();
    let (code, s) = out(neil(home, &repo).args(["wf", "log", &run_id]));
    assert_eq!(code, 0);
    assert!(s.contains("would run"), "{s}");

    let (code, s) = out(neil(home, &repo).args(["wf", "run", "fix-ci"]));
    assert_ne!(code, 0);
    assert!(s.contains("required"), "{s}");
}

#[test]
fn schedule_ls_toggle_next_and_unconfigured_profile() {
    let d = tempfile::tempdir().unwrap();
    let home = d.path();
    let dir = home.join(".neil/workflows");
    std::fs::create_dir_all(&dir).unwrap();
    let ex = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../examples/workflows");
    for f in ["morning-triage.toml", "hourly-ci-watch.toml"] {
        std::fs::copy(ex.join(f), dir.join(f)).unwrap();
    }
    // examples/neil.toml has no [profiles.*]: only `default` exists.
    std::fs::write(
        dir.join("bad.toml"),
        "name = \"bad\"\n[schedule]\nevery = \"1h\"\nprofile = \"nope\"\n\
         [[step]]\nid = \"a\"\nkind = \"run\"\nargv = [\"cargo\", \"--version\"]\n",
    )
    .unwrap();

    let (code, s) = out(neil(home, home).args(["wf", "schedule", "ls"]));
    assert_eq!(code, 0, "{s}");
    let line = |n: &str| {
        s.lines()
            .find(|l| l.starts_with(n))
            .unwrap_or("")
            .to_string()
    };
    assert!(line("morning-triage").contains(" on "), "{s}");
    assert!(line("morning-triage").contains("Europe/Berlin"), "{s}");
    assert!(line("hourly-ci-watch").contains(" off "), "{s}");
    assert!(
        line("bad").contains("invalid") && line("bad").contains("not configured"),
        "{s}"
    );

    let (code, s) = out(neil(home, home).args(["wf", "schedule", "enable", "hourly-ci-watch"]));
    assert_eq!(code, 0, "{s}");
    assert!(s.contains("next "), "{s}");
    let (_, s) = out(neil(home, home).args(["wf", "schedule", "ls", "--json"]));
    let v: serde_json::Value = serde_json::from_str(&s).unwrap();
    let hc = v
        .as_array()
        .unwrap()
        .iter()
        .find(|r| r["name"] == "hourly-ci-watch")
        .unwrap();
    assert_eq!(hc["state"], "on", "{s}");
    let (code, s) = out(neil(home, home).args(["wf", "schedule", "disable", "hourly-ci-watch"]));
    assert_eq!(code, 0, "{s}");
    assert!(s.contains("off"), "{s}");

    let (code, s) =
        out(neil(home, home).args(["wf", "schedule", "next", "morning-triage", "-n", "3"]));
    assert_eq!(code, 0, "{s}");
    assert_eq!(
        s.lines().filter(|l| l.contains("Europe/Berlin")).count(),
        3,
        "{s}"
    );

    // A scheduled run never starts for an invalid workflow, not even "now".
    let (code, s) = out(neil(home, home).args(["wf", "schedule", "next", "bad"]));
    assert_ne!(code, 0, "{s}");
    assert!(s.contains("not configured"), "{s}");
}

/// A `run` step's child knows the run's profile, so `neil …` inside it (e.g. `neil anu
/// post --auto`) acts as that profile, not whatever is the default.
#[cfg(unix)]
#[test]
fn run_step_gets_the_runs_profile() {
    let d = tempfile::tempdir().unwrap();
    let (home, cwd) = (d.path(), d.path().join("w"));
    std::fs::create_dir_all(&cwd).unwrap();
    std::fs::create_dir_all(home.join(".neil/workflows")).unwrap();
    std::fs::write(
        home.join(".neil/workflows/p.toml"),
        "name = \"p\"\n[[step]]\nid = \"a\"\nkind = \"run\"\nargv = [\"printenv\", \"NEIL_PROFILE\"]\n",
    )
    .unwrap();
    let (code, s) = out(neil(home, &cwd).args(["wf", "run", "p"]));
    assert_eq!(code, 0, "{s}");
    assert!(s.contains("[a] default"), "{s}");
}
