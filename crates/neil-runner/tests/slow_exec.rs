//! A slow or hung `gh` / `git` must not stall anything (blocking audit B16 and the
//! "never block" rule): it is killed at its timeout, other calls run beside it, and `git`
//! never takes optional locks.
#![cfg(unix)]
use neil_runner::*;
use std::os::unix::fs::PermissionsExt;
use std::time::{Duration, Instant};

/// Tests here write fake programs and then run them. Run in parallel, one test's fork can
/// hold another's script open for writing while it is exec'd ("Text file busy").
static SERIAL: tokio::sync::Mutex<()> = tokio::sync::Mutex::const_new(());

fn fake(dir: &std::path::Path, name: &str, script: &str) {
    let p = dir.join(name);
    std::fs::write(&p, script).unwrap();
    std::fs::set_permissions(&p, std::fs::Permissions::from_mode(0o755)).unwrap();
}

fn exec_with(dir: &std::path::Path) -> ProcessExec {
    let path = format!("{}:/usr/bin:/bin", dir.display());
    ProcessExec::from_env([("PATH".to_string(), path)])
}

#[test]
fn git_optional_locks_are_off() {
    let p = ProcessExec::from_env([("GIT_OPTIONAL_LOCKS".to_string(), "1".to_string())]);
    assert!(p.env_names().contains(&"GIT_OPTIONAL_LOCKS"));
    // Not on the allowlist, so it is there only because it is forced (value: see below).
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_hung_git_is_killed_at_its_timeout_and_others_run_beside_it() {
    let _serial = SERIAL.lock().await;
    let t = tempfile::tempdir().unwrap();
    let pidfile = t.path().join("pid");
    // `git` hangs (and records its pid); `gh` answers at once with its environment.
    fake(
        t.path(),
        "git",
        &format!(
            "#!/bin/sh\necho $$ > '{}'\nexec sleep 300\n",
            pidfile.display()
        ),
    );
    fake(t.path(), "gh", "#!/bin/sh\nenv\n");
    let exec = std::sync::Arc::new(exec_with(t.path()));
    let dir = SafeDir::new(t.path(), &[t.path().to_path_buf()]).unwrap();
    let slow = Shape::GitStatus { dir }.render();
    let fast = Shape::GhApiGet {
        path: ApiPath::RepoEvents("acme/api".parse().unwrap()),
        etag: None,
    }
    .render();

    let e = exec.clone();
    let started = Instant::now();
    let hung = tokio::spawn(async move { e.run(&slow, Duration::from_millis(500)).await });
    // Beside the hung call, another one is not delayed.
    let t0 = Instant::now();
    let o = exec.run(&fast, Duration::from_secs(10)).await.unwrap();
    assert!(
        t0.elapsed() < Duration::from_millis(400),
        "{:?}",
        t0.elapsed()
    );
    assert!(o.stdout.contains("GIT_OPTIONAL_LOCKS=0"), "{}", o.stdout);

    let r = hung.await.unwrap();
    assert!(matches!(r, Err(RunnerError::Timeout)), "{r:?}");
    assert!(started.elapsed() < Duration::from_secs(3));
    // The hung program was killed, not left behind.
    let pid: i32 = std::fs::read_to_string(&pidfile)
        .unwrap()
        .trim()
        .parse()
        .unwrap();
    let deadline = Instant::now() + Duration::from_secs(5);
    loop {
        let alive = std::fs::read_to_string(format!("/proc/{pid}/stat"))
            .map(|s| !s.contains(") Z "))
            .unwrap_or(false);
        if !alive || !cfg!(target_os = "linux") {
            break;
        }
        assert!(Instant::now() < deadline, "hung git {pid} still running");
        tokio::time::sleep(Duration::from_millis(50)).await;
    }
}

#[tokio::test]
async fn output_over_the_cap_fails_closed_and_the_child_is_not_blocked() {
    let _serial = SERIAL.lock().await;
    let t = tempfile::tempdir().unwrap();
    // 9 MiB on stdout (cap 8 MiB): must drain it all, then report an error, not truncated JSON.
    fake(
        t.path(),
        "gh",
        "#!/bin/sh\nhead -c 9437184 /dev/zero | tr '\\0' x\n",
    );
    let exec = exec_with(t.path());
    let r = Shape::GhApiGet {
        path: ApiPath::RepoEvents("acme/api".parse().unwrap()),
        etag: None,
    }
    .render();
    let e = exec.run(&r, Duration::from_secs(30)).await.unwrap_err();
    assert!(
        matches!(&e, RunnerError::Io(m) if m.contains("exceeds")),
        "{e:?}"
    );
}
