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
    assert_eq!(sp.extra.args, vec!["--teleport".to_string(), CSID.into()]);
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
