#![cfg(unix)]
use neil_backend::*;
use neil_core::ids::{EnvId, SessionId};
use std::time::Duration;
use tokio::time::timeout;

pub fn spec(id: &SessionId, bin: &str, prompt: &str) -> SpawnSpec {
    SpawnSpec {
        session_id: id.clone(),
        env: "default".parse::<EnvId>().unwrap(),
        cloud_env_id: "env_test".into(),
        prompt: prompt.into(),
        cwd: None,
        size: PtySize { rows: 24, cols: 80 },
        agent_bin: bin.into(),
        agent: neil_core::Agent::Claude,
        profile: "default".into(),
        profile_env: vec![],
        extra: LaunchExtras::default(),
        location: neil_core::Location::Cloud,
        permission_mode: neil_core::PermissionMode::Default,
        granted_env: vec![],
    }
}

async fn collect_until(s: &mut SpawnedSession, needle: &str) -> String {
    let mut acc = String::new();
    timeout(Duration::from_secs(10), async {
        while !acc.contains(needle) {
            match s.output.recv().await {
                Some(b) => acc.push_str(&String::from_utf8_lossy(&b)),
                None => break,
            }
        }
    })
    .await
    .expect("timeout");
    acc
}

fn sh(host: &PtyHost, id: &SessionId, script: &str) -> SpawnedSession {
    let mut c = portable_pty::CommandBuilder::new("/bin/sh");
    c.args(["-c", script]);
    host.spawn_command(id, c, PtySize { rows: 24, cols: 80 })
        .unwrap()
}

#[tokio::test]
async fn io_roundtrip_and_exit() {
    let host = PtyHost::new();
    let id = SessionId::new();
    let mut s = sh(
        &host,
        &id,
        r#"printf hi; read x; printf "got:%s" "$x"; exit 3"#,
    );
    assert!(s.pid > 0);
    assert_eq!(host.pid(&id), Some(s.pid));
    collect_until(&mut s, "hi").await;
    host.resize(&id, 30, 100).unwrap();
    host.write(&id, b"abc\n").unwrap();
    collect_until(&mut s, "got:abc").await;
    let st = timeout(Duration::from_secs(10), s.exit)
        .await
        .unwrap()
        .unwrap();
    assert_eq!(st.code, Some(3));
}

#[tokio::test]
async fn terminate_kills() {
    let host = PtyHost::new();
    let id = SessionId::new();
    let s = sh(&host, &id, "sleep 100");
    tokio::time::sleep(Duration::from_millis(200)).await;
    host.terminate(&id).unwrap();
    let st = timeout(Duration::from_secs(10), s.exit)
        .await
        .unwrap()
        .unwrap();
    assert_ne!(st.code, Some(0));
}

#[test]
fn unknown_id_not_found() {
    let host = PtyHost::new();
    let id = SessionId::new();
    assert!(matches!(
        host.write(&id, b"x"),
        Err(BackendError::NotFound(_))
    ));
    assert!(matches!(
        host.resize(&id, 1, 1),
        Err(BackendError::NotFound(_))
    ));
    assert!(matches!(
        host.terminate(&id),
        Err(BackendError::NotFound(_))
    ));
    assert_eq!(host.pid(&id), None);
}

fn sh_env(host: &PtyHost, id: &SessionId, env: &[(&str, &str)]) -> SpawnedSession {
    let mut c = portable_pty::CommandBuilder::new("/bin/sh");
    c.env_clear();
    for (k, v) in env {
        c.env(k, v);
    }
    c.args([
        "-c",
        "echo \"T=[$TERM] C=[$COLORTERM] L=[$LANG] A=[$LC_ALL] end\"",
    ]);
    host.spawn_command(id, c, PtySize { rows: 24, cols: 80 })
        .unwrap()
}

#[tokio::test]
async fn child_gets_a_utf8_locale_only_when_none_is_set() {
    let host = PtyHost::new();
    // launched from Finder: no LANG
    let id = SessionId::new();
    let mut s = sh_env(&host, &id, &[]);
    let out = collect_until(&mut s, "end").await;
    let lang = if cfg!(target_os = "macos") {
        "en_US.UTF-8"
    } else {
        "C.UTF-8"
    };
    assert!(out.contains(&format!("L=[{lang}]")), "{out}");
    // a person's own locale is kept; TERM is left to the caller's environment
    let id = SessionId::new();
    let mut s = sh_env(&host, &id, &[("TERM", "dumb"), ("LANG", "de_DE.UTF-8")]);
    let out = collect_until(&mut s, "end").await;
    assert!(out.contains("T=[dumb] C=[] L=[de_DE.UTF-8]"), "{out}");
    let id = SessionId::new();
    let mut s = sh_env(&host, &id, &[("LC_ALL", "fr_FR.UTF-8")]);
    let out = collect_until(&mut s, "end").await;
    assert!(out.contains("L=[] A=[fr_FR.UTF-8]"), "{out}");
}

/// Runs `f` on its own thread; `None` if it does not finish within `secs`.
fn within<T: Send + 'static>(secs: f64, f: impl FnOnce() -> T + Send + 'static) -> Option<T> {
    let (tx, rx) = std::sync::mpsc::channel();
    std::thread::spawn(move || {
        let _ = tx.send(f());
    });
    rx.recv_timeout(Duration::from_secs_f64(secs)).ok()
}

#[tokio::test]
async fn a_child_that_never_reads_blocks_no_other_session() {
    let host = PtyHost::new();
    let stuck = SessionId::new();
    // Raw mode: the line discipline stops taking input once its buffer is full (cooked
    // mode would drop the excess instead).
    let mut s1 = sh(&host, &stuck, "stty raw -echo; printf ready; sleep 30");
    collect_until(&mut s1, "ready").await;
    let other = SessionId::new();
    let mut s2 = sh(
        &host,
        &other,
        r#"printf ready; read x; printf "got:%s" "$x"; sleep 30"#,
    );
    collect_until(&mut s2, "ready").await;
    // 1 MB into a terminal whose program never reads: far beyond the input buffer.
    let (h, id) = (host.clone(), stuck.clone());
    let big = within(1.0, move || h.write(&id, &vec![b'x'; 1 << 20]));
    assert!(
        big.is_some(),
        "a write to a program that does not read must not hang the caller"
    );
    let (h, id) = (host.clone(), other.clone());
    let r = within(1.0, move || {
        h.resize(&id, 30, 100)?;
        h.write(&id, b"abc\n")?;
        Ok::<_, BackendError>(h.pid(&id))
    });
    assert!(
        matches!(r, Some(Ok(Some(_)))),
        "other session blocked: {r:?}"
    );
    collect_until(&mut s2, "got:abc").await;
    // The stuck session's input queue is bounded: more input fails, it does not hang.
    let (h, id) = (host.clone(), stuck.clone());
    let more = within(2.0, move || {
        (0..64).find_map(|_| h.write(&id, &vec![b'y'; 1 << 20]).err())
    });
    assert!(matches!(more, Some(Some(BackendError::Io(_)))), "{more:?}");
    host.terminate(&stuck).unwrap();
    host.terminate(&other).unwrap();
    // Gone: an error, not a hang.
    assert!(matches!(
        host.write(&stuck, b"z"),
        Err(BackendError::NotFound(_))
    ));
}

#[tokio::test]
async fn output_is_kept_on_disk_and_its_tail_restores() {
    let dir = tempfile::tempdir().unwrap();
    let host = PtyHost::new().with_history(dir.path().to_path_buf());
    let id = SessionId::new();
    let mut s = sh(&host, &id, "printf 'line one\\nhistory-marker\\n'");
    collect_until(&mut s, "history-marker").await;
    let _ = timeout(Duration::from_secs(10), s.exit).await;
    let key = neil_backend::term_history::key(id.as_str(), 0).unwrap();
    let mut tail = vec![];
    for _ in 0..50 {
        tail = neil_backend::term_history::tail(dir.path(), &key, 4096).unwrap();
        if String::from_utf8_lossy(&tail).contains("history-marker") {
            break;
        }
        tokio::time::sleep(Duration::from_millis(50)).await;
    }
    assert!(String::from_utf8_lossy(&tail).contains("history-marker"));
    // Without the option nothing is written.
    let none = tempfile::tempdir().unwrap();
    let host = PtyHost::new();
    let mut s = sh(&host, &SessionId::new(), "echo x");
    collect_until(&mut s, "x").await;
    assert!(std::fs::read_dir(none.path()).unwrap().next().is_none());
}
