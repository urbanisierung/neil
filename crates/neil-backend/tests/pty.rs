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
