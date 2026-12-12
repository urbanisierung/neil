#![cfg(unix)]
use neil_backend::*;
use neil_core::ids::{EnvId, SessionId};
use std::{os::unix::fs::PermissionsExt, time::Duration};

fn spec(bin: &str, prompt: &str) -> SpawnSpec {
    SpawnSpec {
        session_id: SessionId::new(),
        env: "default".parse::<EnvId>().unwrap(),
        cloud_env_id: "env_abc".into(),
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

#[test]
fn command_for_golden_and_no_prompt_leak() {
    let s = spec("claude", "SECRET-PROMPT");
    let c = CloudCliBackend::command_for(&s);
    assert_eq!(c.program, "claude");
    // the environment goes in as the `remote.defaultEnvironmentId` setting: claude reads no
    // environment variable for it
    assert_eq!(
        c.args,
        vec![
            "--cloud",
            "--settings",
            r#"{"remote":{"defaultEnvironmentId":"env_abc"}}"#
        ]
    );
    assert_eq!(
        c.env,
        vec![
            ("TERM".to_string(), "xterm-256color".to_string()),
            ("COLORTERM".to_string(), "truecolor".to_string()),
            ("NEIL_SESSION_ID".to_string(), s.session_id.to_string()),
        ]
    );
    let all = format!("{c:?}");
    assert!(!all.contains("SECRET-PROMPT"));
}

/// Fake `claude`: prints each argument in brackets, then whether anything was typed.
const ARGV_SCRIPT: &str = "#!/bin/bash\nfor a in \"$@\"; do printf '[%s]' \"$a\"; done\necho\nif read -r -t 1 p; then echo \"stdin=$p\"; else echo nostdin; fi\n";

async fn output_until(s: &mut SpawnedSession, needle: &str) -> String {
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

#[tokio::test]
async fn cloud_task_is_the_argument_of_cloud_and_nothing_is_typed() {
    let dir = tempfile::tempdir().unwrap();
    let bin = dir.path().join("fake-claude");
    std::fs::write(&bin, ARGV_SCRIPT).unwrap();
    std::fs::set_permissions(&bin, std::fs::Permissions::from_mode(0o755)).unwrap();
    let b = CloudCliBackend::new();
    let mut sp = spec(
        bin.to_str().unwrap(),
        "## task\nwhat's the most recent commit? \"quoted\" $HOME `x`",
    );
    sp.extra.args = vec!["--mcp-config".into(), "a.json".into()];
    let mut s = b.spawn(sp).await.unwrap();
    let acc = output_until(&mut s, "stdin").await;
    // `--cloud <task>` first (verbatim, newline kept, no shell expansion), then tool argv
    // with the cloud environment as the `remote.defaultEnvironmentId` setting.
    assert!(
        acc.replace("\r\n", "\n").contains(
            r#"[--cloud][## task
what's the most recent commit? "quoted" $HOME `x`][--mcp-config][a.json][--settings][{"remote":{"defaultEnvironmentId":"env_abc"}}]"#
        ),
        "{acc}"
    );
    assert!(acc.contains("nostdin"), "{acc}");
    assert!(!acc.contains("200~"), "{acc}");
}

#[tokio::test]
async fn cloud_without_a_task_starts_nothing() {
    let dir = tempfile::tempdir().unwrap();
    let marker = dir.path().join("started");
    let bin = dir.path().join("fake-claude");
    std::fs::write(&bin, format!("#!/bin/sh\ntouch {}\n", marker.display())).unwrap();
    std::fs::set_permissions(&bin, std::fs::Permissions::from_mode(0o755)).unwrap();
    for p in ["", "  \n "] {
        let r = CloudCliBackend::new()
            .spawn(spec(bin.to_str().unwrap(), p))
            .await;
        assert!(matches!(r, Err(BackendError::Spawn(_))), "{p:?}");
    }
    std::thread::sleep(Duration::from_millis(200));
    assert!(!marker.exists());
}

#[test]
fn prompt_arg_rules() {
    assert_eq!(prompt_arg("a\n\tb").unwrap(), "a\n\tb");
    assert_eq!(prompt_arg("--help me").unwrap(), " --help me");
    assert!(prompt_arg("").is_err());
    assert!(prompt_arg("a\x1b[201~").is_err());
    assert!(prompt_arg(&"x".repeat(MAX_PROMPT_ARG)).is_ok());
    assert!(prompt_arg(&"x".repeat(MAX_PROMPT_ARG + 1)).is_err());
}

#[tokio::test]
async fn missing_binary_is_spawn_error() {
    let b = CloudCliBackend::new();
    assert!(matches!(
        b.spawn(spec("/nonexistent/claude", "t")).await,
        Err(BackendError::Spawn(_))
    ));
}

#[tokio::test]
async fn fake_backend() {
    let f = FakeBackend::new(vec![b"hello".to_vec()]);
    let sp = spec("x", "p0");
    let id = sp.session_id.clone();
    let mut s = f.spawn(sp).await.unwrap();
    assert_eq!(&s.output.recv().await.unwrap()[..], b"hello");
    assert_eq!(f.pid(&id), Some(s.pid));
    f.send_input(&id, b"y").await.unwrap();
    assert_eq!(f.inputs(&id), vec![b"p0".to_vec(), b"y".to_vec()]);
    f.resize(&id, 5, 6).await.unwrap();
    assert_eq!(f.size(&id), Some((5, 6)));
    f.terminate(&id).await.unwrap();
    assert_eq!(s.exit.await.unwrap().code, Some(143));
    assert!(matches!(
        f.send_input(&id, b"z").await,
        Err(BackendError::NotFound(_))
    ));
}

#[tokio::test]
async fn direct_api_not_supported() {
    let d = DirectApiBackend;
    assert!(matches!(
        d.spawn(spec("x", "")).await,
        Err(BackendError::NotSupported(_))
    ));
    let id = SessionId::new();
    assert!(matches!(
        d.terminate(&id).await,
        Err(BackendError::NotSupported(_))
    ));
    assert_eq!(d.pid(&id), None);
}

#[test]
fn profile_env_replaces_inherited_login() {
    let mut s = spec("claude", "");
    s.profile = "work".into();
    s.profile_env = vec![
        ("CLAUDE_CONFIG_DIR".into(), "/home/me/.claude-work".into()),
        ("HOME".into(), "/home/work".into()),
    ];
    let inherited = vec![
        ("PATH".to_string(), "/usr/bin".to_string()),
        ("HOME".to_string(), "/home/me".to_string()),
        (
            "CLAUDE_CONFIG_DIR".to_string(),
            "/home/me/.claude-personal".to_string(),
        ),
        ("ANTHROPIC_API_KEY".to_string(), "sk-other".to_string()),
        (
            "CLAUDE_CODE_REMOTE_ENVIRONMENT_ID".to_string(),
            "env_other".to_string(),
        ),
    ];
    let c = CloudCliBackend::command_with_env(&s, inherited);
    let all = |k: &str| {
        c.env
            .iter()
            .filter(|(a, _)| a == k)
            .map(|(_, v)| v.as_str())
            .collect::<Vec<_>>()
    };
    assert_eq!(all("CLAUDE_CONFIG_DIR"), vec!["/home/me/.claude-work"]);
    assert_eq!(all("HOME"), vec!["/home/work"]);
    assert!(all("CLAUDE_CODE_REMOTE_ENVIRONMENT_ID").is_empty());
    assert_eq!(all("PATH"), vec!["/usr/bin"]);
    assert!(all("ANTHROPIC_API_KEY").is_empty());
}

#[tokio::test]
async fn spawned_process_sees_its_profile_config_dir() {
    let dir = tempfile::tempdir().unwrap();
    let bin = dir.path().join("fake-claude");
    std::fs::write(
        &bin,
        "#!/bin/sh\necho \"cfg=[$CLAUDE_CONFIG_DIR] prof=[$NEIL_SESSION_ID]\"\nread p\n",
    )
    .unwrap();
    std::fs::set_permissions(&bin, std::fs::Permissions::from_mode(0o755)).unwrap();
    let mut sp = spec(bin.to_str().unwrap(), "x");
    sp.profile_env = vec![("CLAUDE_CONFIG_DIR".into(), "/p/work".into())];
    let mut s = CloudCliBackend::new().spawn(sp).await.unwrap();
    let mut acc = String::new();
    tokio::time::timeout(Duration::from_secs(10), async {
        while !acc.contains("prof=[") {
            match s.output.recv().await {
                Some(x) => acc.push_str(&String::from_utf8_lossy(&x)),
                None => break,
            }
        }
    })
    .await
    .unwrap();
    assert!(acc.contains("cfg=[/p/work]"), "{acc}");
}

#[tokio::test]
async fn extras_reach_child_and_stay_out_of_debug() {
    let dir = tempfile::tempdir().unwrap();
    let bin = dir.path().join("fake-claude");
    std::fs::write(
        &bin,
        "#!/bin/sh\necho \"tok=$TOOL_TOKEN args=$*\"\nsleep 1\n",
    )
    .unwrap();
    std::fs::set_permissions(&bin, std::fs::Permissions::from_mode(0o755)).unwrap();
    let mut sp = spec(bin.to_str().unwrap(), "t");
    sp.cloud_env_id = String::new();
    sp.extra = LaunchExtras {
        args: vec!["--settings".into(), "{}".into()],
        env: vec![("TOOL_TOKEN".into(), zeroize::Zeroizing::new("v4lue".into()))],
        ..Default::default()
    };
    let cl = CloudCliBackend::command_for(&sp);
    assert_eq!(cl.args, vec!["--cloud", "--settings", "{}"]);
    assert!(!format!("{cl:?}{sp:?}").contains("v4lue"));
    let mut s = CloudCliBackend::new().spawn(sp).await.unwrap();
    let mut acc = String::new();
    tokio::time::timeout(Duration::from_secs(10), async {
        while !acc.contains("args=") {
            match s.output.recv().await {
                Some(x) => acc.push_str(&String::from_utf8_lossy(&x)),
                None => break,
            }
        }
    })
    .await
    .unwrap();
    assert!(
        acc.contains("tok=v4lue args=--cloud t --settings {}"),
        "{acc}"
    );
}

#[tokio::test]
async fn extra_env_cannot_override_the_profile_login() {
    for k in [
        "CLAUDE_CONFIG_DIR",
        "ANTHROPIC_API_KEY",
        "HOME",
        "NEIL_SESSION_ID",
    ] {
        let mut sp = spec("/bin/true", "");
        sp.extra.env = vec![(k.to_string(), zeroize::Zeroizing::new("x".to_string()))];
        assert!(
            matches!(
                CloudCliBackend::new().spawn(sp).await,
                Err(BackendError::Spawn(_))
            ),
            "{k}"
        );
    }
}

#[test]
fn prompt_is_one_bracketed_paste_and_refuses_controls() {
    assert_eq!(
        prompt_bytes("line one\n\tline two").unwrap(),
        b"\x1b[200~line one\n\tline two\x1b[201~\r".to_vec()
    );
    for bad in [
        "a\x1b[201~\r!rm -rf ~",
        "a\rb",
        "a\x03",
        "a\x7f",
        "a\u{9b}31m",
        "a\x1b",
        "\0",
    ] {
        assert!(!prompt_text_ok(bad), "{bad:?}");
        assert!(
            matches!(prompt_bytes(bad), Err(BackendError::Spawn(_))),
            "{bad:?}"
        );
    }
    assert!(prompt_text_ok("é ünïcode ok\n"));
}

#[tokio::test]
async fn spawn_refuses_prompt_with_escape_or_cr_and_starts_nothing() {
    let dir = tempfile::tempdir().unwrap();
    let marker = dir.path().join("started");
    let bin = dir.path().join("fake-claude");
    std::fs::write(
        &bin,
        format!("#!/bin/sh\ntouch '{}'\nread p\n", marker.display()),
    )
    .unwrap();
    std::fs::set_permissions(&bin, std::fs::Permissions::from_mode(0o755)).unwrap();
    let b = CloudCliBackend::new();
    for bad in ["task\x1b[201~\r!true\r", "task\rsubmit early"] {
        let sp = spec(bin.to_str().unwrap(), bad);
        let id = sp.session_id.clone();
        assert!(matches!(b.spawn(sp).await, Err(BackendError::Spawn(_))));
        assert_eq!(b.pid(&id), None);
    }
    tokio::time::sleep(Duration::from_millis(200)).await;
    assert!(!marker.exists(), "nothing was started");
}

#[test]
fn cloud_env_id_merges_into_the_one_settings_object() {
    let mut s = spec("claude", "");
    s.extra.args = vec![
        "--settings".into(),
        r#"{"permissions":{"allow":["mcp__neil"]},"remote":{"x":1}}"#.into(),
        "--append-system-prompt".into(),
        "note".into(),
    ];
    let c = CloudCliBackend::command_for(&s);
    assert_eq!(c.args.iter().filter(|a| *a == "--settings").count(), 1);
    assert_eq!(c.args[0], "--cloud");
    assert_eq!(c.args[1], "--settings");
    let v: serde_json::Value = serde_json::from_str(&c.args[2]).unwrap();
    assert_eq!(
        v,
        serde_json::json!({
            "permissions": {"allow": ["mcp__neil"]},
            "remote": {"defaultEnvironmentId": "env_abc", "x": 1}
        })
    );
    assert_eq!(&c.args[3..], ["--append-system-prompt", "note"]);
}

#[test]
fn self_hosted_pool_id_uses_the_same_setting_not_environment_flag() {
    // claude trusts a `ccpool_` default from flag settings and maps it to the pool; the
    // `--environment` flag would refuse `--cloud <session>` and so is never used.
    let mut s = spec("claude", "");
    s.cloud_env_id = "ccpool_123".into();
    let c = CloudCliBackend::command_for(&s);
    assert_eq!(
        c.args,
        vec![
            "--cloud",
            "--settings",
            r#"{"remote":{"defaultEnvironmentId":"ccpool_123"}}"#
        ]
    );
    assert!(!c.args.iter().any(|a| a == "--environment"));
}

#[test]
fn empty_cloud_env_id_adds_no_settings() {
    let mut s = spec("claude", "");
    s.cloud_env_id = String::new();
    assert_eq!(CloudCliBackend::command_for(&s).args, vec!["--cloud"]);
}

#[test]
fn env_id_is_json_escaped() {
    let mut s = spec("claude", "");
    s.cloud_env_id = r#"env_"},"x":{"#.into();
    let c = CloudCliBackend::command_for(&s);
    assert_eq!(
        c.args[2],
        r#"{"remote":{"defaultEnvironmentId":"env_\"},\"x\":{"}}"#
    );
}

#[tokio::test]
async fn settings_file_with_cloud_env_id_is_refused() {
    // a settings *file* cannot be merged; two `--settings` flags would drop one of them
    let mut s = spec("/bin/true", "t");
    s.extra.args = vec!["--settings".into(), "/some/file.json".into()];
    assert!(matches!(
        CloudCliBackend::new().spawn(s).await,
        Err(BackendError::Spawn(_))
    ));
}
