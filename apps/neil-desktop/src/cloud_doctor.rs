//! `neil doctor cloud`: a live, read-only check of every mechanism Neil follows cloud
//! sessions with (docs/CLOUD_FOLLOW.md): the `gh` login and its token scopes, SSO per
//! organization, the event feed, and per repository the activity API, the refs ETag, the
//! `Claude-Session` trailers, adoption into the database, the optional status ref and the
//! push permission. Nothing is ever written: only `gh api` GETs and a read-only database.
//!
//! [`cloud_checks`] is the reusable part (one `gh` login = one runner); [`run_cloud`] is the
//! command; [`cloud_checks_all`] runs every login of a config (the default one and each
//! profile with its own `gh_config_dir`).

use crate::doctor::{Check, Status, check, render_check};
use neil_core::{
    RepoSlug,
    cloud_discovery::{self as cd, SessionSummary},
    config::Config,
};
use neil_github::GhError;
use neil_runner::{ApiPath, ClaudeBranch, Etag, Exec, Login, ProcessExec, Runner, Shape};
use neil_storage::{Db, SessionFilter, SessionRow};
use std::{
    collections::HashSet,
    path::PathBuf,
    process::ExitCode,
    sync::{Arc, Mutex},
    time::Duration,
};

/// Time every `gh` call may take.
const CALL_TIMEOUT: Duration = Duration::from_secs(20);
/// Most repositories probed per login.
const MAX_REPOS: usize = 8;
/// Most recently pushed repositories probed per scoped owner.
const PER_OWNER: usize = 3;
/// Marks an adoption check whose session the next poll adopts (counted as pending).
const PENDING: &str = "will be adopted on the next poll";
/// An event feed whose newest event is older than this, while the activity API shows newer
/// pushes, is lagging.
const FEED_LAG_SECS: i64 = 3600;
/// Below this many remaining requests the rate limit is a warning.
const RATE_WARN: i64 = 500;

const LOGIN_FIX: &str = "run `gh auth login`";
const REFRESH_ORG: &str = "gh auth refresh -h github.com -s read:org";

/// What to probe besides what the config names.
#[derive(Clone, Debug, Default)]
pub struct CloudDoctorOpts {
    /// Extra repositories (`owner/name`) to probe (`--repo`).
    pub repos: Vec<String>,
    /// `Some(profile)`: the runner is that profile's own `gh` login (`gh_config_dir`); its
    /// details are prefixed with the profile. `None`: the default login, which serves every
    /// profile without a `gh_config_dir`.
    pub profile: Option<String>,
    /// Session ids in the trailer and adoption checks (`--verbose`, and always in `--json`);
    /// otherwise one summary line per repository.
    pub verbose: bool,
    /// Profiles whose session list comes from `cloud.api`: GitHub discovery adopts nothing
    /// for them (see `cloud_source`), so the doctor does not report sessions as pending.
    pub api_served: HashSet<String>,
}

/// The cloud checks of one `gh` login, in a stable order. Read-only; never panics, a failed
/// prerequisite turns the checks that depend on it into `Skip`.
pub async fn cloud_checks<E: Exec + 'static>(
    cfg: &Config,
    runner: Arc<Runner<E>>,
    db: Option<&Db>,
    opts: &CloudDoctorOpts,
    now: i64,
) -> Vec<Check> {
    let d = Doctor {
        s: Setup::new(cfg, opts),
        probe: Probe {
            runner: &runner,
            timeout: CALL_TIMEOUT,
            rate: Mutex::new(None),
            partial: Mutex::new(vec![]),
        },
        rows: db.map(|d| {
            d.list_sessions(SessionFilter {
                include_archived: true,
                ..SessionFilter::default()
            })
            .map_err(|e| e.to_string())
        }),
        opts,
        now,
    };
    let mut out = d.run().await;
    if let Some(p) = &opts.profile {
        for c in &mut out {
            c.detail = format!("[profile {p}] {}", c.detail);
        }
    }
    out
}

/// The checks of every `gh` login of `cfg`: the default one (`default_runner`) and one runner
/// per profile with its own `gh_config_dir`.
pub async fn cloud_checks_all(
    cfg: &Config,
    default_runner: Arc<Runner<ProcessExec>>,
    db: Option<&Db>,
    repos: &[String],
    verbose: bool,
    now: i64,
) -> Vec<Check> {
    let (api, api_served) = api_checks(cfg, now).await;
    let opts = CloudDoctorOpts {
        repos: repos.to_vec(),
        profile: None,
        verbose,
        api_served: api_served.clone(),
    };
    let mut out = cloud_checks(cfg, default_runner, db, &opts, now).await;
    for (name, p) in &cfg.profiles {
        let Some(dir) = p.gh_config_dir.as_deref() else {
            continue;
        };
        let opts = CloudDoctorOpts {
            repos: repos.to_vec(),
            profile: Some(name.clone()),
            verbose,
            api_served: api_served.clone(),
        };
        let runner = crate::source::gh_login_runner(dir);
        out.extend(cloud_checks(cfg, runner, db, &opts, now).await);
    }
    out.extend(api);
    out.extend(route_checks(cfg, false));
    out
}

/// Config-only checks of the spawn routing (`neil spawn --route`). `rc_disabled` is true when
/// Remote Control is known to be switched off by policy (Neil cannot read that itself: the
/// caller passes what it learned, `false` otherwise).
pub fn route_checks(cfg: &Config, rc_disabled: bool) -> Vec<Check> {
    let mut out = vec![];
    for r in &cfg.repos {
        let slug = r.slug.to_string();
        if r.needs_secrets {
            let cloud_session = cfg
                .profiles
                .values()
                .any(|p| p.default_location == Some(neil_core::Location::Cloud));
            if cloud_session || r.cloud_env.is_some() {
                out.push(check(
                    "route.secrets",
                    Status::Warn,
                    format!("{slug}: needs_secrets, but a cloud session is configured for it"),
                    Some("remove `cloud_env`, or run it local (`neil spawn --route local`)"),
                ));
            }
        } else if r.cloud_env.is_none() {
            out.push(check(
                "route.env",
                Status::Warn,
                format!("{slug}: `cloud_env` is not set; cloud sessions use the account default environment"),
                Some("set `cloud_env` of this repository in your own config"),
            ));
        }
    }
    if rc_disabled {
        out.push(check(
            "route.remote_control",
            Status::Warn,
            "Remote Control is disabled by policy: the Remote Control row cannot start",
            Some("ask an owner of the organization to enable it, or run the session local"),
        ));
    }
    out
}

/// `cloud.api`, one per claude login: asks the local `claude` for the session list, as the
/// `cloud_api` source does. Read-only; Neil reads no token. `Skip` without that source.
/// Also the profiles the list was read for: the ones `cloud_api` serves.
async fn api_checks(cfg: &Config, now: i64) -> (Vec<Check>, HashSet<String>) {
    let implicit = crate::source::implicit_cloud_api(cfg);
    let Some(src) = cfg
        .source
        .iter()
        .chain(implicit.as_ref())
        .find(|s| s.kind == "cloud_api" && s.enabled)
    else {
        return (
            vec![check(
                "cloud.api",
                Status::Skip,
                "`cloud_api` is off: the session list of your claude login is not read",
                Some("remove `enabled = false` from the `cloud_api` source (docs/CLOUD_FOLLOW.md)"),
            )],
            HashSet::new(),
        );
    };
    let age = i64::try_from(src.adopt_max_age_days.saturating_mul(86_400)).unwrap_or(i64::MAX);
    let mut out = vec![];
    let mut served = HashSet::new();
    for login in crate::source::cloud_api_logins(cfg) {
        let profile = login.profile.clone();
        let names: Vec<String> = std::iter::once(profile.clone())
            .chain(login.serves.iter().cloned())
            .collect();
        let program = login.spec.program.clone();
        let version = tokio::task::spawn_blocking(neil_core::task::blocking(move || {
            neil_core::local::agent_version(std::path::Path::new(&program))
        }))
        .await
        .ok()
        .flatten();
        out.push(version_check(&profile, version.as_deref()));
        let listed =
            tokio::task::spawn_blocking(neil_core::task::blocking(move || login.list(now, age)))
                .await
                .unwrap_or(Err(neil_backend::CloudHostError::NoAnswer));
        if listed.is_ok() {
            served.extend(names);
        }
        out.push(api_check(&profile, &listed, now, age));
    }
    (out, served)
}

/// Lowest `claude` version each feature needs. Conservative floors (the first version known
/// to work, not a measured boundary): a lower one may still work, a higher one is safe.
const MIN_LIST_CLOUD: &str = "2.1.300";
const MIN_AGENTS_JSON: &str = "2.1.330";
const MIN_TELEPORT: &str = "1.0.60";
const MIN_FROM_PR: &str = "2.0.0";

/// `a >= b` for dotted numeric versions (`2.1.341`); a part that is not a number counts as 0.
fn version_at_least(a: &str, b: &str) -> bool {
    let n = |v: &str| -> Vec<u64> {
        v.split(['.', '-', '+'])
            .map(|p| p.parse().unwrap_or(0))
            .collect()
    };
    let (mut a, mut b) = (n(a), n(b));
    let len = a.len().max(b.len());
    a.resize(len, 0);
    b.resize(len, 0);
    a >= b
}

/// The `cloud.cli` check of one login: the `claude` version against the minimum of each
/// feature Neil uses. Pure.
fn version_check(profile: &str, version: Option<&str>) -> Check {
    let at = format!("[profile {profile}] ");
    let Some(v) = version else {
        return check(
            "cloud.cli",
            Status::Skip,
            format!(
                "{at}`claude --version` was not readable: the feature minimums are not compared"
            ),
            None,
        );
    };
    let feats = [
        ("cloud list (list_cloud_sessions)", MIN_LIST_CLOUD),
        ("local sessions (agents --json)", MIN_AGENTS_JSON),
        ("--teleport", MIN_TELEPORT),
        ("--from-pr", MIN_FROM_PR),
    ];
    let lines: Vec<String> = feats
        .iter()
        .map(|(f, min)| {
            let ok = if version_at_least(v, min) {
                "ok"
            } else {
                "too old"
            };
            format!("{f} needs {min}+ ({ok})")
        })
        .collect();
    let old = feats.iter().any(|(_, m)| !version_at_least(v, m));
    check(
        "cloud.cli",
        if old { Status::Warn } else { Status::Ok },
        format!("{at}claude {v}: {}", lines.join("; ")),
        old.then_some("update `claude`"),
    )
}

/// The `cloud.api` check of one login from what its CLI answered. Pure.
fn api_check(
    profile: &str,
    listed: &Result<neil_backend::CloudList, neil_backend::CloudHostError>,
    now: i64,
    adopt_max_age_secs: i64,
) -> Check {
    use neil_backend::CloudHostError as E;
    use neil_core::cloud_api::Unavailable as U;
    let at = format!("[profile {profile}] ");
    match listed {
        Ok(l) => {
            let fresh = l
                .sessions
                .iter()
                .filter(|s| s.adoptable(now, adopt_max_age_secs))
                .count();
            let busy = l
                .sessions
                .iter()
                .filter(|s| s.state() == "cloud_busy")
                .count();
            let waiting = l
                .sessions
                .iter()
                .filter(|s| !s.archived() && s.state() == "cloud_waiting")
                .count();
            check(
                "cloud.api",
                Status::Ok,
                format!(
                    "{at}claude lists {}{} sessions: {fresh} to follow, {busy} busy, {waiting} waiting for you",
                    l.sessions.len(),
                    if l.partial { "+" } else { "" },
                ),
                None,
            )
        }
        Err(E::Unavailable(u)) => {
            let (status, fix) = match u {
                U::NotSignedIn => (Status::Fail, Some("run `claude` and /login")),
                U::Policy => (Status::Warn, None),
                U::Provider => (Status::Warn, Some("sign in with a claude.ai account")),
                U::Temporary => (Status::Warn, Some("try again later")),
                U::Unsupported => (Status::Fail, Some("update `claude`")),
            };
            check(
                "cloud.api",
                status,
                format!("{at}{} GitHub discovery is used instead.", u.hint()),
                fix,
            )
        }
        Err(E::NoAnswer) => check(
            "cloud.api",
            Status::Fail,
            format!(
                "{at}`claude` did not answer the list request. GitHub discovery is used instead."
            ),
            Some("update `claude`, then run `bash scripts/probe-cloud-api.sh`"),
        ),
        Err(E::Spawn(why)) => check(
            "cloud.api",
            Status::Fail,
            format!("{at}`claude` could not be started ({why})"),
            Some("install Claude Code, or set `claude_bin`"),
        ),
    }
}

/// Run [`cloud_checks_all`] to completion from synchronous code (own runtime on its own
/// thread, so it is safe inside another runtime).
pub fn block_on_checks(
    cfg: &Config,
    db: Option<&Db>,
    repos: &[String],
    verbose: bool,
    now: i64,
) -> Vec<Check> {
    let runner = Arc::new(Runner::new(
        ProcessExec::new(),
        neil_runner::RunnerPolicy::read_only(),
        neil_runner::Redactor::default(),
    ));
    std::thread::scope(|s| {
        s.spawn(|| {
            let rt = tokio::runtime::Builder::new_current_thread()
                .enable_all()
                .build()
                .ok()?;
            Some(rt.block_on(cloud_checks_all(cfg, runner, db, repos, verbose, now)))
        })
        .join()
        .ok()
        .flatten()
    })
    .unwrap_or_else(|| {
        vec![check(
            "cloud.gh",
            Status::Fail,
            "the check could not start",
            None,
        )]
    })
}

/// The database of `cfg` opened read-only; `None` when it does not exist (never created).
pub fn open_db_read_only(cfg: &Config) -> Option<Db> {
    let data =
        neil_core::config::expand_home(&cfg.global.data_dir, Some(&crate::doctor::home_dir()));
    let path = data.join("neil.db");
    path.is_file()
        .then(|| Db::open_read_only(&path).ok())
        .flatten()
}

/// `neil doctor cloud [--json] [--verbose] [--repo owner/name]...`: exit 1 when a check failed.
pub fn run_cloud(json: bool, verbose: bool, repos: Vec<String>, paths: &[PathBuf]) -> ExitCode {
    let cfg = match crate::wire::startup(paths) {
        crate::wire::Startup::Ready(cfg, _) => cfg,
        crate::wire::Startup::Safe(es) => {
            es.iter().for_each(|e| eprintln!("{e}"));
            return ExitCode::from(2);
        }
    };
    let db = open_db_read_only(&cfg);
    let now = time::OffsetDateTime::now_utc().unix_timestamp();
    // `--json` stays complete: it carries the session ids too.
    let checks = block_on_checks(&cfg, db.as_ref(), &repos, verbose || json, now);
    if json {
        match serde_json::to_string_pretty(&checks) {
            Ok(s) => println!("{s}"),
            Err(e) => {
                eprintln!("neil: {e}");
                return ExitCode::from(1);
            }
        }
    } else {
        println!("Cloud sync (read-only)");
        for c in &checks {
            print!("{}", render_check(c, 16));
        }
    }
    if checks.iter().any(|c| c.status == Status::Fail) {
        ExitCode::from(1)
    } else {
        ExitCode::SUCCESS
    }
}

// ---------- configuration seen by one login ----------

struct Setup {
    has_source: bool,
    every_secs: u64,
    scan_account: bool,
    adopt_days: u64,
    status_ref: bool,
    /// Profiles this login serves, with their `cloud_scope`.
    profiles: Vec<(String, Option<Vec<String>>)>,
    default_profile: String,
    /// Repositories always watched (source, `[[repos]]`, profile repos), as the app does.
    legacy: Vec<String>,
}

impl Setup {
    /// Mirrors what `source::spawn_all` builds for the same login.
    fn new(cfg: &Config, opts: &CloudDoctorOpts) -> Self {
        let src = cfg.source.iter().find(|s| s.kind == "cloud_discovery");
        let (profiles, default_profile, legacy) = match &opts.profile {
            Some(name) => {
                let p = cfg.profiles.get(name);
                (
                    vec![(name.clone(), p.and_then(|p| p.cloud_scope.clone()))],
                    name.clone(),
                    p.map(|p| {
                        p.repos
                            .iter()
                            .flatten()
                            .filter(|r| cd::is_exact_repo(r))
                            .map(ToString::to_string)
                            .collect::<Vec<_>>()
                    })
                    .unwrap_or_default(),
                )
            }
            None => {
                let shared = || {
                    cfg.profiles
                        .iter()
                        .filter(|(_, p)| p.gh_config_dir.is_none())
                };
                let mut legacy: Vec<String> = src.map(|s| s.repos.clone()).unwrap_or_default();
                legacy.extend(cfg.repos.iter().map(|r| r.slug.to_string()));
                legacy.extend(shared().flat_map(|(_, p)| {
                    (p.repos.iter().flatten())
                        .filter(|r| cd::is_exact_repo(r))
                        .map(ToString::to_string)
                }));
                (
                    shared()
                        .map(|(n, p)| (n.clone(), p.cloud_scope.clone()))
                        .collect(),
                    neil_core::config::active_profile_name(cfg, None, None)
                        .unwrap_or_else(|_| "default".into()),
                    legacy,
                )
            }
        };
        Self {
            has_source: src.is_some(),
            every_secs: src.map_or(60, |s| s.every_secs),
            scan_account: src.is_none_or(|s| s.scan_account),
            adopt_days: src.map_or(3, |s| s.adopt_max_age_days),
            status_ref: src.is_some_and(|s| s.status_ref),
            profiles,
            default_profile,
            legacy,
        }
    }

    fn adopt_secs(&self) -> i64 {
        i64::try_from(self.adopt_days.saturating_mul(86_400)).unwrap_or(i64::MAX)
    }

    fn route(&self, repo: &str) -> Option<String> {
        cd::route(&self.profiles, &self.default_profile, repo)
    }

    fn serves(&self, profile: &str) -> bool {
        profile == self.default_profile || self.profiles.iter().any(|(n, _)| n == profile)
    }

    fn patterns(&self) -> impl Iterator<Item = &str> {
        self.profiles
            .iter()
            .flat_map(|(_, s)| s.iter().flatten().map(String::as_str))
    }
}

// ---------- one `gh api -i` read ----------

struct Reply {
    status: u16,
    etag: Option<String>,
    raw: String,
    at: usize,
}

impl Reply {
    fn body(&self) -> &str {
        self.raw.get(self.at..).unwrap_or_default()
    }
    fn header(&self, name: &str) -> Option<String> {
        cd::http_header(&self.raw, name)
    }
    fn ok(&self) -> bool {
        (200..300).contains(&self.status)
    }
}

struct Probe<'a, E: Exec> {
    runner: &'a Runner<E>,
    timeout: Duration,
    /// `x-ratelimit-remaining` of the last reply that had one.
    rate: Mutex<Option<i64>>,
    /// `x-github-sso: partial-results; …` values seen.
    partial: Mutex<Vec<String>>,
}

impl<E: Exec + 'static> Probe<'_, E> {
    async fn get(&self, path: ApiPath, etag: Option<&str>) -> Result<Reply, String> {
        let etag = etag.and_then(|e| Etag::new(e).ok());
        let run = self.runner.run(Shape::GhApiGet { path, etag });
        let o = match tokio::time::timeout(self.timeout, run).await {
            Err(_) => return Err(format!("no answer within {} s", self.timeout.as_secs())),
            Ok(Err(e)) => {
                let e = GhError::Runner(e);
                return Err(e
                    .unavailable()
                    .map_or_else(|| e.to_string(), str::to_string));
            }
            Ok(Ok(o)) => o,
        };
        let (status, etag, at) = match neil_subscribe::github::parse_http(&o.stdout) {
            Ok(r) => (r.status, r.etag, o.stdout.len() - r.body.len()),
            Err(e) => {
                let hint = o.stderr.lines().next().unwrap_or_default().trim();
                return Err(if hint.is_empty() {
                    format!("unexpected gh output: {e}")
                } else {
                    hint.to_string()
                });
            }
        };
        let r = Reply {
            status,
            etag,
            raw: o.stdout,
            at,
        };
        if let Some(n) = r
            .header("x-ratelimit-remaining")
            .and_then(|v| v.parse::<i64>().ok())
        {
            *self.rate.lock().unwrap_or_else(|e| e.into_inner()) = Some(n);
        }
        if let Some(h) = r
            .header("x-github-sso")
            .filter(|h| h.starts_with("partial-results"))
        {
            let mut v = self.partial.lock().unwrap_or_else(|e| e.into_inner());
            if !v.contains(&h) {
                v.push(h);
            }
        }
        Ok(r)
    }
}

/// What a non-2xx reply means, in words.
struct Problem {
    detail: String,
    fix: Option<String>,
}

fn sso_fix(owner: &str, url: Option<&str>) -> String {
    match url {
        Some(u) => format!(
            "authorize the token for {owner}: open {u} (or `{REFRESH_ORG}` and choose the organization)"
        ),
        None => {
            format!("authorize the token for {owner}: `{REFRESH_ORG}` and choose the organization")
        }
    }
}

/// `url=…` of an `x-github-sso: required; url=…` value.
fn sso_url(h: &str) -> Option<&str> {
    h.split(';')
        .find_map(|p| p.trim().strip_prefix("url="))
        .filter(|u| u.starts_with("https://"))
}

fn problem(r: &Reply, owner: &str) -> Problem {
    if let Some(h) = r
        .header("x-github-sso")
        .filter(|h| h.starts_with("required"))
    {
        return Problem {
            detail: format!(
                "HTTP {}: SAML single sign-on is required for {owner}",
                r.status
            ),
            fix: Some(sso_fix(owner, sso_url(&h))),
        };
    }
    let limited = r.header("x-ratelimit-remaining").as_deref() == Some("0");
    match r.status {
        401 => Problem {
            detail: "HTTP 401: gh is not signed in".into(),
            fix: Some(LOGIN_FIX.into()),
        },
        403 | 429 if limited || r.status == 429 => Problem {
            detail: format!("HTTP {}: the GitHub rate limit is used up", r.status),
            fix: Some("wait for the limit to reset (`gh api rate_limit` shows when)".into()),
        },
        403 => Problem {
            detail: "HTTP 403: no access".into(),
            fix: Some(format!(
                "check that this login may read {owner} (`gh auth status`)"
            )),
        },
        404 => Problem {
            detail: "HTTP 404: not found, or not visible to this login".into(),
            fix: Some("check the spelling; a private repository needs the `repo` scope".into()),
        },
        c => Problem {
            detail: format!("HTTP {c}"),
            fix: None,
        },
    }
}

fn age(now: i64, t: i64) -> String {
    let d = now - t;
    match d {
        ..60 => "just now".into(),
        60..3600 => format!("{} min ago", d / 60),
        3600..86_400 => format!("{} h ago", d / 3600),
        _ => format!("{} d ago", d / 86_400),
    }
}

fn owner_of(repo: &str) -> &str {
    repo.split_once('/').map_or(repo, |(o, _)| o)
}

fn skipped(ids: &[&'static str], why: &str) -> Vec<Check> {
    ids.iter()
        .map(|id| check(id, Status::Skip, why, None))
        .collect()
}

// ---------- the checks ----------

struct Doctor<'a, E: Exec> {
    s: Setup,
    probe: Probe<'a, E>,
    /// `None`: no database. `Some(Err)`: it could not be read.
    rows: Option<Result<Vec<SessionRow>, String>>,
    opts: &'a CloudDoctorOpts,
    now: i64,
}

/// What the repository probes learned that other checks need.
#[derive(Default)]
struct Shared {
    newest_push: Option<i64>,
}

/// The event feed read: counts, newest event time, repositories pushed to.
struct Feed {
    events: usize,
    pushes: usize,
    newest: Option<i64>,
    repos: Vec<String>,
}

fn feed_of(body: &str) -> Feed {
    let items = serde_json::from_str::<serde_json::Value>(body)
        .ok()
        .and_then(|v| v.as_array().cloned())
        .unwrap_or_default();
    let pushes = cd::parse_user_events(body);
    let mut repos: Vec<String> = vec![];
    for p in &pushes {
        if !repos.contains(&p.repo) {
            repos.push(p.repo.clone());
        }
    }
    Feed {
        events: items.len(),
        pushes: pushes.len(),
        newest: items
            .iter()
            .filter_map(|e| e["created_at"].as_str().and_then(cd::parse_time))
            .max(),
        repos,
    }
}

impl<E: Exec + 'static> Doctor<'_, E> {
    async fn run(&self) -> Vec<Check> {
        let mut out = vec![];
        // 1-2: the login and its scopes
        let user = self.probe.get(ApiPath::User, None).await;
        let (login, raw) = match user {
            Err(e) => {
                let fix = if e.starts_with("gh not found") {
                    "install the GitHub CLI (https://cli.github.com), then run `gh auth login`"
                } else {
                    LOGIN_FIX
                };
                out.push(check(
                    "cloud.gh",
                    Status::Fail,
                    format!("gh api user failed: {e}"),
                    Some(fix),
                ));
                (None, None)
            }
            Ok(r) if !r.ok() => {
                let p = problem(&r, "GitHub");
                out.push(check(
                    "cloud.gh",
                    Status::Fail,
                    format!("gh api user: {}", p.detail),
                    Some(LOGIN_FIX),
                ));
                (None, None)
            }
            Ok(r) => match cd::parse_user_login(r.body()).and_then(|l| Login::new(&l).ok()) {
                Some(l) => {
                    out.push(check(
                        "cloud.gh",
                        Status::Ok,
                        format!("signed in as {l}"),
                        None,
                    ));
                    (Some(l), Some(r.raw))
                }
                None => {
                    out.push(check(
                        "cloud.gh",
                        Status::Fail,
                        "gh api user: the reply has no login",
                        Some(LOGIN_FIX),
                    ));
                    (None, None)
                }
            },
        };
        out.push(match &raw {
            Some(raw) => scopes_check(raw),
            None => check(
                "cloud.scopes",
                Status::Skip,
                "needs a working gh login",
                None,
            ),
        });
        // 3: the configured source (config only)
        out.push(self.source_check());
        let Some(login) = login else {
            out.extend(skipped(
                &[
                    "cloud.sso",
                    "cloud.events",
                    "cloud.activity",
                    "cloud.refs",
                    "cloud.trailer",
                    "cloud.adoption",
                    "cloud.status_ref",
                    "cloud.delete",
                ],
                "needs a working gh login",
            ));
            return out;
        };
        // 4: SSO / enumeration per owner
        let mut owners: Vec<(String, bool)> = vec![];
        let mut add_owner = |o: &str, scoped: bool| match owners
            .iter_mut()
            .find(|(x, _)| x.eq_ignore_ascii_case(o))
        {
            Some(e) => e.1 |= scoped,
            None => owners.push((o.to_string(), scoped)),
        };
        for p in self.s.patterns().filter(|p| !cd::is_exclude(p)) {
            add_owner(owner_of(p), true);
        }
        for r in &self.opts.repos {
            add_owner(owner_of(r), false);
        }
        let mut top: Vec<String> = vec![];
        if owners.is_empty() {
            out.push(check(
                "cloud.sso",
                Status::Skip,
                "no cloud_scope owner and no --repo to check",
                None,
            ));
        }
        for (o, scoped) in &owners {
            let (c, repos) = self.owner_check(o, &login).await;
            out.push(c);
            if *scoped {
                top.extend(repos.into_iter().take(PER_OWNER));
            }
        }
        let partial_seen = self.partial_check(&mut out, 0);
        // 5 (read now, judged after the repositories): the event feed
        let feed = self
            .probe
            .get(ApiPath::UserEvents(login.clone()), None)
            .await;
        let (feed_check, feed_info) = match feed {
            Err(e) => (
                Some(check(
                    "cloud.events",
                    Status::Warn,
                    format!("the event feed could not be read: {e}"),
                    Some("run `neil doctor cloud` again"),
                )),
                None,
            ),
            Ok(r) if !r.ok() => {
                let p = problem(&r, "GitHub");
                let st = if r.status == 401 {
                    Status::Fail
                } else {
                    Status::Warn
                };
                (
                    Some(check(
                        "cloud.events",
                        st,
                        format!("users/{login}/events: {}", p.detail),
                        p.fix.as_deref(),
                    )),
                    None,
                )
            }
            Ok(r) => (None, Some(feed_of(r.body()))),
        };
        // 6: probed repositories
        let repos = self.probe_list(top, feed_info.as_ref());
        let mut shared = Shared::default();
        let mut repo_checks = vec![];
        if repos.0.is_empty() {
            repo_checks.push(check(
                "cloud.repos",
                Status::Warn,
                "no repository to probe",
                Some("pass one: neil doctor cloud --repo owner/name"),
            ));
        } else {
            let mut d = format!("probing {}", repos.0.join(", "));
            if repos.1 > 0 {
                d.push_str(&format!(
                    " ({} more not probed: at most {MAX_REPOS}; use --repo to pick)",
                    repos.1
                ));
            }
            repo_checks.push(check("cloud.repos", Status::Ok, d, None));
        }
        for r in &repos.0 {
            repo_checks.extend(self.repo_checks(r, &login, &mut shared).await);
        }
        if !self.s.status_ref && !repos.0.is_empty() {
            repo_checks.push(check(
                "cloud.status_ref",
                Status::Skip,
                "status_ref is off (optional)",
                None,
            ));
        }
        // the feed verdict goes before the repository checks
        out.push(match feed_check {
            Some(c) => c,
            None => self.events_check(feed_info.as_ref(), shared.newest_push),
        });
        out.extend(repo_checks);
        self.partial_check(&mut out, partial_seen);
        // 7: the rate limit, when a reply told
        if let Some(n) = *self.probe.rate.lock().unwrap_or_else(|e| e.into_inner()) {
            out.push(if n < RATE_WARN {
                check(
                    "cloud.rate",
                    Status::Warn,
                    format!("{n} GitHub requests left in this window"),
                    Some("wait for the limit to reset, or poll less often (source.every_secs)"),
                )
            } else {
                check(
                    "cloud.rate",
                    Status::Ok,
                    format!("{n} GitHub requests left in this window"),
                    None,
                )
            });
        }
        out
    }

    /// A warning for `partial-results` SSO headers seen since the last call; returns how many
    /// there are now.
    fn partial_check(&self, out: &mut Vec<Check>, seen: usize) -> usize {
        let v = self.probe.partial.lock().unwrap_or_else(|e| e.into_inner());
        if v.len() > seen {
            out.push(check(
                "cloud.sso",
                Status::Warn,
                format!(
                    "GitHub hides repositories of organizations that need SSO authorization (x-github-sso: {})",
                    v[seen..].join("; ")
                ),
                Some(&format!(
                    "authorize the token for the organization: `{REFRESH_ORG}` and choose it"
                )),
            ));
        }
        v.len()
    }

    fn source_check(&self) -> Check {
        let s = &self.s;
        let scopes: Vec<String> = s
            .profiles
            .iter()
            .map(|(n, sc)| match sc {
                Some(sc) => format!("profile {n}: cloud_scope {}", sc.join(", ")),
                None => format!("profile {n}: no cloud_scope"),
            })
            .collect();
        let mut detail = format!(
            "every_secs {}, scan_account {}, adopt_max_age_days {}, status_ref {}",
            s.every_secs, s.scan_account, s.adopt_days, s.status_ref
        );
        for l in scopes {
            detail.push('\n');
            detail.push_str(&l);
        }
        if s.has_source {
            check("cloud.source", Status::Ok, detail, None)
        } else {
            check(
                "cloud.source",
                Status::Warn,
                format!("no [[source]] with kind = \"cloud_discovery\": defaults shown\n{detail}"),
                Some("add one: see docs/CLOUD_FOLLOW.md"),
            )
        }
    }

    /// Owner enumeration (and SSO) for one owner; also the repositories pushed to lately.
    async fn owner_check(&self, owner: &str, me: &Login) -> (Check, Vec<String>) {
        let id = "cloud.sso";
        let Ok(o) = Login::new(owner) else {
            return (
                check(
                    id,
                    Status::Fail,
                    format!("{owner:?} is not a GitHub owner name"),
                    Some("fix the cloud_scope / --repo entry: owner/* or owner/name"),
                ),
                vec![],
            );
        };
        let first = self.probe.get(ApiPath::OrgRepos(o.clone()), None).await;
        let (r, note) = match first {
            Err(e) => {
                return (
                    check(
                        id,
                        Status::Warn,
                        format!("{owner}: repositories could not be listed: {e}"),
                        Some("run `neil doctor cloud` again"),
                    ),
                    vec![],
                );
            }
            Ok(r) if r.status == 404 => {
                let path = if me.as_str().eq_ignore_ascii_case(owner) {
                    ApiPath::UserRepos
                } else {
                    ApiPath::OwnerRepos(o)
                };
                match self.probe.get(path, None).await {
                    Ok(r2) => (r2, "not an organization (user account): "),
                    Err(e) => {
                        return (
                            check(
                                id,
                                Status::Warn,
                                format!("{owner}: repositories could not be listed: {e}"),
                                None,
                            ),
                            vec![],
                        );
                    }
                }
            }
            Ok(r) => (r, ""),
        };
        if !r.ok() {
            let p = problem(&r, owner);
            let st = if r.status == 404 {
                Status::Warn
            } else {
                Status::Fail
            };
            return (
                check(id, st, format!("{owner}: {}", p.detail), p.fix.as_deref()),
                vec![],
            );
        }
        let all = cd::parse_owner_repos(r.body(), 0);
        let recent = cd::parse_owner_repos(r.body(), self.now - self.s.adopt_secs()).len();
        let n = if all.len() >= 100 {
            "100+".to_string()
        } else {
            all.len().to_string()
        };
        (
            check(
                id,
                Status::Ok,
                format!(
                    "{owner}: {note}{n} repositories, {recent} pushed in the last {} d",
                    self.s.adopt_days
                ),
                None,
            ),
            all,
        )
    }

    /// Repositories to probe, in the order of the design, deduplicated and capped; with the
    /// number left out.
    fn probe_list(&self, top: Vec<String>, feed: Option<&Feed>) -> (Vec<String>, usize) {
        let mut all: Vec<String> = vec![];
        let mut seen = HashSet::new();
        let mut add = |r: &str| {
            if seen.insert(r.to_ascii_lowercase()) {
                all.push(r.to_string());
            }
        };
        self.opts.repos.iter().for_each(|r| add(r));
        self.s
            .patterns()
            .filter(|p| cd::is_exact_repo(p))
            .for_each(&mut add);
        top.iter().for_each(|r| add(r));
        self.s.legacy.iter().for_each(|r| add(r));
        if let Some(Ok(rows)) = &self.rows {
            let mut live: Vec<&SessionRow> = rows
                .iter()
                .filter(|r| {
                    r.location == "cloud"
                        && r.cloud_session_id.is_some()
                        && r.archived_at.is_none()
                        && self.s.serves(&r.profile)
                })
                .collect();
            neil_core::sort::by_key(&mut live, |r| std::cmp::Reverse(r.updated_at));
            live.iter()
                .filter_map(|r| r.repo.as_deref())
                .for_each(&mut add);
        }
        if self.s.scan_account
            && let Some(f) = feed
        {
            f.repos.iter().for_each(|r| add(r));
        }
        let extra = all.len().saturating_sub(MAX_REPOS);
        all.truncate(MAX_REPOS);
        (all, extra)
    }

    fn events_check(&self, feed: Option<&Feed>, newest_push: Option<i64>) -> Check {
        let id = "cloud.events";
        let Some(f) = feed else {
            return check(id, Status::Skip, "no event feed", None);
        };
        let Some(newest) = f.newest else {
            return check(
                id,
                Status::Warn,
                "the event feed is empty",
                Some(
                    "not a problem when cloud_scope or repos are set: Neil then reads the repository activity API",
                ),
            );
        };
        let detail = format!(
            "{} events, {} claude/* pushes, newest event {}",
            f.events,
            f.pushes,
            age(self.now, newest)
        );
        if self.now - newest > FEED_LAG_SECS && newest_push.is_some_and(|p| p > newest) {
            return check(
                id,
                Status::Warn,
                format!(
                    "{detail}; the feed lags (the activity API saw a push {})",
                    age(self.now, newest_push.unwrap_or(newest))
                ),
                Some(
                    "nothing to do: Neil uses the repository activity API for scoped and known repositories",
                ),
            );
        }
        check(id, Status::Ok, detail, None)
    }

    /// The per-repository checks, in order: activity, refs, trailer, adoption, status ref,
    /// delete permission.
    async fn repo_checks(&self, name: &str, me: &Login, sh: &mut Shared) -> Vec<Check> {
        let Ok(slug) = name.parse::<RepoSlug>() else {
            return vec![check(
                "cloud.activity",
                Status::Warn,
                format!("{name}: not a repository name (use owner/name)"),
                None,
            )];
        };
        let owner = owner_of(name).to_string();
        let mut out = vec![];
        // activity: which claude/* branches are the user's own
        let mut own: Vec<(String, i64)> = vec![];
        let act = self
            .probe
            .get(ApiPath::RepoActivity(slug.clone(), me.clone()), None)
            .await;
        out.push(match act {
            Err(e) => check(
                "cloud.activity",
                Status::Warn,
                format!("{name}: activity could not be read: {e}"),
                None,
            ),
            Ok(r) if r.ok() => {
                own = cd::parse_repo_activity(r.body(), me.as_str())
                    .into_iter()
                    .filter(|(b, _)| !b.starts_with(cd::BRANCH_PREFIX))
                    .collect();
                neil_core::sort::by_key(&mut own, |(b, t)| (std::cmp::Reverse(*t), b.clone()));
                match own.first() {
                    Some((_, t)) => {
                        sh.newest_push = sh.newest_push.max(Some(*t));
                        check(
                            "cloud.activity",
                            Status::Ok,
                            format!(
                                "{name}: {} own claude/* branches, newest push {}",
                                own.len(),
                                age(self.now, *t)
                            ),
                            None,
                        )
                    }
                    None => check(
                        "cloud.activity",
                        Status::Ok,
                        format!("{name}: no own claude/* push in the last month"),
                        None,
                    ),
                }
            }
            Ok(r) => {
                let p = problem(&r, &owner);
                let st = if r.status == 404 {
                    Status::Warn
                } else {
                    Status::Fail
                };
                check(
                    "cloud.activity",
                    st,
                    format!("{name}: {}", p.detail),
                    p.fix.as_deref(),
                )
            }
        });
        // refs: the list, then the same read with its ETag
        let mut refs: Option<Vec<(String, String)>> = None;
        let first = self
            .probe
            .get(ApiPath::ClaudeRefs(slug.clone()), None)
            .await;
        out.push(match first {
            Err(e) => check(
                "cloud.refs",
                Status::Warn,
                format!("{name}: refs could not be read: {e}"),
                None,
            ),
            Ok(r) if r.ok() => {
                let list = cd::parse_refs(r.body());
                let status_refs = list
                    .iter()
                    .filter(|(b, _)| cd::status_branch_id(b).is_some())
                    .count();
                let head = format!("{name}: {} claude/* refs ({status_refs} status refs)", list.len());
                refs = Some(list);
                match r.etag.clone() {
                    None => check(
                        "cloud.refs",
                        Status::Warn,
                        format!("{head}; the reply has no ETag"),
                        Some("every poll then counts against the rate limit"),
                    ),
                    Some(e) => match self
                        .probe
                        .get(ApiPath::ClaudeRefs(slug.clone()), Some(&e))
                        .await
                    {
                        Ok(r2) if r2.status == 304 => check(
                            "cloud.refs",
                            Status::Ok,
                            format!("{head}; ETag works: polling is free against the rate limit"),
                            None,
                        ),
                        Ok(r2) => check(
                            "cloud.refs",
                            Status::Warn,
                            format!(
                                "{head}; a conditional read answered HTTP {} instead of 304",
                                r2.status
                            ),
                            Some("every poll counts against the rate limit; lower source.every_secs load"),
                        ),
                        Err(e) => check(
                            "cloud.refs",
                            Status::Warn,
                            format!("{head}; the conditional read failed: {e}"),
                            None,
                        ),
                    },
                }
            }
            Ok(r) => {
                let p = problem(&r, &owner);
                let st = if r.status == 404 {
                    Status::Warn
                } else {
                    Status::Fail
                };
                check(
                    "cloud.refs",
                    st,
                    format!("{name}: {}", p.detail),
                    p.fix.as_deref(),
                )
            }
        });
        // trailer: the commits of the newest own branch
        let (trailer, sessions) = self.trailer_check(name, &slug, &own, refs.as_deref()).await;
        out.push(trailer);
        // adoption
        out.extend(self.adoption_checks(name, &sessions));
        // status ref
        if self.s.status_ref {
            let n = refs.as_ref().map_or(0, |l| {
                l.iter()
                    .filter(|(b, _)| cd::status_branch_id(b).is_some())
                    .count()
            });
            let recent = own
                .first()
                .is_some_and(|(_, t)| self.now - t < self.s.adopt_secs());
            out.push(if n > 0 {
                check(
                    "cloud.status_ref",
                    Status::Ok,
                    format!("{name}: {n} status refs (claude/neil-status/*)"),
                    None,
                )
            } else if refs.is_some() && recent {
                check(
                    "cloud.status_ref",
                    Status::Warn,
                    format!("{name}: no status ref although there are recent own branches"),
                    Some("the hook is not installed in the cloud environment: `neil sessions cloud-hook --setup-script`"),
                )
            } else {
                check(
                    "cloud.status_ref",
                    Status::Ok,
                    format!("{name}: no status ref (no recent own branch)"),
                    None,
                )
            });
        }
        // delete: the permission only, never a delete. Only status refs are ever deleted,
        // so there is nothing to check while the status layer is off.
        if !self.s.status_ref {
            return out;
        }
        out.push(match self.probe.get(ApiPath::Repo(slug), None).await {
            Err(e) => check(
                "cloud.delete",
                Status::Warn,
                format!("{name}: the repository could not be read: {e}"),
                None,
            ),
            Ok(r) if r.ok() => {
                let push = push_permission(r.body());
                match push {
                    Some(true) => check(
                        "cloud.delete",
                        Status::Ok,
                        format!("{name}: push permission: Neil can delete finished status refs"),
                        None,
                    ),
                    Some(false) => check(
                        "cloud.delete",
                        Status::Warn,
                        format!("{name}: read-only: leftover status refs cannot be deleted"),
                        Some("harmless: status refs are optional; ask for write access to let Neil clean them up"),
                    ),
                    None => check(
                        "cloud.delete",
                        Status::Skip,
                        format!("{name}: the reply does not report permissions"),
                        None,
                    ),
                }
            }
            Ok(r) => {
                let p = problem(&r, &owner);
                check(
                    "cloud.delete",
                    Status::Warn,
                    format!("{name}: {}", p.detail),
                    p.fix.as_deref(),
                )
            }
        });
        out
    }

    /// Commits of the newest own `claude/*` branch that still exists; the sessions found.
    async fn trailer_check(
        &self,
        name: &str,
        slug: &RepoSlug,
        own: &[(String, i64)],
        refs: Option<&[(String, String)]>,
    ) -> (Check, Vec<SessionSummary>) {
        let id = "cloud.trailer";
        let pick = own.iter().find_map(|(b, _)| {
            let listed = refs.is_none_or(|l| l.iter().any(|(x, _)| x == b));
            let cb = ClaudeBranch::new(b).ok()?;
            listed.then_some((b.clone(), cb))
        });
        let Some((branch, cb)) = pick else {
            return (
                check(
                    id,
                    Status::Skip,
                    format!("{name}: no own claude/* branch to read"),
                    None,
                ),
                vec![],
            );
        };
        match self
            .probe
            .get(ApiPath::BranchCommits(slug.clone(), cb), None)
            .await
        {
            Err(e) => (
                check(
                    id,
                    Status::Warn,
                    format!("{name}: commits of {branch} could not be read: {e}"),
                    None,
                ),
                vec![],
            ),
            Ok(r) if r.ok() => {
                let n = serde_json::from_str::<serde_json::Value>(r.body())
                    .ok()
                    .and_then(|v| v.as_array().map(Vec::len))
                    .unwrap_or(0);
                let sums: Vec<SessionSummary> = cd::parse_commits(r.body(), name, &branch)
                    .into_iter()
                    .filter(|s| s.session_id.is_some())
                    .collect();
                if sums.is_empty() {
                    (
                        check(
                            id,
                            Status::Warn,
                            format!(
                                "{name}: branch {branch}: {n} commits, none with a Claude-Session trailer"
                            ),
                            Some("pseudo session per branch; the session did not write trailers"),
                        ),
                        vec![],
                    )
                } else {
                    let ids: Vec<&str> = sums
                        .iter()
                        .filter_map(|s| s.session_id.as_deref())
                        .collect();
                    let head = format!(
                        "{name}: branch {branch}: {} sessions in last {n} commits",
                        ids.len()
                    );
                    let detail = if self.opts.verbose {
                        format!("{head}, sessions: {}", ids.join(", "))
                    } else {
                        head
                    };
                    (check(id, Status::Ok, detail, None), sums)
                }
            }
            Ok(r) => {
                let p = problem(&r, owner_of(name));
                (
                    check(
                        id,
                        Status::Warn,
                        format!("{name}: commits of {branch}: {}", p.detail),
                        p.fix.as_deref(),
                    ),
                    vec![],
                )
            }
        }
    }

    /// Database state of the sessions found in the trailers.
    fn adoption_checks(&self, name: &str, sessions: &[SessionSummary]) -> Vec<Check> {
        let id = "cloud.adoption";
        let rows = match &self.rows {
            None => {
                return vec![check(
                    id,
                    Status::Skip,
                    format!("{name}: no database yet (Neil has not run on this machine)"),
                    None,
                )];
            }
            Some(Err(e)) => {
                return vec![check(
                    id,
                    Status::Skip,
                    format!("{name}: the database could not be read: {e}"),
                    None,
                )];
            }
            Some(Ok(r)) => r,
        };
        if sessions.is_empty() {
            return vec![check(
                id,
                Status::Skip,
                format!("{name}: no session id in the trailers to look up"),
                None,
            )];
        }
        let all: Vec<Check> = sessions
            .iter()
            .filter_map(|s| {
                let sid = s.session_id.as_deref()?;
                Some(self.adoption_of(name, sid, s.last_commit_at, rows))
            })
            .collect();
        if self.opts.verbose {
            return all;
        }
        vec![adoption_summary(name, &all)]
    }

    fn adoption_of(&self, repo: &str, sid: &str, last_commit: i64, rows: &[SessionRow]) -> Check {
        let id = "cloud.adoption";
        let short = cd::ref_id(sid).unwrap_or(sid);
        let same: Vec<&SessionRow> = rows
            .iter()
            .filter(|r| {
                r.cloud_session_id
                    .as_deref()
                    .and_then(cd::ref_id)
                    .is_some_and(|x| x == short)
            })
            .collect();
        let live: Vec<&&SessionRow> = same.iter().filter(|r| r.archived_at.is_none()).collect();
        let want = self.s.route(repo);
        if live.len() > 1 {
            return check(
                id,
                Status::Fail,
                format!(
                    "{repo}: {sid}: duplicate rows ({} sessions follow the same cloud session)",
                    live.len()
                ),
                Some("archive the extra rows in the app; Neil keeps one row per cloud session"),
            );
        }
        if let Some(r) = live.first() {
            let mine = self.s.serves(&r.profile);
            let adopted = cd::is_adopted(&r.prompt_sha);
            let scoped = self.s.profiles.iter().any(|(_, s)| s.is_some());
            return match &want {
                None if mine && adopted && scoped => check(
                    id,
                    Status::Warn,
                    format!("{repo}: {sid}: out of scope; the next poll archives its row"),
                    Some("add the repository to a profile's cloud_scope to keep it"),
                ),
                Some(w) if mine && adopted && *w != r.profile => check(
                    id,
                    Status::Warn,
                    format!(
                        "{repo}: {sid}: row is in profile {}, the scopes route it to {w}; the next poll moves it",
                        r.profile
                    ),
                    None,
                ),
                _ => check(
                    id,
                    Status::Ok,
                    format!("{repo}: {sid}: row exists (profile {})", r.profile),
                    None,
                ),
            };
        }
        if !same.is_empty() {
            return check(
                id,
                Status::Ok,
                format!("{repo}: {sid}: archived row exists; Neil does not adopt it again"),
                None,
            );
        }
        // The session list of the login adopts; GitHub discovery only adds commit facts.
        if let Some(p) = want
            .as_ref()
            .or(Some(&self.s.default_profile))
            .filter(|p| self.opts.api_served.contains(*p))
        {
            return check(
                id,
                Status::Ok,
                format!(
                    "{repo}: {sid}: followed via cloud.api (profile {p}); GitHub discovery adopts nothing for it"
                ),
                None,
            );
        }
        if !self.s.has_source {
            return check(
                id,
                Status::Warn,
                format!("{repo}: {sid}: not adopted: no cloud_discovery source is configured"),
                Some("add one: see docs/CLOUD_FOLLOW.md"),
            );
        }
        let Some(profile) = want else {
            return check(
                id,
                Status::Warn,
                format!(
                    "{repo}: {sid}: not adopted: out of scope (no profile's cloud_scope matches {repo})"
                ),
                Some("add the repository to a profile's cloud_scope (Settings, Profiles)"),
            );
        };
        if self.now - last_commit > self.s.adopt_secs() {
            return check(
                id,
                Status::Warn,
                format!(
                    "{repo}: {sid}: not adopted: its last commit is older than adopt_max_age_days ({} d)",
                    self.s.adopt_days
                ),
                Some(
                    "raise adopt_max_age_days of the cloud_discovery source to adopt older sessions",
                ),
            );
        }
        check(
            id,
            Status::Ok,
            format!("{repo}: {sid}: {PENDING} (profile {profile})"),
            None,
        )
    }
}

/// One line for the per-session adoption checks of a repository: how many are tracked, how
/// many the next poll adopts, how many need a look (`--verbose` lists them with their ids).
fn adoption_summary(name: &str, all: &[Check]) -> Check {
    let pending = all
        .iter()
        .filter(|c| c.status == Status::Ok && c.detail.contains(PENDING))
        .count();
    let tracked = all.iter().filter(|c| c.status == Status::Ok).count() - pending;
    let bad: Vec<&Check> = all
        .iter()
        .filter(|c| matches!(c.status, Status::Warn | Status::Fail))
        .collect();
    let mut detail = format!(
        "{name}: {} sessions: {tracked} tracked, {pending} pending",
        all.len()
    );
    if !bad.is_empty() {
        detail.push_str(&format!(
            ", {} need a look (--verbose names them)",
            bad.len()
        ));
    }
    let status = if bad.iter().any(|c| c.status == Status::Fail) {
        Status::Fail
    } else if bad.is_empty() {
        Status::Ok
    } else {
        Status::Warn
    };
    check(
        "cloud.adoption",
        status,
        detail,
        bad.iter().find_map(|c| c.fix.clone()).as_deref(),
    )
}

/// `permissions.push` of a `repos/<r>` reply. The redactor may have masked a value and left
/// the body unparseable; then the `permissions` object is read as text.
fn push_permission(body: &str) -> Option<bool> {
    if let Ok(v) = serde_json::from_str::<serde_json::Value>(body) {
        return v["permissions"]["push"].as_bool();
    }
    let p = &body[body.find("\"permissions\"")?..];
    let p: String = p[..p.find('}')?].split_whitespace().collect();
    if p.contains("\"push\":true") {
        Some(true)
    } else if p.contains("\"push\":false") {
        Some(false)
    } else {
        None
    }
}

/// Scopes of a classic token. No header, or an empty one (fine-grained and app tokens): skip.
fn scopes_check(raw: &str) -> Check {
    let id = "cloud.scopes";
    let Some(sc) = cd::oauth_scopes(raw).filter(|s| !s.is_empty()) else {
        return check(
            id,
            Status::Skip,
            "token does not report scopes (fine-grained or app token)",
            None,
        );
    };
    let list = if sc.is_empty() {
        "none".to_string()
    } else {
        sc.join(", ")
    };
    let has = |s: &str| sc.iter().any(|x| x == s);
    if !has("repo") {
        return check(
            id,
            Status::Fail,
            format!("token scopes: {list}; `repo` is missing"),
            Some("gh auth refresh -h github.com -s repo"),
        );
    }
    if !(has("read:org") || has("write:org") || has("admin:org")) {
        return check(
            id,
            Status::Warn,
            format!("token scopes: {list}; `read:org` is missing"),
            Some("org repository listing needs it: `gh auth refresh -h github.com -s read:org`"),
        );
    }
    check(id, Status::Ok, format!("token scopes: {list}"), None)
}

#[cfg(test)]
mod tests {
    use super::*;
    use async_trait::async_trait;
    use neil_core::{Light, SessionId};
    use neil_runner::{Output, Redactor, Rendered, RunnerError, RunnerPolicy};
    use neil_storage::SessionStatus;
    use serde_json::json;
    use std::collections::{HashMap, VecDeque};

    const NOW: i64 = 1_800_000_000;
    const A: &str = "session_01AbCdEfGhIjKlMn";
    const ORG: &str = "orgs/acme/repos?sort=pushed&direction=desc&per_page=100";
    const EVENTS: &str = "users/octo/events?per_page=100";
    const ACT: &str = "repos/acme/api/activity?actor=octo&time_period=month&per_page=100";
    const REFS: &str = "repos/acme/api/git/matching-refs/heads/claude";
    const X: &str = "repos/acme/api/commits?sha=claude/x&per_page=50";
    const REPO: &str = "repos/acme/api";
    const SRC: &str = "[[source]]\nid = \"cloud\"\nkind = \"cloud_discovery\"\nstatus_ref = true\n";
    const SCOPED: &str = "[profiles.work]\ncloud_scope = [\"acme/*\"]\n";

    #[derive(Default)]
    struct Fake {
        routes: Mutex<HashMap<String, VecDeque<String>>>,
        calls: Mutex<Vec<Vec<String>>>,
    }
    impl Fake {
        fn on(&self, key: &str, reply: &str) -> &Self {
            self.routes
                .lock()
                .unwrap()
                .entry(key.into())
                .or_default()
                .push_back(reply.into());
            self
        }
    }
    struct Fx(Arc<Fake>);
    #[async_trait]
    impl Exec for Fx {
        async fn run(&self, r: &Rendered, _t: Duration) -> Result<Output, RunnerError> {
            let key = r.argv().last().cloned().unwrap_or_default();
            self.0.calls.lock().unwrap().push(r.argv().to_vec());
            let mut m = self.0.routes.lock().unwrap();
            let stdout = match m.get_mut(&key) {
                Some(q) if q.len() > 1 => q.pop_front(),
                Some(q) => q.front().cloned(),
                None => None,
            }
            .unwrap_or_else(|| "HTTP/2.0 404 Not Found\r\n\r\n{}".into());
            Ok(Output {
                code: i32::from(!stdout.starts_with("HTTP/2.0 200")),
                stdout,
                stderr: String::new(),
            })
        }
    }

    fn reply(extra: &str, body: &str) -> String {
        format!("HTTP/2.0 200 OK\r\n{extra}\r\n{body}")
    }
    fn ok(body: &str) -> String {
        reply("Etag: \"e1\"\r\n", body)
    }
    fn iso(t: i64) -> String {
        time::OffsetDateTime::from_unix_timestamp(t)
            .unwrap()
            .format(&time::format_description::well_known::Rfc3339)
            .unwrap()
    }
    fn user(scopes: Option<&str>) -> String {
        let h = scopes.map_or(String::new(), |s| format!("X-OAuth-Scopes: {s}\r\n"));
        reply(&h, r#"{"login":"octo"}"#)
    }
    fn commits(id: Option<&str>) -> String {
        let t = id.map_or(String::new(), |i| {
            format!("\n\nClaude-Session: https://claude.ai/code/{i}")
        });
        ok(&json!([{"commit": {"message": format!("work{t}"), "committer": {"date": iso(NOW - 60)}}}]).to_string())
    }
    const SSO: &str = "HTTP/2.0 403 Forbidden\r\nX-GitHub-SSO: required; url=https://github.com/orgs/acme/sso?authorization_request=abc\r\n\r\n{}";
    const NM: &str = "HTTP/2.0 304 Not Modified\r\n\r\n";

    /// Everything answers, the happy path.
    fn green(f: &Fake) {
        f.on("user", &user(Some("repo, read:org")))
            .on(
                ORG,
                &ok(&json!([{"full_name":"acme/api","pushed_at":iso(NOW-600),"archived":false}])
                    .to_string()),
            )
            .on(
                EVENTS,
                &ok(&json!([{"type":"PushEvent","created_at":iso(NOW-60),"repo":{"name":"acme/api"},"payload":{"ref":"refs/heads/claude/x"}}])
                    .to_string()),
            )
            .on(
                ACT,
                &ok(&json!([{"ref":"refs/heads/claude/x","activity_type":"push","timestamp":iso(NOW-90),"actor":{"login":"octo"}}])
                    .to_string()),
            )
            .on(
                REFS,
                &ok(&json!([
                    {"ref":"refs/heads/claude/x","object":{"sha":"s1"}},
                    {"ref":"refs/heads/claude/neil-status/01AbCdEfGhIjKlMn","object":{"sha":"s2"}}
                ])
                .to_string()),
            )
            .on(REFS, NM)
            .on(X, &commits(Some(A)))
            .on(REPO, &ok(r#"{"permissions":{"push":true}}"#));
    }

    async fn run(
        toml: &str,
        f: &Arc<Fake>,
        db: Option<&Db>,
        repos: &[&str],
        profile: Option<&str>,
    ) -> Vec<Check> {
        run_with(toml, f, db, repos, profile, true, &[]).await
    }
    async fn run_with(
        toml: &str,
        f: &Arc<Fake>,
        db: Option<&Db>,
        repos: &[&str],
        profile: Option<&str>,
        verbose: bool,
        served: &[&str],
    ) -> Vec<Check> {
        let cfg = neil_core::config::load_str(toml).unwrap();
        let runner = Arc::new(Runner::new(
            Fx(f.clone()),
            RunnerPolicy::read_only(),
            Redactor::default(),
        ));
        let opts = CloudDoctorOpts {
            repos: repos.iter().map(ToString::to_string).collect(),
            profile: profile.map(Into::into),
            verbose,
            api_served: served.iter().map(ToString::to_string).collect(),
        };
        cloud_checks(&cfg, runner, db, &opts, NOW).await
    }
    fn of<'a>(cs: &'a [Check], id: &str) -> Vec<&'a Check> {
        cs.iter().filter(|c| c.id == id).collect()
    }
    fn one<'a>(cs: &'a [Check], id: &str) -> &'a Check {
        let v = of(cs, id);
        assert_eq!(v.len(), 1, "{id}: {cs:#?}");
        v[0]
    }
    fn row(csid: &str, profile: &str, state: &str) -> SessionRow {
        SessionRow {
            id: SessionId::new(),
            parent_id: None,
            env_id: "default".into(),
            repo: Some("acme/api".into()),
            title: "t".into(),
            status: SessionStatus::Exited,
            state: state.into(),
            light: Light::Green,
            pid: None,
            cloud_session_id: Some(csid.into()),
            prompt_sha: "abc".into(),
            created_at: 1,
            updated_at: NOW - 10,
            archived_at: None,
            profile: profile.into(),
            location: "cloud".into(),
            work_dir: None,
            agent: "claude".into(),
        }
    }

    #[tokio::test]
    async fn the_happy_path_is_green_and_never_writes() {
        let f = Arc::new(Fake::default());
        green(&f);
        let db = Db::open_in_memory().unwrap();
        let cs = run(&format!("{SRC}{SCOPED}"), &f, Some(&db), &[], None).await;
        let bad: Vec<_> = cs.iter().filter(|c| c.status != Status::Ok).collect();
        assert!(bad.is_empty(), "{bad:#?}");
        let ids: Vec<&str> = cs.iter().map(|c| c.id).collect();
        assert_eq!(
            ids,
            [
                "cloud.gh",
                "cloud.scopes",
                "cloud.source",
                "cloud.sso",
                "cloud.events",
                "cloud.repos",
                "cloud.activity",
                "cloud.refs",
                "cloud.trailer",
                "cloud.adoption",
                "cloud.status_ref",
                "cloud.delete",
            ]
        );
        assert!(one(&cs, "cloud.gh").detail.contains("octo"));
        assert!(
            one(&cs, "cloud.sso")
                .detail
                .contains("1 repositories, 1 pushed in the last 3 d")
        );
        assert!(
            one(&cs, "cloud.events")
                .detail
                .contains("1 events, 1 claude/* pushes")
        );
        assert!(
            one(&cs, "cloud.activity")
                .detail
                .contains("1 own claude/* branches")
        );
        assert!(one(&cs, "cloud.refs").detail.contains("ETag works"));
        assert!(one(&cs, "cloud.trailer").detail.contains(A));
        assert!(
            one(&cs, "cloud.adoption")
                .detail
                .contains("will be adopted")
        );
        assert!(one(&cs, "cloud.delete").detail.contains("Neil can delete"));
        // only GETs, the second refs read is conditional
        let calls = f.calls.lock().unwrap();
        assert!(calls.iter().all(|c| !c.contains(&"-X".to_string())));
        assert!(
            calls
                .iter()
                .any(|c| c.contains(&"If-None-Match: \"e1\"".to_string()))
        );
    }

    #[tokio::test]
    async fn sso_required_fails_with_the_authorize_url() {
        let f = Arc::new(Fake::default());
        green(&f);
        f.routes.lock().unwrap().get_mut(ORG).unwrap().clear();
        f.on(ORG, SSO);
        let cs = run(&format!("{SRC}{SCOPED}"), &f, None, &[], None).await;
        let c = one(&cs, "cloud.sso");
        assert_eq!(c.status, Status::Fail);
        let fix = c.fix.as_deref().unwrap();
        assert!(fix.contains("authorize the token for acme"), "{fix}");
        assert!(fix.contains("https://github.com/orgs/acme/sso?authorization_request=abc"));
        assert!(fix.contains("gh auth refresh -h github.com -s read:org"));
    }

    #[tokio::test]
    async fn partial_results_warn_and_a_user_account_falls_back() {
        let f = Arc::new(Fake::default());
        green(&f);
        // acme is no organization: users/acme/repos answers, with a partial-results header
        f.routes.lock().unwrap().get_mut(ORG).unwrap().clear();
        f.on(
            "users/acme/repos?sort=pushed&direction=desc&per_page=100",
            &reply("X-GitHub-SSO: partial-results; organizations=1,2\r\n", "[]"),
        );
        let cs = run(&format!("{SRC}{SCOPED}"), &f, None, &[], None).await;
        let v = of(&cs, "cloud.sso");
        assert_eq!(v.len(), 2, "{cs:#?}");
        assert!(v[0].detail.contains("not an organization (user account)"));
        assert_eq!(v[1].status, Status::Warn);
        assert!(v[1].detail.contains("partial-results"));
    }

    #[tokio::test]
    async fn scopes_are_judged_by_repo_and_read_org() {
        for (hdr, st, word) in [
            (Some("read:org"), Status::Fail, "`repo` is missing"),
            (Some("repo"), Status::Warn, "`read:org` is missing"),
            (Some("repo, read:org"), Status::Ok, "repo, read:org"),
            (None, Status::Skip, "does not report scopes"),
        ] {
            let f = Arc::new(Fake::default());
            green(&f);
            f.routes.lock().unwrap().get_mut("user").unwrap().clear();
            f.on("user", &user(hdr));
            let cs = run(SRC, &f, None, &["acme/api"], None).await;
            let c = one(&cs, "cloud.scopes");
            assert_eq!(c.status, st, "{hdr:?}");
            assert!(c.detail.contains(word), "{}", c.detail);
            if st == Status::Warn {
                assert!(c.fix.as_deref().unwrap().contains("-s read:org"));
            }
        }
    }

    #[tokio::test]
    async fn an_api_served_profile_is_followed_via_cloud_api_not_pending() {
        let f = Arc::new(Fake::default());
        green(&f);
        let db = Db::open_in_memory().unwrap();
        let src = format!("{SRC}{SCOPED}");
        // without the API: the session is pending adoption by GitHub discovery
        let cs = run(&src, &f, Some(&db), &["acme/api"], None).await;
        assert!(one(&cs, "cloud.adoption").detail.contains(PENDING));
        // the API serves the profile: nothing is pending, and the doctor says who follows it
        let f = Arc::new(Fake::default());
        green(&f);
        let cs = run_with(
            &src,
            &f,
            Some(&db),
            &["acme/api"],
            None,
            true,
            &["work", "default"],
        )
        .await;
        let a = one(&cs, "cloud.adoption");
        assert_eq!(a.status, Status::Ok);
        assert!(a.detail.contains("followed via cloud.api"), "{}", a.detail);
        assert!(!a.detail.contains(PENDING));
    }

    #[tokio::test]
    async fn terse_output_is_one_summary_line_per_repo_and_verbose_names_the_ids() {
        let f = Arc::new(Fake::default());
        green(&f);
        let db = Db::open_in_memory().unwrap();
        let cs = run_with(SRC, &f, Some(&db), &["acme/api"], None, false, &[]).await;
        let t = one(&cs, "cloud.trailer");
        assert!(
            t.detail.contains("1 sessions in last 1 commits"),
            "{}",
            t.detail
        );
        assert!(!t.detail.contains(A), "{}", t.detail);
        let a = one(&cs, "cloud.adoption");
        assert!(
            a.detail.contains("1 sessions: 0 tracked, 1 pending"),
            "{}",
            a.detail
        );
        assert!(!a.detail.contains(A), "{}", a.detail);
        // verbose (and so --json) keeps the ids
        let f = Arc::new(Fake::default());
        green(&f);
        let cs = run_with(SRC, &f, Some(&db), &["acme/api"], None, true, &[]).await;
        assert!(one(&cs, "cloud.trailer").detail.contains(A));
        assert!(one(&cs, "cloud.adoption").detail.contains(A));
    }

    #[tokio::test]
    async fn no_delete_check_while_the_status_layer_is_off() {
        let f = Arc::new(Fake::default());
        green(&f);
        let cs = run("", &f, None, &["acme/api"], None).await;
        assert!(of(&cs, "cloud.delete").is_empty(), "{cs:#?}");
        assert_eq!(one(&cs, "cloud.status_ref").status, Status::Skip);
    }

    #[tokio::test]
    async fn a_dead_login_skips_everything_that_needs_it() {
        let f = Arc::new(Fake::default());
        f.on("user", "HTTP/2.0 401 Unauthorized\r\n\r\n{}");
        let cs = run(SRC, &f, None, &["acme/api"], None).await;
        let gh = one(&cs, "cloud.gh");
        assert_eq!(gh.status, Status::Fail);
        assert!(gh.fix.as_deref().unwrap().contains("gh auth login"));
        assert_eq!(one(&cs, "cloud.source").status, Status::Ok);
        for id in [
            "cloud.sso",
            "cloud.events",
            "cloud.activity",
            "cloud.adoption",
            "cloud.delete",
        ] {
            assert_eq!(one(&cs, id).status, Status::Skip, "{id}");
        }
        assert_eq!(f.calls.lock().unwrap().len(), 1, "nothing else is called");
    }

    #[tokio::test]
    async fn no_source_warns_and_the_rest_runs_with_defaults() {
        let f = Arc::new(Fake::default());
        green(&f);
        let cs = run("", &f, None, &["acme/api"], None).await;
        let c = one(&cs, "cloud.source");
        assert_eq!(c.status, Status::Warn);
        assert!(c.fix.as_deref().unwrap().contains("docs/CLOUD_FOLLOW.md"));
        assert!(c.detail.contains("adopt_max_age_days 3"));
        assert_eq!(one(&cs, "cloud.refs").status, Status::Ok);
        // no status ref layer: optional, skipped once
        assert_eq!(one(&cs, "cloud.status_ref").status, Status::Skip);
    }

    #[tokio::test]
    async fn an_etag_that_is_not_honoured_warns() {
        let f = Arc::new(Fake::default());
        green(&f);
        let refs = ok(&json!([{"ref":"refs/heads/claude/x","object":{"sha":"s1"}}]).to_string());
        f.routes.lock().unwrap().get_mut(REFS).unwrap().clear();
        f.on(REFS, &refs).on(REFS, &refs);
        let cs = run(SRC, &f, None, &["acme/api"], None).await;
        let c = one(&cs, "cloud.refs");
        assert_eq!(c.status, Status::Warn);
        assert!(c.detail.contains("HTTP 200 instead of 304"), "{}", c.detail);
    }

    #[tokio::test]
    async fn duplicate_rows_for_one_session_fail_whichever_spelling_they_use() {
        let f = Arc::new(Fake::default());
        green(&f);
        let db = Db::open_in_memory().unwrap();
        db.insert_session(&row("cse_01AbCdEfGhIjKlMn", "work", "in_cloud"))
            .unwrap();
        db.insert_session(&row(A, "work", "cloud_quiet")).unwrap();
        let cs = run(&format!("{SRC}{SCOPED}"), &f, Some(&db), &[], None).await;
        let c = one(&cs, "cloud.adoption");
        assert_eq!(c.status, Status::Fail);
        assert!(c.detail.contains("duplicate rows"), "{}", c.detail);
        // one live + one archived is fine
        let db = Db::open_in_memory().unwrap();
        let r = row("cse_01AbCdEfGhIjKlMn", "work", "in_cloud");
        db.insert_session(&r).unwrap();
        db.insert_session(&row(A, "work", "cloud_quiet")).unwrap();
        db.archive(&r.id, 5).unwrap();
        let cs = run(&format!("{SRC}{SCOPED}"), &f, Some(&db), &[], None).await;
        let c = one(&cs, "cloud.adoption");
        assert_eq!(c.status, Status::Ok);
        assert!(c.detail.contains("row exists (profile work)"));
    }

    #[tokio::test]
    async fn an_existing_row_in_the_wrong_profile_warns() {
        let f = Arc::new(Fake::default());
        green(&f);
        let db = Db::open_in_memory().unwrap();
        let mut r = row(A, "default", "cloud_quiet");
        r.prompt_sha = cd::ADOPTED_MARK.into();
        db.insert_session(&r).unwrap();
        let toml = format!("{SRC}{SCOPED}[profiles.default]\n");
        let cs = run(&toml, &f, Some(&db), &[], None).await;
        let c = one(&cs, "cloud.adoption");
        assert_eq!(c.status, Status::Warn);
        assert!(c.detail.contains("route it to work"), "{}", c.detail);
    }

    #[tokio::test]
    async fn an_out_of_scope_session_is_not_adopted() {
        let f = Arc::new(Fake::default());
        green(&f);
        let db = Db::open_in_memory().unwrap();
        // the default profile is scoped to another organization
        let toml = format!("{SRC}[profiles.default]\ncloud_scope = [\"other/*\"]\n");
        let cs = run(&toml, &f, Some(&db), &["acme/api"], None).await;
        let c = one(&cs, "cloud.adoption");
        assert_eq!(c.status, Status::Warn);
        assert!(c.detail.contains("out of scope"), "{}", c.detail);
        assert!(c.fix.as_deref().unwrap().contains("cloud_scope"));
    }

    #[tokio::test]
    async fn an_old_session_and_a_missing_source_are_explained() {
        let f = Arc::new(Fake::default());
        green(&f);
        let old = ok(&json!([{"commit": {"message": format!("w\n\nClaude-Session: https://claude.ai/code/{A}"), "committer": {"date": iso(NOW - 10 * 86_400)}}}]).to_string());
        f.routes.lock().unwrap().get_mut(X).unwrap().clear();
        f.on(X, &old);
        let db = Db::open_in_memory().unwrap();
        let cs = run(SRC, &f, Some(&db), &["acme/api"], None).await;
        let c = one(&cs, "cloud.adoption");
        assert_eq!(c.status, Status::Warn);
        assert!(
            c.detail.contains("older than adopt_max_age_days"),
            "{}",
            c.detail
        );
        let cs = run("", &f, Some(&db), &["acme/api"], None).await;
        assert!(
            one(&cs, "cloud.adoption")
                .detail
                .contains("no cloud_discovery source")
        );
    }

    #[tokio::test]
    async fn without_a_database_adoption_is_skipped() {
        let f = Arc::new(Fake::default());
        green(&f);
        let cs = run(SRC, &f, None, &["acme/api"], None).await;
        let c = one(&cs, "cloud.adoption");
        assert_eq!(c.status, Status::Skip);
        assert!(c.detail.contains("no database"));
    }

    #[tokio::test]
    async fn trailers_status_refs_and_permissions_are_judged() {
        let f = Arc::new(Fake::default());
        green(&f);
        f.routes.lock().unwrap().get_mut(X).unwrap().clear();
        f.on(X, &commits(None));
        f.routes.lock().unwrap().get_mut(REFS).unwrap().clear();
        f.on(
            REFS,
            &ok(&json!([{"ref":"refs/heads/claude/x","object":{"sha":"s1"}}]).to_string()),
        )
        .on(REFS, NM);
        f.routes.lock().unwrap().get_mut(REPO).unwrap().clear();
        f.on(REPO, &ok(r#"{"permissions":{"push":false}}"#));
        let cs = run(SRC, &f, None, &["acme/api"], None).await;
        let t = one(&cs, "cloud.trailer");
        assert_eq!(t.status, Status::Warn);
        assert!(
            t.fix
                .as_deref()
                .unwrap()
                .contains("pseudo session per branch")
        );
        let s = one(&cs, "cloud.status_ref");
        assert_eq!(s.status, Status::Warn);
        assert!(
            s.fix
                .as_deref()
                .unwrap()
                .contains("cloud-hook --setup-script")
        );
        let d = one(&cs, "cloud.delete");
        assert_eq!(d.status, Status::Warn);
        assert!(d.detail.contains("read-only"));
    }

    #[tokio::test]
    async fn a_lagging_feed_warns_and_repositories_are_capped() {
        let f = Arc::new(Fake::default());
        green(&f);
        f.routes.lock().unwrap().get_mut(EVENTS).unwrap().clear();
        f.on(
            EVENTS,
            &ok(&json!([{"type":"WatchEvent","created_at":iso(NOW-7200),"repo":{"name":"x/y"},"payload":{}}]).to_string()),
        );
        let repos: Vec<String> = (0..11).map(|i| format!("acme/r{i}")).collect();
        let r: Vec<&str> = repos.iter().map(String::as_str).collect();
        let cs = run(SRC, &f, None, &r, None).await;
        let e = one(&cs, "cloud.events");
        assert_eq!(
            e.status,
            Status::Ok,
            "no newer push seen in the probed repos"
        );
        let n = one(&cs, "cloud.repos");
        assert!(n.detail.contains("3 more not probed"), "{}", n.detail);
        assert_eq!(of(&cs, "cloud.refs").len(), 8);
        // a probed repository with a newer push makes the same feed a warning
        let cs = run(SRC, &f, None, &["acme/api"], None).await;
        let e = one(&cs, "cloud.events");
        assert_eq!(e.status, Status::Warn);
        assert!(e.detail.contains("the feed lags"), "{}", e.detail);
        assert!(
            e.fix
                .as_deref()
                .unwrap()
                .contains("repository activity API")
        );
    }

    #[tokio::test]
    async fn the_rate_limit_and_the_profile_prefix() {
        let f = Arc::new(Fake::default());
        green(&f);
        f.routes.lock().unwrap().get_mut("user").unwrap().clear();
        f.on(
            "user",
            &reply(
                "X-RateLimit-Remaining: 120\r\nX-OAuth-Scopes: repo, read:org\r\n",
                r#"{"login":"octo"}"#,
            ),
        );
        let cs = run(
            "[profiles.work]\ncloud_scope = [\"acme/api\"]\n",
            &f,
            None,
            &[],
            Some("work"),
        )
        .await;
        let r = one(&cs, "cloud.rate");
        assert_eq!(r.status, Status::Warn);
        assert!(r.detail.starts_with("[profile work] 120"), "{}", r.detail);
        assert!(one(&cs, "cloud.gh").detail.starts_with("[profile work] "));
        // the exact scope repository is probed without --repo
        assert!(one(&cs, "cloud.activity").detail.contains("acme/api"));
    }

    #[test]
    fn push_permission_survives_a_masked_body() {
        assert_eq!(
            push_permission(r#"{"permissions":{"push":true}}"#),
            Some(true)
        );
        let masked = r#"{"a": [REDACTED], "permissions": {"admin":false, "push": false}}"#;
        assert_eq!(push_permission(masked), Some(false));
        assert_eq!(push_permission("{}"), None);
        assert_eq!(
            scopes_check("HTTP/1.1 200 OK\nx-oauth-scopes: \n\n{}").status,
            Status::Skip
        );
    }
}

#[cfg(test)]
mod api_tests {
    use super::*;
    use neil_backend::{CloudHostError, CloudList};
    use neil_core::cloud_api::{CloudSession, Unavailable};

    #[test]
    fn api_check_counts_and_reasons() {
        let now = 1_796_382_000;
        let s = |worker: &str, life: &str, age: i64| CloudSession {
            id: "session_01AAAAAAAAAAAAAAAAAAAAAA".into(),
            title: "SECRET TITLE".into(),
            worker: worker.into(),
            lifecycle: life.into(),
            last_event_at: Some(now - age),
            ..Default::default()
        };
        let ok = Ok(CloudList {
            sessions: vec![
                s("running", "active", 60),
                s("requires_action", "active", 60),
                s("idle", "archived", 60),
                s("idle", "active", 9 * 86_400),
            ],
            partial: true,
            pages: 2,
            ..Default::default()
        });
        let c = api_check("work", &ok, now, 3 * 86_400);
        assert_eq!(c.status, Status::Ok);
        assert_eq!(
            c.detail,
            "[profile work] claude lists 4+ sessions: 2 to follow, 1 busy, 1 waiting for you"
        );
        assert!(!c.detail.contains("SECRET"));
        let st = |e| api_check("work", &Err(e), now, 1).status;
        assert_eq!(
            st(CloudHostError::Unavailable(Unavailable::NotSignedIn)),
            Status::Fail
        );
        assert_eq!(
            st(CloudHostError::Unavailable(Unavailable::Policy)),
            Status::Warn
        );
        assert_eq!(st(CloudHostError::NoAnswer), Status::Fail);
        assert_eq!(st(CloudHostError::Spawn("not found".into())), Status::Fail);
    }

    /// What `neil doctor cloud` prints for the `cloud.api` check (docs/screenshots/153).
    #[test]
    fn api_check_lines_as_the_command_prints_them() {
        let now = 1_796_382_000;
        let s = |worker: &str, age: i64| CloudSession {
            id: "session_01AAAAAAAAAAAAAAAAAAAAAA".into(),
            worker: worker.into(),
            lifecycle: "active".into(),
            last_event_at: Some(now - age),
            ..Default::default()
        };
        let ok = Ok(CloudList {
            sessions: vec![s("running", 60), s("requires_action", 90), s("idle", 600)],
            partial: false,
            pages: 1,
            ..Default::default()
        });
        let text: String = [
            api_check("work", &ok, now, 3 * 86_400),
            api_check(
                "client",
                &Err(CloudHostError::Unavailable(Unavailable::Policy)),
                now,
                1,
            ),
            api_check(
                "personal",
                &Err(CloudHostError::Unavailable(Unavailable::NotSignedIn)),
                now,
                1,
            ),
        ]
        .iter()
        .map(|c| render_check(c, 9))
        .collect();
        assert_eq!(
            text,
            "  ok   cloud.api [profile work] claude lists 3 sessions: 3 to follow, 1 busy, 1 waiting for you\n  \
             warn cloud.api [profile client] Your organization turned cloud sessions off for this login. GitHub discovery is used instead.\n  \
             fail cloud.api [profile personal] Not signed in: run `claude` and /login. GitHub discovery is used instead.\n                 \
             fix: run `claude` and /login\n"
        );
    }
}

#[cfg(test)]
mod version_tests {
    use super::*;

    #[test]
    fn version_lines() {
        assert!(version_at_least("2.1.341", "2.1.330"));
        assert!(version_at_least("2.1.330", "2.1.330"));
        assert!(!version_at_least("2.1.299", "2.1.300"));
        assert!(version_at_least("10.0", "2.1.300"));
        let ok = version_check("work", Some("2.1.341"));
        assert_eq!(ok.status, Status::Ok);
        assert_eq!(
            ok.detail,
            "[profile work] claude 2.1.341: cloud list (list_cloud_sessions) needs 2.1.300+ (ok); \
             local sessions (agents --json) needs 2.1.330+ (ok); --teleport needs 1.0.60+ (ok); \
             --from-pr needs 2.0.0+ (ok)"
        );
        let old = version_check("work", Some("2.1.310"));
        assert_eq!(old.status, Status::Warn);
        assert!(
            old.detail
                .contains("agents --json) needs 2.1.330+ (too old)")
        );
        assert_eq!(version_check("work", None).status, Status::Skip);
    }
}
