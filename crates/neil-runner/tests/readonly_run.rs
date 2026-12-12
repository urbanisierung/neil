//! The run shapes (`tui10-run`): argv goldens, and no write shape for workflow runs
//! (no re-run, cancel or dispatch). Demo data only.
use neil_core::RepoSlug;
use neil_runner::{BranchName, Shape, WorkflowRef, deny_scan};

fn repo() -> RepoSlug {
    "acme/widgets".parse().unwrap()
}

fn s(v: &[&str]) -> Vec<String> {
    v.iter().map(|x| x.to_string()).collect()
}

#[test]
fn workflow_list_argv() {
    let r = Shape::GhWorkflowList { repo: repo() }.render();
    assert_eq!(r.program(), "gh");
    assert_eq!(
        r.argv(),
        s(&[
            "workflow",
            "list",
            "-R",
            "acme/widgets",
            "--limit",
            "100",
            "--json",
            "id,name,path,state"
        ])
    );
    deny_scan(&r).unwrap();
}

#[test]
fn run_list_argv_with_and_without_filters() {
    let fields = "databaseId,name,status,conclusion,headBranch,headSha,event,createdAt,url";
    let all = Shape::GhRunList {
        repo: repo(),
        workflow: None,
        branch: None,
    }
    .render();
    assert_eq!(
        all.argv(),
        s(&[
            "run",
            "list",
            "-R",
            "acme/widgets",
            "--limit",
            "5",
            "--json",
            fields
        ])
    );
    let one = Shape::GhRunList {
        repo: repo(),
        workflow: Some(WorkflowRef::new("CI").unwrap()),
        branch: Some(BranchName::new("main").unwrap()),
    }
    .render();
    assert_eq!(
        one.argv(),
        s(&[
            "run",
            "list",
            "-R",
            "acme/widgets",
            "--workflow=CI",
            "--branch=main",
            "--limit",
            "5",
            "--json",
            fields
        ])
    );
    deny_scan(&one).unwrap();
}

#[test]
fn a_workflow_named_like_a_denied_word_is_still_one_argument() {
    for w in ["release", "tag", "push", "deploy prod.yml"] {
        let r = Shape::GhRunList {
            repo: repo(),
            workflow: Some(WorkflowRef::new(w).unwrap()),
            branch: Some(BranchName::new("release").unwrap()),
        }
        .render();
        deny_scan(&r).unwrap_or_else(|e| panic!("{w}: {e}"));
    }
}

#[test]
fn a_workflow_never_looks_like_a_flag() {
    for bad in [
        "",
        "-x",
        "--force",
        " ci",
        "ci ",
        "a;b",
        "a\nb",
        &"x".repeat(101),
    ] {
        assert!(WorkflowRef::new(bad).is_err(), "{bad:?}");
    }
    assert!(WorkflowRef::new("deploy.yml").is_ok());
    assert!(WorkflowRef::new("12345").is_ok());
}

#[test]
fn the_run_shapes_are_reads_and_nothing_writes_runs() {
    assert!(!Shape::GhWorkflowList { repo: repo() }.is_write());
    let list = Shape::GhRunList {
        repo: repo(),
        workflow: None,
        branch: None,
    };
    assert!(!list.is_write());
    // No shape re-runs, cancels or dispatches a workflow.
    for n in Shape::NAMES {
        for bad in [
            "rerun",
            "cancel",
            "dispatch",
            "workflow_run",
            "workflow_run_",
        ] {
            assert!(!n.contains(bad), "{n}");
        }
    }
    for w in Shape::WRITE_NAMES {
        assert!(!w.contains("run") && !w.contains("workflow"), "{w}");
    }
    // The rendered argv of the run reads never has a verb that changes a run.
    let r = list.render();
    for v in ["rerun", "cancel", "delete", "watch", "disable", "enable"] {
        assert!(r.argv().iter().all(|a| a != v), "{v}");
    }
}
