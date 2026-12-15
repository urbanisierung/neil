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

/// Improve PLAN 3.7: opencode's prompts cannot be read, so a quiet screen with the cursor
/// showing is only "maybe waiting": a state of its own, never a notification, gone with
/// the next output. Fixture: an opencode-like screen at its input box.
#[tokio::test]
async fn quiet_opencode_with_a_visible_cursor_is_maybe_waiting_and_never_notifies() {
    use std::time::Duration;
    let screen = include_str!("screens/opencode_waiting.txt")
        .trim_end()
        .replace('\n', "\r\n");
    let root = tempfile::tempdir().unwrap();
    let h = harness(cfg_with(root.path(), ""), vec![screen.into_bytes()]);
    let shown = h.o.spawn(oc("t")).await.unwrap();
    let hidden = h.o.spawn(oc("t")).await.unwrap();
    // The same screen as claude: never guessed for an agent whose screen Neil reads.
    let claude =
        h.o.spawn(SpawnRequest {
            task: "t".into(),
            location: Some(Location::Local),
            ..Default::default()
        })
        .await
        .unwrap();
    h.fake.push_output(&hidden, b"\x1b[?25l").unwrap();
    h.o.pump_all();
    h.o.tick().await;
    let state = |id| h.db.get_session(id).unwrap().state;
    assert_eq!(state(&shown), "working");
    tokio::time::sleep(Duration::from_millis(1000)).await;
    h.o.tick().await;
    assert_eq!(state(&shown), "working", "1 s of quiet is not enough");
    tokio::time::sleep(Duration::from_millis(2200)).await;
    h.o.tick().await;
    assert_eq!(state(&shown), "maybe_waiting");
    assert_eq!(
        h.db.get_session(&shown).unwrap().light,
        neil_core::Light::Blue
    );
    assert_eq!(state(&hidden), "working", "hidden cursor");
    assert_eq!(state(&claude), "working", "claude");
    h.o.tick().await;
    let kinds = |id| {
        h.db.events_since(id, 0)
            .unwrap()
            .into_iter()
            .map(|e| e.kind)
            .collect::<Vec<_>>()
    };
    let n = |id| {
        kinds(id)
            .iter()
            .filter(|k| *k == "vt.maybe_waiting")
            .count()
    };
    assert_eq!((n(&shown), n(&hidden), n(&claude)), (1, 0, 0));
    assert!(h.os.sent().is_empty() && h.bridge.sent().is_empty());
    // New output: working again.
    h.fake
        .push_output(&shown, b"\r\nrunning the tests")
        .unwrap();
    h.o.pump_all();
    h.o.tick().await;
    assert_eq!(state(&shown), "working");
}
