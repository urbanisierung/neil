//! Services (docs/SERVICES.md, lane `tui10-service`): no child outlives Neil, restarts are
//! bounded, a failed `once` run needs you, output is redacted, the folder stays untouched.
#![cfg(unix)]

use neil_orchestrator::service::{Host, MAX_RESTARTS, Mode, Phase, Restart, Spec, View};
use std::path::Path;
use std::sync::Arc;
use std::time::{Duration, Instant};

fn env() -> Vec<(String, String)> {
    vec![("PATH".into(), "/usr/bin:/bin".into())]
}

fn sh(script: &str, mode: Mode, restart: Restart) -> Spec {
    Spec {
        argv: vec!["sh".into(), "-c".into(), script.into()],
        mode,
        restart,
        ..Default::default()
    }
}

fn until(max: Duration, mut f: impl FnMut() -> bool) -> bool {
    let end = Instant::now() + max;
    while Instant::now() < end {
        if f() {
            return true;
        }
        std::thread::sleep(Duration::from_millis(20));
    }
    f()
}

fn view(h: &Host, id: i64) -> View {
    h.view(id).expect("known")
}

/// A pid that still runs (a zombie counts as gone).
fn runs(pid: i32) -> bool {
    match std::fs::read_to_string(format!("/proc/{pid}/stat")) {
        Ok(s) => !s
            .rsplit_once(") ")
            .is_some_and(|(_, r)| r.starts_with('Z') || r.starts_with('X')),
        Err(_) => nix::sys::signal::kill(nix::unistd::Pid::from_raw(pid), None).is_ok(),
    }
}

/// A script that starts a grandchild, writes both pids to `out`, then waits.
fn spawner(out: &Path) -> String {
    format!(
        "sleep 300 & echo \"$$ $!\" > {}.tmp; mv {0}.tmp {0}; echo ready; wait",
        out.display()
    )
}

fn pids(out: &Path) -> Vec<i32> {
    assert!(until(Duration::from_secs(10), || out.exists()), "pid file");
    let s = std::fs::read_to_string(out).unwrap();
    s.split_whitespace().map(|p| p.parse().unwrap()).collect()
}

#[test]
fn dropping_the_host_leaves_no_child_or_grandchild() {
    let dir = tempfile::tempdir().unwrap();
    let side = tempfile::tempdir().unwrap();
    let out = side.path().join("pids");
    let h = Host::with_env(None, env());
    h.start(1, sh(&spawner(&out), Mode::Keep, Restart::No), dir.path())
        .unwrap();
    let p = pids(&out);
    assert_eq!(p.len(), 2);
    assert!(p.iter().all(|x| runs(*x)));
    drop(h);
    assert!(
        until(Duration::from_secs(5), || p.iter().all(|x| !runs(*x))),
        "still running: {p:?}"
    );
}

/// The child side of [`a_caught_signal_stops_every_service`]: runs one service, then waits
/// for the signal.
#[test]
#[ignore = "run by a_caught_signal_stops_every_service"]
fn signal_child() {
    let Ok(out) = std::env::var("NEIL_SERVICE_TEST_OUT") else {
        return;
    };
    let dir = std::env::var("NEIL_SERVICE_TEST_DIR").unwrap();
    let rt = tokio::runtime::Builder::new_multi_thread()
        .enable_all()
        .build()
        .unwrap();
    rt.block_on(async move {
        let h = Arc::new(Host::with_env(None, env()));
        neil_orchestrator::service::stop_on_signals(h.clone());
        h.start(
            7,
            sh(&spawner(Path::new(&out)), Mode::Keep, Restart::No),
            Path::new(&dir),
        )
        .unwrap();
        tokio::time::sleep(Duration::from_secs(60)).await;
    });
}

#[test]
fn a_caught_signal_stops_every_service() {
    let dir = tempfile::tempdir().unwrap();
    let side = tempfile::tempdir().unwrap();
    let out = side.path().join("pids");
    let mut child = std::process::Command::new(std::env::current_exe().unwrap())
        .args(["--exact", "signal_child", "--ignored", "--nocapture"])
        .env("NEIL_SERVICE_TEST_OUT", &out)
        .env("NEIL_SERVICE_TEST_DIR", dir.path())
        .stdout(std::process::Stdio::null())
        .stderr(std::process::Stdio::null())
        .spawn()
        .unwrap();
    let p = pids(&out);
    assert!(p.iter().all(|x| runs(*x)));
    let me = nix::unistd::Pid::from_raw(child.id() as i32);
    nix::sys::signal::kill(me, nix::sys::signal::Signal::SIGTERM).unwrap();
    let st = child.wait().unwrap();
    assert!(!st.success());
    assert!(
        until(Duration::from_secs(5), || p.iter().all(|x| !runs(*x))),
        "still running: {p:?}"
    );
}

#[test]
fn a_failed_once_run_needs_you_and_a_good_one_does_not() {
    let dir = tempfile::tempdir().unwrap();
    let h = Host::with_env(None, env());
    h.start(
        1,
        sh("echo bad; exit 1", Mode::Once, Restart::OnFailure),
        dir.path(),
    )
    .unwrap();
    h.start(
        2,
        sh("echo good", Mode::Once, Restart::OnFailure),
        dir.path(),
    )
    .unwrap();
    assert!(until(Duration::from_secs(10), || {
        !view(&h, 1).running() && !view(&h, 2).running()
    }));
    let (a, b) = (view(&h, 1), view(&h, 2));
    assert_eq!(a.phase, Phase::Exited(1));
    assert!(a.needs());
    assert_eq!(a.restarts, 0, "a once run never restarts");
    assert_eq!(b.phase, Phase::Exited(0));
    assert!(!b.needs());
    assert_eq!(b.lines.last().map(String::as_str), Some("good"));
}

#[test]
fn a_failing_keep_service_restarts_at_most_three_times_when_set() {
    let dir = tempfile::tempdir().unwrap();
    let h = Host::with_env(None, env());
    h.start(
        1,
        sh("echo run; exit 3", Mode::Keep, Restart::OnFailure),
        dir.path(),
    )
    .unwrap();
    h.start(2, sh("exit 3", Mode::Keep, Restart::No), dir.path())
        .unwrap();
    assert!(until(Duration::from_secs(15), || {
        let v = view(&h, 1);
        v.restarts == MAX_RESTARTS && !v.running()
    }));
    std::thread::sleep(Duration::from_millis(1_200));
    let v = view(&h, 1);
    assert_eq!(
        (v.restarts, v.phase.clone()),
        (MAX_RESTARTS, Phase::Exited(3))
    );
    assert_eq!(v.lines.iter().filter(|l| *l == "run").count(), 4);
    let n = view(&h, 2);
    assert_eq!((n.restarts, n.phase), (0, Phase::Exited(3)));
}

#[test]
fn output_is_redacted_before_it_is_kept_and_names_the_port() {
    let dir = tempfile::tempdir().unwrap();
    let h = Host::with_env(None, env());
    let fake = format!("gh{}_{}", "p", "Z9".repeat(15));
    let script = format!(
        "printf '\\033[32mVITE ready\\033[0m\\n  Local: http://localhost:5173/\\n'; echo token {fake}; echo end"
    );
    h.start(1, sh(&script, Mode::Once, Restart::No), dir.path())
        .unwrap();
    assert!(until(Duration::from_secs(10), || !view(&h, 1).running()));
    let v = view(&h, 1);
    assert_eq!(v.port, Some(5173));
    assert!(v.lines.iter().any(|l| l == "VITE ready"), "{:?}", v.lines);
    assert!(!v.lines.iter().any(|l| l.contains(&fake)), "{:?}", v.lines);
    assert!(v.lines.iter().any(|l| l.starts_with("token ")));
}

#[test]
fn the_environment_is_only_what_the_host_passes() {
    let dir = tempfile::tempdir().unwrap();
    // SAFETY: tests of this binary do not read this variable; set before any service starts.
    unsafe { std::env::set_var("NEIL_TEST_SECRET_SERVICE", "do-not-pass") };
    let h = Host::new(None);
    h.start(1, sh("env", Mode::Once, Restart::No), dir.path())
        .unwrap();
    assert!(until(Duration::from_secs(10), || !view(&h, 1).running()));
    let v = view(&h, 1);
    assert!(
        v.lines.iter().any(|l| l.starts_with("PATH=")),
        "{:?}",
        v.lines
    );
    assert!(
        !v.lines
            .iter()
            .any(|l| l.contains("NEIL_TEST_SECRET_SERVICE"))
    );
}

/// Every file under `d` with its length, modification time and content.
fn tree(d: &Path) -> Vec<(String, u64, std::time::SystemTime, Vec<u8>)> {
    let mut v = vec![];
    for e in std::fs::read_dir(d).unwrap() {
        let e = e.unwrap();
        let m = e.metadata().unwrap();
        let body = if m.is_file() {
            std::fs::read(e.path()).unwrap()
        } else {
            vec![]
        };
        v.push((
            e.file_name().to_string_lossy().into(),
            m.len(),
            m.modified().unwrap(),
            body,
        ));
    }
    v.sort();
    v
}

#[test]
fn neil_creates_and_changes_no_file_in_the_service_folder() {
    let dir = tempfile::tempdir().unwrap();
    std::fs::write(dir.path().join("package.json"), "{}").unwrap();
    std::fs::create_dir(dir.path().join("src")).unwrap();
    let before = tree(dir.path());
    let dir_mtime = std::fs::metadata(dir.path()).unwrap().modified().unwrap();
    let h = Host::with_env(None, env());
    h.start(
        1,
        sh("ls; echo up; sleep 30", Mode::Keep, Restart::OnFailure),
        dir.path(),
    )
    .unwrap();
    assert!(until(Duration::from_secs(10), || {
        view(&h, 1).lines.iter().any(|l| l == "up")
    }));
    h.restart(1).unwrap();
    std::thread::sleep(Duration::from_millis(300));
    drop(h);
    assert_eq!(tree(dir.path()), before);
    assert_eq!(
        std::fs::metadata(dir.path()).unwrap().modified().unwrap(),
        dir_mtime
    );
}

#[test]
fn stop_and_start_again_and_a_missing_folder_is_refused() {
    let dir = tempfile::tempdir().unwrap();
    let h = Host::with_env(None, env());
    assert!(
        h.start(
            1,
            sh("true", Mode::Once, Restart::No),
            &dir.path().join("nope")
        )
        .is_err()
    );
    h.start(
        2,
        sh("echo on; sleep 30", Mode::Keep, Restart::OnFailure),
        dir.path(),
    )
    .unwrap();
    assert!(
        h.start(2, sh("true", Mode::Keep, Restart::No), dir.path())
            .is_err()
    );
    assert!(until(Duration::from_secs(10), || view(&h, 2).phase == Phase::Up));
    assert_eq!(h.running(), vec![2]);
    assert!(h.stop(2));
    assert_eq!(view(&h, 2).phase, Phase::Stopped);
    assert!(!h.stop(2));
    std::thread::sleep(Duration::from_millis(300));
    assert_eq!(view(&h, 2).restarts, 0, "a stop is not a failure");
    h.start(2, sh("echo again", Mode::Once, Restart::No), dir.path())
        .unwrap();
    assert!(until(Duration::from_secs(10), || {
        view(&h, 2).phase == Phase::Exited(0)
    }));
    assert!(
        h.start(
            3,
            sh("no-such-program-neil", Mode::Once, Restart::No),
            dir.path()
        )
        .is_ok()
            || matches!(view(&h, 3).phase, Phase::Failed(_))
    );
}
