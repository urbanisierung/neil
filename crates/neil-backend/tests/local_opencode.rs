#![cfg(unix)]
//! Local `opencode` sessions against a fake `opencode` script, and fleet routing by agent.
use neil_backend::*;
use neil_core::{
    Agent, Location, PermissionMode,
    ids::{EnvId, SessionId},
};
use std::{os::unix::fs::PermissionsExt, path::Path, sync::Arc, time::Duration};

fn spec(bin: &str, prompt: &str, cwd: &Path) -> SpawnSpec {
    SpawnSpec {
        session_id: SessionId::new(),
        env: "default".parse::<EnvId>().unwrap(),
        cloud_env_id: "env_abc".into(),
        prompt: prompt.into(),
        cwd: Some(cwd.to_path_buf()),
        size: PtySize { rows: 24, cols: 80 },
        agent_bin: bin.into(),
        agent: Agent::Opencode,
        profile: "default".into(),
        profile_env: vec![],
        extra: LaunchExtras::default(),
        location: Location::Local,
        permission_mode: PermissionMode::Default,
        granted_env: vec![],
    }
}

fn script(dir: &Path, body: &str) -> String {
    let bin = dir.join("opencode");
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
fn command_has_no_claude_flags_and_drops_claude_env() {
    let d = tempfile::tempdir().unwrap();
    let mut s = spec("opencode", "SECRET-PROMPT", d.path());
    s.permission_mode = PermissionMode::AcceptEdits;
    s.profile_env = vec![
        ("CLAUDE_CONFIG_DIR".into(), "/p/work".into()),
        ("HOME".into(), "/p/home".into()),
    ];
    let inherited = vec![
        ("PATH".to_string(), "/usr/bin".to_string()),
        ("ANTHROPIC_API_KEY".to_string(), "sk".to_string()),
    ];
    let c = LocalOpencodeBackend::command_with_env(&s, inherited).unwrap();
    assert_eq!(c.program, "opencode");
    assert!(c.args.is_empty(), "{:?}", c.args);
    assert!(!format!("{c:?}").contains("SECRET-PROMPT"));
    let keys: Vec<&str> = c.env.iter().map(|(k, _)| k.as_str()).collect();
    assert!(keys.contains(&"PATH") && keys.contains(&"NEIL_SESSION_ID"));
    assert!(c.env.contains(&("HOME".into(), "/p/home".into())));
    for k in ["CLAUDE_CONFIG_DIR", "ANTHROPIC_API_KEY"] {
        assert!(!keys.contains(&k), "{k}");
    }
}

#[test]
fn refuses_what_it_cannot_honour() {
    let d = tempfile::tempdir().unwrap();
    let mut s = spec("opencode", "", d.path());
    s.permission_mode = PermissionMode::Plan;
    // plan is warned about, not refused (docs/OPENCODE.md)
    assert!(LocalOpencodeBackend::command_with_env(&s, vec![]).is_ok());
    let mut s = spec("opencode", "", d.path());
    s.extra.args = vec!["--mcp-config".into()];
    assert!(LocalOpencodeBackend::command_with_env(&s, vec![]).is_err());
    let mut s = spec("opencode", "", d.path());
    s.location = Location::Cloud;
    assert!(matches!(
        LocalOpencodeBackend::command_with_env(&s, vec![]),
        Err(BackendError::NotSupported(_))
    ));
    let mut s = spec("claude", "", d.path());
    s.agent = Agent::Claude;
    assert!(LocalOpencodeBackend::command_with_env(&s, vec![]).is_err());
}

#[tokio::test]
async fn spawn_runs_fake_opencode_in_cwd_with_prompt_flag() {
    let bin_dir = tempfile::tempdir().unwrap();
    let work = tempfile::tempdir().unwrap();
    let bin = script(
        bin_dir.path(),
        "echo \"pwd=$(pwd -P) cfg=${CLAUDE_CONFIG_DIR:-none}\"\nfor a in \"$@\"; do printf '[%s]' \"$a\"; done\necho\nif read -r -t 1 p; then echo \"stdin=$p\"; else echo nostdin; fi\n",
    );
    let b = LocalOpencodeBackend::new();
    let mut sp = spec(&bin, "fix the build\nand test", work.path());
    sp.profile_env = vec![("CLAUDE_CONFIG_DIR".into(), "/p/work".into())];
    let mut s = b.spawn(sp).await.unwrap();
    let acc = until(&mut s, "stdin").await;
    let canon = std::fs::canonicalize(work.path()).unwrap();
    assert!(
        acc.contains(&format!("pwd={} cfg=none", canon.display())),
        "{acc:?}"
    );
    assert!(
        acc.replace("\r\n", "\n")
            .contains("[--prompt][fix the build\nand test]"),
        "{acc:?}"
    );
    assert!(acc.contains("nostdin"), "{acc:?}");
}

#[tokio::test]
async fn fleet_routes_by_agent_and_refuses_cloud_opencode() {
    let cloud = FakeBackend::new(vec![]);
    let local = FakeBackend::new(vec![]);
    let oc = FakeBackend::new(vec![]);
    let d = tempfile::tempdir().unwrap();
    // Without an opencode backend: refused, nothing spawned.
    let bare = FleetBackend::new(Arc::new(cloud.clone()), Arc::new(local.clone()));
    assert!(matches!(
        bare.spawn(spec("x", "", d.path())).await,
        Err(BackendError::NotSupported(_))
    ));
    let f = FleetBackend::new(Arc::new(cloud.clone()), Arc::new(local.clone()))
        .with_opencode(Arc::new(oc.clone()));
    let o = spec("x", "", d.path());
    let oid = o.session_id.clone();
    f.spawn(o).await.unwrap();
    let mut c = spec("x", "", d.path());
    c.agent = Agent::Claude;
    f.spawn(c).await.unwrap();
    let mut bad = spec("x", "", d.path());
    bad.location = Location::Cloud;
    assert!(matches!(
        f.spawn(bad).await,
        Err(BackendError::NotSupported(_))
    ));
    assert_eq!(oc.spawned().len(), 1);
    assert_eq!(local.spawned().len(), 1);
    assert!(cloud.spawned().is_empty());
    f.send_input(&oid, b"y").await.unwrap();
    assert_eq!(oc.inputs(&oid), vec![b"y".to_vec()]);
}
