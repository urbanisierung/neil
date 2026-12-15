//! F3: a lost codex or gemini session resumes by its own session id when Neil stored it,
//! else with the agent's "latest of this folder" argv. Fake backend only.
mod common;
use common::*;
use neil_core::{
    Agent, Location,
    config::{Config, load_str},
};
use neil_orchestrator::SpawnRequest;
use neil_storage::{ResumeState, SessionStatus};
use std::sync::Arc;

fn cfg(root: &std::path::Path) -> Config {
    let src = format!(
        "{}\n[profiles.work]\nwork_dirs = [{:?}]\n",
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

async fn lost(h: &H, a: Agent, root: &std::path::Path, n: u8) -> neil_core::SessionId {
    let r = SpawnRequest {
        task: "fix the build".into(),
        location: Some(Location::Local),
        agent: Some(a),
        dir: Some(root.to_path_buf()),
        ..Default::default()
    };
    let id = h.o.spawn(r).await.unwrap();
    let mut row = h.db.get_session(&id).unwrap();
    row.id = format!("{n}{n}{n}{n}{n}{n}{n}{n}-1111-7111-8111-111111111111")
        .parse()
        .unwrap();
    row.status = SessionStatus::Running;
    h.db.insert_session(&row).unwrap();
    h.db.set_resume_proc(&row.id, 4242, Some(99)).unwrap();
    row.id
}

fn args_of(h: &H, id: &neil_core::SessionId) -> Vec<String> {
    (h.fake.spawned().into_iter())
        .rfind(|s| &s.session_id == id)
        .and_then(|s| s.extra.agent)
        .unwrap()
        .args
}

#[tokio::test]
async fn resume_uses_the_stored_agent_id_or_falls_back_to_latest() {
    let root = tempfile::tempdir().unwrap();
    let h = harness(cfg(root.path()), vec![]);
    h.o.set_proc_probe(Arc::new(|_| None));
    let cid = "0195cda5-433d-7f9a-9d7b-a9f15b60c2e2";
    let c1 = lost(&h, Agent::Codex, root.path(), 4).await;
    let c2 = lost(&h, Agent::Codex, root.path(), 5).await;
    let g1 = lost(&h, Agent::Gemini, root.path(), 6).await;
    let g2 = lost(&h, Agent::Gemini, root.path(), 7).await;
    let ai = lost(&h, Agent::Aider, root.path(), 8).await;
    h.db.set_resume_claude_id(&c1, cid).unwrap();
    h.db.set_resume_claude_id(&g1, "5b2f9c1e-0a4d").unwrap();
    // an id that is not safe on a command line is never used
    h.db.set_resume_claude_id(&g2, "--yolo").unwrap();
    // aider has no id template: a stored value is ignored
    h.db.set_resume_claude_id(&ai, "whatever").unwrap();
    h.o.recover().await.unwrap();
    for id in [&c1, &c2, &g1, &g2, &ai] {
        let i = h.db.resume_info(id).unwrap().unwrap();
        assert_eq!(i.state, ResumeState::Resumable, "{id}: {}", i.reason);
    }
    for id in [&c1, &c2, &g1, &g2, &ai] {
        h.o.resume(id).await.unwrap();
    }
    assert_eq!(args_of(&h, &c1), ["resume", cid]);
    assert_eq!(args_of(&h, &c2), ["resume", "--last"]);
    assert_eq!(args_of(&h, &g1), ["--resume", "5b2f9c1e-0a4d"]);
    assert_eq!(args_of(&h, &g2), ["--resume", "latest"]);
    assert_eq!(args_of(&h, &ai), ["--restore-chat-history"]);
}
