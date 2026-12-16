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
    account_ok_cfg(&w.cfg, a)
}

fn account_ok_cfg(cfg: &neil_core::config::Config, a: &str) -> Result<()> {
    if neil_core::config::profile(cfg, a).is_none() {
        bail!(
            "unknown account {a:?} (defined: {})",
            neil_core::config::profile_names(cfg).join(", ")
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

/// One project of [`tree`]: the row and where it sits.
pub struct TreeItem {
    pub row: ProjectRow,
    pub depth: usize,
    /// Ancestor names and its own, joined ` / `.
    pub path: String,
    /// Direct sub-projects.
    pub children: usize,
}

/// Every project in tree order: parents before their sub-projects, siblings by `ord,id`
/// (the order `projects_all` gives). A project whose parent is missing counts as top level;
/// one in a (malformed) loop comes last, at depth 0.
pub fn tree(all: Vec<ProjectRow>) -> Vec<TreeItem> {
    use std::collections::{HashMap, HashSet};
    let ids: HashSet<_> = all.iter().map(|p| p.id).collect();
    let parent = |p: &ProjectRow| p.parent_id.filter(|x| ids.contains(x) && *x != p.id);
    let pairs: Vec<_> = all.iter().map(|p| (p.id, parent(p))).collect();
    let mut kids: HashMap<i64, usize> = HashMap::new();
    for (_, p) in &pairs {
        if let Some(p) = p {
            *kids.entry(*p).or_default() += 1;
        }
    }
    let by_id: HashMap<_, _> = all.iter().map(|p| (p.id, p)).collect();
    let mut order: Vec<i64> = vec![];
    for (id, p) in &pairs {
        if p.is_none() {
            order.extend(neil_core::project::subtree(&pairs, *id));
        }
    }
    let seen: HashSet<_> = order.iter().copied().collect();
    order.extend(all.iter().map(|p| p.id).filter(|i| !seen.contains(i)));
    let mut out: Vec<TreeItem> = vec![];
    let mut at: HashMap<i64, (usize, String)> = HashMap::new();
    for id in order {
        let row = by_id[&id].clone();
        let (depth, path) = match parent(&row).and_then(|p| at.get(&p)) {
            Some((d, path)) => (d + 1, format!("{path} / {}", row.name)),
            None => (0, row.name.clone()),
        };
        at.insert(id, (depth, path.clone()));
        out.push(TreeItem {
            children: kids.get(&id).copied().unwrap_or(0),
            row,
            depth,
            path,
        });
    }
    out
}

fn project_by_id(w: &Wire, id: i64) -> Result<ProjectRow> {
    project_by_id_db(&w.db, id)
}

pub fn project_by_id_db(db: &neil_storage::Db, id: i64) -> Result<ProjectRow> {
    db.project_get(id)?
        .ok_or_else(|| anyhow!("no project {id} (see `neil project list`)"))
}

/// C1: the rows `neil project list --json` prints.
pub fn list_json(db: &neil_storage::Db) -> Result<Vec<serde_json::Value>> {
    let mut v = vec![];
    for t in &tree(db.projects_all()?) {
        let p = &t.row;
        let n = db.activities(ActivityScope::Project(p.id))?.len();
        v.push(serde_json::json!({"id": p.id, "name": p.name,
            "parent_id": p.parent_id, "depth": t.depth, "path": t.path,
            "note": p.note, "account": p.account, "repos": p.repos,
            "archived": p.archived_at.is_some(), "children": t.children,
            "activities": n}));
    }
    Ok(v)
}

/// `neil project new`: every rule (account, repo pattern, depth) lives here and in storage.
pub fn create_project(
    db: &neil_storage::Db,
    cfg: &neil_core::config::Config,
    name: &str,
    parent: Option<i64>,
    repo: &[String],
    account: Option<&str>,
    note: Option<String>,
) -> Result<i64> {
    if let Some(a) = account {
        account_ok_cfg(cfg, a)?;
    }
    Ok(match parent {
        None => db.project_create(name, &note.unwrap_or_default(), account, repo, now())?,
        Some(par) => {
            // Checked before the row exists, so a bad pattern leaves nothing behind.
            if let Some(r) = repo
                .iter()
                .find(|r| !neil_core::project::valid_repo_pattern(r))
            {
                bail!("invalid repository pattern {r:?} (owner/name or owner/*)");
            }
            let id = db.project_create_under(name, Some(par), now())?;
            if let Some(n) = note.filter(|n| !n.is_empty()) {
                db.project_set_note(id, &n)?;
            }
            if account.is_some() {
                db.project_set_account(id, account)?;
            }
            if !repo.is_empty() {
                db.project_set_repos(id, repo)?;
            }
            id
        }
    })
}

/// The profile a local session of `p` runs under: `--profile`, else the project's account
/// (when defined), else the active profile.
pub fn session_profile(w: &Wire, flag: Option<&str>, p: &ProjectRow) -> String {
    session_profile_with(&w.cfg, flag, p, &w.orchestrator.active_profile())
}

pub fn session_profile_with(
    cfg: &neil_core::config::Config,
    flag: Option<&str>,
    p: &ProjectRow,
    active: &str,
) -> String {
    flag.map(str::to_string)
        .or_else(|| {
            p.account
                .clone()
                .filter(|a| neil_core::config::profile(cfg, a).is_some())
        })
        .unwrap_or_else(|| active.to_string())
}

/// The folders local sessions of `profile` may run in (its `work_dirs`, else home).
pub fn profile_roots(cfg: &neil_core::config::Config, profile: &str) -> Vec<PathBuf> {
    let home = crate::tools::user_home();
    let wd = neil_core::config::profile(cfg, profile)
        .map(|p| p.work_dirs.clone())
        .unwrap_or_default();
    neil_core::local::local_roots(&wd, home.as_deref())
}

/// A candidate working folder (C5).
#[derive(Clone, Debug, PartialEq, Eq, serde::Serialize)]
pub struct DirHit {
    pub path: PathBuf,
    pub label: String,
    /// `recent`, `repo` or `work_dir`.
    pub source: &'static str,
}

/// Most candidates [`project_dirs`] gives.
pub const MAX_DIRS: usize = 20;

/// `owner/name` of the `origin` remote in `<dir>/.git/config` (read, never run git).
fn origin_slug(dir: &std::path::Path) -> Option<String> {
    let cfg = std::fs::read_to_string(dir.join(".git").join("config")).ok()?;
    let mut in_origin = false;
    for l in cfg.lines().map(str::trim) {
        if l.starts_with('[') {
            in_origin = l == "[remote \"origin\"]";
        } else if in_origin
            && let Some((k, v)) = l.split_once('=')
            && k.trim() == "url"
        {
            let (_, o, n) = neil_core::checkout::parse_remote(v.trim())?;
            return Some(format!("{o}/{n}"));
        }
    }
    None
}

/// Does `slug` match a project repo pattern (`owner/name` or `owner/*`, any case)?
fn repo_match(patterns: &[String], slug: &str) -> bool {
    let slug = slug.to_ascii_lowercase();
    patterns.iter().any(|p| {
        let p = p.to_ascii_lowercase();
        match p.strip_suffix("/*") {
            Some(owner) => slug.split_once('/').is_some_and(|(o, _)| o == owner),
            None => p == slug,
        }
    })
}

/// Git checkouts one or two levels under `root` (a root that is one counts too).
fn checkouts_under(root: &std::path::Path) -> Vec<PathBuf> {
    let is_co = |p: &std::path::Path| p.join(".git").is_dir();
    let subdirs = |p: &std::path::Path| -> Vec<PathBuf> {
        let mut v: Vec<PathBuf> = std::fs::read_dir(p)
            .map(|rd| {
                rd.flatten()
                    .filter(|e| e.file_type().is_ok_and(|t| t.is_dir()))
                    .filter(|e| !e.file_name().to_string_lossy().starts_with('.'))
                    .map(|e| e.path())
                    .take(500)
                    .collect()
            })
            .unwrap_or_default();
        v.sort();
        v
    };
    let mut out = vec![];
    if is_co(root) {
        out.push(root.to_path_buf());
    }
    for a in subdirs(root) {
        if is_co(&a) {
            out.push(a);
            continue;
        }
        out.extend(subdirs(&a).into_iter().filter(|b| is_co(b)));
    }
    out
}

/// Candidate working folders for a local session of `p` (C5), best first, at most
/// [`MAX_DIRS`], each canonical, existing and inside `roots`: the folders of its local
/// sessions (newest first), checkouts whose `origin` matches its repositories, the roots.
pub fn project_dirs(
    db: &neil_storage::Db,
    p: &ProjectRow,
    roots: &[PathBuf],
) -> Result<Vec<DirHit>> {
    let home = crate::tools::user_home();
    let ok =
        |d: &std::path::Path| neil_core::local::resolve_local_dir(d, roots, home.as_deref()).ok();
    let canon_roots: Vec<PathBuf> = roots.iter().filter_map(|r| ok(r)).collect();
    let label = |d: &std::path::Path| {
        canon_roots
            .iter()
            .filter_map(|r| d.strip_prefix(r).ok())
            .map(|rel| rel.display().to_string())
            .find(|s| !s.is_empty())
            .or_else(|| {
                let h = home.as_deref()?;
                let rel = d.strip_prefix(h).ok()?;
                Some(
                    format!("~/{}", rel.display())
                        .trim_end_matches('/')
                        .to_string(),
                )
            })
            .unwrap_or_else(|| d.display().to_string())
    };
    let mut out: Vec<DirHit> = vec![];
    let push = |out: &mut Vec<DirHit>, path: PathBuf, label: String, source| {
        if out.len() < MAX_DIRS && !out.iter().any(|h| h.path == path) {
            out.push(DirHit {
                path,
                label,
                source,
            });
        }
    };
    let mut acts = db.activities(ActivityScope::Project(p.id))?;
    acts.retain(|a| a.kind == ActivityKind::Local);
    acts.sort_by_key(|a| std::cmp::Reverse((a.updated_at, a.id)));
    for a in acts {
        let Ok(sid) = a.key.parse::<neil_core::SessionId>() else {
            continue;
        };
        let dir = db.get_session(&sid).ok().and_then(|r| r.work_dir);
        if let Some(d) = dir.as_deref().and_then(|d| ok(std::path::Path::new(d))) {
            let l = label(&d);
            push(&mut out, d, l, "recent");
        }
    }
    if !p.repos.is_empty() {
        for r in &canon_roots {
            for co in checkouts_under(r) {
                if let Some(slug) = origin_slug(&co).filter(|s| repo_match(&p.repos, s))
                    && let Some(d) = ok(&co)
                {
                    push(&mut out, d, slug, "repo");
                }
            }
        }
    }
    for r in &canon_roots {
        let l = home
            .as_deref()
            .and_then(|h| r.strip_prefix(h).ok())
            .map(|rel| {
                format!("~/{}", rel.display())
                    .trim_end_matches('/')
                    .to_string()
            })
            .unwrap_or_else(|| r.display().to_string());
        push(&mut out, r.clone(), l, "work_dir");
    }
    Ok(out)
}

pub fn run_project(w: &Wire, c: ProjectCmd, profile: Option<&str>) -> Result<ExitCode> {
    let mut out = std::io::stdout().lock();
    match c {
        ProjectCmd::List { json } => {
            let items = tree(w.db.projects_all()?);
            if json {
                let v = list_json(&w.db)?;
                writeln!(out, "{}", serde_json::to_string_pretty(&v)?)?;
            } else {
                for t in items {
                    let p = t.row;
                    let n = w.db.activities(ActivityScope::Project(p.id))?.len();
                    writeln!(
                        out,
                        "{:>4}  {}{}{}  ({n} activities){}",
                        p.id,
                        "  ".repeat(t.depth),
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
            parent,
            repo,
            account,
            note,
        } => {
            let id = create_project(
                &w.db,
                &w.cfg,
                &name,
                parent,
                &repo,
                account.as_deref(),
                note,
            )?;
            writeln!(out, "{id}")?;
        }
        ProjectCmd::Move { id, parent_id } => {
            if !w.db.project_set_parent(id, parent_id)? {
                eprintln!("error: no project {id} (see `neil project list`)");
                return Ok(ExitCode::from(3));
            }
        }
        ProjectCmd::Dirs { id, json } => {
            let p = project_by_id(w, id)?;
            let prof = session_profile(w, profile, &p);
            let hits = project_dirs(&w.db, &p, &profile_roots(&w.cfg, &prof))?;
            if json {
                writeln!(out, "{}", serde_json::to_string_pretty(&hits)?)?;
            } else {
                for h in hits {
                    writeln!(out, "{:<9} {}  {}", h.source, h.path.display(), h.label)?;
                }
            }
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
