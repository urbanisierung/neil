#![cfg(unix)]
//! Table agents (codex, gemini, aider) against fake programs: argv from the table, the
//! prompt where the table says, resume argv, fleet routing. No real agent CLI is needed.
use neil_backend::*;
use neil_core::agents::PromptAt;
use neil_core::{
    Agent, Location, PermissionMode,
    ids::{EnvId, SessionId},
};
use std::{os::unix::fs::PermissionsExt, path::Path, sync::Arc, time::Duration};

fn spec(
    agent: Agent,
    bin: &str,
    prompt: &str,
    cwd: &Path,
    launch: Option<AgentLaunch>,
) -> SpawnSpec {
    SpawnSpec {
        session_id: SessionId::new(),
        env: "default".parse::<EnvId>().unwrap(),
        cloud_env_id: String::new(),
        prompt: prompt.into(),
        cwd: Some(cwd.to_path_buf()),
        size: PtySize { rows: 24, cols: 80 },
        agent_bin: bin.into(),
        agent,
        profile: "default".into(),
        profile_env: vec![],
        extra: LaunchExtras {
            agent: launch,
            ..Default::default()
        },
        location: Location::Local,
        permission_mode: PermissionMode::Default,
        granted_env: vec![],
    }
}

fn launch(a: Agent, resume: bool) -> Option<AgentLaunch> {
    let t = neil_core::agents::builtin(a).unwrap();
    Some(AgentLaunch {
        args: if resume { t.resume } else { t.args },
        prompt: if resume { PromptAt::None } else { t.prompt },
    })
}

/// A fake agent: prints its folder and argv, then (if `-t`) a line typed into it.
fn fake(dir: &Path, name: &str) -> String {
    let bin = dir.join(name);
    std::fs::write(
        &bin,
        "#!/bin/bash\necho \"pwd=$(pwd -P) cfg=${CLAUDE_CONFIG_DIR:-none}\"\nfor a in \"$@\"; do printf '[%s]' \"$a\"; done\necho\nprintf '\\033[?2004h'\nif read -r -t 3 p; then echo \"typed=$p\"; else echo notyped; fi\n",
    )
    .unwrap();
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
    acc.replace("\r\n", "\n")
}

async fn run(a: Agent, prompt: &str, resume: bool) -> String {
    let bins = tempfile::tempdir().unwrap();
    let work = tempfile::tempdir().unwrap();
    let bin = fake(bins.path(), a.as_str());
    let mut sp = spec(a, &bin, prompt, work.path(), launch(a, resume));
    sp.profile_env = vec![("CLAUDE_CONFIG_DIR".into(), "/p/work".into())];
    let mut s = LocalAgentBackend::new().spawn(sp).await.unwrap();
    let acc = until(&mut s, "typed").await;
    let canon = std::fs::canonicalize(work.path()).unwrap();
    assert!(
        acc.contains(&format!("pwd={} cfg=none", canon.display())),
        "{acc:?}"
    );
    acc
}

#[tokio::test]
async fn codex_takes_the_prompt_as_its_last_argument() {
    let acc = run(Agent::Codex, "fix the build", false).await;
    assert!(acc.contains("\n[fix the build]\n"), "{acc:?}");
    assert!(acc.contains("notyped"), "{acc:?}");
}

#[tokio::test]
async fn gemini_takes_the_prompt_after_dash_i() {
    let acc = run(Agent::Gemini, "fix the build", false).await;
    assert!(acc.contains("[-i][fix the build]"), "{acc:?}");
}

#[tokio::test]
async fn aider_gets_the_prompt_typed_not_as_an_argument() {
    let acc = run(Agent::Aider, "fix the build", false).await;
    assert!(!acc.contains("[fix the build]"), "{acc:?}");
    assert!(
        acc.contains("typed=") && acc.contains("fix the build"),
        "{acc:?}"
    );
}

#[tokio::test]
async fn resume_runs_the_resume_argv_without_a_prompt() {
    let acc = run(Agent::Codex, "", true).await;
    assert!(acc.contains("[resume][--last]"), "{acc:?}");
    let acc = run(Agent::Gemini, "", true).await;
    assert!(acc.contains("[--resume][latest]"), "{acc:?}");
    let acc = run(Agent::Aider, "", true).await;
    assert!(acc.contains("[--restore-chat-history]"), "{acc:?}");
}

#[test]
fn command_refuses_tool_argv_claude_and_a_missing_launch() {
    let d = tempfile::tempdir().unwrap();
    let ok = spec(
        Agent::Codex,
        "codex",
        "x",
        d.path(),
        launch(Agent::Codex, false),
    );
    assert!(LocalAgentBackend::command_with_env(&ok, vec![]).is_ok());
    let mut tools = ok.clone();
    tools.extra.args = vec!["--mcp".into()];
    assert!(LocalAgentBackend::command_with_env(&tools, vec![]).is_err());
    let mut claude = ok.clone();
    claude.agent = Agent::Claude;
    assert!(LocalAgentBackend::command_with_env(&claude, vec![]).is_err());
    let none = spec(Agent::Codex, "codex", "x", d.path(), None);
    assert!(LocalAgentBackend::command_with_env(&none, vec![]).is_err());
    let mut cloud = ok.clone();
    cloud.location = Location::Cloud;
    assert!(LocalAgentBackend::command_with_env(&cloud, vec![]).is_err());
}

#[tokio::test]
async fn a_missing_program_is_a_clear_spawn_error() {
    let d = tempfile::tempdir().unwrap();
    let sp = spec(
        Agent::Gemini,
        "/nope/gemini",
        "x",
        d.path(),
        launch(Agent::Gemini, false),
    );
    match LocalAgentBackend::new().spawn(sp).await {
        Err(BackendError::Spawn(m)) => assert!(m.contains("gemini"), "{m}"),
        Err(e) => panic!("{e}"),
        Ok(_) => panic!("spawned a missing program"),
    }
}

#[tokio::test]
async fn fleet_routes_table_agents_and_refuses_them_in_the_cloud() {
    let (cloud, local, oc, table) = (
        FakeBackend::new(vec![]),
        FakeBackend::new(vec![]),
        FakeBackend::new(vec![]),
        FakeBackend::new(vec![]),
    );
    let d = tempfile::tempdir().unwrap();
    let bare = FleetBackend::new(Arc::new(cloud.clone()), Arc::new(local.clone()));
    assert!(matches!(
        bare.spawn(spec(Agent::Codex, "x", "", d.path(), None))
            .await,
        Err(BackendError::NotSupported(_))
    ));
    let f = FleetBackend::new(Arc::new(cloud.clone()), Arc::new(local.clone()))
        .with_opencode(Arc::new(oc.clone()))
        .with_agents(Arc::new(table.clone()));
    let custom: Agent = "goose".parse().unwrap();
    for a in [Agent::Codex, Agent::Gemini, Agent::Aider, custom] {
        f.spawn(spec(a, "x", "", d.path(), None)).await.unwrap();
    }
    let mut c = spec(Agent::Codex, "x", "", d.path(), None);
    c.location = Location::Cloud;
    assert!(matches!(
        f.spawn(c).await,
        Err(BackendError::NotSupported(_))
    ));
    assert_eq!(table.spawned().len(), 4);
    assert!(oc.spawned().is_empty() && local.spawned().is_empty() && cloud.spawned().is_empty());
}
