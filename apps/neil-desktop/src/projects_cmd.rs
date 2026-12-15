//! `neil project`, `neil accounts`, `neil prompts` (docs/design/tui/03-plan.md, phase 6 core
//! lane): the CLI over projects and activities, accounts and saved prompts. The TUI views
//! (phase 6 views lane) read the same storage and modules.
use crate::cli::{AccountsArgs, ProjectCmd, PromptsCmd};
use crate::wire::Wire;
use anyhow::{Context, Result, anyhow, bail};
use neil_core::project::ActivityKind;
use neil_storage::{ActivityRow, ActivityScope, ProjectRow};
use std::io::Write;
use std::path::PathBuf;
use std::process::ExitCode;

fn now() -> i64 {
    crate::ledger_cmd::now_unix()
}

fn project(w: &Wire, name: &str) -> Result<ProjectRow> {
    w.db.project_find(name)?
        .ok_or_else(|| anyhow!("no project {name:?} (see `neil project list`)"))
}

/// An activity by id, or by `kind:key` (e.g. `local:<session id>`, `pr:acme/api#12`).
fn activity(w: &Wire, r: &str) -> Result<ActivityRow> {
    if let Ok(id) = r.parse::<i64>() {
        return w
            .db
            .activity_get(id)?
            .ok_or_else(|| anyhow!("no activity {id}"));
    }
    let (k, key) = r
        .split_once(':')
        .ok_or_else(|| anyhow!("an activity is its id or kind:key"))?;
    let kind = ActivityKind::parse(k).ok_or_else(|| anyhow!("unknown activity kind {k:?}"))?;
    w.db.activity_by_key(kind, key)?
        .ok_or_else(|| anyhow!("no activity {r:?}"))
}

fn account_ok(w: &Wire, a: &str) -> Result<()> {
    if neil_core::config::profile(&w.cfg, a).is_none() {
        bail!(
            "unknown account {a:?} (defined: {})",
            neil_core::config::profile_names(&w.cfg).join(", ")
        );
    }
    Ok(())
}

fn line(a: &ActivityRow, suggested: Option<&str>) -> String {
    let mut s = format!("{:>5}  {:<15} {}", a.id, a.kind.label(), a.title);
    if let Some(r) = &a.repo {
        s.push_str(&format!("  [{r}]"));
    }
    if let Some(acc) = &a.account {
        s.push_str(&format!("  @{acc}"));
    }
    if let Some(p) = suggested {
        s.push_str(&format!("  → {p}?"));
    }
    s
}

fn json_activity(a: &ActivityRow) -> serde_json::Value {
    serde_json::json!({
        "id": a.id, "kind": a.kind.as_str(), "key": a.key, "project": a.project_id,
        "parent": a.parent_id, "title": a.title, "repo": a.repo, "account": a.account,
        "updated_at": a.updated_at,
    })
}

pub fn run_project(w: &Wire, c: ProjectCmd) -> Result<ExitCode> {
    let mut out = std::io::stdout().lock();
    match c {
        ProjectCmd::List { json } => {
            let ps = w.db.projects_all()?;
            if json {
                let v: Vec<_> = ps
                    .iter()
                    .map(|p| {
                        serde_json::json!({"id": p.id, "name": p.name, "note": p.note,
                        "account": p.account, "repos": p.repos, "archived": p.archived_at.is_some()})
                    })
                    .collect();
                writeln!(out, "{}", serde_json::to_string_pretty(&v)?)?;
            } else {
                for p in ps {
                    let n = w.db.activities(ActivityScope::Project(p.id))?.len();
                    writeln!(
                        out,
                        "{:>4}  {}{}  ({n} activities){}",
                        p.id,
                        p.name,
                        if p.archived_at.is_some() {
                            " (archived)"
                        } else {
                            ""
                        },
                        if p.repos.is_empty() {
                            String::new()
                        } else {
                            format!("  [{}]", p.repos.join(", "))
                        }
                    )?;
                }
            }
        }
        ProjectCmd::New {
            name,
            repo,
            account,
            note,
        } => {
            if let Some(a) = &account {
                account_ok(w, a)?;
            }
            let id = w.db.project_create(
                &name,
                &note.unwrap_or_default(),
                account.as_deref(),
                &repo,
                now(),
            )?;
            writeln!(out, "{id}")?;
        }
        ProjectCmd::Show { project: p, json } => {
            let p = project(w, &p)?;
            let acts = w.db.activities(ActivityScope::Project(p.id))?;
            if json {
                let v: Vec<_> = acts.iter().map(json_activity).collect();
                writeln!(out, "{}", serde_json::to_string_pretty(&v)?)?;
            } else {
                writeln!(out, "{} (#{})", p.name, p.id)?;
                if !p.note.is_empty() {
                    writeln!(out, "{}", p.note)?;
                }
                for a in &acts {
                    writeln!(out, "{}", line(a, None))?;
                }
            }
        }
        ProjectCmd::Rename { project: p, name } => {
            w.db.project_rename(project(w, &p)?.id, &name)?;
        }
        ProjectCmd::Repos { project: p, repo } => {
            w.db.project_set_repos(project(w, &p)?.id, &repo)?;
        }
        ProjectCmd::Account {
            project: p,
            account,
        } => {
            if let Some(a) = &account {
                account_ok(w, a)?;
            }
            w.db.project_set_account(project(w, &p)?.id, account.as_deref())?;
        }
        ProjectCmd::Archive { project: p, undo } => {
            let id = project(w, &p)?.id;
            w.db.project_archive(id, (!undo).then(now))?;
        }
        ProjectCmd::Rm { project: p } => {
            w.db.project_delete(project(w, &p)?.id)?;
        }
        ProjectCmd::Unsorted { json } => {
            w.db.activities_refresh(&[], now())?;
            let names: std::collections::HashMap<_, _> =
                w.db.projects_all()?
                    .into_iter()
                    .map(|p| (p.id, p.name))
                    .collect();
            let rows = w.db.unsorted_with_suggestions()?;
            if json {
                let v: Vec<_> = rows
                    .iter()
                    .map(|(a, s)| {
                        let mut j = json_activity(a);
                        j["suggested"] = serde_json::json!(s);
                        j
                    })
                    .collect();
                writeln!(out, "{}", serde_json::to_string_pretty(&v)?)?;
            } else {
                for (a, s) in &rows {
                    writeln!(
                        out,
                        "{}",
                        line(a, s.and_then(|s| names.get(&s)).map(String::as_str))
                    )?;
                }
            }
        }
        ProjectCmd::File {
            activity: a,
            project: p,
        } => {
            let a = activity(w, &a)?;
            let to = match p.as_deref() {
                None | Some("unsorted") => None,
                Some(p) => Some(project(w, p)?.id),
            };
            w.db.activity_file(a.id, to, now())?;
        }
        ProjectCmd::Refresh => {
            let s = w.db.activities_refresh(&[], now())?;
            writeln!(out, "{} new, {} updated", s.added, s.updated)?;
        }
        ProjectCmd::SetAccount {
            activity: a,
            account,
        } => {
            if let Some(acc) = &account {
                account_ok(w, acc)?;
            }
            w.db.activity_set_account(activity(w, &a)?.id, account.as_deref())?;
        }
    }
    Ok(ExitCode::SUCCESS)
}

pub fn run_accounts(w: &Wire, a: AccountsArgs) -> Result<ExitCode> {
    let home = std::env::var_os("HOME").map(PathBuf::from);
    if let Some(repo) = &a.repo {
        if let Some(acc) = &a.set {
            let acc = (acc != "-").then_some(acc.as_str());
            if let Some(x) = acc {
                account_ok(w, x)?;
            }
            w.db.repo_account_set(repo, acc)?;
            return Ok(ExitCode::SUCCESS);
        }
        let active = neil_core::config::active_profile_name(&w.cfg, None, None)
            .unwrap_or_else(|_| neil_core::accounts::DEFAULT_ACCOUNT.into());
        let d = neil_core::accounts::default_for_repo(
            &w.cfg,
            &w.db.repo_accounts()?,
            Some(repo),
            &active,
        );
        println!("{d}");
        return Ok(ExitCode::SUCCESS);
    }
    let probe = neil_core::onboard::probe::SystemProbe;
    for acc in neil_core::accounts::list(&w.cfg, home.as_deref()) {
        let status = if a.status {
            match neil_core::accounts::auth_status(
                &probe,
                &w.cfg,
                &acc.name,
                home.as_deref(),
                std::env::vars(),
                neil_core::onboard::detect::AUTH_TIMEOUT,
            ) {
                neil_core::onboard::detect::Login::Present => "  signed in",
                neil_core::onboard::detect::Login::Absent => "  not signed in",
                neil_core::onboard::detect::Login::Unknown => "  unknown",
            }
        } else {
            ""
        };
        let dir = acc
            .claude_config_dir
            .as_ref()
            .map(|d| format!("  {}", d.display()))
            .unwrap_or_default();
        println!("{:<16} {}{dir}{status}", acc.name, acc.label);
    }
    for (repo, acc) in w.db.repo_accounts()? {
        println!("  {repo} → {acc}");
    }
    Ok(ExitCode::SUCCESS)
}

/// `<user config folder>/prompts`.
pub fn prompts_dir() -> Result<PathBuf> {
    let env = |k: &str| std::env::var_os(k);
    let cfg = neil_core::config::user_config_path(&env)
        .context("no user config folder (set HOME or XDG_CONFIG_HOME)")?;
    Ok(neil_core::snippets::default_dir(
        cfg.parent().unwrap_or(std::path::Path::new(".")),
    ))
}

/// The session profiles folder (`neil_core::session_profile::dir` under the config folder).
pub fn session_profiles_dir() -> Result<PathBuf> {
    let env = |k: &str| std::env::var_os(k);
    let cfg = neil_core::config::user_config_path(&env)
        .context("no user config folder (set HOME or XDG_CONFIG_HOME)")?;
    Ok(neil_core::session_profile::dir(
        cfg.parent().unwrap_or(std::path::Path::new(".")),
    ))
}

pub fn run_prompts(c: PromptsCmd) -> Result<ExitCode> {
    let dir = prompts_dir()?;
    let (all, errs) = neil_core::snippets::load_dir(&dir);
    for e in &errs {
        eprintln!("neil: {e}");
    }
    let find = |n: &str| {
        all.iter()
            .find(|s| s.name == n)
            .ok_or_else(|| anyhow!("no prompt {n:?} in {}", dir.display()))
    };
    match c {
        PromptsCmd::List => {
            for s in &all {
                let auto = matches!(s.attach, neil_core::snippets::Attach::Auto);
                println!(
                    "{:<24} {}{}",
                    s.name,
                    s.title,
                    if auto { "  (auto-attach)" } else { "" }
                );
            }
        }
        PromptsCmd::Show { name, var } => {
            let s = find(&name)?;
            let vars = var
                .iter()
                .map(|kv| {
                    kv.split_once('=')
                        .map(|(k, v)| (k.to_string(), v.to_string()))
                        .ok_or_else(|| anyhow!("a variable is name=value: {kv:?}"))
                })
                .collect::<Result<_>>()?;
            // No newline at the end: the text is pasted, never sent.
            print!("{}", neil_core::snippets::paste_text(&s.render(&vars)?));
        }
        PromptsCmd::Path => println!("{}", dir.display()),
    }
    Ok(ExitCode::SUCCESS)
}

/// What `neil plan` may refer to: configured and project repositories, accounts, prompts.
pub fn plan_context(w: &Wire) -> Result<neil_core::plan::PlanContext> {
    let mut repos: Vec<String> = w.cfg.repos.iter().map(|r| r.slug.to_string()).collect();
    for p in w.db.projects_all()? {
        repos.extend(p.repos.into_iter().filter(|r| !r.ends_with("/*")));
    }
    repos.sort();
    repos.dedup();
    let snippets = prompts_dir()
        .map(|d| neil_core::snippets::load_dir(&d).0)
        .unwrap_or_default();
    Ok(neil_core::plan::PlanContext {
        repos,
        accounts: neil_core::config::profile_names(&w.cfg),
        snippets: snippets.into_iter().map(|s| s.name).collect(),
    })
}

/// A session a confirmed plan starts (after the steps ran).
#[derive(Clone, Debug, PartialEq)]
pub struct PlannedSession {
    pub repo: Option<String>,
    pub prompt: String,
    pub account: Option<String>,
    pub location: Option<neil_core::plan::Location>,
    pub project: Option<neil_core::project::ProjectId>,
}

/// Runs confirmed plan steps against local storage. Sessions are collected in `sessions`
/// and started by the caller; everything else is local metadata.
pub struct DbExecutor<'a> {
    pub db: &'a neil_storage::Db,
    pub project: Option<neil_core::project::ProjectId>,
    pub prompts: Vec<neil_core::snippets::Snippet>,
    /// Prompts attached to the sessions that follow.
    pub attached: Vec<String>,
    pub sessions: Vec<PlannedSession>,
    seq: usize,
    stamp: i64,
}

impl<'a> DbExecutor<'a> {
    pub fn new(db: &'a neil_storage::Db, prompts: Vec<neil_core::snippets::Snippet>) -> Self {
        Self {
            db,
            project: None,
            prompts,
            attached: vec![],
            sessions: vec![],
            seq: 0,
            stamp: now(),
        }
    }

    fn file(&mut self, a: neil_core::project::NewActivity) -> Result<i64> {
        self.db.activities_sync(std::slice::from_ref(&a), now())?;
        let row = (self.db.activity_by_key(a.kind, &a.key)?)
            .ok_or_else(|| anyhow!("activity not stored"))?;
        if self.project.is_some() {
            self.db.activity_file(row.id, self.project, now())?;
        }
        Ok(row.id)
    }

    fn key(&mut self, what: &str) -> String {
        self.seq += 1;
        format!("plan-{}-{}-{what}", self.stamp, self.seq)
    }
}

impl crate::plan::PlanExecutor for DbExecutor<'_> {
    fn exec(&mut self, step: &neil_core::plan::Step) -> Result<String> {
        use neil_core::plan::Step;
        use neil_core::project::NewActivity;
        let base = |kind, key: String, title: String, repo: Option<String>| NewActivity {
            kind,
            key,
            title,
            repo,
            account: None,
            parent: None,
        };
        Ok(match step {
            Step::CreateProject { name, note } => {
                let id = self.db.project_create(
                    name,
                    note.as_deref().unwrap_or_default(),
                    None,
                    &[],
                    now(),
                )?;
                self.project = Some(id);
                format!("project {name:?} (#{id})")
            }
            Step::AddRepo { repo } => {
                let id = self
                    .project
                    .ok_or_else(|| anyhow!("no project to add {repo} to"))?;
                let mut repos = self
                    .db
                    .project_get(id)?
                    .map(|p| p.repos)
                    .unwrap_or_default();
                repos.push(repo.clone());
                self.db.project_set_repos(id, &repos)?;
                format!("{repo} added")
            }
            Step::StartSession {
                repo,
                prompt,
                account,
                location,
            } => {
                let mut text = prompt.clone();
                for n in &self.attached {
                    if let Some(s) = self.prompts.iter().find(|s| &s.name == n) {
                        text.push_str("\n\n");
                        text.push_str(&s.render(&Default::default()).unwrap_or(s.body.clone()));
                    }
                }
                self.sessions.push(PlannedSession {
                    repo: repo.clone(),
                    prompt: text,
                    account: account.clone(),
                    location: *location,
                    project: self.project,
                });
                "session queued (starts when the plan has run)".into()
            }
            Step::OpenTerminal { repo } => {
                let key = self.key("terminal");
                self.file(base(
                    ActivityKind::Terminal,
                    key,
                    format!(
                        "terminal{}",
                        repo.as_deref()
                            .map(|r| format!(" in {r}"))
                            .unwrap_or_default()
                    ),
                    repo.clone(),
                ))?;
                "terminal added (opens in the TUI)".into()
            }
            Step::WatchPr { repo, number } => {
                let key = format!("{}#{number}", repo.to_ascii_lowercase());
                self.file(base(
                    ActivityKind::WatchPr,
                    key.clone(),
                    key.clone(),
                    Some(repo.clone()),
                ))?;
                format!("watching {key}")
            }
            Step::WatchCommand { argv, every_secs } => {
                let key = self.key("watch");
                let id = self.file(base(ActivityKind::WatchCmd, key, argv.join(" "), None))?;
                let spec = serde_json::json!({"argv": argv, "every_secs": every_secs});
                self.db
                    .activity_event_add(id, now(), "watch.spec", &spec.to_string())?;
                format!("watching `{}` every {every_secs} s", argv.join(" "))
            }
            Step::AttachPrompt { name } => {
                self.attached.push(name.clone());
                format!("prompt {name:?} attached to the sessions that follow")
            }
            Step::Note { text } => {
                if let Some(id) = self.project {
                    let old = self.db.project_get(id)?.map(|p| p.note).unwrap_or_default();
                    let note = if old.is_empty() {
                        text.clone()
                    } else {
                        format!("{old}\n{text}")
                    };
                    self.db.project_set_note(id, &note)?;
                }
                "noted".into()
            }
            Step::AddItem {
                item,
                key,
                title,
                repo,
                spec,
            } => {
                // `validate` checked the kind against the allow-list; check again here, as
                // the executor is the last step before the database.
                let kind = ActivityKind::parse(item)
                    .filter(|k| neil_core::kind::add_item_allowed(k.spec()))
                    .ok_or_else(|| anyhow!("{item:?} is not added by add_item"))?;
                // Checked before the row exists, so a refused spec leaves no row behind.
                if let Some(v) = spec {
                    neil_core::plan::check_item_spec(v).map_err(|e| anyhow!("{e}"))?;
                }
                let repo = repo.as_deref().map(str::to_ascii_lowercase);
                let id = self.file(base(kind, key.clone(), title.clone(), repo))?;
                if let Some(v) = spec {
                    self.db.activity_spec_put(id, &v.to_string())?;
                }
                format!("{} added", kind.label())
            }
        })
    }
}

/// Starts the sessions of a confirmed plan and files each one into its project.
pub async fn spawn_planned(
    w: &Wire,
    sessions: Vec<PlannedSession>,
) -> Result<Vec<neil_core::SessionId>> {
    let mut ids = vec![];
    for s in sessions {
        let req = neil_orchestrator::SpawnRequest {
            repo: s.repo.as_deref().map(str::parse).transpose()?,
            env: None,
            task: s.prompt,
            title: None,
            parent: None,
            profile: s.account,
            location: s.location.map(|l| match l {
                neil_core::plan::Location::Local => neil_core::Location::Local,
                neil_core::plan::Location::Cloud => neil_core::Location::Cloud,
            }),
            dir: None,
            agent: None,
            extra_root: None,
            allowed_tools: Vec::new(),
            model: None,
            add_dirs: Vec::new(),
            ..Default::default()
        };
        ids.push(spawn_into(w, req, s.project).await?);
    }
    Ok(ids)
}

/// Spawns `req` and files its activity in `project`.
pub async fn spawn_into(
    w: &Wire,
    req: neil_orchestrator::SpawnRequest,
    project: Option<neil_core::project::ProjectId>,
) -> Result<neil_core::SessionId> {
    let id = w.orchestrator.spawn(req).await?;
    w.db.activities_refresh(&[], now())?;
    let kinds = [ActivityKind::Local, ActivityKind::Cloud];
    for k in kinds {
        if let Some(a) = w.db.activity_by_key(k, id.as_str())? {
            w.db.activity_file(a.id, project, now())?;
        }
    }
    Ok(id)
}

/// Runs a CONFIRMED plan (the TUI's Create): the steps, then the planned sessions. Blocking;
/// call it from a blocking thread of the app's runtime. One line per step, then per session.
pub fn apply_plan(w: &Wire, plan: &neil_core::plan::Plan) -> Result<Vec<String>> {
    use crate::plan::PlanExecutor;
    let prompts = prompts_dir()
        .map(|d| neil_core::snippets::load_dir(&d).0)
        .unwrap_or_default();
    let mut exec = DbExecutor::new(&w.db, prompts);
    let mut lines = vec![];
    for (i, step) in plan.steps.iter().enumerate() {
        let l = exec
            .exec(step)
            .with_context(|| format!("step {} ({}) failed", i + 1, step.kind()))?;
        lines.push(l);
    }
    let sessions = std::mem::take(&mut exec.sessions);
    if !sessions.is_empty() {
        let h = tokio::runtime::Handle::try_current().context("no runtime to start sessions")?;
        let ids = h.block_on(spawn_planned(w, sessions))?;
        lines.extend(ids.iter().map(|id| format!("session {id} started")));
    }
    Ok(lines)
}

/// How long the planning call may take.
const PLAN_TIMEOUT: std::time::Duration = std::time::Duration::from_secs(180);

/// `neil plan`: plan with the active account's claude, confirm on the terminal, run the steps,
/// then start the planned sessions and host them until they end (as `neil spawn` does).
pub async fn run_plan(
    w: &Wire,
    prompt: &str,
    json: bool,
    yes: bool,
    budget: f64,
) -> Result<ExitCode> {
    let ctx = plan_context(w)?;
    let account = w.orchestrator.active_profile();
    let home = std::env::var_os("HOME").map(PathBuf::from);
    let profile = neil_core::config::profile(&w.cfg, &account)
        .ok_or_else(|| anyhow!("unknown account {account:?}"))?;
    let env = neil_core::config::profile::process_env(
        std::env::vars(),
        &neil_core::accounts::spawn_env(&w.cfg, &account, home.as_deref()),
        &[],
    );
    let mut planner = crate::plan::claude_planner(profile.claude_bin(&w.cfg), &env, PLAN_TIMEOUT);
    let prompts = prompts_dir()
        .map(|d| neil_core::snippets::load_dir(&d).0)
        .unwrap_or_default();
    let mut exec = DbExecutor::new(&w.db, prompts);
    let mut ask = |_: &crate::plan::Plan| {
        use std::io::{BufRead, IsTerminal};
        if !std::io::stdin().is_terminal() {
            eprintln!("neil: not a terminal; pass --yes to run the plan");
            return false;
        }
        eprint!("Run this plan? [y/N] ");
        let mut l = String::new();
        let _ = std::io::stdin().lock().read_line(&mut l);
        matches!(l.trim(), "y" | "Y" | "yes")
    };
    let out = &mut std::io::stdout();
    let outcome = tokio::task::block_in_place(|| {
        crate::plan::run(
            prompt,
            &ctx,
            budget,
            json,
            yes,
            &mut ask,
            &mut planner,
            &mut exec,
            out,
        )
    })?;
    if !matches!(outcome, crate::plan::Outcome::Done { .. }) {
        return Ok(ExitCode::SUCCESS);
    }
    let ids = spawn_planned(w, std::mem::take(&mut exec.sessions)).await?;
    for id in &ids {
        println!("session {id}");
    }
    if ids.is_empty() {
        return Ok(ExitCode::SUCCESS);
    }
    let ctrl_c = tokio::signal::ctrl_c();
    tokio::pin!(ctrl_c);
    loop {
        tokio::select! {
            _ = &mut ctrl_c => break,
            _ = tokio::time::sleep(std::time::Duration::from_millis(200)) => {}
        }
        w.orchestrator.tick().await;
        let live = ids.iter().any(|id| {
            w.db.get_session(id).is_ok_and(|r| {
                matches!(
                    r.status,
                    neil_storage::SessionStatus::Queued
                        | neil_storage::SessionStatus::Spawning
                        | neil_storage::SessionStatus::Running
                )
            })
        });
        if !live {
            break;
        }
    }
    Ok(ExitCode::SUCCESS)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::plan::PlanExecutor;
    use neil_core::plan::{Location, Step};

    #[test]
    fn executor_files_everything_into_the_new_project() {
        let db = neil_storage::Db::open_in_memory().unwrap();
        let snip = neil_core::snippets::Snippet::parse("style", "Keep commits small.").unwrap();
        let mut x = DbExecutor::new(&db, vec![snip]);
        let steps = [
            Step::CreateProject {
                name: "Billing".into(),
                note: None,
            },
            Step::AddRepo {
                repo: "acme/api".into(),
            },
            Step::AttachPrompt {
                name: "style".into(),
            },
            Step::StartSession {
                repo: Some("acme/api".into()),
                prompt: "Add invoices".into(),
                account: Some("work".into()),
                location: Some(Location::Cloud),
            },
            Step::OpenTerminal {
                repo: Some("acme/api".into()),
            },
            Step::WatchPr {
                repo: "acme/api".into(),
                number: 3,
            },
            Step::WatchCommand {
                argv: vec!["make".into(), "test".into()],
                every_secs: 60,
            },
            Step::Note {
                text: "ship by Friday".into(),
            },
        ];
        for s in &steps {
            x.exec(s).unwrap();
        }
        let p = db.project_find("billing").unwrap().unwrap();
        assert_eq!(p.repos, ["acme/api"]);
        assert_eq!(p.note, "ship by Friday");
        assert_eq!(
            db.activities(ActivityScope::Project(p.id)).unwrap().len(),
            3
        );
        assert_eq!(x.sessions.len(), 1);
        assert!(x.sessions[0].prompt.ends_with("Keep commits small."));
        assert_eq!(x.sessions[0].project, Some(p.id));
    }

    #[test]
    fn add_repo_without_a_project_fails() {
        let db = neil_storage::Db::open_in_memory().unwrap();
        let mut x = DbExecutor::new(&db, vec![]);
        assert!(
            x.exec(&Step::AddRepo {
                repo: "acme/api".into()
            })
            .is_err()
        );
    }
}
