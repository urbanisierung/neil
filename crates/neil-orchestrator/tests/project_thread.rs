//! A pasted claude.ai session link becomes a cloud row tagged with its project, and is then
//! kept as a cloud row or teleported. Demo data only (acme/widgets).
mod common;
use common::*;
use neil_core::{
    Location,
    config::{Config, load_str},
};
use neil_orchestrator::{OrchError, ThreadHint, ThreadHow};
use std::path::Path;

const CSID: &str = "session_01AbCdEfGhIjKl";
const PROJECTS: &str = r#"
[[project]]
name = "Widgets"
url = "https://claude.ai/code/proj_acme_widgets"
repos = ["acme/widgets"]

[[project]]
name = "Shared"
url = "https://claude.ai/code/proj_acme_shared"
repos = ["acme/widgets", "acme/api"]
"#;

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

fn hint(project: Option<&str>, repo: Option<&str>) -> ThreadHint {
    ThreadHint {
        project: project.map(Into::into),
        repo: repo.map(Into::into),
    }
}

#[tokio::test]
async fn cloud_keeps_a_tagged_row_and_starts_nothing() {
    let root = tempfile::tempdir().unwrap();
    let h = harness(cfg_with(root.path(), PROJECTS), vec![]);
    let out =
        h.o.follow_thread(CSID, ThreadHow::Cloud, &hint(Some("widgets"), None))
            .await
            .unwrap();
    assert!(out.created);
    assert_eq!(out.project.as_deref(), Some("Widgets"));
    let row = h.db.get_session(&out.id).unwrap();
    assert_eq!(
        (row.location.as_str(), row.state.as_str()),
        ("cloud", "in_cloud")
    );
    assert_eq!(row.cloud_session_id.as_deref(), Some(CSID));
    assert_eq!(
        row.repo.as_deref(),
        Some("acme/widgets"),
        "the project's one repo"
    );
    assert!(!neil_core::cloud_discovery::is_adopted(&row.prompt_sha));
    assert!(h.fake.spawned().is_empty(), "no process: nothing to block");
    assert_eq!(
        h.db.project_tags().unwrap(),
        [(out.id.to_string(), "Widgets".to_string())]
    );
    // the same link again: the same row, still one tag
    let again =
        h.o.follow_thread(CSID, ThreadHow::Cloud, &hint(Some("Widgets"), None))
            .await
            .unwrap();
    assert_eq!((again.id, again.created), (out.id, false));
    assert_eq!(h.db.project_tags().unwrap().len(), 1);
}

#[tokio::test]
async fn ambiguous_or_unknown_projects_leave_the_row_untagged() {
    let root = tempfile::tempdir().unwrap();
    let h = harness(cfg_with(root.path(), PROJECTS), vec![]);
    // acme/widgets is listed by two projects: no guess
    let out =
        h.o.follow_thread(CSID, ThreadHow::Cloud, &hint(None, Some("acme/widgets")))
            .await
            .unwrap();
    assert_eq!(out.project, None);
    assert!(h.db.project_tags().unwrap().is_empty());
    // no repository known and no project chosen
    let other = "session_01ZyXwVuTsRqPo";
    let out =
        h.o.follow_thread(other, ThreadHow::Cloud, &hint(None, None))
            .await
            .unwrap();
    assert_eq!(out.project, None);
    // a repository only one project lists
    let third = "session_01QwErTyUiOpAs";
    let out =
        h.o.follow_thread(third, ThreadHow::Cloud, &hint(None, Some("acme/api")))
            .await
            .unwrap();
    assert_eq!(out.project.as_deref(), Some("Shared"));
}

#[tokio::test]
async fn a_malformed_id_is_refused_before_any_row() {
    let root = tempfile::tempdir().unwrap();
    let h = harness(cfg_with(root.path(), PROJECTS), vec![]);
    for bad in ["", "session_x", "proj_acme_widgets", "session_01Ab/../x y"] {
        let r =
            h.o.follow_thread(bad, ThreadHow::Cloud, &ThreadHint::default())
                .await;
        assert!(
            matches!(r, Err(OrchError::NotResumable(_))),
            "{bad:?} {r:?}"
        );
    }
    assert!(h.db.project_tags().unwrap().is_empty());
    assert!(h.db.find_by_cloud_session_id(CSID).unwrap().is_none());
}

#[tokio::test]
async fn teleport_runs_claude_teleport_in_the_projects_checkout() {
    let root = tempfile::tempdir().unwrap();
    let checkout = root.path().join("widgets");
    std::fs::create_dir_all(&checkout).unwrap();
    assert!(
        std::process::Command::new("git")
            .arg("-C")
            .arg(&checkout)
            .args(["init", "-q"])
            .status()
            .unwrap()
            .success()
    );
    let extra = format!(
        "{PROJECTS}\n[[repos]]\nslug = \"acme/widgets\"\npath = {:?}\n",
        checkout.to_str().unwrap()
    );
    let h = harness(cfg_with(root.path(), &extra), vec![]);
    let out =
        h.o.follow_thread(CSID, ThreadHow::Teleport, &hint(Some("Widgets"), None))
            .await
            .unwrap();
    let sp = h
        .fake
        .spawned()
        .into_iter()
        .rfind(|s| s.session_id == out.id)
        .unwrap();
    assert_eq!(sp.location, Location::Local);
    assert_eq!(sp.extra.args, vec!["--teleport".to_string(), CSID.into()]);
    assert_eq!(h.db.get_session(&out.id).unwrap().location, "local");
    assert_eq!(h.db.project_tags().unwrap().len(), 1);
}

#[tokio::test]
async fn teleport_without_a_checkout_says_why_and_keeps_the_tagged_row() {
    let root = tempfile::tempdir().unwrap();
    let h = harness(cfg_with(root.path(), PROJECTS), vec![]);
    let r =
        h.o.follow_thread(CSID, ThreadHow::Teleport, &hint(Some("Widgets"), None))
            .await;
    assert!(matches!(r, Err(OrchError::NotResumable(_))), "{r:?}");
    assert!(h.fake.spawned().is_empty());
    assert_eq!(
        h.db.project_tags().unwrap().len(),
        1,
        "the row stays, tagged"
    );
}
