//! The checkout of a cloud session found on claude.ai (`SessionRow::work_dir` is only set
//! for sessions Neil spawned): how it is resolved for the views and the follow-up flows,
//! and the clone Neil offers when there is none. Out-of-scope repositories
//! (`profiles.<p>.repos` / `cloud_scope`) are never resolved and never cloned.
use crate::checkouts::{CLONE_TIMEOUT, CloneError, Lookup, run_clone};
use crate::orchestrator::{OrchError, Orchestrator, lock};
use neil_core::SessionId;
use neil_core::checkout::ClonePlan;
use std::path::PathBuf;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};

/// A clone in flight: git's latest progress line, and the cancel flag.
#[derive(Clone, Default)]
pub struct CloneJob {
    pub progress: Arc<std::sync::Mutex<String>>,
    pub cancel: Arc<AtomicBool>,
}

fn home() -> Option<PathBuf> {
    std::env::var_os("HOME").map(PathBuf::from)
}

/// What resolving a checkout reads: the config, its scope filter and the cache. Cheap to
/// clone, so a blocking thread can own one.
#[derive(Clone)]
pub(crate) struct CheckoutCtx {
    cfg: Arc<neil_core::config::Config>,
    scope: Arc<neil_core::scope_filter::ScopeFilter>,
    resolver: crate::checkouts::CheckoutResolver,
}

impl CheckoutCtx {
    /// Whether the config lets `profile` see `repo` (what it hides is never resolved or
    /// cloned).
    fn in_scope(&self, profile: &str, repo: &str) -> bool {
        self.scope.visible_at(profile, "cloud", Some(repo))
    }

    fn lookup(&self, profile: &str, repo: &str, block: bool) -> Option<PathBuf> {
        if !self.in_scope(profile, repo) {
            return None;
        }
        match self
            .resolver
            .lookup(&self.cfg, profile, repo, home().as_deref(), block)
        {
            Lookup::Found(p) => Some(p),
            _ => None,
        }
    }

    /// The checkout of a session row: its stored working directory when it is a checkout,
    /// else the resolved one. Blocks (the first scan): never on an async thread.
    pub(crate) fn row(&self, row: &neil_storage::SessionRow) -> Option<PathBuf> {
        // The stored folder only counts when it is still inside the profile's work folders
        // (what `resolve_local_dir` checks for every other use of it).
        let h = home();
        let roots = crate::checkouts::roots_of(&self.cfg, &row.profile, h.as_deref());
        let stored = row.work_dir.as_deref().and_then(|d| {
            neil_core::local::resolve_local_dir(std::path::Path::new(d), &roots, h.as_deref()).ok()
        });
        if let Some(p) = stored.filter(|p| crate::checkouts::is_checkout(p)) {
            return Some(p);
        }
        let repo = row.repo.as_deref().filter(|r| !r.is_empty())?;
        self.lookup(&row.profile, repo, true)
    }
}

/// Checkout and clone-plan reads for a whole list of views: the config, the scope filter
/// and `HOME` are read once, not per repository.
pub struct CheckoutReader {
    ctx: CheckoutCtx,
    home: Option<PathBuf>,
}

impl CheckoutReader {
    /// `(checkout, clone plan)` of `repo` for `profile`, as [`Orchestrator::session_checkout`]
    /// and [`Orchestrator::clone_plan`] answer (never blocks; a plan only without a checkout).
    pub fn view(&self, profile: &str, repo: &str) -> (Option<PathBuf>, Option<ClonePlan>) {
        let c = &self.ctx;
        if !c.in_scope(profile, repo) {
            return (None, None);
        }
        match c
            .resolver
            .lookup(&c.cfg, profile, repo, self.home.as_deref(), false)
        {
            Lookup::Found(p) => (Some(p), None),
            _ => (
                None,
                c.resolver
                    .clone_plan(&c.cfg, profile, repo, self.home.as_deref(), false),
            ),
        }
    }
}

impl Orchestrator {
    /// One [`CheckoutReader`] for a pass over many sessions.
    pub fn checkout_reader(&self) -> CheckoutReader {
        CheckoutReader {
            ctx: self.checkout_ctx(),
            home: home(),
        }
    }

    pub(crate) fn checkout_ctx(&self) -> CheckoutCtx {
        CheckoutCtx {
            cfg: self.cfg(),
            scope: self.scope(),
            resolver: self.resolver.clone(),
        }
    }

    /// The checkout of cloud session repo `repo` for the views: never blocks. `None` until
    /// the first scan of the work folders is done, and for a repository out of scope.
    pub fn session_checkout(&self, profile: &str, repo: &str) -> Option<PathBuf> {
        self.checkout_ctx().lookup(profile, repo, false)
    }

    /// [`Self::session_checkout`], scanning now when needed (a blocking thread only).
    pub fn session_checkout_blocking(&self, profile: &str, repo: &str) -> Option<PathBuf> {
        self.checkout_ctx().lookup(profile, repo, true)
    }

    /// What a clone of `repo` would do, for the views (never blocks; `None` while the scan
    /// runs, without a work folder, or for a repository out of scope).
    pub fn clone_plan(&self, profile: &str, repo: &str) -> Option<ClonePlan> {
        let c = self.checkout_ctx();
        if !c.in_scope(profile, repo) {
            return None;
        }
        c.resolver
            .clone_plan(&c.cfg, profile, repo, home().as_deref(), false)
    }

    /// Checkouts found under `profile`'s work folders: `(owner/name lowercase, folder)`.
    pub fn detected_checkouts(&self, profile: &str) -> Vec<(String, PathBuf)> {
        self.resolver
            .detected(&self.cfg(), profile, home().as_deref(), true)
    }

    /// The latest progress line of the clone running for `id`.
    pub fn clone_progress(&self, id: &SessionId) -> Option<String> {
        let j = lock(&self.clones).get(id).cloned()?;
        let p = j.progress.lock().unwrap_or_else(|e| e.into_inner()).clone();
        Some(p)
    }

    /// Cancel the clone running for `id` (it is stopped and its folder removed). Returns
    /// whether one was running.
    pub fn cancel_clone(&self, id: &SessionId) -> bool {
        match lock(&self.clones).get(id) {
            Some(j) => {
                j.cancel.store(true, Ordering::Relaxed);
                true
            }
            None => false,
        }
    }

    /// Clone the repository of cloud session `id` into its work folder, as planned by
    /// [`Self::clone_plan`], off the async threads, and remember the folder for this run.
    /// Plain `git` with the user's own credential helper: no token is read or passed.
    /// A failed or cancelled clone leaves nothing behind. Returns the new checkout.
    pub async fn clone_checkout(&self, id: &SessionId) -> Result<PathBuf, OrchError> {
        if let Some(reason) = self.safe_mode() {
            return Err(OrchError::SafeMode(reason));
        }
        let row = self.d.db.get_session(id)?;
        let repo = row.repo.clone().filter(|r| !r.is_empty()).ok_or_else(|| {
            OrchError::NotResumable("Neil knows no repository of this session".into())
        })?;
        let ctx = self.checkout_ctx();
        if !ctx.in_scope(&row.profile, &repo) {
            return Err(OrchError::NotResumable(format!(
                "{repo} is out of scope for profile {:?}: it is never cloned",
                row.profile
            )));
        }
        let job = CloneJob::default();
        {
            let mut g = lock(&self.clones);
            if g.contains_key(id) {
                return Err(OrchError::NotResumable("a clone is already running".into()));
            }
            g.insert(id.clone(), job.clone());
        }
        let (cfg, profile, r2) = (ctx.cfg.clone(), row.profile.clone(), repo.clone());
        let resolver = ctx.resolver.clone();
        let (j2, plan_repo) = (job.clone(), repo.clone());
        let res = tokio::task::spawn_blocking(move || {
            let h = home();
            // Cloned or found since the key was pressed: nothing to do.
            if let Lookup::Found(p) = resolver.lookup(&cfg, &profile, &r2, h.as_deref(), true) {
                return Ok((p, None));
            }
            let plan = resolver
                .clone_plan(&cfg, &profile, &r2, h.as_deref(), true)
                .ok_or_else(|| {
                    CloneFail::Other(format!(
                        "no folder to clone {plan_repo} into: add a work folder to the profile"
                    ))
                })?;
            let progress = |l: String| {
                *j2.progress.lock().unwrap_or_else(|e| e.into_inner()) = l;
            };
            run_clone(
                "git",
                &plan.url,
                std::path::Path::new(&plan.target),
                &j2.cancel,
                CLONE_TIMEOUT,
                &progress,
            )
            .map_err(|e| CloneFail::Git(e, plan.clone()))?;
            resolver.remember(&profile, &r2, PathBuf::from(&plan.target));
            Ok((PathBuf::from(&plan.target), Some(plan)))
        })
        .await;
        lock(&self.clones).remove(id);
        match res {
            Ok(Ok((p, _))) => Ok(p),
            Ok(Err(CloneFail::Other(m))) => Err(OrchError::NotResumable(m)),
            Ok(Err(CloneFail::Git(e, plan))) => Err(OrchError::NotResumable(match e {
                CloneError::Cancelled => "clone cancelled: nothing was left behind".to_string(),
                e => format!(
                    "clone of {repo} failed: {e}. To do it yourself: {}",
                    plan.command()
                ),
            })),
            Err(e) => Err(OrchError::NotResumable(e.to_string())),
        }
    }
}

enum CloneFail {
    Other(String),
    Git(CloneError, ClonePlan),
}

/// How [`Orchestrator::local_checkout`] got the folder.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum CheckoutHow {
    Configured,
    Reused,
    Cloned,
}

impl Orchestrator {
    /// The folder of `repo` for a new local session of `profile`
    /// (docs/design/tui/08-local-repos.md): `[[repos]] path`, else
    /// `<work_dirs[0]>/<owner>/<name>`, reused when it is a checkout (a `git fetch` runs in
    /// the background, never waited for), else cloned there with plain `git` and the user's
    /// own credential helper (no token is read or passed). Out of scope is refused. BLOCKS
    /// (scan, clone): a blocking thread only. `progress` gets git's latest progress line.
    pub fn local_checkout(
        &self,
        profile: &str,
        repo: &str,
        cancel: &AtomicBool,
        progress: &(dyn Fn(String) + Sync),
    ) -> Result<(PathBuf, CheckoutHow), OrchError> {
        use neil_core::checkout::{LocalCheckout, parse_remote, plan_local, slug_key};
        if let Some(reason) = self.safe_mode() {
            return Err(OrchError::SafeMode(reason));
        }
        let ctx = self.checkout_ctx();
        let bad = |m: String| OrchError::NotResumable(m);
        let repo = repo.trim();
        let (owner, name) = repo
            .split_once('/')
            .filter(|_| parse_remote(&format!("https://github.com/{repo}")).is_some())
            .ok_or_else(|| bad(format!("{repo:?} is not owner/name")))?;
        if !ctx.scope.visible_at(profile, "local", Some(repo)) {
            return Err(bad(format!(
                "{repo} is out of scope for profile {profile:?}: it is never cloned"
            )));
        }
        let h = home();
        let configured = (ctx.cfg.repos.iter())
            .find(|x| slug_key(x.slug.as_str()) == slug_key(repo))
            .and_then(|x| x.path.as_deref())
            .map(|p| neil_core::config::expand_home(p, h.as_deref()));
        let base =
            neil_core::config::profile(&ctx.cfg, profile).and_then(|p| p.work_dir(h.as_deref()));
        let form = ctx.resolver.form_blocking(&ctx.cfg, profile, h.as_deref());
        let state = |p: &std::path::Path| crate::checkouts::target_state(p, owner, name);
        match plan_local(owner, name, configured, base.as_deref(), form, &state).map_err(bad)? {
            LocalCheckout::Configured(p) => Ok((p, CheckoutHow::Configured)),
            LocalCheckout::Reuse(p) => {
                fetch_in_background(&p);
                Ok((p, CheckoutHow::Reused))
            }
            LocalCheckout::Clone { url, target } => {
                if let Some(org) = target.parent() {
                    std::fs::create_dir_all(org)
                        .map_err(|e| bad(format!("{} could not be created: {e}", org.display())))?;
                }
                run_clone("git", &url, &target, cancel, CLONE_TIMEOUT, progress).map_err(|e| {
                    bad(match e {
                        CloneError::Cancelled => "clone cancelled: nothing was left behind".into(),
                        e => format!(
                            "clone of {repo} failed: {e}. To do it yourself: {}",
                            ClonePlan {
                                repo: repo.into(),
                                url,
                                target: target.to_string_lossy().into_owned(),
                            }
                            .command()
                        ),
                    })
                })?;
                ctx.resolver.remember(profile, repo, target.clone());
                Ok((target, CheckoutHow::Cloned))
            }
        }
    }
}

/// `git fetch --quiet` in `dir` on its own thread; the result is only logged.
fn fetch_in_background(dir: &std::path::Path) {
    let dir = dir.to_path_buf();
    let _ = std::thread::Builder::new()
        .name("neil-git-fetch".into())
        .spawn(move || {
            let r = std::process::Command::new("git")
                .arg("-C")
                .arg(&dir)
                .args(["fetch", "--quiet"])
                .env("GIT_TERMINAL_PROMPT", "0")
                .stdin(std::process::Stdio::null())
                .stdout(std::process::Stdio::null())
                .stderr(std::process::Stdio::null())
                .status();
            tracing::debug!(dir = %dir.display(), ok = r.is_ok_and(|s| s.success()), "background fetch");
        });
}
