//! Workflow runs through the runner (Run kind, `tui10-run`): the read shapes
//! `GhWorkflowList` and `GhRunList`, the failed log through `GhRunLogFailed`. Read-only: no
//! re-run, cancel or dispatch exists as a shape. Parsing and states live in
//! `neil_core::run`; this file only runs the shapes and explains an empty answer.

use crate::gh::GhError;
use neil_core::RepoSlug;
use neil_core::run::{self, RunLine, RunRead, RunSpec, Workflow};
use neil_runner::{BranchName, Exec, Runner, Shape, WorkflowRef};

fn parse_err(what: &str) -> GhError {
    GhError::Parse(format!("gh {what} answered something unexpected"))
}

/// The workflows of `repo`.
pub async fn workflows<E: Exec>(
    runner: &Runner<E>,
    repo: &RepoSlug,
) -> Result<Vec<Workflow>, GhError> {
    let o = runner
        .run(Shape::GhWorkflowList { repo: repo.clone() })
        .await?;
    run::parse_workflows(&o.stdout).ok_or_else(|| parse_err("workflow list"))
}

/// The latest runs (at most five) of `spec` in `repo`, newest first.
pub async fn runs<E: Exec>(
    runner: &Runner<E>,
    repo: &RepoSlug,
    spec: &RunSpec,
) -> Result<Vec<RunLine>, GhError> {
    let workflow = (spec.workflow.as_deref())
        .map(WorkflowRef::new)
        .transpose()
        .map_err(|e| GhError::Parse(e.to_string()))?;
    let branch = BranchName::new(&spec.branch).map_err(|e| GhError::Parse(e.to_string()))?;
    let o = runner
        .run(Shape::GhRunList {
            repo: repo.clone(),
            workflow,
            branch: Some(branch),
        })
        .await?;
    run::parse_runs(&o.stdout).ok_or_else(|| parse_err("run list"))
}

/// One read of a row: its runs, and when there are none, why (a workflow that does not
/// exist, a branch without runs). The workflow list is read only for that explanation.
pub async fn read<E: Exec>(
    runner: &Runner<E>,
    repo: &RepoSlug,
    spec: &RunSpec,
) -> Result<RunRead, GhError> {
    let list = runs(runner, repo, spec).await?;
    if !list.is_empty() {
        return Ok(RunRead {
            runs: list,
            note: None,
        });
    }
    let note = match &spec.workflow {
        Some(w) => match workflows(runner, repo).await {
            Ok(all) => match run::find_workflow(&all, w) {
                None => {
                    let names: Vec<&str> = all.iter().map(|x| x.name.as_str()).take(4).collect();
                    Some(format!(
                        "no workflow named {w}; known: {}",
                        names.join(", ")
                    ))
                }
                Some(_) => Some(format!("no run of {w} on {} yet", spec.branch)),
            },
            // The explanation is a bonus: a failed list is "no run yet".
            Err(_) => None,
        },
        None => Some(format!("no run on {} yet", spec.branch)),
    };
    Ok(RunRead { runs: vec![], note })
}

/// The failed steps' log of run `id` as Details show it: cleaned, redacted by the runner,
/// the end of at most [`run::LOG_CAP`] bytes.
pub async fn failed_log<E: Exec>(
    runner: &Runner<E>,
    repo: &RepoSlug,
    id: u64,
) -> Result<String, GhError> {
    let o = runner
        .run(Shape::GhRunLogFailed {
            repo: repo.clone(),
            run: id,
        })
        .await?;
    Ok(run::clean_log(&o.stdout, run::LOG_CAP))
}

/// `job · step` of the first failed step of run `id`, when its log says.
pub async fn failed_step<E: Exec>(runner: &Runner<E>, repo: &RepoSlug, id: u64) -> Option<String> {
    let o = runner
        .run(Shape::GhRunLogFailed {
            repo: repo.clone(),
            run: id,
        })
        .await
        .ok()?;
    let (job, step) = run::failed_step(&o.stdout)?;
    Some(format!("{job} · {step}"))
}
