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

    let (code, s) = out(neil(home, &repo).args(["wf", "list"]));
    assert_eq!(code, 0, "{s}");
    assert!(
        s.contains("morning-triage") && s.contains("UNTRUSTED"),
        "{s}"
    );

    // Untrusted: refused, nothing runs; dry-run allowed.
    let (code, s) = out(neil(home, &repo).args(["wf", "run", "v"]));
    assert_ne!(code, 0);
    assert!(s.contains("untrusted"), "{s}");
    let (code, s) = out(neil(home, &repo).args(["wf", "run", "v", "--dry-run"]));
    assert_eq!(code, 0, "{s}");
    assert!(s.contains("would run") && !s.contains("cargo 1."), "{s}");

    let (code, s) = out(neil(home, &repo).args(["wf", "trust"]).arg(&wf));
    assert_eq!(code, 0, "{s}");
    let (code, s) = out(neil(home, &repo).args(["wf", "run", "v"]));
    assert_eq!(code, 0, "{s}");
    assert!(s.contains("cargo ") && s.contains(" ok"), "{s}");

    // An edit revokes the trust.
    std::fs::write(&wf, std::fs::read_to_string(&wf).unwrap() + "retries = 0\n").unwrap();
    let (code, _) = out(neil(home, &repo).args(["wf", "run", "v"]));
    assert_ne!(code, 0);

    let (code, s) = out(neil(home, &repo).args(["wf", "history", "v"]));
    assert_eq!(code, 0);
    assert_eq!(s.lines().count(), 2, "{s}");
    let run_id = s
        .lines()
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
