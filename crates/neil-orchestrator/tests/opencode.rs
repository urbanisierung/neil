//! opencode sessions through the orchestrator: agent resolution and storage, local only,
//! and Claude-only screen signals (prompt, context) never guessed for opencode.
mod common;
use common::*;
use neil_core::{
    Agent, Location,
    config::{Config, load_str},
};
use neil_orchestrator::SpawnRequest;

/// A screen Claude's parser reads as a pending prompt plus a context footer.
const CLAUDE_LIKE: &[u8] = b"Do you want to proceed? (y/n) \r\n 91% context used";

fn cfg_with(root: &std::path::Path, extra: &str) -> Config {
    let src = format!(
        "{}\n[profiles.work]\nwork_dirs = [{:?}]\n{extra}",
        include_str!("../../../examples/neil.toml").replace(
            "default_environment = \"default\"",
            "default_environment = \"default\"\ndefault_profile = \"work\""
        ),
        root.to_str().unwrap()
    );
    load_str(&src).unwrap()
}

fn oc(task: &str) -> SpawnRequest {
    SpawnRequest {
        task: task.into(),
        location: Some(Location::Local),
        agent: Some(Agent::Opencode),
        ..Default::default()
    }
}

#[tokio::test]
async fn opencode_spawn_records_agent_and_bin_and_child_inherits() {
    let root = tempfile::tempdir().unwrap();
    let h = harness(
        cfg_with(root.path(), "opencode_bin = \"/opt/opencode\"\n"),
        vec![],
    );
    let id = h.o.spawn(oc("build it")).await.unwrap();
    let sp = h
        .fake
        .spawned()
        .into_iter()
        .find(|s| s.session_id == id)
        .unwrap();
    assert_eq!(sp.agent, Agent::Opencode);
    assert_eq!(sp.agent_bin, "/opt/opencode");
    assert_eq!(h.db.get_session(&id).unwrap().agent, "opencode");
    let c =
        h.o.spawn(SpawnRequest {
            task: "child".into(),
            parent: Some(id.clone()),
            ..Default::default()
        })
        .await
        .unwrap();
    assert_eq!(h.db.get_session(&c).unwrap().agent, "opencode");
    // No agent named: claude, as before.
    let d =
        h.o.spawn(SpawnRequest {
            task: "t".into(),
            location: Some(Location::Local),
            ..Default::default()
        })
        .await
        .unwrap();
    assert_eq!(h.db.get_session(&d).unwrap().agent, "claude");
}

#[tokio::test]
async fn opencode_in_the_cloud_is_refused() {
    let root = tempfile::tempdir().unwrap();
    let h = harness(cfg_with(root.path(), ""), vec![]);
    let mut r = oc("t");
    r.location = Some(Location::Cloud);
    let e = h.o.spawn(r).await.unwrap_err();
    assert!(e.to_string().contains("local"), "{e}");
    assert!(h.fake.spawned().is_empty());
}

#[tokio::test]
async fn claude_prompt_parsers_do_not_apply_to_opencode() {
    let root = tempfile::tempdir().unwrap();
    let h = harness(cfg_with(root.path(), ""), vec![CLAUDE_LIKE.to_vec()]);
    let oid = h.o.spawn(oc("t")).await.unwrap();
    let cid =
        h.o.spawn(SpawnRequest {
            task: "t".into(),
            location: Some(Location::Local),
            ..Default::default()
        })
        .await
        .unwrap();
    h.o.pump_all();
    h.o.tick().await;
    // Same screen: claude's prompt is surfaced, opencode's is unsupported (no guard).
    assert!(
        h.o.issue_guard(&cid)
            .is_some_and(|g| g.fingerprint.is_some())
    );
    assert!(
        h.o.issue_guard(&oid)
            .is_none_or(|g| g.fingerprint.is_none())
    );
    let kinds = |id| {
        h.db.events_since(id, 0)
            .unwrap()
            .into_iter()
            .map(|e| e.kind)
            .collect::<Vec<_>>()
    };
    assert!(kinds(&cid).iter().any(|k| k == "vt.decision"));
    assert!(
        !kinds(&oid)
            .iter()
            .any(|k| k == "vt.decision" || k == "vt.context_high")
    );
}
