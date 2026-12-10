//! The window's session detail hook (round 3 WP6): commits and files of a briefed session.
//! Read-only and blocking (the GUI calls it on the blocking thread, at most once per selection
//! rest): one conditional `gh api` GET of the branch compare for a cloud session (with that
//! profile's own `gh` login, so Neil reads no token), `git status` for an ended local one
//! (`--no-optional-locks`: never writes the index). No side effects on any repository.
use neil_core::detail::Outcome;
use neil_runner::{BranchName, ClaudeBranch, ProcessExec, Redactor, Runner, RunnerPolicy, SafeDir};
use neil_ui::brief::DetailTarget;
use std::{
    collections::HashMap,
    path::PathBuf,
    sync::{Arc, Mutex},
};

/// Default branches already read, by repository (they rarely change while Neil runs).
type Bases = Mutex<HashMap<String, BranchName>>;

fn runner_for(cfg: &neil_core::config::Config, profile: &str) -> Arc<Runner<ProcessExec>> {
    match neil_core::config::profile::profile(cfg, profile).and_then(|p| p.gh_config_dir.clone()) {
        Some(dir) => crate::source::gh_login_runner(&dir),
        None => Arc::new(Runner::new(
            ProcessExec::from_env(std::env::vars()),
            RunnerPolicy::read_only(),
            Redactor::default(),
        )),
    }
}

/// The hook for `cfg`. Runners are made once per profile.
pub fn hook(cfg: &neil_core::config::Config) -> Arc<neil_ui::handle::ListsFn> {
    let cfg = cfg.clone();
    let runners: Mutex<HashMap<String, Arc<Runner<ProcessExec>>>> = Mutex::default();
    let bases: Arc<Bases> = Arc::default();
    let local = Arc::new(Runner::new(
        ProcessExec::from_env(std::env::vars()),
        RunnerPolicy::read_only(),
        Redactor::default(),
    ));
    Arc::new(move |t: &DetailTarget, etag: Option<&str>| {
        let fail = |cause: String| Outcome::Failed { cause };
        let Ok(rt) = tokio::runtime::Handle::try_current() else {
            return fail("no runtime".into());
        };
        match t {
            DetailTarget::Cloud {
                profile,
                repo,
                branch,
            } => {
                let (Ok(slug), Ok(b)) = (repo.parse(), ClaudeBranch::new(branch)) else {
                    return fail("repository or branch name not readable".into());
                };
                let runner = runners
                    .lock()
                    .unwrap_or_else(|e| e.into_inner())
                    .entry(profile.clone())
                    .or_insert_with(|| runner_for(&cfg, profile))
                    .clone();
                let known = bases
                    .lock()
                    .unwrap_or_else(|e| e.into_inner())
                    .get(repo)
                    .cloned();
                rt.block_on(async {
                    let base = match known {
                        Some(b) => b,
                        None => match neil_github::detail::default_branch(&runner, &slug).await {
                            Ok(b) => {
                                bases
                                    .lock()
                                    .unwrap_or_else(|e| e.into_inner())
                                    .insert(repo.clone(), b.clone());
                                b
                            }
                            Err(c) => return fail(c),
                        },
                    };
                    neil_github::detail::fetch_cloud(&runner, &slug, &base, &b, etag).await
                })
            }
            DetailTarget::Local { dir } => {
                let d = PathBuf::from(dir);
                let Ok(safe) = SafeDir::new(&d, std::slice::from_ref(&d)) else {
                    return fail("working directory is gone".into());
                };
                rt.block_on(neil_github::detail::fetch_local(&local, safe))
            }
        }
    })
}
