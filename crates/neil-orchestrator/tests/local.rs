//! Local sessions through the orchestrator: location, validated working directory,
//! permission mode, granted env, mixed fleet and the same answer path as cloud sessions.
mod common;
use common::*;
use neil_board::Surface;
use neil_core::{
    Location, PermissionMode,
    config::{Config, load_str},
};
use neil_orchestrator::SpawnRequest;
use neil_runner::Answer;

const PROMPT: &[u8] = b"Do you want to proceed? (y/n) ";

fn cfg_with(root: &std::path::Path, extra: &str) -> Config {
    let src = format!(
        "{}\n[profiles.work]\nwork_dirs = [{:?}]\nlocal_env = [\"GOPATH\"]\n{extra}",
        include_str!("../../../examples/neil.toml").replace(
            "default_environment = \"default\"",
            "default_environment = \"default\"\ndefault_profile = \"work\""
        ),
        root.to_str().unwrap()
    );
    load_str(&src).unwrap()
}

fn local(task: &str, dir: Option<&std::path::Path>) -> SpawnRequest {
    SpawnRequest {
        task: task.into(),
        location: Some(Location::Local),
        dir: dir.map(|d| d.to_path_buf()),
        ..Default::default()
    }
}

#[tokio::test]
async fn local_spawn_validates_dir_and_records_location() {
    let root = tempfile::tempdir().unwrap();
    let proj = root.path().join("proj");
    std::fs::create_dir(&proj).unwrap();
    let h = harness(cfg_with(root.path(), ""), vec![PROMPT.to_vec()]);
    let id = h.o.spawn(local("build it", Some(&proj))).await.unwrap();
    let sp = h
        .fake
        .spawned()
        .into_iter()
        .find(|s| s.session_id == id)
        .unwrap();
    let canon = std::fs::canonicalize(&proj).unwrap();
    assert_eq!(sp.location, Location::Local);
    assert_eq!(sp.cwd.as_deref(), Some(canon.as_path()));
    assert_eq!(sp.permission_mode, PermissionMode::Default);
    assert_eq!(sp.granted_env, vec!["GOPATH".to_string()]);
    let row = h.db.get_session(&id).unwrap();
    assert_eq!(row.location, "local");
    assert_eq!(row.work_dir.as_deref(), canon.to_str());

    // Same answer path as a cloud session: the y/n prompt is surfaced and answerable.
    h.o.pump_all();
    h.o.tick().await;
    let g = h.o.issue_guard(&id).expect("guard for pending prompt");
    h.o.answer(g, Answer::Yes, Surface::Local).await.unwrap();
    assert_eq!(h.fake.inputs(&id).last().unwrap(), b"y\r");

    // Default dir = the first work_dir; a child inherits location and dir.
    let d = h.o.spawn(local("t", None)).await.unwrap();
    let row = h.db.get_session(&d).unwrap();
    assert_eq!(
        row.work_dir.as_deref(),
        std::fs::canonicalize(root.path()).unwrap().to_str()
    );
    let c =
        h.o.spawn(SpawnRequest {
            task: "child".into(),
            parent: Some(id.clone()),
            ..Default::default()
        })
        .await
        .unwrap();
    let crow = h.db.get_session(&c).unwrap();
    assert_eq!(crow.location, "local");
    assert_eq!(crow.work_dir.as_deref(), canon.to_str());
}

#[tokio::test]
async fn local_dir_outside_work_dirs_or_on_cloud_is_refused() {
    let root = tempfile::tempdir().unwrap();
    let outside = tempfile::tempdir().unwrap();
    let h = harness(cfg_with(root.path(), ""), vec![]);
    let e =
        h.o.spawn(local("x", Some(outside.path())))
            .await
            .unwrap_err();
    assert!(e.to_string().contains("outside"), "{e}");
    #[cfg(unix)]
    {
        let link = root.path().join("esc");
        std::os::unix::fs::symlink(outside.path(), &link).unwrap();
        assert!(h.o.spawn(local("x", Some(&link))).await.is_err());
    }
    // A cloud session's dir is validated the same way.
    let e =
        h.o.spawn(SpawnRequest {
            task: "x".into(),
            location: Some(Location::Cloud),
            dir: Some(outside.path().to_path_buf()),
            ..Default::default()
        })
        .await
        .unwrap_err();
    assert!(e.to_string().contains("outside"), "{e}");
    assert!(h.fake.spawned().is_empty(), "nothing started");
}

fn cloud(task: &str, repo: Option<&str>, dir: Option<&std::path::Path>) -> SpawnRequest {
    SpawnRequest {
        task: task.into(),
        location: Some(Location::Cloud),
        repo: repo.map(|r| r.parse().unwrap()),
        dir: dir.map(|d| d.to_path_buf()),
        ..Default::default()
    }
}

fn cwd_of(h: &H, id: &neil_core::SessionId) -> Option<std::path::PathBuf> {
    h.fake
        .spawned()
        .into_iter()
        .find(|s| &s.session_id == id)
        .and_then(|s| s.cwd)
}

#[tokio::test]
async fn cloud_spawn_starts_in_chosen_dir() {
    let root = tempfile::tempdir().unwrap();
    let proj = root.path().join("proj");
    std::fs::create_dir(&proj).unwrap();
    let h = harness(cfg_with(root.path(), ""), vec![]);
    let id = h.o.spawn(cloud("x", None, Some(&proj))).await.unwrap();
    let canon = std::fs::canonicalize(&proj).unwrap();
    assert_eq!(cwd_of(&h, &id), Some(canon.clone()));
    let row = h.db.get_session(&id).unwrap();
    assert_eq!(row.location, "cloud");
    assert_eq!(row.work_dir.as_deref(), canon.to_str());
}

#[tokio::test]
async fn repo_runs_in_configured_path_cloud_and_local() {
    let root = tempfile::tempdir().unwrap();
    let api = root.path().join("api");
    std::fs::create_dir_all(api.join(".git")).unwrap();
    let cfg = cfg_with(root.path(), "");
    let mut cfg = cfg;
    cfg.repos
        .iter_mut()
        .find(|r| r.slug.as_str() == "acme/api")
        .unwrap()
        .path = Some(api.to_str().unwrap().into());
    let h = harness(cfg, vec![]);
    h.o.set_checkout_finder(std::sync::Arc::new(|_, _, _| panic!("path wins")));
    let canon = std::fs::canonicalize(&api).unwrap();
    let c = h.o.spawn(cloud("x", Some("acme/api"), None)).await.unwrap();
    assert_eq!(cwd_of(&h, &c), Some(canon.clone()));
    let mut l = local("x", None);
    l.repo = Some("acme/api".parse().unwrap());
    let l = h.o.spawn(l).await.unwrap();
    assert_eq!(cwd_of(&h, &l), Some(canon));
}

#[tokio::test]
async fn repo_checkout_found_by_search_else_cloud_refused() {
    let root = tempfile::tempdir().unwrap();
    let api = root.path().join("code").join("api");
    std::fs::create_dir_all(api.join(".git")).unwrap();
    let h = harness(cfg_with(root.path(), ""), vec![]);
    let found = api.clone();
    h.o.set_checkout_finder(std::sync::Arc::new(move |slug, dirs, _| {
        assert_eq!(dirs.len(), 1, "searches the profile's work_dirs");
        (slug.as_str() == "acme/api").then(|| found.clone())
    }));
    let c = h.o.spawn(cloud("x", Some("acme/api"), None)).await.unwrap();
    assert_eq!(cwd_of(&h, &c), Some(std::fs::canonicalize(&api).unwrap()));

    // No checkout: a cloud session is refused with advice; nothing started.
    h.o.set_checkout_finder(std::sync::Arc::new(|_, _, _| None));
    let n = h.fake.spawned().len();
    let e =
        h.o.spawn(cloud("x", Some("acme/api"), None))
            .await
            .unwrap_err();
    let m = e.to_string();
    assert!(
        m.contains("no local clone of acme/api") && m.contains("[[repos]]"),
        "{m}"
    );
    assert_eq!(h.fake.spawned().len(), n);

    // An explicit dir wins over the search (when it is a git checkout).
    std::fs::create_dir_all(root.path().join(".git")).unwrap();
    let d =
        h.o.spawn(cloud("x", Some("acme/api"), Some(root.path())))
            .await
            .unwrap();
    assert_eq!(
        cwd_of(&h, &d),
        Some(std::fs::canonicalize(root.path()).unwrap())
    );

    // A local session without a checkout keeps the profile's first work_dir.
    let mut l = local("x", None);
    l.repo = Some("acme/api".parse().unwrap());
    let l = h.o.spawn(l).await.unwrap();
    assert_eq!(
        cwd_of(&h, &l),
        Some(std::fs::canonicalize(root.path()).unwrap())
    );
}

#[tokio::test]
async fn repo_checkout_outside_work_dirs_is_refused() {
    let root = tempfile::tempdir().unwrap();
    let outside = tempfile::tempdir().unwrap();
    let h = harness(cfg_with(root.path(), ""), vec![]);
    let o = outside.path().to_path_buf();
    h.o.set_checkout_finder(std::sync::Arc::new(move |_, _, _| Some(o.clone())));
    let e =
        h.o.spawn(cloud("x", Some("acme/api"), None))
            .await
            .unwrap_err();
    assert!(e.to_string().contains("outside"), "{e}");
}

#[tokio::test]
async fn mixed_fleet_and_profile_defaults() {
    let root = tempfile::tempdir().unwrap();
    let h = harness(
        cfg_with(
            root.path(),
            "default_location = \"local\"\npermission_mode = \"acceptEdits\"\n",
        ),
        vec![],
    );
    let l = h.o.spawn(req("default is local")).await.unwrap();
    let c =
        h.o.spawn(SpawnRequest {
            task: "explicit cloud".into(),
            location: Some(Location::Cloud),
            ..Default::default()
        })
        .await
        .unwrap();
    let specs = h.fake.spawned();
    let ls = specs.iter().find(|s| s.session_id == l).unwrap();
    let cs = specs.iter().find(|s| s.session_id == c).unwrap();
    assert_eq!(ls.location, Location::Local);
    assert_eq!(ls.permission_mode, PermissionMode::AcceptEdits);
    assert_eq!(cs.location, Location::Cloud);
    assert_eq!(h.db.get_session(&c).unwrap().location, "cloud");
    assert_eq!(h.db.get_session(&c).unwrap().work_dir, None);
}

#[test]
fn later_layer_cannot_loosen_permission_mode_or_widen_local_env() {
    use neil_core::config::{Profile, merge_narrowing};
    let mut base = Config::default();
    base.profiles.insert(
        "w".into(),
        Profile {
            permission_mode: Some(PermissionMode::Default),
            local_env: vec!["GOPATH".into()],
            default_location: Some(Location::Cloud),
            ..Default::default()
        },
    );
    let mut over = Config::default();
    over.profiles.insert(
        "w".into(),
        Profile {
            permission_mode: Some(PermissionMode::BypassPermissions),
            local_env: vec!["GOPATH".into(), "AWS_SECRET_ACCESS_KEY".into()],
            default_location: Some(Location::Local),
            ..Default::default()
        },
    );
    let m = merge_narrowing(base.clone(), over);
    let p = &m.profiles["w"];
    assert_eq!(p.permission_mode, Some(PermissionMode::Default));
    assert_eq!(p.local_env, vec!["GOPATH".to_string()]);
    assert_eq!(p.default_location, Some(Location::Cloud));
    let mut stricter = Config::default();
    stricter.profiles.insert(
        "w".into(),
        Profile {
            permission_mode: Some(PermissionMode::Plan),
            ..Default::default()
        },
    );
    let m = merge_narrowing(base, stricter);
    assert_eq!(m.profiles["w"].permission_mode, Some(PermissionMode::Plan));
}

#[test]
fn reserved_local_env_is_a_config_error() {
    let root = tempfile::tempdir().unwrap();
    let src = format!(
        "{}\n[profiles.work]\nwork_dirs = [{:?}]\nlocal_env = [\"ANTHROPIC_API_KEY\"]\n",
        include_str!("../../../examples/neil.toml"),
        root.path().to_str().unwrap()
    );
    let cfg = load_str(&src).unwrap();
    let ok = |_: &str| Ok(());
    let errs = neil_core::config::validate(
        &cfg,
        &neil_core::config::ValidateCtx {
            ceiling: &CEIL,
            compile_expr: &ok,
        },
    )
    .unwrap_err();
    assert!(format!("{errs:?}").contains("local_env"), "{errs:?}");
}

// GUI → new session → cloud, for a repository with a folder that is not its clone (e.g. a
// `[[repos]] path` pointing at the wrong place): refused before anything is stored, naming
// the folder and the fix.
#[tokio::test]
async fn cloud_repo_path_not_a_git_checkout_is_refused() {
    let root = tempfile::tempdir().unwrap();
    let api = root.path().join("api");
    std::fs::create_dir(&api).unwrap();
    let mut cfg = cfg_with(root.path(), "");
    cfg.repos
        .iter_mut()
        .find(|r| r.slug.as_str() == "acme/api")
        .unwrap()
        .path = Some(api.to_str().unwrap().into());
    let h = harness(cfg, vec![]);
    let e =
        h.o.spawn(cloud("x", Some("acme/api"), None))
            .await
            .unwrap_err();
    let m = neil_orchestrator::error_chain(&e);
    assert!(
        m.contains("not a git repository") && m.contains("acme/api"),
        "{m}"
    );
    assert!(h.fake.spawned().is_empty());
}

// The backend fails to start the agent (e.g. `claude` not on PATH): the session is marked
// failed, and the reason is kept for the GUI (`take_start_failure`) and in the timeline.
#[tokio::test]
async fn cloud_start_failure_is_kept_with_its_cause() {
    let root = tempfile::tempdir().unwrap();
    let proj = root.path().join("proj");
    std::fs::create_dir_all(proj.join(".git")).unwrap();
    let h = harness(cfg_with(root.path(), ""), vec![]);
    h.fake
        .fail_spawn("`claude --cloud` in /x: No such file or directory (os error 2)");
    let id = h.o.spawn(cloud("x", None, Some(&proj))).await.unwrap();
    let why = h.o.take_start_failure(&id).expect("failure kept");
    assert!(why.contains("No such file or directory"), "{why}");
    assert_eq!(h.o.take_start_failure(&id), None, "returned once");
    assert_eq!(
        h.db.get_session(&id).unwrap().status,
        neil_storage::SessionStatus::Failed
    );
}

#[tokio::test]
async fn local_session_never_takes_a_claude_ai_id_from_its_screen() {
    // a local agent printing a PR body or `git log` is not a cloud session
    let root = tempfile::tempdir().unwrap();
    let h = harness(
        cfg_with(root.path(), ""),
        vec![b"Claude-Session: https://claude.ai/code/session_01AbCdEfGh (x)\r\n".to_vec()],
    );
    let id = h.o.spawn(local("a", None)).await.unwrap();
    h.o.tick().await;
    h.o.tick().await;
    assert_eq!(h.db.get_session(&id).unwrap().cloud_session_id, None);
}
