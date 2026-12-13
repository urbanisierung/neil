//! The Home views' store in the real app (6.8-6.10): local metadata is the database's; the
//! planner, running a plan, accounts and login are added by the view lane (V2).
use crate::wire::Wire;
use neil_core::project::{ActivityId, ProjectId};
use neil_tui::views::home::store::{
    AccountLine, AgentChoice, LocalStart, Login, PrLine, PromptLine, RepoCand, RepoKind,
    SessionProfile, Snapshot, Store,
};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};

pub struct DesktopStore {
    pub w: Arc<Wire>,
    /// Set by `plan_cancel`: the running planner child is killed.
    cancel: Arc<AtomicBool>,
    /// The app's runtime, captured where the store is made: the TUI calls the store from
    /// its own job threads, which have no runtime context of their own.
    rt: Option<tokio::runtime::Handle>,
}

impl DesktopStore {
    /// Call inside the app's runtime (the start of sessions runs on it).
    pub fn new(w: Arc<Wire>) -> Self {
        Self {
            w,
            cancel: Arc::default(),
            rt: tokio::runtime::Handle::try_current().ok(),
        }
    }
}

/// The runtime a blocking store call runs async work on: the captured one, else the
/// caller's own. Never call from a runtime worker thread (`block_on` would panic there).
fn runtime(captured: Option<&tokio::runtime::Handle>) -> Result<tokio::runtime::Handle, String> {
    captured
        .cloned()
        .or_else(|| tokio::runtime::Handle::try_current().ok())
        .ok_or_else(|| "no runtime to start sessions".into())
}

/// What a failed `gh` read says, for a status line (no secret: the runner redacted it).
fn gh_why(e: neil_github::gh::GhError) -> String {
    match e.unavailable() {
        Some(why) => why.to_string(),
        None => e.to_string().chars().take(160).collect(),
    }
}

/// Whether `slug` matches a scope entry (`owner/name`, `owner/*` or `*`; any case).
fn matches_entry(pat: &str, slug: &str) -> bool {
    let (p, s) = (
        pat.trim().to_ascii_lowercase(),
        slug.trim().to_ascii_lowercase(),
    );
    match p.strip_suffix("/*") {
        _ if p == "*" => true,
        Some(owner) => s.split_once('/').is_some_and(|(o, _)| o == owner),
        None => p == s,
    }
}

/// Repository suggestions, best first: checked out, then preferred (exact entries, then
/// the known repositories a wildcard entry matches), deduplicated, scope applied.
fn order_repos(
    cfg: &neil_core::config::Config,
    profile: &str,
    checkouts: Vec<String>,
    prefs: Vec<String>,
    known: Vec<String>,
) -> Vec<RepoCand> {
    let exact = |s: &String| !s.contains('*') && !s.starts_with('!') && s.contains('/');
    let wild: Vec<&String> = prefs
        .iter()
        .filter(|s| s.contains('*') && !s.starts_with('!'))
        .collect();
    let mut out: Vec<RepoCand> = vec![];
    let mut put = |v: Vec<String>, kind: RepoKind| {
        for s in in_scope_ordered(cfg, profile, v) {
            if !out.iter().any(|c| c.slug.eq_ignore_ascii_case(&s)) {
                out.push(RepoCand::new(s, kind));
            }
        }
    };
    put(checkouts, RepoKind::Checkout);
    let mut p: Vec<String> = prefs.iter().filter(|s| exact(s)).cloned().collect();
    let mut k: Vec<String> = known
        .into_iter()
        .filter(|r| wild.iter().any(|w| matches_entry(w, r)))
        .collect();
    k.sort_by_key(|s| s.to_ascii_lowercase());
    p.extend(k);
    put(p, RepoKind::Preferred);
    out
}

impl DesktopStore {
    /// Archives the session through the orchestrator: it stops the process (and the
    /// session's own children) and records the archive. A session that is archived or gone
    /// already is fine. Blocks (a job thread); needs the runtime like starting a session.
    fn stop_session(&self, id: &neil_core::SessionId) -> Result<(), String> {
        match self.w.db.get_session(id) {
            Ok(r) if r.archived_at.is_some() => return Ok(()),
            Err(neil_storage::StorageError::NotFound) => return Ok(()),
            _ => {}
        }
        let h = runtime(self.rt.as_ref())?;
        h.block_on(
            self.w
                .orchestrator
                .archive_by(id, neil_board::Surface::Local),
        )
        .map_err(|e| e.to_string())
    }
}

/// Files the activity of session `new` into the project of session `next_to` (a handoff
/// start: the new row shows next to the old one). Best effort. Blocks.
fn file_next_to(db: &neil_storage::Db, new: &neil_core::SessionId, next_to: &neil_core::SessionId) {
    let now = neil_tui::views::home::store::time_now();
    let _ = db.activities_refresh(&[], now);
    let Ok(acts) = db.activities(neil_storage::ActivityScope::All) else {
        return;
    };
    let find = |k: &str| acts.iter().find(|a| a.key == k);
    if let (Some(n), Some(p)) = (
        find(new.as_str()),
        find(next_to.as_str()).and_then(|a| a.project_id),
    ) && n.project_id.is_none()
    {
        let _ = db.assign(&[n.id], p);
    }
}

impl DesktopStore {
    /// Whether profile `profile` may use `repo` in the cloud (the config's scopes).
    fn cloud_allowed(&self, profile: &str) -> impl Fn(&str) -> bool + Send + 'static {
        let f = neil_core::scope_filter::ScopeFilter::new(&self.w.cfg);
        let profile = profile.to_string();
        move |r: &str| f.visible(&profile, true, Some(r))
    }

    /// The last prompt of local session `row` from its claude transcript (the newest 2 MiB).
    fn last_prompt(&self, row: &neil_storage::SessionRow) -> Option<String> {
        use std::io::{Read, Seek};
        let cwd = row.work_dir.as_deref()?;
        let dir = crate::ledger_cmd::config_dir_of(&self.w.cfg, &row.profile, home().as_deref())?;
        let file = neil_core::ledger::paths::main_path(&dir, cwd, row.id.as_str());
        let mut f = std::fs::File::open(file).ok()?;
        let len = f.metadata().ok()?.len();
        f.seek(std::io::SeekFrom::Start(len.saturating_sub(2 << 20)))
            .ok()?;
        let mut buf = vec![];
        f.read_to_end(&mut buf).ok()?;
        neil_orchestrator::handoff::last_prompt(&buf[..])
    }
}

impl Store for DesktopStore {
    fn handoff_links(&self) -> Result<Vec<neil_orchestrator::handoff::Link>, String> {
        Ok(self.w.orchestrator.handoff_links())
    }
    fn handoff_checks(
        &self,
        s: &neil_core::SessionId,
    ) -> Result<(Vec<neil_orchestrator::handoff::Check>, String), String> {
        use neil_orchestrator::handoff as h;
        let row = self.w.db.get_session(s).map_err(|e| e.to_string())?;
        if row.location != "local" {
            return Err("only a local session continues in the cloud".into());
        }
        let dir = row.work_dir.clone().ok_or("the session has no folder")?;
        let facts = h::read_facts(std::path::Path::new(&dir));
        let checks = h::checks_of(&facts, &self.cloud_allowed(&row.profile));
        let brief = h::brief(&h::BriefInput {
            title: row.title.clone(),
            repo: facts.repo.clone(),
            branch: facts.branch.clone(),
            last_prompt: self.last_prompt(&row),
            status: checks
                .iter()
                .map(|c| format!("{} {}", c.glyph(), c.line))
                .collect(),
        });
        Ok((checks, brief))
    }
    fn handoff_ask_push(&self, s: &neil_core::SessionId) -> Result<String, String> {
        let o = self.w.orchestrator.clone();
        let id = s.clone();
        runtime(self.rt.as_ref())?
            .block_on(async move { o.handoff_ask_push(&id).await })
            .map(|()| "Asked the session to commit and push; r checks again".into())
            .map_err(|e| e.to_string())
    }
    fn handoff_cloud(&self, s: &neil_core::SessionId, brief: &str) -> Result<String, String> {
        let row = self.w.db.get_session(s).map_err(|e| e.to_string())?;
        let allowed = Box::new(self.cloud_allowed(&row.profile));
        let (o, id, brief) = (self.w.orchestrator.clone(), s.clone(), brief.to_string());
        let new = runtime(self.rt.as_ref())?
            .block_on(async move { o.handoff_to_cloud(&id, &brief, allowed).await })
            .map_err(|e| e.to_string())?;
        file_next_to(&self.w.db, &new, s);
        Ok("Started in the cloud: the rows are linked (→ / ←)".into())
    }
    fn handoff_route(
        &self,
        s: &neil_core::SessionId,
    ) -> Result<neil_orchestrator::branch_here::LocalRoute, String> {
        self.w.orchestrator.handoff_local_route(s)
    }
    fn handoff_local(&self, s: &neil_core::SessionId, teleport: bool) -> Result<String, String> {
        let (o, id) = (self.w.orchestrator.clone(), s.clone());
        let new = runtime(self.rt.as_ref())?
            .block_on(async move { o.handoff_to_local(&id, teleport).await })
            .map_err(|e| e.to_string())?;
        file_next_to(&self.w.db, &new, s);
        Ok(if teleport {
            "Teleported: the session continues here".into()
        } else {
            "Started alongside: a local session on its own branch".into()
        })
    }
    fn grants(&self) -> Result<Vec<neil_orchestrator::grants::Grant>, String> {
        Ok(self.w.orchestrator.live_grants())
    }
    fn grant_call(
        &self,
        s: &neil_core::SessionId,
    ) -> Result<neil_orchestrator::grants::Pending, String> {
        let o = &self.w.orchestrator;
        if let Some(why) = o.grant_unavailable(s) {
            return Err(why.into());
        }
        o.grant_pending(s)
            .ok_or_else(|| "no MCP tool prompt is waiting in this session".into())
    }
    fn grant_create(&self, spec: neil_orchestrator::grants::Spec) -> Result<String, String> {
        let o = self.w.orchestrator.clone();
        runtime(self.rt.as_ref())?
            .block_on(async move { o.create_grant(spec, neil_board::Surface::Local).await })
    }
    fn grant_revoke(&self, id: Option<&str>) -> Result<usize, String> {
        let o = self.w.orchestrator.clone();
        let id = id.map(str::to_string);
        Ok(runtime(self.rt.as_ref())?.block_on(async move {
            match id {
                Some(id) => usize::from(o.revoke_grant(&id).await),
                None => o.revoke_all_grants().await,
            }
        }))
    }
    fn snapshot(&self) -> Result<Snapshot, String> {
        let mut s = self.w.db.snapshot()?;
        // Rows of a plugin that cannot answer show `…` and say why (in memory only).
        #[cfg(feature = "plugins")]
        crate::plugin::items::mark_down(&mut s);
        // The picker lists only what the config's scopes let through.
        let f = neil_core::scope_filter::ScopeFilter::new(&self.w.cfg);
        let keep: std::collections::HashSet<_> = s
            .acts
            .iter()
            .filter(|a| {
                f.visible(
                    a.account.as_deref().unwrap_or(""),
                    a.kind == neil_core::project::ActivityKind::Cloud,
                    a.repo.as_deref(),
                )
            })
            .map(|a| a.id)
            .collect();
        s.candidates.retain(|id| keep.contains(id));
        s.services = crate::services::views();
        Ok(s)
    }
    fn session_refs(
        &self,
        a: &neil_storage::ActivityRow,
    ) -> Result<Vec<neil_tui::views::home::store::BranchLine>, String> {
        crate::session_refs::read(&self.w.db, &neil_core::onboard::SystemProbe, a)
    }
    fn agent_usage(
        &self,
        a: &neil_storage::ActivityRow,
    ) -> Option<neil_core::ledger::agents::AgentUsage> {
        let id: neil_core::SessionId = a.key.parse().ok()?;
        let row = self.w.db.get_session(&id).ok()?;
        let agent: neil_core::Agent = row.agent.parse().ok()?;
        let kind = neil_core::agents::spec(&self.w.cfg, agent)?.usage;
        if row.location != "local" || !kind.reads_files() {
            return None;
        }
        let stored = (self.w.db.resume_info(&id).ok().flatten())
            .map(|i| i.claude_session_id)
            .filter(|i| !i.is_empty());
        let profile_env = neil_core::config::profile(&self.w.cfg, &row.profile)
            .map(|p| {
                p.launch_env(
                    std::env::var_os("HOME")
                        .map(std::path::PathBuf::from)
                        .as_deref(),
                )
            })
            .unwrap_or_default();
        let home = neil_orchestrator::agent_home_for(kind, &profile_env)?;
        let started =
            std::time::UNIX_EPOCH + std::time::Duration::from_secs(row.created_at.max(0) as u64);
        neil_core::ledger::agents::session_usage(
            kind,
            &home,
            row.work_dir.as_deref()?,
            started,
            stored.as_deref(),
        )
    }
    fn create_project_under(&self, n: &str, p: Option<ProjectId>) -> Result<ProjectId, String> {
        self.w.db.create_project_under(n, p)
    }
    fn rename_project(&self, id: ProjectId, n: &str) -> Result<(), String> {
        self.w.db.rename_project(id, n)
    }
    fn delete_project(&self, id: ProjectId) -> Result<(), String> {
        self.w.db.delete_project(id)
    }
    fn move_project(&self, id: ProjectId, p: Option<ProjectId>) -> Result<(), String> {
        self.w.db.move_project(id, p)
    }
    fn service(
        &self,
        a: ActivityId,
        act: neil_orchestrator::service::Act,
    ) -> Result<String, String> {
        crate::services::act(&self.w, a, act)
    }
    fn commands(
        &self,
        project: &str,
        repos: &[String],
    ) -> Result<(Vec<neil_core::commands::Command>, Option<String>), String> {
        Ok(crate::services::commands(&self.w, project, repos))
    }
    fn edit_command(&self, e: &neil_core::commands::Edit) -> Result<String, String> {
        neil_core::commands::edit_user(&|k| std::env::var_os(k), e)
    }
    fn run_command(
        &self,
        p: ProjectId,
        c: &neil_core::commands::Command,
        repo: Option<String>,
    ) -> Result<String, String> {
        use neil_core::plan::Step;
        let spec = neil_orchestrator::service::Spec::of_command(c, repo.clone());
        if spec.dir.is_none() && repo.is_none() {
            return Err(format!(
                "{}: no repository in this project: give it a cwd (docs/WATCHES.md)",
                c.name
            ));
        }
        let key = c.key(p);
        self.add_activity(
            p,
            &Step::AddItem {
                item: neil_core::project::ActivityKind::Service.as_str().into(),
                key: key.clone(),
                title: c.name.clone(),
                repo,
                spec: Some(spec.to_json()),
            },
        )?;
        let row = (self
            .w
            .db
            .activity_by_key(neil_core::project::ActivityKind::Service, &key))
        .map_err(|e| e.to_string())?
        .ok_or("the command's row was not stored")?;
        crate::services::act(&self.w, row.id, neil_orchestrator::service::Act::Restart)?;
        Ok(format!("Running {}", c.name))
    }
    fn archive_activity(&self, a: ActivityId) -> Result<String, String> {
        // A service stops before its row is archived (a no-op for other rows).
        crate::services::forget(a);
        neil_tui::views::home::store::archive_rows(&self.w.db, a, &|id| self.stop_session(id))
    }
    fn archive_project(&self, p: ProjectId) -> Result<String, String> {
        neil_tui::views::home::store::archive_project_with(&self.w.db, p, &|a| {
            self.archive_activity(a).map(|_| ())
        })
    }
    fn assign(&self, acts: &[ActivityId], p: ProjectId) -> Result<usize, String> {
        self.w.db.assign(acts, p)
    }
    fn start_session(&self, p: ProjectId, prompt: &str, cloud: bool) -> Result<String, String> {
        use crate::plan::PlanExecutor;
        use neil_core::plan::{Location, Step};
        let proj = self
            .w
            .db
            .project_get(p)
            .map_err(|e| e.to_string())?
            .ok_or("no such project")?;
        // Only an exact `owner/name` pattern names one repository.
        let repo = proj
            .repos
            .first()
            .filter(|r| !r.contains('*') && neil_core::project::valid_repo_pattern(r))
            .cloned();
        let step = Step::StartSession {
            repo,
            prompt: prompt.to_string(),
            account: None,
            location: Some(if cloud {
                Location::Cloud
            } else {
                Location::Local
            }),
        };
        let mut x = crate::projects_cmd::DbExecutor::new(&self.w.db, vec![]);
        x.project = Some(p);
        x.exec(&step).map_err(|e| format!("{e:#}"))?;
        let h = runtime(self.rt.as_ref())?;
        let ids = h
            .block_on(crate::projects_cmd::spawn_planned(&self.w, x.sessions))
            .map_err(|e| format!("{e:#}"))?;
        ids.first()
            .map(|id| format!("session {id} started"))
            .ok_or_else(|| "no session started".into())
    }
    fn local_repos(&self, p: ProjectId) -> Vec<RepoCand> {
        let cfg = self.w.orchestrator.cfg();
        let profile = self.w.orchestrator.active_profile();
        let mut prefs: Vec<String> = vec![];
        if let Some(pr) = neil_core::config::profile(&cfg, &profile) {
            prefs.extend(pr.repos.iter().flatten().cloned());
            prefs.extend(pr.cloud_scope.iter().flatten().cloned());
        }
        if let Ok(Some(pj)) = self.w.db.project_get(p) {
            prefs.extend(pj.repos);
        }
        prefs.extend(cfg.repos.iter().map(|r| r.slug.to_string()));
        // Repositories Neil already knows (its activities), for the wildcard entries.
        let known: Vec<String> = (self.w.db.snapshot().map(|s| s.acts).unwrap_or_default())
            .into_iter()
            .filter_map(|a| a.repo)
            .collect();
        // Blocks on the first scan of the work folders: a job thread only.
        let checkouts = (self.w.orchestrator.detected_checkouts(&profile).into_iter())
            .map(|(slug, _)| slug)
            .collect();
        order_repos(&cfg, &profile, checkouts, prefs, known)
    }
    fn open_prs(&self, repo: &str) -> Result<Vec<PrLine>, String> {
        use neil_core::onboard::{Probe, SystemProbe};
        let slug: neil_core::ids::RepoSlug =
            (repo.trim().parse()).map_err(|_| format!("{repo} is not an owner/name repository"))?;
        let gh = SystemProbe
            .which("gh")
            .ok_or("gh is not installed: type the pull request number")?;
        let v = neil_core::onboard::pick::gh_open_prs(
            &SystemProbe,
            &gh,
            &slug,
            neil_core::onboard::pick::GH_PR_LIMIT,
        );
        Ok(v.into_iter()
            .map(|(number, title)| PrLine { number, title })
            .collect())
    }
    fn pr_subs(&self) -> Result<Vec<neil_storage::PrSubRow>, String> {
        self.w.db.pr_subs().map_err(|e| e.to_string())
    }
    fn config_subs(&self) -> Vec<neil_tui::views::home::store::ConfigSubLine> {
        (self.w.orchestrator.cfg().subscription.iter())
            .map(|s| neil_tui::views::home::store::ConfigSubLine {
                id: s.id.clone(),
                kind: s.kind.clone(),
                what: match s.kind.as_str() {
                    "github" => s.repos.join(", "),
                    "claude" => format!("{} {}", s.connector, s.target).trim().to_string(),
                    _ => s.plugin.clone(),
                },
                enabled: s.enabled,
            })
            .collect()
    }
    fn pr_sub_save(&self, s: &neil_storage::PrSubRow) -> Result<i64, String> {
        s.validate()?;
        let known = (self.w.db.project_get(s.project_id)).map_err(|e| e.to_string())?;
        if known.is_none() {
            return Err("that project does not exist".into());
        }
        let at = time::OffsetDateTime::now_utc().unix_timestamp();
        let id = self.w.db.pr_sub_put(s, at).map_err(|e| e.to_string())?;
        neil_core::activity::data_changed();
        Ok(id)
    }
    fn pr_sub_remove(&self, id: i64) -> Result<(), String> {
        self.w.db.pr_sub_remove(id).map_err(|e| e.to_string())?;
        neil_core::activity::data_changed();
        Ok(())
    }
    fn pr_sub_pause(&self, id: i64, paused: bool) -> Result<(), String> {
        self.w
            .db
            .pr_sub_set_paused(id, paused)
            .map_err(|e| e.to_string())?;
        neil_core::activity::data_changed();
        Ok(())
    }
    fn repo_labels(&self, repo: &str) -> Result<Vec<String>, String> {
        use neil_core::onboard::{Probe, SystemProbe};
        let slug: neil_core::ids::RepoSlug =
            (repo.trim().parse()).map_err(|_| format!("{repo} is not an owner/name repository"))?;
        let gh = SystemProbe
            .which("gh")
            .ok_or("gh is not installed: type the label")?;
        let v = neil_core::onboard::pick::gh_labels(&SystemProbe, &gh, &slug);
        if v.is_empty() {
            return Err("no labels found (or gh is signed out): type the label".into());
        }
        Ok(v)
    }
    fn activity_state_put(
        &self,
        a: ActivityId,
        st: &neil_core::kind::ItemState,
    ) -> Result<(), String> {
        self.w
            .db
            .activity_state_put(a, st)
            .map_err(|e| e.to_string())
    }
    fn activity_state_get(&self, a: ActivityId) -> Option<neil_core::kind::ItemState> {
        self.w.db.activity_state(a).ok().flatten()
    }
    fn mention_state(
        &self,
        channel: &str,
        ts: &str,
        state: neil_storage::MentionState,
    ) -> Result<(), String> {
        match self.w.db.mention_set_state(channel, ts, state) {
            Ok(true) => Ok(()),
            Ok(false) => Err("that mention is gone".into()),
            Err(e) => Err(e.to_string()),
        }
    }
    fn row_snooze(&self, a: ActivityId, until: i64) -> Result<(), String> {
        (self.w.db.row_overlay_snooze(a, until)).map_err(|e| e.to_string())
    }
    fn utc_offset(&self) -> i64 {
        i64::from(crate::ledger_cmd::local_offset())
    }
    fn row_remind(&self, a: ActivityId, at: Option<i64>, text: &str) -> Result<(), String> {
        (self.w.db.row_remind(a, at, text)).map_err(|e| e.to_string())
    }
    fn nest(&self, child: ActivityId, parent: ActivityId) -> Result<(), String> {
        self.w
            .db
            .activity_nest(child, parent, neil_tui::views::home::store::time_now())
            .map_err(|e| e.to_string())
    }
    fn runs(&self, a: ActivityId, repo: &str) -> Result<neil_core::run::RunRead, String> {
        let slug: neil_core::ids::RepoSlug = repo
            .trim()
            .parse()
            .map_err(|_| format!("{repo} is not owner/name"))?;
        let spec = self
            .w
            .db
            .activity_spec(a)
            .map_err(|e| e.to_string())?
            .map(|j| neil_core::run::RunSpec::from_json(&j))
            .unwrap_or_default();
        let r = self.w.runner.clone();
        runtime(self.rt.as_ref())?
            .block_on(async move { neil_github::run::read(&r, &slug, &spec).await })
            .map_err(gh_why)
    }
    fn run_log(&self, repo: &str, id: u64) -> Result<String, String> {
        let slug: neil_core::ids::RepoSlug = repo
            .trim()
            .parse()
            .map_err(|_| format!("{repo} is not owner/name"))?;
        let r = self.w.runner.clone();
        runtime(self.rt.as_ref())?
            .block_on(async move { neil_github::run::failed_log(&r, &slug, id).await })
            .map_err(gh_why)
    }
    fn run_failed_step(&self, repo: &str, id: u64) -> Option<String> {
        let slug: neil_core::ids::RepoSlug = repo.trim().parse().ok()?;
        let r = self.w.runner.clone();
        runtime(self.rt.as_ref())
            .ok()?
            .block_on(async move { neil_github::run::failed_step(&r, &slug, id).await })
    }
    fn notify_failure(&self, title: &str, body: &str) {
        use neil_bridge::{NotifyKind, NotifyRequest};
        let _ =
            neil_bridge::send_notification(&NotifyRequest::new(NotifyKind::CiFailed, title, body));
    }
    fn pr_status(&self, repo: &str, number: u64) -> Option<neil_core::pr_status::PrStatus> {
        use neil_core::onboard::{Probe, SystemProbe};
        let slug: neil_core::ids::RepoSlug = repo.trim().parse().ok()?;
        let gh = SystemProbe.which("gh")?;
        neil_core::onboard::pick::gh_pr_status(&SystemProbe, &gh, &slug, number)
    }
    fn open_issues(&self, repo: &str) -> Result<Vec<neil_tui::views::home::store::PrLine>, String> {
        let slug: neil_core::RepoSlug =
            (repo.trim().parse()).map_err(|_| format!("{repo} is not an owner/name repository"))?;
        let (w, red) = (&self.w, crate::subscribe::redactor());
        let v = runtime(self.rt.as_ref())?.block_on(async {
            let me = neil_github::pr_watch::login(&w.runner).await;
            neil_github::issue::list(&w.runner, red, &slug, me.as_deref()).await
        })?;
        Ok(v.into_iter()
            .map(|l| neil_tui::views::home::store::PrLine {
                number: l.number,
                title: if l.mine {
                    format!("{} (yours)", l.title)
                } else {
                    l.title
                },
            })
            .collect())
    }
    fn issue_state(&self, repo: &str, number: u64) -> Option<neil_core::kind::ItemState> {
        let slug: neil_core::RepoSlug = repo.trim().parse().ok()?;
        let red = crate::subscribe::redactor();
        let v = runtime(self.rt.as_ref())
            .ok()?
            .block_on(neil_github::issue::view(&self.w.runner, red, &slug, number))
            .ok()?;
        let now = time::OffsetDateTime::now_utc().unix_timestamp();
        Some(neil_github::issue::as_item(&v, now))
    }
    fn issue_brief(&self, repo: &str, number: u64) -> Result<String, String> {
        let slug: neil_core::RepoSlug =
            (repo.trim().parse()).map_err(|_| format!("{repo} is not an owner/name repository"))?;
        let red = crate::subscribe::redactor();
        let v = runtime(self.rt.as_ref())?.block_on(neil_github::issue::view(
            &self.w.runner,
            red,
            &slug,
            number,
        ))?;
        Ok(neil_github::issue::brief(&v))
    }
    fn start_under(
        &self,
        parent: neil_core::project::ActivityId,
        p: ProjectId,
        prompt: &str,
        cloud: bool,
    ) -> Result<String, String> {
        use neil_core::project::ActivityKind;
        let row = (self.w.db.activity_get(parent))
            .map_err(|e| e.to_string())?
            .ok_or("the row is gone")?;
        if !row.kind.spec().parent_of_sessions {
            return Err("sessions do not file under this row".into());
        }
        let line = self.start_session(p, prompt, cloud)?;
        // `start_session` says "session <id> started"; its row files under the parent.
        let id = line.split_whitespace().nth(1).unwrap_or_default();
        let at = time::OffsetDateTime::now_utc().unix_timestamp();
        for k in [ActivityKind::Local, ActivityKind::Cloud] {
            if let Ok(Some(a)) = self.w.db.activity_by_key(k, id)
                && a.parent_id.is_none()
            {
                (self.w.db.activity_nest(a.id, parent, at)).map_err(|e| e.to_string())?;
                neil_core::activity::data_changed();
                return Ok(format!("{line}, filed under {}", row.title));
            }
        }
        Ok(line)
    }
    fn gh_repos(&self) -> Option<Vec<String>> {
        use neil_core::onboard::{Probe, SystemProbe};
        let gh = SystemProbe.which("gh")?;
        let v = neil_core::onboard::pick::gh_repo_list(&SystemProbe, &gh, 300);
        if v.is_empty() {
            return None;
        }
        let cfg = self.w.orchestrator.cfg();
        let profile = self.w.orchestrator.active_profile();
        Some(in_scope(
            &cfg,
            &profile,
            v.into_iter().map(|s| s.to_string()),
        ))
    }
    fn agents(&self) -> (Vec<AgentChoice>, neil_core::Agent) {
        let cfg = self.w.orchestrator.cfg();
        let name = self.w.orchestrator.active_profile();
        let p = neil_core::config::profile::profile(&cfg, &name).unwrap_or_default();
        (
            agent_choices(
                &cfg,
                |a| p.agent_bin(&cfg, a).to_string(),
                neil_core::local::program_installed,
            ),
            p.default_agent(),
        )
    }
    fn start_local(
        &self,
        s: &LocalStart,
        progress: &(dyn Fn(String) + Sync),
    ) -> Result<String, String> {
        use neil_orchestrator::CheckoutHow;
        let o = &self.w.orchestrator;
        let profile = o.active_profile();
        let cancel = AtomicBool::new(false);
        let mut got = vec![];
        for r in &s.repos {
            progress(format!("{r}: getting the checkout…"));
            let line = |l: String| progress(format!("{r}: {l}"));
            let (dir, how) = o
                .local_checkout(&profile, r, &cancel, &line)
                .map_err(|e| e.to_string())?;
            progress(format!(
                "{r}: {} {}",
                match how {
                    CheckoutHow::Configured => "configured",
                    CheckoutHow::Reused => "reused",
                    CheckoutHow::Cloned => "cloned into",
                },
                dir.display()
            ));
            got.push((r.clone(), dir));
        }
        let (dir, add_dirs) = neil_core::checkout::session_dirs(&got, &s.cwd)
            .ok_or("the working folder is not among the repositories")?;
        let mut req = neil_orchestrator::SpawnRequest {
            repo: Some(s.cwd.parse().map_err(|e| format!("{e}"))?),
            task: s.prompt.clone(),
            location: Some(neil_core::Location::Local),
            dir: Some(dir),
            add_dirs,
            model: s.model.clone(),
            agent: s.agent,
            ..Default::default()
        };
        if let Some(name) = &s.profile {
            // The profile's folder is ignored here: the session runs in the checkout.
            with_profile(&mut req, &load_profile(name)?);
        }
        progress("Starting the session…".into());
        let h = runtime(self.rt.as_ref())?;
        let id = h
            .block_on(crate::projects_cmd::spawn_into(
                &self.w,
                req,
                Some(s.project),
            ))
            .map_err(|e| format!("{e:#}"))?;
        Ok(format!("session {id} started in {}", s.cwd))
    }
    fn file(&self, a: ActivityId, to: Option<ProjectId>) -> Result<(), String> {
        self.w.db.file(a, to)
    }
    fn create_project(&self, n: &str, note: &str, repos: &[String]) -> Result<ProjectId, String> {
        self.w.db.create_project(n, note, repos)
    }
    fn plan(&self, prompt: &str) -> Result<neil_core::plan::Plan, String> {
        use neil_core::plan::{parse_plan, validate};
        let args = plan_argv(prompt)?;
        let exe = std::env::current_exe().map_err(|e| format!("cannot find neil: {e}"))?;
        let account = self.w.orchestrator.active_profile();
        let env = neil_core::config::profile::process_env(
            std::env::vars(),
            &neil_core::accounts::spawn_env(&self.w.cfg, &account, home().as_deref()),
            &[],
        );
        self.cancel.store(false, Ordering::Relaxed);
        let mut run = crate::plan::claude_planner_cancel(
            &exe.to_string_lossy(),
            &env,
            std::time::Duration::from_secs(180),
            self.cancel.clone(),
        );
        let out = run(&args, "")?;
        let plan = parse_plan(&out).map_err(|e| e.to_string())?;
        let ctx = crate::projects_cmd::plan_context(&self.w).map_err(|e| e.to_string())?;
        validate(&plan, &ctx).map_err(|e| e.to_string())?;
        Ok(plan)
    }
    fn plan_cancel(&self) {
        self.cancel.store(true, Ordering::Relaxed);
    }
    fn apply(&self, plan: &neil_core::plan::Plan) -> Result<Vec<String>, String> {
        crate::projects_cmd::apply_plan(&self.w, plan).map_err(|e| format!("{e:#}"))
    }
    fn item_kinds(&self) -> Vec<neil_tui::views::home::store::ItemKindLine> {
        #[cfg(feature = "plugins")]
        return crate::plugin::items::lines();
        #[cfg(not(feature = "plugins"))]
        Vec::new()
    }
    fn list_items(
        &self,
        plugin: &str,
        kind: &str,
        query: &str,
    ) -> Result<Vec<neil_tui::views::home::store::ListedItem>, String> {
        #[cfg(feature = "plugins")]
        return crate::plugin::items::list(&runtime(self.rt.as_ref())?, plugin, kind, query);
        #[cfg(not(feature = "plugins"))]
        {
            let _ = (plugin, kind, query);
            Err("this build has no plugin support (feature `plugins`)".into())
        }
    }
    fn item_actions(&self) -> Vec<neil_tui::views::home::store::ItemActionLine> {
        #[cfg(feature = "plugins")]
        return crate::plugin::items::actions();
        #[cfg(not(feature = "plugins"))]
        Vec::new()
    }
    fn run_item_action(
        &self,
        plugin: &str,
        kind: &str,
        id: &str,
        action: &str,
    ) -> Result<Option<neil_core::kind::ItemState>, String> {
        #[cfg(feature = "plugins")]
        return crate::plugin::items::run(&runtime(self.rt.as_ref())?, plugin, kind, id, action);
        #[cfg(not(feature = "plugins"))]
        {
            let _ = (plugin, kind, id, action);
            Err("this build has no plugin support (feature `plugins`)".into())
        }
    }
    fn add_activity(&self, p: ProjectId, step: &neil_core::plan::Step) -> Result<String, String> {
        use crate::plan::PlanExecutor;
        use neil_core::plan::Step;
        // The allow-list: a terminal, a watch, or a row of an item kind (`add_item`, whose
        // kind `validate` checks against `neil_core::kind::add_item_allowed`).
        if !matches!(
            step,
            Step::OpenTerminal { .. }
                | Step::WatchPr { .. }
                | Step::WatchCommand { .. }
                | Step::AddItem { .. }
        ) {
            return Err("only a terminal, a watch or an item can be added here".into());
        }
        let one = neil_core::plan::Plan {
            title: "activity".into(),
            summary: String::new(),
            steps: vec![step.clone()],
        };
        neil_core::plan::validate(&one, &Default::default()).map_err(|e| e.to_string())?;
        let mut x = crate::projects_cmd::DbExecutor::new(&self.w.db, vec![]);
        x.project = Some(p);
        x.exec(step).map_err(|e| format!("{e:#}"))
    }
    fn accounts(&self) -> Vec<AccountLine> {
        neil_core::accounts::list(&self.w.cfg, home().as_deref())
            .into_iter()
            .map(|a| AccountLine {
                name: a.name,
                label: a.label,
                login: None,
                dir: a.claude_config_dir.map(|d| d.display().to_string()),
                repos: a.repos.unwrap_or_default(),
            })
            .collect()
    }
    fn auth_status(&self, account: &str) -> String {
        use neil_core::onboard::detect::Login as L;
        // `claude auth status` of that account (a child process; no file is read).
        match neil_core::accounts::auth_status(
            &neil_core::onboard::probe::SystemProbe,
            &self.w.cfg,
            account,
            home().as_deref(),
            std::env::vars(),
            neil_core::onboard::detect::AUTH_TIMEOUT,
        ) {
            L::Present => "signed in",
            L::Absent => "not signed in",
            L::Unknown => "unknown",
        }
        .into()
    }
    fn login(&self, account: &str) -> Option<Login> {
        let h = home();
        let a = neil_core::accounts::list(&self.w.cfg, h.as_deref())
            .into_iter()
            .find(|a| a.name == account)?;
        Some(Login {
            argv: vec![a.claude_bin, "auth".into(), "login".into()],
            env: neil_core::accounts::spawn_env(&self.w.cfg, account, h.as_deref()),
        })
    }
    fn recent_models(&self) -> Vec<String> {
        self.w.db.recent_models(8).unwrap_or_default()
    }
    fn prompts(&self) -> Vec<PromptLine> {
        let Ok(d) = crate::projects_cmd::prompts_dir() else {
            return vec![];
        };
        neil_core::snippets::load_dir(&d)
            .0
            .into_iter()
            .map(|s| PromptLine {
                vars: s.vars(),
                name: s.name,
                body: s.body,
            })
            .collect()
    }
    fn prompt_save(&self, name: &str, body: &str) -> Result<(), String> {
        let d = crate::projects_cmd::prompts_dir().map_err(|e| e.to_string())?;
        neil_core::snippets::save(&d, name, body)
            .map(|_| ())
            .map_err(|e| e.to_string())
    }
    fn session_profiles(&self) -> Result<Vec<SessionProfile>, String> {
        use neil_core::session_profile as sp;
        let d = crate::projects_cmd::session_profiles_dir().map_err(|e| e.to_string())?;
        sp::ensure_example(&d).map_err(|e| format!("session profiles: {e}"))?;
        let (v, errs) = sp::load_dir(&d);
        for e in errs {
            tracing::warn!(error = %e, "session profile not loaded");
        }
        let recent = self.w.db.recent_session_profiles().unwrap_or_default();
        Ok(sp::by_recent(v, &recent))
    }
    fn session_profile_file(&self, name: &str, create: bool) -> Result<std::path::PathBuf, String> {
        use neil_core::session_profile as sp;
        let d = crate::projects_cmd::session_profiles_dir().map_err(|e| e.to_string())?;
        if create {
            return sp::create(&d, name).map_err(|e| e.to_string());
        }
        let f = sp::path(&d, name).map_err(|e| e.to_string())?;
        f.is_file()
            .then_some(f)
            .ok_or_else(|| format!("profile {name} is gone"))
    }
    fn session_profile_rename(&self, from: &str, to: &str) -> Result<(), String> {
        let d = crate::projects_cmd::session_profiles_dir().map_err(|e| e.to_string())?;
        neil_core::session_profile::rename(&d, from, to).map_err(|e| e.to_string())
    }
    fn session_profile_remove(&self, name: &str) -> Result<(), String> {
        let d = crate::projects_cmd::session_profiles_dir().map_err(|e| e.to_string())?;
        neil_core::session_profile::remove(&d, name).map_err(|e| e.to_string())
    }
    fn start_quick(&self, name: &str) -> Result<String, String> {
        let p = load_profile(name)?;
        let h = home();
        let dir = match &p.work_dir {
            Some(d) => neil_core::config::expand_home(d, h.as_deref()),
            None => {
                let data =
                    neil_core::config::expand_home(&self.w.cfg.global.data_dir, h.as_deref());
                scratch_dir(&data, name)?
            }
        };
        let mut req = neil_orchestrator::SpawnRequest {
            task: String::new(),
            title: Some(format!("{name} session")),
            location: Some(neil_core::Location::Local),
            agent: Some(neil_core::Agent::Claude),
            dir: Some(dir.clone()),
            ..Default::default()
        };
        with_profile(&mut req, &p);
        if p.work_dir.is_some()
            && let Some(sp) = req.session_profile.as_mut()
        {
            sp.extra_roots.push(dir.clone());
        }
        let rt = runtime(self.rt.as_ref())?;
        let id = rt
            .block_on(crate::projects_cmd::spawn_into(&self.w, req, None))
            .map_err(|e| format!("{e:#}"))?;
        Ok(format!(
            "Quick session {id} ({name}) started in {} — under Loose sessions",
            dir.display()
        ))
    }
    fn add_account(&self, name: &str) -> Result<String, String> {
        let env = |k: &str| std::env::var_os(k);
        let target = std::env::var_os("NEIL_CONFIG")
            .filter(|v| !v.is_empty())
            .map(std::path::PathBuf::from)
            .or_else(|| neil_core::config::user_config_path(&env))
            .ok_or("there is no place for the config file (HOME is not set)")?;
        add_profile(&target, name)
    }
    fn prompt_remove(&self, name: &str) -> Result<(), String> {
        let d = crate::projects_cmd::prompts_dir().map_err(|e| e.to_string())?;
        neil_core::snippets::remove(&d, name).map_err(|e| e.to_string())
    }
}

/// Adds `[profiles.<name>]` with `claude_config_dir = "~/.claude-<name>"` to the config file
/// at `target` (the writer keeps comments, backs up, validates). Never overwrites a profile.
fn add_profile(target: &std::path::Path, name: &str) -> Result<String, String> {
    use neil_core::onboard::write::{Edits, Mode, Op, Section, render, write};
    if !neil_core::config::profile::valid_profile_name(name) {
        return Err("A name is lower-case letters, digits, - and _ (up to 32)".into());
    }
    let existing = std::fs::read_to_string(target).ok();
    if let Some(t) = &existing {
        let cfg = neil_core::config::load_str(t)
            .map_err(|e| format!("{} does not load: {e}", target.display()))?;
        if name == "default" || cfg.profiles.contains_key(name) {
            return Err(format!("{name} exists: l signs in to it"));
        }
    }
    let dir = format!("~/.claude-{name}");
    let edits = Edits {
        ops: vec![Op::Add {
            section: Section::Profiles,
            id: name.into(),
            fields: vec![("claude_config_dir".into(), dir.clone().into())],
        }],
        ..Default::default()
    };
    let mode = if existing.is_some() {
        Mode::Edit
    } else {
        Mode::New
    };
    let text = render(
        existing.as_deref(),
        &edits,
        mode,
        &crate::connect::validator,
    )
    .map_err(|e| e.to_string())?;
    write(target, &text).map_err(|e| e.to_string())?;
    Ok(format!(
        "added [profiles.{name}] claude_config_dir = \"{dir}\" to {}",
        target.display()
    ))
}

/// Session profile `name` from the profiles folder.
fn load_profile(name: &str) -> Result<SessionProfile, String> {
    let d = crate::projects_cmd::session_profiles_dir().map_err(|e| e.to_string())?;
    let f = neil_core::session_profile::path(&d, name).map_err(|e| e.to_string())?;
    let t = std::fs::read_to_string(&f).map_err(|e| format!("profile {name}: {e}"))?;
    neil_core::session_profile::parse(name, &t).map_err(|e| format!("profile {name}: {e}"))
}

/// Adds what session profile `p` sets to `req`: instructions, model, permission mode,
/// allowed tools and `--add-dir` folders (which may also be used).
fn with_profile(req: &mut neil_orchestrator::SpawnRequest, p: &SessionProfile) {
    let h = home();
    let x = |d: &str| neil_core::config::expand_home(d, h.as_deref());
    let more: Vec<std::path::PathBuf> = p.add_dirs.iter().map(|d| x(d)).collect();
    let sp = req.session_profile.get_or_insert_with(Default::default);
    sp.extra_roots.extend(more.iter().cloned());
    sp.name = p.name.clone();
    sp.append_system_prompt = Some(p.instructions.clone()).filter(|t| !t.trim().is_empty());
    sp.permission_mode = p.permission_mode;
    req.add_dirs.extend(more);
    req.model = p.model.clone();
    req.allowed_tools = p.allowed_tools.clone();
}

/// A fresh folder for a loose session of profile `name` under the scratch root.
fn scratch_dir(data: &std::path::Path, name: &str) -> Result<std::path::PathBuf, String> {
    let root = neil_core::session_profile::scratch_root(data);
    let stamp = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_or(0, |d| d.as_millis());
    let d = root.join(format!("{name}-{stamp}"));
    std::fs::create_dir_all(&d).map_err(|e| format!("scratch folder: {e}"))?;
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        let _ = std::fs::set_permissions(&d, std::fs::Permissions::from_mode(0o700));
    }
    Ok(d)
}

fn home() -> Option<std::path::PathBuf> {
    std::env::var_os("HOME").map(std::path::PathBuf::from)
}

/// The argv of the planning child: `plan --json -- <words>` (a word that starts with `-` is
/// text). The prompt travels in argv, so a long one is refused; it is never logged.
fn plan_argv(prompt: &str) -> Result<Vec<String>, String> {
    if prompt.len() > 4096 {
        return Err("the prompt is too long for the planner (4 KB at most)".into());
    }
    let mut args = vec!["plan".to_string(), "--json".into(), "--".into()];
    args.extend(prompt.split_whitespace().map(str::to_string));
    if args.len() == 3 {
        return Err("say what you want to plan".into());
    }
    Ok(args)
}

/// `v` without duplicates (case-insensitive) and what the scope of `profile` hides (local),
/// sorted.
fn in_scope(
    cfg: &neil_core::config::Config,
    profile: &str,
    v: impl IntoIterator<Item = String>,
) -> Vec<String> {
    let mut out = in_scope_ordered(cfg, profile, v);
    out.sort_by_key(|s| s.to_ascii_lowercase());
    out
}

/// [`in_scope`] keeping the order of `v`.
fn in_scope_ordered(
    cfg: &neil_core::config::Config,
    profile: &str,
    v: impl IntoIterator<Item = String>,
) -> Vec<String> {
    let f = neil_core::scope_filter::ScopeFilter::new(cfg);
    let mut out: Vec<String> = vec![];
    for s in v {
        let s = s.trim().to_string();
        if !s.is_empty()
            && f.visible(profile, false, Some(&s))
            && !out.iter().any(|x| x.eq_ignore_ascii_case(&s))
        {
            out.push(s);
        }
    }
    out
}

/// The agent picker's rows: Claude Code, then every other agent that is installed or named
/// in `[[agent]]` (a missing one carries the hint that says how to fix it). Pure given
/// `bin_of` and `installed` (a `PATH` probe; this runs on a job).
pub fn agent_choices(
    cfg: &neil_core::config::Config,
    bin_of: impl Fn(neil_core::Agent) -> String,
    installed: impl Fn(&str) -> bool,
) -> Vec<AgentChoice> {
    let mut v = vec![];
    for a in neil_core::agents::all(cfg) {
        let bin = bin_of(a);
        let configured = cfg.agent.iter().any(|e| e.name == a.as_str());
        let mut c = if a == neil_core::Agent::Claude || installed(&bin) {
            AgentChoice::installed(a)
        } else if configured {
            AgentChoice::missing(a, &bin)
        } else {
            continue;
        };
        if let Some(s) = neil_core::agents::spec(cfg, a) {
            c.label = s.label;
            c.mark = s.mark;
        }
        v.push(c);
    }
    v
}

#[cfg(test)]
mod tests {
    #[test]
    fn agent_choices_list_installed_and_configured_agents() {
        use neil_core::Agent;
        let cfg = neil_core::config::Config {
            agent: vec![neil_core::config::schema::AgentEntry {
                name: "aider".into(),
                ..Default::default()
            }],
            ..Default::default()
        };
        let v = super::agent_choices(&cfg, |a| a.as_str().to_string(), |b| b == "codex");
        let got: Vec<(Agent, bool)> = v.iter().map(|c| (c.agent, c.installed)).collect();
        assert_eq!(
            got,
            vec![
                (Agent::Claude, true),
                (Agent::Codex, true),
                (Agent::Aider, false)
            ]
        );
        assert!(v[2].hint.contains("aider not found"), "{}", v[2].hint);
        assert_eq!(v[1].mark, "⬢");
    }

    use super::{add_profile, in_scope, order_repos, plan_argv, runtime};
    use neil_tui::views::home::store::{RepoCand, RepoKind};

    #[test]
    fn suggestions_put_checkouts_first_then_preferences() {
        let cfg: neil_core::config::Config = toml::from_str(
            "[profiles.work]\nrepos = [\"acme/zeta\", \"tools/*\", \"!acme/secret\", \"acme/*\"]\n",
        )
        .unwrap();
        let s = |v: &[&str]| v.iter().map(|x| x.to_string()).collect::<Vec<_>>();
        let got = order_repos(
            &cfg,
            "work",
            s(&["acme/widgets", "acme/secret"]),
            s(&[
                "acme/zeta",
                "tools/*",
                "!acme/secret",
                "acme/*",
                "Acme/Widgets",
            ]),
            s(&["tools/b", "tools/a", "other/x", "acme/secret"]),
        );
        assert_eq!(
            got,
            [
                RepoCand::new("acme/widgets", RepoKind::Checkout),
                RepoCand::new("acme/zeta", RepoKind::Preferred),
                RepoCand::new("tools/a", RepoKind::Preferred),
                RepoCand::new("tools/b", RepoKind::Preferred),
            ]
        );
    }

    #[test]
    fn a_thread_without_a_runtime_uses_the_captured_one() {
        let rt = tokio::runtime::Builder::new_multi_thread()
            .worker_threads(1)
            .enable_all()
            .build()
            .unwrap();
        let captured = rt.block_on(async { tokio::runtime::Handle::try_current().ok() });
        // The TUI's job threads are plain threads: no runtime context there.
        let got = std::thread::spawn(move || {
            assert!(tokio::runtime::Handle::try_current().is_err());
            let h = runtime(captured.as_ref())?;
            Ok::<_, String>(h.block_on(async { 41 + 1 }))
        })
        .join()
        .unwrap();
        assert_eq!(got, Ok(42));
        let none = std::thread::spawn(|| runtime(None).err()).join().unwrap();
        assert_eq!(none.as_deref(), Some("no runtime to start sessions"));
    }

    #[test]
    fn local_candidates_follow_the_scope() {
        let cfg: neil_core::config::Config =
            toml::from_str("[profiles.work]\nrepos = [\"acme/*\", \"!acme/secret\"]\n").unwrap();
        let v = [
            "acme/widgets",
            "Acme/Widgets",
            "acme/secret",
            "other/x",
            "acme/api",
        ];
        assert_eq!(
            in_scope(&cfg, "work", v.map(String::from)),
            ["acme/api", "acme/widgets"]
        );
    }

    #[test]
    fn add_profile_writes_once_and_keeps_the_file() {
        let d = std::env::temp_dir().join(format!("neil-addprof-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&d);
        std::fs::create_dir_all(&d).unwrap();
        let f = d.join("neil.toml");
        std::fs::write(
            &f,
            "# mine\n[profiles.work]\nclaude_config_dir = \"~/.claude-work\"\n",
        )
        .unwrap();
        let line = add_profile(&f, "side").unwrap();
        assert!(
            line.contains("[profiles.side]") && line.contains("~/.claude-side"),
            "{line}"
        );
        let t = std::fs::read_to_string(&f).unwrap();
        assert!(t.contains("# mine") && t.contains("[profiles.work]"), "{t}");
        assert!(
            t.contains("[profiles.side]") && t.contains("claude_config_dir = \"~/.claude-side\""),
            "{t}"
        );
        // An existing profile is never overwritten; a bad name is refused; the file is as it was.
        let before = t.clone();
        assert!(add_profile(&f, "side").unwrap_err().contains("exists"));
        assert!(add_profile(&f, "work").is_err());
        assert!(add_profile(&f, "Bad Name").is_err());
        assert_eq!(std::fs::read_to_string(&f).unwrap(), before);
        // No file yet: it is created.
        let g = d.join("new/neil.toml");
        add_profile(&g, "solo").unwrap();
        assert!(
            std::fs::read_to_string(&g)
                .unwrap()
                .contains("[profiles.solo]")
        );
        let _ = std::fs::remove_dir_all(&d);
    }

    #[test]
    fn cancel_ends_a_slow_planner_child_quickly() {
        use std::sync::{
            Arc,
            atomic::{AtomicBool, Ordering},
        };
        let cancel = Arc::new(AtomicBool::new(false));
        let mut run = crate::plan::claude_planner_cancel(
            "sleep",
            &[("PATH".into(), std::env::var("PATH").unwrap_or_default())],
            std::time::Duration::from_secs(60),
            cancel.clone(),
        );
        let c = cancel.clone();
        let t = std::time::Instant::now();
        std::thread::spawn(move || {
            std::thread::sleep(std::time::Duration::from_millis(200));
            c.store(true, Ordering::Relaxed);
        });
        let r = run(&["30".to_string()], "");
        assert!(r.unwrap_err().contains("cancelled"));
        assert!(
            t.elapsed() < std::time::Duration::from_secs(3),
            "{:?}",
            t.elapsed()
        );
    }

    #[test]
    fn argv_is_closed_and_long_prompts_are_refused() {
        let a = plan_argv(
            "add  invoices
-x now",
        )
        .unwrap();
        assert_eq!(a, ["plan", "--json", "--", "add", "invoices", "-x", "now"]);
        assert!(plan_argv("   ").is_err());
        assert!(plan_argv(&"a ".repeat(2100)).is_err());
        assert!(plan_argv(&"a ".repeat(2000)).is_ok());
    }
}
