//! Sessions left by a restart: marked resumable or not (with a reason), offered, resumed with
//! `--resume <id>`; a leftover process is never touched.
mod common;
use common::*;
use neil_core::{
    Location,
    config::{Config, load_str},
};
use neil_orchestrator::{OrchError, SpawnRequest};
use neil_storage::{ResumeState, SessionStatus};
use std::sync::Arc;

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

fn local(dir: &std::path::Path) -> SpawnRequest {
    SpawnRequest {
        task: "work".into(),
        location: Some(Location::Local),
        dir: Some(dir.to_path_buf()),
        ..Default::default()
    }
}

/// A local session as a previous Neil run left it: Running in the DB, no live PTY.
async fn leave_behind(h: &H, root: &std::path::Path) -> neil_core::SessionId {
    let mut row = {
        let id = h.o.spawn(local(root)).await.unwrap();
        h.db.get_session(&id).unwrap()
    };
    row.id = "11111111-1111-7111-8111-111111111111".parse().unwrap();
    row.status = SessionStatus::Running;
    h.db.insert_session(&row).unwrap();
    h.db.set_resume_claude_id(&row.id, row.id.as_str()).unwrap();
    h.db.set_resume_proc(&row.id, 4242, Some(99)).unwrap();
    row.id
}

#[tokio::test]
async fn local_spawn_passes_session_id_and_stores_it() {
    let root = tempfile::tempdir().unwrap();
    let h = harness(cfg_with(root.path()), vec![]);
    h.o.set_proc_probe(Arc::new(|_| Some(55)));
    let id = h.o.spawn(local(root.path())).await.unwrap();
    let sp = h.fake.spawned().into_iter().find(|s| s.session_id == id);
    assert_eq!(
        sp.unwrap().extra.args,
        vec!["--session-id".to_string(), id.to_string()]
    );
    let i = h.db.resume_info(&id).unwrap().unwrap();
    assert_eq!(i.claude_session_id, id.as_str());
    assert_eq!((i.pid.is_some(), i.pid_start), (true, Some(55)));
    // cloud sessions get no such argument
    let c = h.o.spawn(req("x")).await.unwrap();
    let sp = h.fake.spawned().into_iter().find(|s| s.session_id == c);
    assert!(sp.unwrap().extra.args.is_empty());
}

#[tokio::test]
async fn allowed_tools_only_for_the_spawn_that_asks() {
    let root = tempfile::tempdir().unwrap();
    let h = harness(cfg_with(root.path()), vec![]);
    let mut r = local(root.path());
    r.allowed_tools = vec!["Bash(/x/neil config:*)".into()];
    let id = h.o.spawn(r).await.unwrap();
    let plain = h.o.spawn(local(root.path())).await.unwrap();
    let args = |i| {
        h.fake
            .spawned()
            .into_iter()
            .find(|s| s.session_id == i)
            .unwrap()
            .extra
            .args
    };
    assert_eq!(
        args(id.clone()),
        [
            "--session-id",
            id.as_str(),
            "--allowedTools",
            "Bash(/x/neil config:*)"
        ]
    );
    assert_eq!(args(plain.clone()), ["--session-id", plain.as_str()]);
}

#[tokio::test]
async fn model_only_for_the_spawn_that_asks() {
    let root = tempfile::tempdir().unwrap();
    let h = harness(cfg_with(root.path()), vec![]);
    let mut r = local(root.path());
    r.model = Some("sonnet".into());
    r.allowed_tools = vec!["Bash(/x/neil config:*)".into()];
    let id = h.o.spawn(r).await.unwrap();
    let plain = h.o.spawn(local(root.path())).await.unwrap();
    let args = |i| {
        h.fake
            .spawned()
            .into_iter()
            .find(|s| s.session_id == i)
            .unwrap()
            .extra
            .args
    };
    // --model comes before the variadic --allowedTools
    assert_eq!(
        args(id.clone()),
        [
            "--session-id",
            id.as_str(),
            "--model",
            "sonnet",
            "--allowedTools",
            "Bash(/x/neil config:*)"
        ]
    );
    assert_eq!(args(plain.clone()), ["--session-id", plain.as_str()]);
}

#[tokio::test]
async fn recover_marks_resumable_and_resume_uses_claude_resume() {
    let root = tempfile::tempdir().unwrap();
    let h = harness(cfg_with(root.path()), vec![]);
    h.o.set_proc_probe(Arc::new(|_| None)); // old process is gone
    let id = leave_behind(&h, root.path()).await;
    h.o.recover().await.unwrap();
    let r = h.db.resume_info(&id).unwrap().unwrap();
    assert_eq!(r.state, ResumeState::Resumable);
    assert_eq!(h.db.get_session(&id).unwrap().status, SessionStatus::Failed);
    let es = h.o.resume_entries().unwrap();
    assert_eq!(es.len(), 1);
    assert!(es[0].resumable && es[0].old_pid.is_none());
    h.o.resume(&id).await.unwrap();
    let sp = h
        .fake
        .spawned()
        .into_iter()
        .rfind(|s| s.session_id == id)
        .unwrap();
    assert_eq!(sp.extra.args, vec!["--resume".to_string(), id.to_string()]);
    assert!(sp.prompt.is_empty());
    assert_eq!(
        h.db.get_session(&id).unwrap().status,
        SessionStatus::Running
    );
    assert!(h.o.resume_entries().unwrap().is_empty());
    // a second resume is refused
    assert!(h.o.resume(&id).await.is_err());
}

#[tokio::test]
async fn live_old_process_blocks_resume_and_is_never_signalled() {
    let root = tempfile::tempdir().unwrap();
    let h = harness(cfg_with(root.path()), vec![]);
    h.o.set_proc_probe(Arc::new(|pid| (pid == 4242).then_some(99)));
    let id = leave_behind(&h, root.path()).await;
    h.o.recover().await.unwrap();
    let e = &h.o.resume_entries().unwrap()[0];
    assert_eq!(e.old_pid, Some(4242));
    assert!(e.reason.contains("still running"), "{}", e.reason);
    let r = h.o.resume(&id).await;
    assert!(matches!(r, Err(OrchError::NotResumable(_))), "{r:?}");
    // same pid, different start time (reused pid) → not the old process
    h.o.set_proc_probe(Arc::new(|_| Some(100)));
    h.o.resume(&id).await.unwrap();
}

#[tokio::test]
async fn unknown_start_time_but_existing_pid_blocks_resume() {
    let root = tempfile::tempdir().unwrap();
    let h = harness(cfg_with(root.path()), vec![]);
    h.o.set_proc_probe(Arc::new(|_| None)); // start time unreadable (e.g. unsupported OS)
    let id = leave_behind(&h, root.path()).await;
    h.o.recover().await.unwrap();
    h.o.set_pid_exists_probe(Arc::new(|pid| pid == 4242));
    let e = &h.o.resume_entries().unwrap()[0];
    assert_eq!(e.old_pid, Some(4242));
    assert!(e.reason.contains("may still be running"), "{}", e.reason);
    let r = h.o.resume(&id).await;
    assert!(matches!(r, Err(OrchError::NotResumable(_))), "{r:?}");
    // the pid is gone → resume is offered
    h.o.set_pid_exists_probe(Arc::new(|_| false));
    h.o.resume(&id).await.unwrap();
}

#[tokio::test]
async fn not_resumable_keeps_record_with_reason() {
    let root = tempfile::tempdir().unwrap();
    let h = harness(cfg_with(root.path()), vec![]);
    // no stored Claude id (started before this feature)
    let a = leave_behind(&h, root.path()).await;
    h.db.set_resume_claude_id(&a, "").unwrap();
    // working directory removed
    let gone = root.path().join("gone");
    std::fs::create_dir(&gone).unwrap();
    let mut row = h.db.get_session(&a).unwrap();
    row.id = "22222222-2222-7222-8222-222222222222".parse().unwrap();
    row.work_dir = Some(gone.to_string_lossy().into_owned());
    h.db.insert_session(&row).unwrap();
    h.db.set_resume_claude_id(&row.id, "x").unwrap();
    std::fs::remove_dir(&gone).unwrap();
    // a cloud session
    let mut cloud = row.clone();
    cloud.id = "33333333-3333-7333-8333-333333333333".parse().unwrap();
    cloud.location = "cloud".into();
    h.db.insert_session(&cloud).unwrap();
    h.o.recover().await.unwrap();
    for id in [&a, &row.id, &cloud.id] {
        let i = h.db.resume_info(id).unwrap().unwrap();
        assert_eq!(i.state, ResumeState::NotResumable, "{id}");
        assert!(!i.reason.is_empty());
        assert_eq!(h.db.get_session(id).unwrap().status, SessionStatus::Failed);
        let r = h.o.resume(id).await;
        assert!(matches!(r, Err(OrchError::NotResumable(_))), "{r:?}");
    }
    let es = h.o.resume_entries().unwrap();
    assert_eq!(es.len(), 3);
    assert!(es.iter().all(|e| !e.resumable));
}

/// A restart: copy the spawned session's stored launch info onto a row that is Running with
/// no live PTY (as `leave_behind` does), recover it and resume it. Returns the resume args.
async fn resumed_args(h: &H, spawned: &neil_core::SessionId) -> Vec<String> {
    let i = h.db.resume_info(spawned).unwrap().unwrap();
    let mut row = h.db.get_session(spawned).unwrap();
    row.id = "22222222-2222-7222-8222-222222222222".parse().unwrap();
    row.status = SessionStatus::Running;
    h.db.insert_session(&row).unwrap();
    h.db.set_resume_claude_id(&row.id, row.id.as_str()).unwrap();
    h.db.set_resume_proc(&row.id, 4242, Some(99)).unwrap();
    h.db.set_resume_launch(&row.id, i.model.as_deref(), &i.allowed_tools)
        .unwrap();
    h.db.set_resume_add_dirs(&row.id, &i.add_dirs).unwrap();
    if let Some(p) = &i.profile {
        h.db.set_resume_profile(
            &row.id,
            p,
            i.append_prompt.as_deref(),
            i.permission_mode.as_deref(),
        )
        .unwrap();
    }
    h.o.recover().await.unwrap();
    h.o.resume(&row.id).await.unwrap();
    let args = h
        .fake
        .spawned()
        .into_iter()
        .rfind(|s| s.session_id == row.id)
        .unwrap()
        .extra
        .args;
    assert_eq!(args[..2], ["--resume".to_string(), row.id.to_string()]);
    args[2..].to_vec()
}

#[tokio::test]
async fn resume_passes_stored_model_and_allowed_tools() {
    let root = tempfile::tempdir().unwrap();
    let h = harness(cfg_with(root.path()), vec![]);
    h.o.set_proc_probe(Arc::new(|_| None));
    let mut r = local(root.path());
    r.model = Some(" haiku ".into());
    r.allowed_tools = vec!["Bash(/x/neil config:*)".into(), "Read".into()];
    let id = h.o.spawn(r).await.unwrap();
    assert_eq!(
        h.db.get_session(&id).unwrap().status,
        SessionStatus::Running
    );
    let i = h.db.resume_info(&id).unwrap().unwrap();
    assert_eq!(i.model.as_deref(), Some("haiku"));
    assert_eq!(i.allowed_tools, ["Bash(/x/neil config:*)", "Read"]);
    // a restart: the process is gone, Neil resumes it
    h.o.set_proc_probe(Arc::new(|_| None));
    assert_eq!(
        resumed_args(&h, &id).await,
        [
            "--model",
            "haiku",
            "--allowedTools",
            "Bash(/x/neil config:*)",
            "Read"
        ]
    );
}

#[tokio::test]
async fn resume_without_stored_model_is_unchanged() {
    let root = tempfile::tempdir().unwrap();
    let h = harness(cfg_with(root.path()), vec![]);
    h.o.set_proc_probe(Arc::new(|_| None));
    let id = h.o.spawn(local(root.path())).await.unwrap();
    let i = h.db.resume_info(&id).unwrap().unwrap();
    assert_eq!((i.model, i.allowed_tools.is_empty()), (None, true));
    assert!(resumed_args(&h, &id).await.is_empty());
}

#[tokio::test]
async fn add_dirs_reach_claude_and_its_resume() {
    let root = tempfile::tempdir().unwrap();
    let other = root.path().join("acme").join("api");
    std::fs::create_dir_all(&other).unwrap();
    let h = harness(cfg_with(root.path()), vec![]);
    h.o.set_proc_probe(Arc::new(|_| None));
    let mut r = local(root.path());
    r.add_dirs = vec![other.clone()];
    let id = h.o.spawn(r).await.unwrap();
    let canon = other.canonicalize().unwrap().to_string_lossy().into_owned();
    let sp = h.fake.spawned().into_iter().find(|s| s.session_id == id);
    assert_eq!(
        sp.unwrap().extra.args,
        ["--session-id", id.as_str(), "--add-dir", canon.as_str()]
    );
    assert_eq!(
        h.db.resume_info(&id).unwrap().unwrap().add_dirs,
        std::slice::from_ref(&canon)
    );
    assert_eq!(resumed_args(&h, &id).await, ["--add-dir", canon.as_str()]);
    // a folder outside the work folders is refused before anything is stored
    let mut bad = local(root.path());
    bad.add_dirs = vec!["/".into()];
    assert!(h.o.spawn(bad).await.is_err());
}

#[tokio::test]
async fn session_profile_reaches_claude_and_its_resume() {
    let root = tempfile::tempdir().unwrap();
    let data = tempfile::tempdir().unwrap();
    let scratch = neil_core::session_profile::scratch_root(data.path()).join("s1");
    std::fs::create_dir_all(&scratch).unwrap();
    let mut cfg = cfg_with(root.path());
    cfg.global.data_dir = data.path().to_string_lossy().into_owned();
    let h = harness(cfg, vec![]);
    h.o.set_proc_probe(Arc::new(|_| None));
    let mut r = local(root.path());
    r.task = String::new();
    r.dir = Some(scratch.clone());
    r.session_profile = Some(Box::new(neil_orchestrator::ProfileLaunch {
        name: "investigate".into(),
        append_system_prompt: Some("Read first.\nNo edits.".into()),
        permission_mode: Some(neil_core::local::PermissionMode::Plan),
        extra_roots: vec![],
    }));
    r.model = Some("sonnet".into());
    let id = h.o.spawn(r).await.unwrap();
    let sp = h.fake.spawned().into_iter().find(|s| s.session_id == id);
    let sp = sp.unwrap();
    assert_eq!(sp.prompt, "", "no task: claude starts interactive");
    assert_eq!(sp.permission_mode, neil_core::local::PermissionMode::Plan);
    assert_eq!(
        sp.extra.args,
        [
            "--session-id",
            id.as_str(),
            "--append-system-prompt",
            "Read first.\nNo edits.",
            "--model",
            "sonnet"
        ]
    );
    let i = h.db.resume_info(&id).unwrap().unwrap();
    assert_eq!(i.profile.as_deref(), Some("investigate"));
    assert_eq!(i.permission_mode.as_deref(), Some("plan"));
    assert_eq!(
        resumed_args(&h, &id).await,
        [
            "--append-system-prompt",
            "Read first.\nNo edits.",
            "--model",
            "sonnet"
        ]
    );
    let last = h.fake.spawned().into_iter().last().unwrap();
    assert_eq!(last.permission_mode, neil_core::local::PermissionMode::Plan);
}
