//! Following a cloud session after `claude --cloud "<task>"` has exited (or Neil restarted):
//! re-attach with `claude --cloud <id>`, or pull it here with `claude --teleport <id>`.
mod common;
use common::*;
use neil_core::{
    Location,
    config::{Config, load_str},
};
use neil_orchestrator::{CloudFollow, OrchError, SpawnRequest};
use neil_storage::{ResumeState, SessionStatus};

const CSID: &str = "session_01AbCdEfGhIjKl";

fn cfg_with(root: &std::path::Path) -> Config {
    let src = format!(
        "{}\n[profiles.work]\nwork_dirs = [{:?}]\n",
        include_str!("../../../examples/neil.toml").replace(
            "default_environment = \"default\"",
            "default_environment = \"default\"\ndefault_profile = \"work\""
        ),
        root.to_str().unwrap()
    );
    load_str(&src).unwrap()
}

/// A cloud session whose `claude --cloud` process has ended, with its claude.ai id known.
async fn ended_cloud(h: &H, dir: &std::path::Path, csid: Option<&str>) -> neil_core::SessionId {
    let id =
        h.o.spawn(SpawnRequest {
            task: "fix it".into(),
            location: Some(Location::Cloud),
            dir: Some(dir.to_path_buf()),
            ..Default::default()
        })
        .await
        .unwrap();
    let mut row = h.db.get_session(&id).unwrap();
    row.id = "44444444-4444-7444-8444-444444444444".parse().unwrap();
    row.status = SessionStatus::Exited;
    row.cloud_session_id = csid.map(Into::into);
    row.work_dir = Some(dir.to_string_lossy().into_owned());
    h.db.insert_session(&row).unwrap();
    row.id
}

fn last_spawn(h: &H, id: &neil_core::SessionId) -> neil_backend::SpawnSpec {
    h.fake
        .spawned()
        .into_iter()
        .rfind(|s| &s.session_id == id)
        .unwrap()
}

#[tokio::test]
async fn attach_runs_claude_cloud_with_the_session_id() {
    let root = tempfile::tempdir().unwrap();
    let h = harness(cfg_with(root.path()), vec![]);
    let id = ended_cloud(&h, root.path(), Some(CSID)).await;
    h.o.follow_cloud(&id, CloudFollow::Attach).await.unwrap();
    let sp = last_spawn(&h, &id);
    assert_eq!(sp.location, Location::Cloud);
    // CloudCliBackend puts the prompt right after `--cloud`: here the id, never a task
    assert_eq!(sp.prompt, CSID);
    assert!(sp.extra.args.is_empty());
    assert_eq!(
        h.db.get_session(&id).unwrap().status,
        SessionStatus::Running
    );
    // already following: refused
    let r = h.o.follow_cloud(&id, CloudFollow::Attach).await;
    assert!(matches!(r, Err(OrchError::Active(_))), "{r:?}");
}

#[tokio::test]
async fn teleport_runs_local_claude_teleport_in_the_checkout() {
    let root = tempfile::tempdir().unwrap();
    let h = harness(cfg_with(root.path()), vec![]);
    let id = ended_cloud(&h, root.path(), Some(CSID)).await;
    h.o.follow_cloud(&id, CloudFollow::Teleport).await.unwrap();
    let sp = last_spawn(&h, &id);
    assert_eq!(sp.location, Location::Local);
    assert!(sp.prompt.is_empty());
    assert_eq!(
        sp.extra.args,
        vec![
            "--teleport".to_string(),
            CSID.into(),
            "--session-id".into(),
            id.to_string()
        ]
    );
    // resumable as a local session after a restart
    assert_eq!(
        h.db.resume_info(&id).unwrap().unwrap().claude_session_id,
        id.as_str()
    );
    assert_eq!(
        sp.cwd.as_deref().map(|p| p.canonicalize().unwrap()),
        Some(root.path().canonicalize().unwrap())
    );
    // the row is local now: no re-attach to the cloud copy after a restart
    assert_eq!(h.db.get_session(&id).unwrap().location, "local");
    h.o.terminate(&id).await.ok();
    let mut row = h.db.get_session(&id).unwrap();
    row.status = SessionStatus::Running;
    row.id = "77777777-7777-7777-8777-777777777777".parse().unwrap();
    h.db.insert_session(&row).unwrap();
    h.o.recover().await.unwrap();
    // a row teleported before `--session-id` was stored is not resumable, with the reason
    h.db.set_resume_claude_id(&row.id, "").unwrap();
    h.o.recover().await.unwrap();
    let i = h.db.resume_info(&row.id).unwrap().unwrap();
    assert_eq!(i.state, ResumeState::NotResumable);
    assert!(i.reason.contains("teleport"), "{}", i.reason);
}

#[tokio::test]
async fn refused_without_an_id_or_for_local_sessions() {
    let root = tempfile::tempdir().unwrap();
    let h = harness(cfg_with(root.path()), vec![]);
    let id = ended_cloud(&h, root.path(), None).await;
    let r = h.o.follow_cloud(&id, CloudFollow::Attach).await;
    assert!(matches!(r, Err(OrchError::NotResumable(_))), "{r:?}");
    // a malformed stored id is never passed to claude
    let mut row = h.db.get_session(&id).unwrap();
    row.id = "55555555-5555-7555-8555-555555555555".parse().unwrap();
    row.cloud_session_id = Some("session_../x --help".into());
    h.db.insert_session(&row).unwrap();
    let r = h.o.follow_cloud(&row.id, CloudFollow::Attach).await;
    assert!(matches!(r, Err(OrchError::NotResumable(_))), "{r:?}");
    let mut local = row.clone();
    local.id = "66666666-6666-7666-8666-666666666666".parse().unwrap();
    local.location = "local".into();
    local.cloud_session_id = Some(CSID.into());
    h.db.insert_session(&local).unwrap();
    let r = h.o.follow_cloud(&local.id, CloudFollow::Teleport).await;
    assert!(matches!(r, Err(OrchError::NotResumable(_))), "{r:?}");
}

#[tokio::test]
async fn restart_makes_a_known_cloud_session_resumable_by_reattaching() {
    let root = tempfile::tempdir().unwrap();
    let h = harness(cfg_with(root.path()), vec![]);
    let id = ended_cloud(&h, root.path(), Some(CSID)).await;
    // the previous Neil died while attached
    h.db.update_status(&id, SessionStatus::Exited, SessionStatus::Running)
        .unwrap();
    h.o.recover().await.unwrap();
    let i = h.db.resume_info(&id).unwrap().unwrap();
    assert_eq!(i.state, ResumeState::Resumable, "{}", i.reason);
    h.o.resume(&id).await.unwrap();
    let sp = last_spawn(&h, &id);
    assert_eq!((sp.location, sp.prompt.as_str()), (Location::Cloud, CSID));
    assert!(h.o.resume_entries().unwrap().is_empty());
}

fn spawns(h: &H, id: &neil_core::SessionId) -> usize {
    h.fake
        .spawned()
        .iter()
        .filter(|s| &s.session_id == id)
        .count()
}

fn kinds(h: &H, id: &neil_core::SessionId) -> Vec<String> {
    h.db.events_since(id, 0)
        .unwrap()
        .into_iter()
        .map(|e| e.kind)
        .collect()
}

/// Real output of `claude --cloud "say hi and stop"` (2.1.x, logged in); it then exits 0.
const CREATE_OUT: &[u8] = b"Created cloud session: Say hi and stop\r\n\
View: https://claude.ai/code/session_013rdtRmtj82hdAobEo7kNqu?from=cli&m=0\r\n\
Resume with: claude --teleport session_013rdtRmtj82hdAobEo7kNqu\r\n";

#[tokio::test]
async fn create_exits_at_once_and_the_session_runs_on_in_the_cloud() {
    let root = tempfile::tempdir().unwrap();
    let h = harness(cfg_with(root.path()), vec![]);
    let id =
        h.o.spawn(SpawnRequest {
            task: "say hi and stop".into(),
            location: Some(Location::Cloud),
            dir: Some(root.path().to_path_buf()),
            ..Default::default()
        })
        .await
        .unwrap();
    h.fake.push_output(&id, CREATE_OUT).unwrap();
    h.o.tick().await;
    h.fake.exit(&id, 0).unwrap();
    h.o.tick().await;
    let row = h.db.get_session(&id).unwrap();
    assert_eq!(
        row.cloud_session_id.as_deref(),
        Some("session_013rdtRmtj82hdAobEo7kNqu")
    );
    assert_eq!(
        (row.status, row.state.as_str()),
        (SessionStatus::Exited, "in_cloud")
    );
    let ev =
        h.db.events_since(&id, 0)
            .unwrap()
            .into_iter()
            .rfind(|e| e.kind == "session.in_cloud")
            .unwrap();
    // the link Neil shows has no query string
    assert_eq!(
        ev.data["url"],
        "https://claude.ai/code/session_013rdtRmtj82hdAobEo7kNqu"
    );
}

#[tokio::test]
async fn a_refused_attach_is_remembered_for_the_profile_and_never_retried() {
    let root = tempfile::tempdir().unwrap();
    let h = harness(cfg_with(root.path()), vec![]);
    let id = ended_cloud(&h, root.path(), Some(CSID)).await;
    let profile = h.db.get_session(&id).unwrap().profile;
    h.o.follow_cloud(&id, CloudFollow::Attach).await.unwrap();
    h.fake
        .push_output(
            &id,
            b"Error: Attaching to an existing cloud session is not enabled for your account.\r\n",
        )
        .unwrap();
    h.o.tick().await;
    h.fake.exit(&id, 1).unwrap();
    h.o.tick().await;
    h.o.tick().await;
    let row = h.db.get_session(&id).unwrap();
    assert_eq!(
        (row.status, row.state.as_str()),
        (SessionStatus::Exited, "in_cloud")
    );
    assert!(h.o.attach_unavailable(&profile));
    assert_eq!(h.o.attach_unavailable_profiles(), vec![profile]);
    assert_eq!(spawns(&h, &id), 1, "no automatic retry");
    let r = h.o.follow_cloud(&id, CloudFollow::Attach).await;
    assert!(matches!(r, Err(OrchError::NotResumable(_))), "{r:?}");
    h.o.follow_cloud(&id, CloudFollow::Teleport).await.unwrap();
}

#[tokio::test]
async fn reattach_does_not_record_known_pr_links_again() {
    let root = tempfile::tempdir().unwrap();
    let h = harness(cfg_with(root.path()), vec![]);
    let id = ended_cloud(&h, root.path(), Some(CSID)).await;
    let pr = b"PR: https://github.com/acme/api/pull/7 opened\r\n";
    let count = |h: &H| {
        kinds(h, &id)
            .iter()
            .filter(|k| *k == "session.pr_url")
            .count()
    };
    h.o.follow_cloud(&id, CloudFollow::Attach).await.unwrap();
    h.fake.push_output(&id, pr).unwrap();
    h.o.tick().await;
    h.o.tick().await;
    assert_eq!(count(&h), 1);
    h.o.terminate(&id).await.unwrap();
    h.o.tick().await;
    h.o.follow_cloud(&id, CloudFollow::Attach).await.unwrap();
    h.fake.push_output(&id, pr).unwrap();
    h.o.tick().await;
    h.o.tick().await;
    assert_eq!(count(&h), 1);
}
