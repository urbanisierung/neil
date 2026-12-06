#![cfg(unix)]
//! Local `claude` sessions against a fake `claude` script.
use neil_backend::*;
use neil_core::{
    Location, PermissionMode,
    ids::{EnvId, SessionId},
};
use std::{os::unix::fs::PermissionsExt, path::Path, time::Duration};

fn spec(bin: &str, prompt: &str, cwd: &Path) -> SpawnSpec {
    SpawnSpec {
        session_id: SessionId::new(),
        env: "default".parse::<EnvId>().unwrap(),
        cloud_env_id: "env_abc".into(),
        prompt: prompt.into(),
        cwd: Some(cwd.to_path_buf()),
        size: PtySize { rows: 24, cols: 80 },
        agent_bin: bin.into(),
        agent: neil_core::Agent::Claude,
        profile: "default".into(),
        profile_env: vec![],
        extra: LaunchExtras::default(),
        location: Location::Local,
        permission_mode: PermissionMode::Default,
        granted_env: vec![],
    }
}

fn script(dir: &Path, body: &str) -> String {
    let bin = dir.join("fake-claude");
    std::fs::write(&bin, format!("#!/bin/bash\n{body}")).unwrap();
    std::fs::set_permissions(&bin, std::fs::Permissions::from_mode(0o755)).unwrap();
    bin.to_str().unwrap().to_string()
}

async fn until(s: &mut SpawnedSession, needle: &str) -> String {
    let mut acc = String::new();
    let _ = tokio::time::timeout(Duration::from_secs(10), async {
        while !acc.contains(needle) {
            match s.output.recv().await {
                Some(x) => acc.push_str(&String::from_utf8_lossy(&x)),
                None => break,
            }
        }
    })
    .await;
    acc
}

#[test]
fn command_is_local_with_permission_mode_and_no_skip() {
    let d = tempfile::tempdir().unwrap();
    let mut s = spec("claude", "SECRET-PROMPT", d.path());
    s.permission_mode = PermissionMode::AcceptEdits;
    let c = LocalClaudeBackend::command_with_env(&s, vec![]).unwrap();
    assert_eq!(c.args, vec!["--permission-mode", "acceptEdits"]);
    assert!(!c.args.iter().any(|a| a == "--cloud"));
    assert!(!format!("{c:?}").contains("SECRET-PROMPT"));
    assert!(!format!("{c:?}").contains("dangerously"));
    for bad in LOCAL_FORBIDDEN_ARGS {
        let mut s = spec("claude", "", d.path());
        s.extra.args = vec![bad.to_string()];
        assert!(matches!(
            LocalClaudeBackend::command_with_env(&s, vec![]),
            Err(BackendError::Spawn(_))
        ));
    }
}

#[test]
fn env_is_allowlist_plus_granted_never_login() {
    let d = tempfile::tempdir().unwrap();
    let mut s = spec("claude", "", d.path());
    s.granted_env = vec!["GOPATH".into(), "ANTHROPIC_API_KEY".into()];
    s.profile_env = vec![("CLAUDE_CONFIG_DIR".into(), "/p/work".into())];
    let inherited = vec![
        ("PATH".to_string(), "/usr/bin".to_string()),
        ("GOPATH".to_string(), "/go".to_string()),
        ("AWS_SECRET_ACCESS_KEY".to_string(), "aws".to_string()),
        ("ANTHROPIC_API_KEY".to_string(), "sk".to_string()),
        ("CLAUDE_CONFIG_DIR".to_string(), "/me/.claude".to_string()),
        ("GH_TOKEN".to_string(), "gh".to_string()),
    ];
    let c = LocalClaudeBackend::command_with_env(&s, inherited).unwrap();
    let keys: Vec<&str> = c.env.iter().map(|(k, _)| k.as_str()).collect();
    assert!(
        keys.contains(&"PATH") && keys.contains(&"GOPATH"),
        "{keys:?}"
    );
    for k in ["AWS_SECRET_ACCESS_KEY", "ANTHROPIC_API_KEY", "GH_TOKEN"] {
        assert!(!keys.contains(&k), "{k}");
    }
    assert!(
        c.env
            .contains(&("CLAUDE_CONFIG_DIR".into(), "/p/work".into()))
    );
    assert!(!c.env.iter().any(|(_, v)| v == "/me/.claude"));
}

#[tokio::test]
async fn spawn_runs_in_cwd_with_prompt_as_first_argument() {
    let bin_dir = tempfile::tempdir().unwrap();
    let work = tempfile::tempdir().unwrap();
    let bin = script(
        bin_dir.path(),
        "echo \"pwd=$(pwd -P)\"\nfor a in \"$@\"; do printf '[%s]' \"$a\"; done\necho\nif read -r -t 1 p; then echo \"stdin=$p\"; else echo nostdin; fi\n",
    );
    let b = LocalClaudeBackend::new();
    let mut sp = spec(&bin, "## task\nrun make", work.path());
    sp.extra.args = vec!["--add-dir".into(), "/a".into()];
    let mut s = b.spawn(sp).await.unwrap();
    let acc = until(&mut s, "stdin").await;
    let canon = std::fs::canonicalize(work.path()).unwrap();
    assert!(acc.contains(&format!("pwd={}", canon.display())), "{acc}");
    // First, so a tool flag taking several values cannot swallow it; nothing typed.
    assert!(
        acc.replace("\r\n", "\n")
            .contains("[## task\nrun make][--permission-mode][default][--add-dir][/a]"),
        "{acc}"
    );
    assert!(acc.contains("nostdin"), "{acc}");
}

#[tokio::test]
async fn paste_waits_for_bracketed_paste_mode() {
    // The fallback for a Windows .cmd shim: nothing is typed before the agent enables
    // bracketed paste (DECSET 2004); then the prompt arrives as one paste.
    let bin_dir = tempfile::tempdir().unwrap();
    let bin = script(
        bin_dir.path(),
        "stty -echo\nif read -r -t 1 p; then echo \"early=$p\"; else echo noearly; fi\nprintf '\\033[?2004h'\nread -r p\necho \"got=$p|end\"\n",
    );
    let host = PtyHost::new();
    let id = SessionId::new();
    let mut cmd = portable_pty::CommandBuilder::new("/bin/bash");
    cmd.arg(&bin);
    let mut s = host
        .spawn_command_paste(
            &id,
            cmd,
            PtySize { rows: 24, cols: 80 },
            Some(prompt_bytes("hi there").unwrap()),
        )
        .unwrap();
    let acc = until(&mut s, "|end").await;
    assert!(acc.contains("noearly"), "{acc:?}");
    assert!(
        acc.contains("got=\x1b[200~hi there\x1b[201~|end"),
        "{acc:?}"
    );
}

#[tokio::test]
async fn missing_binary_and_missing_dir_are_clear_errors() {
    let work = tempfile::tempdir().unwrap();
    let b = LocalClaudeBackend::new();
    match b.spawn(spec("/nonexistent/claude", "", work.path())).await {
        Err(BackendError::Spawn(m)) => assert!(m.contains("not found"), "{m}"),
        _ => panic!("expected spawn error"),
    }
    let mut sp = spec("/bin/true", "", work.path());
    sp.cwd = None;
    assert!(matches!(b.spawn(sp).await, Err(BackendError::Spawn(_))));
}

#[tokio::test]
async fn refuses_control_chars_and_reserved_extras() {
    let work = tempfile::tempdir().unwrap();
    let b = LocalClaudeBackend::new();
    assert!(matches!(
        b.spawn(spec("/bin/true", "x\x1b[201~\r!rm", work.path()))
            .await,
        Err(BackendError::Spawn(_))
    ));
    let mut sp = spec("/bin/true", "", work.path());
    sp.extra.env = vec![(
        "ANTHROPIC_API_KEY".into(),
        zeroize::Zeroizing::new("x".into()),
    )];
    assert!(matches!(b.spawn(sp).await, Err(BackendError::Spawn(_))));
}

fn alive(pid: u32) -> bool {
    std::process::Command::new("kill")
        .args(["-0", &pid.to_string()])
        .status()
        .is_ok_and(|s| s.success())
}

#[tokio::test]
async fn terminate_kills_the_process_tree() {
    let bin_dir = tempfile::tempdir().unwrap();
    let work = tempfile::tempdir().unwrap();
    // A "dev server" in the background that ignores SIGHUP, like a tool the agent started.
    let pidfile = work.path().join("child.pid");
    let bin = script(
        bin_dir.path(),
        &format!(
            "trap '' HUP\n(trap '' HUP TERM; sleep 300) &\necho $! > '{}'\necho started\nsleep 300\n",
            pidfile.display()
        ),
    );
    let b = LocalClaudeBackend::new();
    let sp = spec(&bin, "", work.path());
    let id = sp.session_id.clone();
    let mut s = b.spawn(sp).await.unwrap();
    until(&mut s, "started").await;
    let child: u32 = std::fs::read_to_string(&pidfile)
        .unwrap()
        .trim()
        .parse()
        .unwrap();
    assert!(alive(child));
    b.terminate(&id).await.unwrap();
    let ok = tokio::time::timeout(Duration::from_secs(8), async {
        while alive(child) {
            tokio::time::sleep(Duration::from_millis(100)).await;
        }
    })
    .await;
    assert!(ok.is_ok(), "background child {child} survived stop");
}

#[tokio::test]
async fn fleet_routes_by_location() {
    let cloud = FakeBackend::new(vec![]);
    let local = FakeBackend::new(vec![]);
    let f = FleetBackend::new(
        std::sync::Arc::new(cloud.clone()),
        std::sync::Arc::new(local.clone()),
    );
    let d = tempfile::tempdir().unwrap();
    let l = spec("x", "", d.path());
    let mut c = spec("x", "", d.path());
    c.location = Location::Cloud;
    let (lid, cid) = (l.session_id.clone(), c.session_id.clone());
    f.spawn(l).await.unwrap();
    f.spawn(c).await.unwrap();
    assert_eq!(local.spawned().len(), 1);
    assert_eq!(cloud.spawned().len(), 1);
    f.send_input(&lid, b"y").await.unwrap();
    assert_eq!(local.inputs(&lid), vec![b"y".to_vec()]);
    assert!(cloud.inputs(&lid).is_empty());
    f.terminate(&cid).await.unwrap();
    assert!(matches!(
        f.send_input(&cid, b"z").await,
        Err(BackendError::NotFound(_))
    ));
}
