//! A terminal activity's shell keeps its history, scrollback and folder across a restart: a
//! real bash on a PTY (docs/design/tui/05-lanes.md L7c). Own test binary: it sets `SHELL`
//! and `HOME` for the process.
#![cfg(unix)]

use neil_tui::term::{host::Engine, host::Host, persist};
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

fn wait(what: &str, mut ok: impl FnMut() -> bool) {
    let end = Instant::now() + Duration::from_secs(20);
    while !ok() {
        assert!(Instant::now() < end, "timed out waiting for {what}");
        std::thread::sleep(Duration::from_millis(50));
    }
}

fn bash() -> Option<PathBuf> {
    ["/bin/bash", "/usr/bin/bash"]
        .into_iter()
        .map(PathBuf::from)
        .find(|p| p.is_file())
}

fn start(rt: &tokio::runtime::Runtime, keep: &Path, home: &Path) -> std::sync::Arc<Engine> {
    let sid = "term:1".parse().unwrap();
    Engine::activity_shell(rt.handle(), &sid, keep.to_path_buf(), 1, home, (24, 100)).unwrap()
}

#[test]
fn bash_history_scrollback_and_folder_survive_a_restart() {
    let Some(sh) = bash() else {
        eprintln!("no bash: skipped");
        return;
    };
    let base = std::env::temp_dir().join(format!("neil-term-persist-{}", std::process::id()));
    let (home, data) = (base.join("home"), base.join("data"));
    let work = home.join("work dir");
    std::fs::create_dir_all(&work).unwrap();
    // SAFETY: the only test of this binary; set before any thread reads the environment.
    unsafe {
        std::env::set_var("SHELL", &sh);
        std::env::set_var("HOME", &home);
    }
    let rt = tokio::runtime::Builder::new_multi_thread()
        .worker_threads(2)
        .enable_all()
        .build()
        .unwrap();
    let keep = persist::dir(&data, 1);

    let e = start(&rt, &keep, &home);
    e.write(b"echo neil-hist-test\r".to_vec());
    e.write(format!("cd '{}'\r", work.display()).into_bytes());
    e.write(b"exit\r".to_vec());
    wait("the shell to end", || e.frame(0).is_some_and(|f| f.ended));
    wait("the scrollback file", || keep.join("scrollback").is_file());
    let hist = std::fs::read_to_string(keep.join("history")).unwrap();
    assert!(hist.contains("echo neil-hist-test"), "history: {hist:?}");
    let sb = std::fs::read_to_string(keep.join("scrollback")).unwrap();
    assert!(sb.contains("neil-hist-test"), "scrollback: {sb:?}");
    assert_eq!(persist::load(&keep).cwd.as_deref(), Some(work.as_path()));

    let e = start(&rt, &keep, &home);
    wait("the restored scrollback", || {
        e.tail(200).contains("restored from")
    });
    e.write(
        b"history | grep -q '^ *[0-9]* *echo neil-hist-test$' && echo HIT-$((40+2))\r".to_vec(),
    );
    e.write(b"echo AT=$(pwd)\r".to_vec());
    wait("history | grep in the new shell", || {
        let t = e.tail(200);
        t.contains("HIT-42") && t.contains(&format!("AT={}", work.display()))
    });
    // Quit: saved once, at the stop, never again when the output ends.
    e.stop();
    assert!(
        std::fs::read_to_string(keep.join("scrollback"))
            .unwrap()
            .contains("HIT-42")
    );
    // Activity deleted: its folder goes, and nothing writes it again.
    assert_eq!(persist::prune(&data, &[]), 1);
    std::thread::sleep(Duration::from_millis(500));
    assert!(!keep.exists());
    std::fs::remove_dir_all(&base).ok();
}
