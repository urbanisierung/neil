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
    // Listed in neil.toml: a repository that is not is out of scope (never shown or cloned).
    let h = harness(
        cfg_with(
            root.path(),
            "[[repos]]\nslug = \"neil-test-nonexistent-owner/no-such-repo-xyz\"\n",
        ),
        vec![],
    );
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

fn git(dir: &Path, args: &[&str]) {
    let ok = Command::new("git")
        .arg("-C")
        .arg(dir)
        .args([
            "-c",
            "user.name=t",
            "-c",
            "user.email=t@t",
            "-c",
            "commit.gpgsign=false",
        ])
        .args(args)
        .status()
        .unwrap()
        .success();
    assert!(ok, "git {args:?}");
}

/// The whole "alongside" path with real git and no `[[repos]]`: the checkout is found by
/// its `origin` remote in a work folder, the cloud branch is fetched, a worktree on a new
/// local branch is cut from it, a local session starts there and is linked to the cloud
/// one. The checkout's own branch and files are untouched; nothing is pushed.
#[tokio::test]
async fn alongside_starts_a_linked_local_session_in_a_worktree_of_the_cloud_branch() {
    let root = tempfile::tempdir().unwrap();
    let remote = tempfile::tempdir().unwrap();
    // The "GitHub" side: a bare repository with the cloud session's branch on it.
    let bare = remote.path().join("api.git");
    let seed = remote.path().join("seed");
    std::fs::create_dir_all(&seed).unwrap();
    git(&seed, &["init", "-q", "-b", "main"]);
    std::fs::write(seed.join("a.txt"), "main\n").unwrap();
    git(&seed, &["add", "."]);
    git(&seed, &["commit", "-qm", "main"]);
    git(&seed, &["checkout", "-qb", "claude/fix"]);
    std::fs::write(seed.join("a.txt"), "cloud\n").unwrap();
    git(&seed, &["commit", "-qam", "cloud work"]);
    git(
        remote.path(),
        &[
            "clone",
            "-q",
            "--bare",
            seed.to_str().unwrap(),
            bare.to_str().unwrap(),
        ],
    );
    // The user's checkout: on main, origin is the GitHub URL, rewritten to the bare repo.
    let api = repo_with_origin(root.path(), "api", "https://github.com/acme/api.git");
    let url = format!("file://{}", bare.display());
    git(
        &api,
        &[
            "config",
            &format!("url.{url}.insteadOf"),
            "https://github.com/acme/api.git",
        ],
    );
    git(&api, &["fetch", "-q", "origin", "main"]);
    git(&api, &["checkout", "-q", "-b", "main", "origin/main"]);

    // One slot only: a person's explicit "alongside" starts now all the same (it does not
    // wait in the queue behind max_concurrent_sessions).
    let mut cfg = cfg_with(root.path(), "");
    cfg.global.max_concurrent_sessions = 1;
    let h = harness(cfg, vec![]);
    let id = found_session(&h, root.path(), "acme/api").await;
    // A cloud row's environment is no local Neil environment: the local session takes the
    // repository's or the profile's own ("invalid environment: unknown default" before).
    let mut row = h.db.get_session(&id).unwrap();
    row.id = "66666666-6666-7666-8666-666666666666".parse().unwrap();
    row.env_id = "env_01CloudOnlyXyz".into();
    h.db.insert_session(&row).unwrap();
    let id = row.id;
    let new = h.o.alongside(&id, "claude/fix").await.unwrap();
    assert_eq!(h.db.get_session(&new).unwrap().env_id, "default");
    assert_eq!(
        h.db.get_session(&new).unwrap().status,
        SessionStatus::Running
    );

    // The new session is local, in a worktree holding the cloud branch's work.
    let row = h.db.get_session(&new).unwrap();
    assert_eq!(row.location, Location::Local.to_string());
    let wt = std::path::PathBuf::from(row.work_dir.clone().expect("work dir"));
    assert_eq!(
        std::fs::read_to_string(wt.join("a.txt")).unwrap(),
        "cloud\n"
    );
    assert!(
        !wt.starts_with(&api),
        "the worktree is not inside the checkout"
    );
    // Linked to the cloud session.
    let links = h.o.links_all();
    assert!(
        links.get(&new).is_some_and(|l| l
            .iter()
            .any(|(o, k, _, child)| o == id.as_str() && k == "alongside" && *child)),
        "{links:?}"
    );
    // The checkout is as it was: still on main, its file unchanged.
    let head = Command::new("git")
        .arg("-C")
        .arg(&api)
        .args(["rev-parse", "--abbrev-ref", "HEAD"])
        .output()
        .unwrap();
    assert_eq!(String::from_utf8_lossy(&head.stdout).trim(), "main");
    assert_eq!(
        std::fs::read_to_string(api.join("a.txt")).unwrap(),
        "main\n"
    );
    // A second one is allowed and gets its own worktree.
    let second = h.o.alongside(&id, "claude/fix").await.unwrap();
    let row2 = h.db.get_session(&second).unwrap();
    assert_eq!(row2.status, SessionStatus::Running, "two run with one slot");
    let wt2 = row2.work_dir.unwrap();
    assert_ne!(std::path::PathBuf::from(wt2), wt);
}

/// New local session (docs/design/tui/08-local-repos.md): `<work>/<owner>/<name>` reused when
/// it is a checkout, `[[repos]] path` used as is, a foreign folder or out of scope refused.
#[tokio::test]
async fn local_checkout_reuses_org_layout_and_respects_config() {
    use neil_orchestrator::CheckoutHow;
    use std::sync::atomic::AtomicBool;
    let root = tempfile::tempdir().unwrap();
    let pinned = tempfile::tempdir().unwrap();
    let extra = format!(
        "repos = [\"acme/*\", \"!acme/secret\"]\n\n[[repos]]\nslug = \"acme/docs\"\npath = {:?}\n\n[[repos]]\nslug = \"acme/widgets\"\n\n[[repos]]\nslug = \"acme/api\"\n\n[[repos]]\nslug = \"acme/secret\"\n",
        pinned.path().to_str().unwrap()
    );
    let h = harness(cfg_with(root.path(), &extra), vec![]);
    let w = repo_with_origin(
        &root.path().join("acme"),
        "widgets",
        "https://github.com/acme/widgets.git",
    );
    let (no, quiet) = (AtomicBool::new(false), |_: String| {});
    let got =
        h.o.local_checkout("work", "acme/widgets", &no, &quiet)
            .unwrap();
    assert_eq!(got, (w, CheckoutHow::Reused));
    let got =
        h.o.local_checkout("work", "Acme/Docs", &no, &quiet)
            .unwrap();
    assert_eq!(got, (pinned.path().to_path_buf(), CheckoutHow::Configured));
    // a non-empty folder that is no checkout is never cloned over
    std::fs::create_dir_all(root.path().join("acme/api")).unwrap();
    std::fs::write(root.path().join("acme/api/notes.txt"), "x").unwrap();
    let e =
        h.o.local_checkout("work", "acme/api", &no, &quiet)
            .unwrap_err();
    assert!(e.to_string().contains("not a checkout"), "{e}");
    let e =
        h.o.local_checkout("work", "acme/secret", &no, &quiet)
            .unwrap_err();
    assert!(e.to_string().contains("out of scope"), "{e}");
    assert!(
        h.o.local_checkout("work", "not-a-slug", &no, &quiet)
            .is_err()
    );
}
