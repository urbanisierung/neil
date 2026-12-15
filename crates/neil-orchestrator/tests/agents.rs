//! Table agents (codex, gemini, aider, `[[agent]]`) through the orchestrator: the program
//! and argv come from the table, the agent is stored, a lost session resumes with the
//! agent's resume argv. Fake backend only; no real agent CLI.
mod common;
use common::*;
use neil_backend::AgentLaunch;
use neil_core::agents::PromptAt;
use neil_core::{
    Agent, Location,
    config::{Config, load_str},
};
use neil_orchestrator::SpawnRequest;
use neil_storage::{ResumeState, SessionStatus};
use std::sync::Arc;

fn cfg_with(root: &std::path::Path, extra: &str) -> Config {
    let src = format!(
        "{}\n{extra}\n[profiles.work]\nwork_dirs = [{:?}]\n",
        include_str!("../../../examples/neil.toml")
            .replace(
                "default_environment = \"default\"",
                "default_environment = \"default\"\ndefault_profile = \"work\""
            )
            .replace(
                "max_concurrent_sessions = 4",
                "max_concurrent_sessions = 16"
            ),
        root.to_str().unwrap()
    );
    load_str(&src).unwrap()
}

fn req(a: Agent, dir: &std::path::Path) -> SpawnRequest {
    SpawnRequest {
        task: "fix the build".into(),
        location: Some(Location::Local),
        agent: Some(a),
        dir: Some(dir.to_path_buf()),
        ..Default::default()
    }
}

const TABLE: &str = r#"
[[agent]]
name = "codex"
bin = "/opt/codex"
args = ["--sandbox", "workspace-write"]

[[agent]]
name = "goose"
label = "Goose"
prompt = "flag:--text"
resume = ["session", "resume"]
"#;

#[tokio::test]
async fn a_profiles_agent_bin_beats_the_tables_bin() {
    let root = tempfile::tempdir().unwrap();
    let cfg = cfg_with(
        root.path(),
        &format!("{TABLE}\n[profiles.work.agent_bin]\ncodex = \"/opt/work/codex\"\n"),
    );
    let h = harness(cfg, vec![]);
    let id = h.o.spawn(req(Agent::Codex, root.path())).await.unwrap();
    let sp = (h.fake.spawned().into_iter())
        .find(|s| s.session_id == id)
        .unwrap();
    assert_eq!(sp.agent_bin, "/opt/work/codex");
    // another agent keeps the table's / built-in program
    let id = h.o.spawn(req(Agent::Gemini, root.path())).await.unwrap();
    let sp = (h.fake.spawned().into_iter())
        .find(|s| s.session_id == id)
        .unwrap();
    assert_eq!(sp.agent_bin, "gemini");
}

#[tokio::test]
async fn a_table_agent_starts_with_the_tables_program_and_argv() {
    let root = tempfile::tempdir().unwrap();
    let h = harness(cfg_with(root.path(), TABLE), vec![]);
    let id = h.o.spawn(req(Agent::Codex, root.path())).await.unwrap();
    let sp = (h.fake.spawned().into_iter())
        .find(|s| s.session_id == id)
        .unwrap();
    assert_eq!(sp.agent_bin, "/opt/codex");
    assert!(sp.extra.args.is_empty(), "no claude argv");
    assert_eq!(
        sp.extra.agent,
        Some(AgentLaunch {
            args: vec!["--sandbox".into(), "workspace-write".into()],
            prompt: PromptAt::Last,
        })
    );
    assert_eq!(h.db.get_session(&id).unwrap().agent, "codex");
    // an added agent
    let g: Agent = "goose".parse().unwrap();
    let id = h.o.spawn(req(g, root.path())).await.unwrap();
    let sp = (h.fake.spawned().into_iter())
        .find(|s| s.session_id == id)
        .unwrap();
    assert_eq!(sp.agent_bin, "goose");
    assert_eq!(
        sp.extra.agent.unwrap().prompt,
        PromptAt::Flag("--text".into())
    );
    assert_eq!(h.db.get_session(&id).unwrap().agent, "goose");
    // built-in defaults
    let id = h.o.spawn(req(Agent::Gemini, root.path())).await.unwrap();
    let sp = (h.fake.spawned().into_iter())
        .find(|s| s.session_id == id)
        .unwrap();
    assert_eq!(sp.agent_bin, "gemini");
    assert_eq!(sp.extra.agent.unwrap().prompt, PromptAt::Flag("-i".into()));
}

#[tokio::test]
async fn a_table_agent_in_the_cloud_is_refused() {
    let root = tempfile::tempdir().unwrap();
    let h = harness(cfg_with(root.path(), ""), vec![]);
    let mut r = req(Agent::Aider, root.path());
    r.location = Some(Location::Cloud);
    assert!(h.o.spawn(r).await.is_err());
    assert!(h.fake.spawned().is_empty());
}

/// A session of `a` as a previous Neil run left it: Running in the DB, no live PTY.
async fn leave_behind(h: &H, a: Agent, root: &std::path::Path, n: u8) -> neil_core::SessionId {
    let mut row = {
        let id = h.o.spawn(req(a, root)).await.unwrap();
        h.db.get_session(&id).unwrap()
    };
    row.id = format!("{n}{n}{n}{n}{n}{n}{n}{n}-1111-7111-8111-111111111111")
        .parse()
        .unwrap();
    row.status = SessionStatus::Running;
    h.db.insert_session(&row).unwrap();
    h.db.set_resume_proc(&row.id, 4242, Some(99)).unwrap();
    row.id
}

#[tokio::test]
async fn a_lost_table_session_resumes_with_its_resume_argv() {
    let root = tempfile::tempdir().unwrap();
    let h = harness(cfg_with(root.path(), TABLE), vec![]);
    h.o.set_proc_probe(Arc::new(|_| None));
    let codex = leave_behind(&h, Agent::Codex, root.path(), 4).await;
    let goose = leave_behind(&h, "goose".parse().unwrap(), root.path(), 5).await;
    let oc = leave_behind(&h, Agent::Opencode, root.path(), 6).await;
    h.o.recover().await.unwrap();
    for id in [&codex, &goose] {
        let i = h.db.resume_info(id).unwrap().unwrap();
        assert_eq!(i.state, ResumeState::Resumable, "{id}: {}", i.reason);
    }
    let i = h.db.resume_info(&oc).unwrap().unwrap();
    assert_eq!(i.state, ResumeState::NotResumable);
    assert!(i.reason.contains("opencode has no resume"), "{}", i.reason);
    h.o.resume(&codex).await.unwrap();
    let sp = (h.fake.spawned().into_iter())
        .rfind(|s| s.session_id == codex)
        .unwrap();
    assert!(sp.prompt.is_empty());
    assert!(sp.extra.args.is_empty());
    assert_eq!(
        sp.extra.agent,
        Some(AgentLaunch {
            args: vec!["resume".into(), "--last".into()],
            prompt: PromptAt::None,
        })
    );
    assert_eq!(sp.agent_bin, "/opt/codex");
    assert_eq!(
        h.db.get_session(&codex).unwrap().status,
        SessionStatus::Running
    );
    h.o.resume(&goose).await.unwrap();
    let sp = (h.fake.spawned().into_iter())
        .rfind(|s| s.session_id == goose)
        .unwrap();
    assert_eq!(sp.extra.agent.unwrap().args, vec!["session", "resume"]);
}
