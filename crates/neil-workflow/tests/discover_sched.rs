use neil_storage::Db;
use neil_workflow::{
    History, Origin, Registry, discover,
    host::{EnvVal, ProcSpec},
    sched::{event_inputs, event_value},
    schedule::Spec,
};
use serde_json::json;
use std::path::{Path, PathBuf};

fn examples() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("../../examples/workflows")
}

#[test]
fn shipped_examples_validate() {
    let (ls, errs) = discover(&[(examples(), Origin::User)], &Registry::builtin(), &|_| {
        None
    });
    assert!(errs.is_empty(), "{errs:?}");
    let names: Vec<_> = ls.iter().map(|l| l.wf.name.as_str()).collect();
    assert_eq!(
        names,
        [
            "deploy-on-label",
            "fix-ci",
            "hourly-ci-watch",
            "morning-triage",
            "slack-mention",
            "update-deps"
        ]
    );
    for l in &ls {
        assert!(l.errors.is_empty(), "{}: {:?}", l.wf.name, l.errors);
        assert!(l.runnable());
    }
}

#[test]
fn repo_workflows_need_a_matching_pin_and_user_wins() {
    let d = tempfile::tempdir().unwrap();
    let (user, repo) = (d.path().join("u"), d.path().join("r"));
    std::fs::create_dir_all(&user).unwrap();
    std::fs::create_dir_all(&repo).unwrap();
    let wf = "name = \"x\"\n[[step]]\nid = \"a\"\nkind = \"notify\"\ntitle = \"t\"\n";
    std::fs::write(repo.join("x.toml"), wf).unwrap();
    std::fs::write(repo.join("y.toml"), wf.replace("\"x\"", "\"y\"")).unwrap();
    std::fs::write(repo.join("broken.toml"), "name = ").unwrap();
    std::fs::write(user.join("y.toml"), wf.replace("\"x\"", "\"y\"")).unwrap();

    let h = History::new(Db::open_in_memory().unwrap()).unwrap();
    let dirs = [(user.clone(), Origin::User), (repo.clone(), Origin::Repo)];
    let reg = Registry::builtin();
    let (ls, errs) = discover(&dirs, &reg, &|p| h.pinned(p));
    assert_eq!(errs.len(), 1, "broken file reported");
    let x = ls.iter().find(|l| l.wf.name == "x").unwrap();
    assert!(!x.trusted);
    let y = ls.iter().find(|l| l.wf.name == "y").unwrap();
    assert_eq!(y.origin, Origin::User);

    let key = neil_workflow::discover::trust_key(&x.path);
    h.pin(&key, &x.sha256, 0).unwrap();
    let (ls, _) = discover(&dirs, &reg, &|p| h.pinned(p));
    assert!(ls.iter().find(|l| l.wf.name == "x").unwrap().trusted);

    // Any edit revokes the trust.
    std::fs::write(repo.join("x.toml"), format!("{wf}text = \"changed\"\n")).unwrap();
    let (ls, _) = discover(&dirs, &reg, &|p| h.pinned(p));
    assert!(!ls.iter().find(|l| l.wf.name == "x").unwrap().trusted);
}

#[test]
fn event_trigger_maps_inputs_and_filters() {
    let (ls, _) = discover(&[(examples(), Origin::User)], &Registry::builtin(), &|_| {
        None
    });
    let fix = ls.iter().find(|l| l.wf.name == "fix-ci").unwrap();
    let ev = event_value(
        9,
        "sess",
        "pr.checks_failed",
        &json!({"number": 4, "url": "https://github.com/acme/api/pull/4"}),
    );
    let i = event_inputs(fix, &ev).unwrap().unwrap();
    assert_eq!(i["pr"], "acme/api#4");
    assert_eq!(i["repo"], "acme/api");
    let other = event_value(10, "s", "pr.checks_passed", &json!({}));
    assert!(event_inputs(fix, &other).is_none());

    let wf = neil_workflow::Workflow::parse(
        r#"
name = "f"
[[trigger]]
kind = "event"
event = "session.exited"
if = "event.code != 0"
[[step]]
id = "a"
kind = "notify"
title = "${{ event.session_id }}"
"#,
    )
    .unwrap();
    let l = neil_workflow::Loaded {
        errors: neil_workflow::validate(&wf, &Registry::builtin()),
        wf,
        path: "/f".into(),
        sha256: String::new(),
        origin: Origin::User,
        trusted: true,
    };
    assert!(l.errors.is_empty(), "{:?}", l.errors);
    let ok = event_value(1, "s", "session.exited", &json!({"code": 0}));
    let bad = event_value(2, "s", "session.exited", &json!({"code": 1}));
    assert!(event_inputs(&l, &ok).is_none());
    assert!(event_inputs(&l, &bad).unwrap().is_ok());
}

#[test]
fn morning_triage_schedule_next_fire_is_berlin_0830() {
    let (ls, errs) = discover(&[(examples(), Origin::User)], &Registry::builtin(), &|_| {
        None
    });
    assert!(errs.is_empty(), "{errs:?}");
    let t = ls.iter().find(|l| l.wf.name == "morning-triage").unwrap();
    assert!(t.errors.is_empty(), "{:?}", t.errors);
    let spec = Spec::compile(t.wf.schedule.as_ref().unwrap()).unwrap();
    assert_eq!(spec.profile, "default");
    let after = "2026-12-02T00:00:00Z"
        .parse::<jiff::Timestamp>()
        .unwrap()
        .as_second();
    // Wednesday 2026-12-02 08:30 CET = 07:30Z; jitter adds [0, 2m).
    let slot = "2026-12-02T07:30:00Z"
        .parse::<jiff::Timestamp>()
        .unwrap()
        .as_second();
    assert_eq!(spec.next_after(after), Some(slot));
    let fire = spec.upcoming("morning-triage", after, 1)[0];
    assert!((slot..slot + 120).contains(&fire), "{fire} vs {slot}");
}

#[test]
fn hourly_ci_watch_example_loads() {
    let (ls, errs) = discover(&[(examples(), Origin::User)], &Registry::builtin(), &|_| {
        None
    });
    assert!(errs.is_empty(), "{errs:?}");
    let l = ls.iter().find(|l| l.wf.name == "hourly-ci-watch").unwrap();
    assert!(l.errors.is_empty(), "{:?}", l.errors);
    assert!(l.runnable());
}

#[tokio::test]
async fn real_process_argv_env_and_exit_code() {
    // `cargo` exists wherever these tests run, on every OS.
    let out = neil_workflow::proc::run(ProcSpec {
        argv: vec!["cargo".into(), "--version".into()],
        cwd: None,
        env: vec![("NEIL_WF_TEST".into(), EnvVal::Plain("1".into()))],
        inherit: vec![],
    })
    .await
    .unwrap();
    assert_eq!(out.code, Some(0));
    assert!(out.stdout.starts_with("cargo "), "{}", out.stdout);
    let e = neil_workflow::proc::run(ProcSpec {
        argv: vec!["definitely-not-a-program-xyz".into()],
        cwd: None,
        env: vec![],
        inherit: vec![],
    })
    .await;
    assert!(e.is_err());
}

#[cfg(unix)]
#[tokio::test]
async fn timeout_kills_child() {
    let d = tempfile::tempdir().unwrap();
    let marker = d.path().join("m");
    let spec = ProcSpec {
        argv: vec!["sh".into(), "-c".into(), "sleep 2; touch \"$M\"".into()],
        cwd: None,
        env: vec![("M".into(), EnvVal::Plain(marker.display().to_string()))],
        inherit: vec![],
    };
    let r = tokio::time::timeout(
        std::time::Duration::from_millis(200),
        neil_workflow::proc::run(spec),
    )
    .await;
    assert!(r.is_err());
    tokio::time::sleep(std::time::Duration::from_millis(2500)).await;
    assert!(!marker.exists(), "child was killed on timeout");
}

#[cfg(unix)]
#[tokio::test]
async fn child_env_is_cleared_except_baseline_and_inherit() {
    // cargo sets CARGO_PKG_NAME for test processes; it is not in the baseline.
    let run = |inherit: Vec<String>| {
        neil_workflow::proc::run(ProcSpec {
            argv: vec![
                "sh".into(),
                "-c".into(),
                "echo \"${CARGO_PKG_NAME:-none} ${PATH:+path}\"".into(),
            ],
            cwd: None,
            env: vec![],
            inherit,
        })
    };
    assert_eq!(run(vec![]).await.unwrap().stdout.trim(), "none path");
    assert_eq!(
        run(vec!["CARGO_PKG_NAME".into()])
            .await
            .unwrap()
            .stdout
            .trim(),
        "neil-workflow path"
    );
}

#[test]
fn repo_workflow_files_are_not_loaded_and_are_named() {
    let d = tempfile::tempdir().unwrap();
    std::fs::create_dir_all(d.path().join(".git")).unwrap();
    let wfdir = d.path().join(".neil/workflows");
    std::fs::create_dir_all(&wfdir).unwrap();
    let wf = "name = \"x\"\n[[step]]\nid = \"a\"\nkind = \"notify\"\ntitle = \"t\"\n";
    std::fs::write(wfdir.join("x.toml"), wf).unwrap();
    std::fs::write(wfdir.join("notes.txt"), "no").unwrap();
    let sub = d.path().join("src/deep");
    std::fs::create_dir_all(&sub).unwrap();

    // The repo dir is not a discovery dir any more: only user dirs are.
    let env = |k: &str| (k == "HOME").then(|| std::ffi::OsString::from("/nonexistent-home"));
    let user = neil_workflow::user_dirs_from(&env);
    assert!(user.iter().all(|u| !u.starts_with(d.path())));
    let (ls, _) = discover(
        &user
            .iter()
            .map(|u| (u.clone(), Origin::User))
            .collect::<Vec<_>>(),
        &Registry::builtin(),
        &|_| None,
    );
    assert!(ls.is_empty());

    let files = neil_workflow::ignored_repo_files(&sub);
    assert_eq!(files, vec![wfdir.join("x.toml")]);
    let w = neil_workflow::repo_files_warning(&files, user.first().map(|p| p.as_path())).unwrap();
    assert!(
        w.contains("x.toml") && w.contains("copy to") && w.contains("workflows"),
        "{w}"
    );
    assert!(neil_workflow::repo_files_warning(&[], None).is_none());
    assert!(neil_workflow::ignored_repo_files(Path::new("/nonexistent-zz")).is_empty());
}
