//! A cloud session found on claude.ai has no working directory: its checkout is resolved
//! from `[[repos]]`, the work folders' `origin` remotes or a clone; teleport and
//! "alongside" use it; out-of-scope repositories are never resolved or cloned.
mod common;
use common::*;
use neil_core::{
    Location,
    config::{Config, load_str},
};
use neil_orchestrator::{CloudFollow, OrchError, SpawnRequest};
use neil_storage::SessionStatus;
use std::path::Path;
use std::process::Command;

const CSID: &str = "session_01AbCdEfGhIjKl";

fn cfg_with(root: &Path, extra: &str) -> Config {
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

fn repo_with_origin(parent: &Path, dir: &str, origin: &str) -> std::path::PathBuf {
    let p = parent.join(dir);
    std::fs::create_dir_all(&p).unwrap();
    for args in [vec!["init", "-q"], vec!["remote", "add", "origin", origin]] {
        assert!(
            Command::new("git")
                .arg("-C")
                .arg(&p)
                .args(args)
                .status()
                .unwrap()
                .success()
        );
    }
    p
}

/// An ended cloud session of `repo` with no working directory (found on claude.ai).
async fn found_session(h: &H, root: &Path, repo: &str) -> neil_core::SessionId {
    let id =
        h.o.spawn(SpawnRequest {
            task: "fix it".into(),
            location: Some(Location::Cloud),
            dir: Some(root.to_path_buf()),
            ..Default::default()
        })
        .await
        .unwrap();
    let mut row = h.db.get_session(&id).unwrap();
    row.id = "55555555-5555-7555-8555-555555555555".parse().unwrap();
    row.status = SessionStatus::Exited;
    row.cloud_session_id = Some(CSID.into());
    row.work_dir = None;
    row.repo = Some(repo.into());
    row.profile = "work".into();
    h.db.insert_session(&row).unwrap();
    row.id
}

#[tokio::test]
async fn found_session_resolves_by_remote_with_no_repos_config() {
    let root = tempfile::tempdir().unwrap();
    let api = repo_with_origin(root.path(), "somewhere", "git@github.com:Acme/API.git");
    let h = harness(cfg_with(root.path(), ""), vec![]);
    assert_eq!(
        h.o.session_checkout_blocking("work", "acme/api"),
        Some(api.clone())
    );
    // The views read the same answer without blocking once the scan is done.
    assert_eq!(h.o.session_checkout("work", "acme/api"), Some(api));
    assert_eq!(h.o.session_checkout("work", "acme/none"), None);
}

#[tokio::test]
async fn no_checkout_teleport_says_where_to_add_it() {
    let root = tempfile::tempdir().unwrap();
    let h = harness(cfg_with(root.path(), ""), vec![]);
    let id = found_session(&h, root.path(), "acme/api").await;
    let e =
        h.o.follow_cloud(&id, CloudFollow::Teleport)
            .await
            .unwrap_err();
    assert!(
        matches!(&e, OrchError::NotResumable(m) if m.contains("No checkout of acme/api known: add it under Settings → Repositories (slug + path)")),
        "{e:?}"
    );
    let e = h.o.alongside(&id, "claude/fix").await.unwrap_err();
    assert!(
        e.to_string().contains("No checkout of acme/api known"),
        "{e}"
    );
}

#[tokio::test]
async fn out_of_scope_repository_is_never_resolved_or_cloned() {
    let root = tempfile::tempdir().unwrap();
    repo_with_origin(root.path(), "api", "https://github.com/acme/api.git");
    let h = harness(cfg_with(root.path(), "repos = [\"other/*\"]\n"), vec![]);
    assert_eq!(h.o.session_checkout_blocking("work", "acme/api"), None);
    assert_eq!(h.o.session_checkout("work", "acme/api"), None);
    assert!(h.o.clone_plan("work", "acme/api").is_none());
    let id = found_session(&h, root.path(), "acme/api").await;
    let e =
        h.o.follow_cloud(&id, CloudFollow::Teleport)
            .await
            .unwrap_err();
    assert!(e.to_string().contains("No checkout of acme/api"), "{e}");
    let e = h.o.clone_checkout(&id).await.unwrap_err();
    assert!(e.to_string().contains("out of scope"), "{e}");
    // Nothing was cloned next to the checkout.
    let names: Vec<_> = std::fs::read_dir(root.path())
        .unwrap()
        .map(|e| e.unwrap().file_name().to_string_lossy().into_owned())
        .collect();
    assert_eq!(names, vec!["api"]);
}

#[tokio::test]
async fn clone_of_an_unreachable_repository_leaves_nothing_and_says_why() {
    let root = tempfile::tempdir().unwrap();
    let h = harness(cfg_with(root.path(), ""), vec![]);
    // A repository that cannot be reached (no network in tests: git fails fast either way).
    let id = found_session(
        &h,
        root.path(),
        "neil-test-nonexistent-owner/no-such-repo-xyz",
    )
    .await;
    let plan =
        h.o.clone_plan("work", "neil-test-nonexistent-owner/no-such-repo-xyz");
    let _ = plan;
    let e = h.o.clone_checkout(&id).await;
    if let Err(e) = e {
        let m = e.to_string();
        assert!(m.contains("git clone https://github.com/"), "{m}");
    }
    assert!(!root.path().join("no-such-repo-xyz").exists());
}
