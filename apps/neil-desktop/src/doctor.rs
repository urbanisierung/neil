//! `neil doctor`, `neil config explain`, `neil config path` (onboarding spec section 8).

use crate::wire;
use neil_core::config::docs::{self, FieldDoc};
use neil_core::config::{Config, ValidateCtx, expand_home, user_config_path, validate};
use neil_core::error::{ConfigError, Located};
use neil_core::onboard::{
    Checklist, Claude, Detected, Fix, Gh, Inputs, Item, ItemState, Limits, Login, Need, Page,
    State, SystemProbe, detect,
    detect::{Availability, BuildFeatures},
    evaluate, status,
};
use serde::Serialize;
use std::path::{Path, PathBuf};
use std::process::ExitCode;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Status {
    Ok,
    Warn,
    Fail,
    Skip,
}

#[derive(Clone, Debug, Serialize)]
pub struct Check {
    pub id: &'static str,
    /// `check` (built in) or `integration` (one line per integration, design §5 Doctor).
    pub kind: &'static str,
    pub status: Status,
    pub detail: String,
    pub fix: Option<String>,
}

pub(crate) fn check(
    id: &'static str,
    status: Status,
    detail: impl Into<String>,
    fix: Option<&str>,
) -> Check {
    Check {
        id,
        kind: "check",
        status,
        detail: detail.into(),
        fix: fix.map(str::to_string),
    }
}

fn avail(id: &'static str, a: Availability, what: &str, fix: &str) -> Check {
    match a {
        Availability::Available => check(id, Status::Ok, format!("{what} available"), None),
        Availability::Unavailable => check(
            id,
            Status::Skip,
            format!("{what} not compiled into this build"),
            Some(fix),
        ),
        Availability::Unknown => check(id, Status::Skip, "not checked", None),
    }
}

/// Writable-folder check without creating anything: the nearest existing ancestor must be a
/// directory that is not read-only.
fn data_dir_check(dir: &Path) -> Check {
    let fix = format!(
        "Make {} writable, or set global.data_dir to a folder you can write to",
        dir.display()
    );
    let mut probe = dir;
    loop {
        match std::fs::metadata(probe) {
            Ok(m) if m.is_dir() => {
                return if m.permissions().readonly() {
                    check(
                        "data_dir",
                        Status::Fail,
                        format!("{} is not writable", probe.display()),
                        Some(&fix),
                    )
                } else {
                    let note = if probe == dir {
                        ""
                    } else {
                        " (will be created)"
                    };
                    check(
                        "data_dir",
                        Status::Ok,
                        format!("{}{note}", dir.display()),
                        None,
                    )
                };
            }
            Ok(_) => {
                return check(
                    "data_dir",
                    Status::Fail,
                    format!("{} is not a folder", probe.display()),
                    Some(&fix),
                );
            }
            Err(_) => match probe.parent() {
                Some(p) if !p.as_os_str().is_empty() => probe = p,
                _ => {
                    return check(
                        "data_dir",
                        Status::Fail,
                        format!("{} cannot be reached", dir.display()),
                        Some(&fix),
                    );
                }
            },
        }
    }
}

fn config_check(paths: &[PathBuf]) -> (Check, Config) {
    match wire::startup(paths) {
        wire::Startup::Ready(cfg, src) => {
            let detail = match src {
                neil_core::config::Source::Defaults => {
                    "no config file: built-in defaults in effect".to_string()
                }
                neil_core::config::Source::Files => "ok".to_string(),
            };
            let w = neil_core::config::warnings(&cfg);
            if w.is_empty() {
                return (check("config", Status::Ok, detail, None), cfg);
            }
            let detail = format!("{detail}\n{}", w.join("\n"));
            (
                check(
                    "config",
                    Status::Warn,
                    detail,
                    Some("Remove or fix the ignored entries; the config still loads"),
                ),
                cfg,
            )
        }
        wire::Startup::Safe(es) => {
            let detail = es
                .iter()
                .map(|e| e.to_string())
                .collect::<Vec<_>>()
                .join("\n");
            (
                check(
                    "config",
                    Status::Fail,
                    detail,
                    Some("Fix the file, then run: neil config check"),
                ),
                Config::default(),
            )
        }
    }
}

/// What the working directory asked for that Neil ignores (keys `./neil.toml` may not set,
/// repository workflows, repository subscriptions): one `warn local` check per line.
fn local_checks(paths: &[PathBuf]) -> Vec<Check> {
    wire::local_notes(paths)
        .into_iter()
        .map(|n| {
            check(
                "local",
                Status::Warn,
                n,
                Some("Move these to your own config or workflows dir (neil config path)"),
            )
        })
        .collect()
}

/// One line per `[[agent]]` entry (codex, gemini, aider or an added one): its program, or a
/// warning when it cannot be found. Agents without an entry add no line (they are optional).
fn agent_checks(cfg: &Config) -> Vec<Check> {
    use neil_core::onboard::Probe;
    let base = neil_core::config::Profile::default();
    // The default program, then one line per profile whose program differs.
    let profiles = neil_core::config::profile::profile_names(cfg);
    let mut rows: Vec<(
        neil_core::Agent,
        Option<String>,
        &neil_core::config::Profile,
    )> = vec![];
    let named: Vec<(String, neil_core::config::Profile)> = profiles
        .iter()
        .filter_map(|n| {
            neil_core::config::profile::profile(cfg, n).map(|p| (n.clone(), p.into_owned()))
        })
        .collect();
    for a in neil_core::agents::all(cfg).into_iter().filter(|a| {
        !matches!(a, neil_core::Agent::Claude | neil_core::Agent::Opencode)
            && cfg.agent.iter().any(|e| e.name == a.as_str())
    }) {
        rows.push((a, None, &base));
        for (n, p) in &named {
            if p.agent_bin.contains_key(a.as_str()) {
                rows.push((a, Some(n.clone()), p));
            }
        }
    }
    rows.into_iter()
        .map(|(a, who, prof)| {
            let bin = prof.agent_bin(cfg, a);
            let name = match &who {
                Some(n) => format!("agent {} (profile {n})", a.as_str()),
                None => format!("agent {}", a.as_str()),
            };
            let p = std::path::Path::new(bin);
            let found = if p.is_absolute() {
                p.is_file().then(|| p.to_path_buf())
            } else {
                SystemProbe.which(bin)
            };
            match found {
                Some(f) => check(
                    "agent",
                    Status::Ok,
                    format!("{name}: {}", f.display()),
                    None,
                ),
                None => check(
                    "agent",
                    Status::Warn,
                    format!("{name}: {bin} not found; its sessions cannot start"),
                    Some("Install it, or set `bin` in its [[agent]] entry (neil config path)"),
                ),
            }
        })
        .collect()
}

/// One line per declared Claude Code project (`[[project]]`): name, link and repositories.
/// Nothing is fetched and no token exists; the link is only listed. No project: no line.
fn project_checks(cfg: &Config) -> Vec<Check> {
    cfg.project
        .iter()
        .map(|p| match neil_core::claude_ai::check_project_url(&p.url) {
            Ok(()) => check(
                "project",
                Status::Ok,
                format!(
                    "project {}: {} (repos: {})",
                    p.name,
                    p.url,
                    if p.repos.is_empty() {
                        "-".to_string()
                    } else {
                        p.repos.join(", ")
                    }
                ),
                None,
            ),
            Err(m) => check(
                "project",
                Status::Warn,
                format!("project {}: link {m}", p.name),
                Some("Fix `url` in its [[project]] entry (neil config path)"),
            ),
        })
        .collect()
}

/// One warning per configured browser whose program cannot be found.
fn browser_checks(cfg: &Config) -> Vec<Check> {
    let named = cfg
        .global
        .browser
        .iter()
        .map(|b| ("global.browser".to_string(), b))
        .chain(cfg.profiles.iter().filter_map(|(n, p)| {
            p.browser
                .as_ref()
                .map(|b| (format!("profiles.{n}.browser"), b))
        }));
    named
        .filter_map(|(key, b)| {
            let prog = b.first()?;
            (!neil_core::browser::program_found(prog)).then(|| {
                check(
                    "browser",
                    Status::Warn,
                    format!("{key}: {prog} not found; links will not open"),
                    Some("Install it, or fix the path in your config (neil config path)"),
                )
            })
        })
        .collect()
}

/// Everything the setup checklist is built from: the user's config file (the layer setup
/// writes), what parsed of it, every problem, and the merged config detection looks at.
pub struct Snapshot {
    pub target: Option<PathBuf>,
    /// The target file's text, when it exists and can be read.
    pub text: Option<String>,
    /// The parsed config, even when validation failed; `None` only when nothing parses.
    pub cfg: Option<Config>,
    pub problems: Vec<Located>,
    /// The merged config of every layer (defaults when it does not load).
    pub merged: Config,
}

/// The file `neil init` writes: `--config`, else `NEIL_CONFIG`, else the user level file.
/// `paths` is the layer list, strongest last; `--config` and `NEIL_CONFIG` end it.
pub fn write_target(paths: &[PathBuf]) -> Option<PathBuf> {
    let env = |k: &str| std::env::var_os(k);
    match paths.last() {
        Some(l) if l != Path::new("neil.toml") && l != Path::new("/etc/neil/neil.toml") => {
            Some(l.clone())
        }
        _ => user_config_path(&env),
    }
}

/// Validation with the app's guard ceiling and rule compiler.
pub fn validator(c: &Config) -> Result<(), Vec<ConfigError>> {
    validate(
        c,
        &ValidateCtx {
            ceiling: &wire::GUARD_CEILING,
            compile_expr: &neil_rules::compile_check,
        },
    )
}

impl Snapshot {
    pub fn load(paths: &[PathBuf], target: Option<&Path>) -> Self {
        let text = target.and_then(|t| std::fs::read_to_string(t).ok());
        let own = match (target, &text) {
            (Some(t), Some(x)) => Some(status::load(t, x, &validator)),
            _ => None,
        };
        let (merged, layer_problems) = match wire::startup(paths) {
            wire::Startup::Ready(c, _) => (Some(c), vec![]),
            wire::Startup::Safe(es) => (None, es),
        };
        let (own_cfg, mut problems) = own.unwrap_or((None, vec![]));
        if problems.is_empty() {
            problems = layer_problems;
        } else {
            problems.extend(
                layer_problems
                    .into_iter()
                    .filter(|p| p.file.as_deref() != target),
            );
        }
        // A valid merged config is what runs; otherwise judge what parsed of the file.
        let cfg = merged.clone().or(own_cfg);
        Self {
            target: target.map(Path::to_path_buf),
            text,
            cfg,
            problems,
            merged: merged.unwrap_or_default(),
        }
    }

    /// The checklist for this snapshot.
    pub fn checklist(&self, det: &Detected, state: &State, home: &Path) -> Checklist {
        let file = match (&self.target, &self.text) {
            (Some(t), Some(x)) => Some((t.as_path(), x.as_str())),
            _ => None,
        };
        let key_conflicts = self
            .cfg
            .as_ref()
            .map(|c| neil_ui::keymap::conflicts(&c.bind))
            .unwrap_or_default();
        evaluate(&Inputs {
            file,
            problems: &self.problems,
            cfg: self.cfg.as_ref(),
            det,
            state,
            key_conflicts: &key_conflicts,
            probe: &SystemProbe,
            home: Some(home),
        })
    }
}

pub fn build_limits() -> Limits {
    Limits {
        features: BuildFeatures {
            keychain: cfg!(feature = "keychain"),
            os_notify: cfg!(feature = "os-notify"),
        },
        ..Limits::default()
    }
}

pub fn home_dir() -> PathBuf {
    std::env::var_os("HOME")
        .map(PathBuf::from)
        .unwrap_or_else(|| PathBuf::from("/"))
}

/// The machine checks (the legacy rows included: JSON keeps them) and the setup checklist.
pub struct Report {
    pub checks: Vec<Check>,
    pub list: Checklist,
}

/// Checks the checklist already shows (text output leaves them out).
const COVERED: [&str; 6] = ["config", "claude", "login", "git", "gh", "opencode"];

/// Every check, in a stable order. Never fails; a broken config does not stop the others.
pub fn report(paths: &[PathBuf]) -> Report {
    let target = write_target(paths);
    let snap = Snapshot::load(paths, target.as_deref());
    let (config, _) = config_check(paths);
    let home = home_dir();
    let cwd = std::env::current_dir().unwrap_or_else(|_| home.clone());
    let det = detect(&SystemProbe, &snap.merged, &home, &cwd, build_limits());
    let data = expand_home(&snap.merged.global.data_dir, Some(&home));
    let state = State::load(&data);
    let list = snap.checklist(&det, &state, &home);
    let log = crate::paths::log_file(&data);
    let rows = crate::paths::path_rows(
        crate::paths::config_file(paths).as_deref(),
        &log.display().to_string(),
    );
    let files = check(
        "files",
        Status::Ok,
        crate::paths::render_rows(&rows, false)
            .lines()
            .map(str::trim_start)
            .collect::<Vec<_>>()
            .join("\n"),
        None,
    );
    let mut v = vec![config, files];
    v.extend(local_checks(paths));
    v.extend(browser_checks(&snap.merged));
    v.extend(agent_checks(&snap.merged));
    v.extend(project_checks(&snap.merged));
    v.extend(detected_checks(&det, &data));
    v.extend(
        crate::connect::doctor_lines(paths)
            .into_iter()
            .map(|(id, status, detail, fix)| Check {
                id: id.as_str(),
                kind: "integration",
                status,
                detail,
                fix,
            }),
    );
    Report { checks: v, list }
}

/// How a fix reads in the terminal.
pub fn fix_line(f: &Fix) -> String {
    match f {
        Fix::Edit { label, edits } => {
            let what = if edits.sets.is_empty() && !edits.remove.is_empty() {
                format!("remove {}", edits.remove.join(", "))
            } else {
                label.clone()
            };
            format!("{what} (neil init fixes this)")
        }
        Fix::Command(c) => format!("run: {c}"),
        Fix::Page(p) => format!("neil init --step {}", p.name()),
        Fix::Hub => "open the integrations hub (Ctrl+, in the app)".into(),
        Fix::OpenFile { path, line } => match (path, line) {
            (Some(p), Some(l)) => format!("edit {}:{l}", p.display()),
            (Some(p), None) => format!("edit {}", p.display()),
            _ => "edit your config file (neil config path)".into(),
        },
    }
}

fn marker(s: ItemState) -> &'static str {
    match s {
        ItemState::Done => "ok",
        ItemState::Missing => "missing",
        ItemState::Broken => "broken",
        ItemState::Optional => "optional",
        ItemState::Skipped => "skipped",
        ItemState::Blocked => "blocked",
    }
}

/// The checklist as text, grouped by page.
pub fn render_checklist(list: &Checklist) -> String {
    let mut out = String::new();
    for p in Page::ALL {
        let items: Vec<&Item> = list.items.iter().filter(|i| i.page == p).collect();
        if items.is_empty() {
            continue;
        }
        let mut name = p.name().to_string();
        name[..1].make_ascii_uppercase();
        out.push_str(&format!("{name}\n"));
        for i in items {
            let mut lines = i.detail.lines();
            let first = lines.next().unwrap_or("");
            let head = if first.is_empty() {
                i.title.clone()
            } else {
                format!("{}: {first}", i.title)
            };
            out.push_str(&format!("  {:<9}{:<20} {head}\n", marker(i.state), i.id));
            for l in lines {
                out.push_str(&format!("{:31}{l}\n", ""));
            }
            if let Some(f) = &i.fix
                && i.state != ItemState::Done
            {
                out.push_str(&format!("{:31}fix: {}\n", "", fix_line(f)));
            }
        }
    }
    out
}

/// One setup item in the JSON output, next to the legacy checks.
fn setup_row(i: &Item) -> serde_json::Value {
    let status = match i.state {
        ItemState::Done => Status::Ok,
        ItemState::Broken => Status::Fail,
        ItemState::Missing if i.need == Need::Required => Status::Fail,
        ItemState::Missing => Status::Warn,
        _ => Status::Skip,
    };
    let mut v = serde_json::to_value(i).unwrap_or_default();
    if let Some(o) = v.as_object_mut() {
        o.insert("kind".into(), "setup".into());
        o.insert(
            "status".into(),
            serde_json::to_value(status).unwrap_or_default(),
        );
        o.insert(
            "fix_text".into(),
            i.fix
                .as_ref()
                .map(fix_line)
                .map_or(serde_json::Value::Null, Into::into),
        );
    }
    v
}

fn detected_checks(det: &Detected, data: &Path) -> Vec<Check> {
    let claude = match &det.claude {
        Claude::Found { path, version, .. } => check(
            "claude",
            Status::Ok,
            match version {
                Some(v) => format!("{} ({v})", path.display()),
                None => path.display().to_string(),
            },
            None,
        ),
        Claude::Missing { did_you_mean, .. } => {
            let mut detail = "Claude Code was not found".to_string();
            if let Some(p) = did_you_mean {
                detail.push_str(&format!(" (did you mean {}?)", p.display()));
            }
            check(
                "claude",
                Status::Fail,
                detail,
                Some(&format!(
                    "Install Claude Code ({}), or set global.claude_bin to its path",
                    neil_core::integrations::CLAUDE_INSTALL
                )),
            )
        }
        Claude::Unknown => check(
            "claude",
            Status::Fail,
            "Claude Code could not be checked in time",
            Some("Run `neil doctor` again, or set global.claude_bin to its path"),
        ),
    };
    let login = match det.login {
        Login::Present => check("login", Status::Ok, "a Claude login was found", None),
        Login::Absent => check(
            "login",
            Status::Fail,
            "Claude Code is not signed in (claude auth status)",
            Some("Run `claude auth login`"),
        ),
        Login::Unknown => check(
            "login",
            Status::Skip,
            "not verified: claude auth status did not answer (it may be in your keychain)",
            Some("Run `claude` once and sign in"),
        ),
    };
    let git = match &det.git {
        Some(p) => check("git", Status::Ok, p.display().to_string(), None),
        None => check(
            "git",
            Status::Skip,
            "git not found; repository detection is off",
            Some("Install git to let Neil find your repositories"),
        ),
    };
    let gh = match det.gh {
        Gh::Ready => check("gh", Status::Ok, "gh is signed in", None),
        Gh::NotLoggedIn => check(
            "gh",
            Status::Skip,
            "gh is installed but not signed in",
            Some("Run: gh auth login"),
        ),
        Gh::Missing => check(
            "gh",
            Status::Skip,
            "gh not found; pull request status is off",
            Some("Install the GitHub CLI (https://cli.github.com), then run: gh auth login"),
        ),
        Gh::Unknown => check("gh", Status::Skip, "gh could not be checked in time", None),
    };
    let reports = detection_reports(data);
    let reports: Option<Vec<(i64, &str)>> = reports
        .as_ref()
        .map(|r| r.iter().map(|(t, w)| (*t, w.as_str())).collect());
    let detection = detection_check(
        match &det.claude {
            Claude::Found { version, .. } => version.as_deref(),
            _ => None,
        },
        reports.as_deref(),
        time::OffsetDateTime::now_utc().unix_timestamp(),
    );
    // Optional: only sessions with `agent = opencode` need it.
    let opencode = match &det.opencode {
        Some(p) => check(
            "opencode",
            Status::Ok,
            p.display().to_string(),
            Some(neil_core::local::OPENCODE_PERMISSION_WARNING),
        ),
        None => check(
            "opencode",
            Status::Skip,
            "opencode not found; opencode sessions are off",
            Some("Install opencode (https://opencode.ai), or set global.opencode_bin to its path"),
        ),
    };
    vec![
        claude,
        login,
        git,
        gh,
        data_dir_check(data),
        avail(
            "keychain",
            det.keychain,
            "OS keychain",
            "Use env: secrets, or build with the keychain feature",
        ),
        avail(
            "notify",
            det.notify,
            "Desktop notifications",
            "Build with the os-notify feature to get desktop notifications",
        ),
        opencode,
        detection,
    ]
}

/// (unix time, reason) of the newest `detect.health` events in the database of `data`,
/// read-only. `None` when there is no database yet or it cannot be read.
fn detection_reports(data: &Path) -> Option<Vec<(i64, String)>> {
    let path = data.join("neil.db");
    let db = path
        .is_file()
        .then(|| neil_storage::Db::open_read_only(&path).ok())??;
    let evs = db.recent_events(&["detect.health"], 1000).ok()?;
    let reason = |e: &neil_core::Event| e.data["reason"].as_str().unwrap_or("").to_string();
    Some(
        evs.iter()
            .map(|e| (e.ts.unix_timestamp(), reason(e)))
            .collect(),
    )
}

/// State detection health (improve PLAN 3.5, 3.6): whether Neil's screen reading was
/// tested with the installed claude, and what the running app reported in the last 7 days
/// (`reports`: time and reason of its `detect.health` events): hook-vs-scrape
/// disagreements and sessions that went silent. Pure.
pub(crate) fn detection_check(
    version: Option<&str>,
    reports: Option<&[(i64, &str)]>,
    now: i64,
) -> Check {
    use neil_core::local::{claude_version_tested, parse_claude_version, tested_claude_versions};
    let mut lines = vec![];
    let mut warn = false;
    let v = version.and_then(parse_claude_version);
    if let Some(v) = &v {
        if claude_version_tested(v) {
            lines.push(format!("claude {v}: tested version"));
        } else {
            warn = true;
            lines.push(format!(
                "claude {v}: untested version (tested: {})",
                tested_claude_versions().join(", ")
            ));
        }
    }
    if let Some(r) = reports {
        let week = |reason: &str| {
            r.iter()
                .filter(|(ts, why)| *why == reason && now - ts <= 7 * 86_400)
                .count()
        };
        let (hook, silent) = (week("hook_only"), week("silent"));
        let s = |n: usize| if n == 1 { "" } else { "s" };
        lines.push(if hook + silent == 0 {
            "last 7 days: no hook/scrape disagreement, no silent session".to_string()
        } else {
            warn = true;
            format!(
                "last 7 days: {hook} hook/scrape disagreement{}, {silent} silent session{}",
                s(hook),
                s(silent)
            )
        });
    }
    let status = match (lines.is_empty(), warn) {
        (true, _) => Status::Skip,
        (_, true) => Status::Warn,
        _ => Status::Ok,
    };
    if lines.is_empty() {
        lines.push("nothing to check yet".into());
    }
    check(
        "detection",
        status,
        lines.join("\n"),
        Some(
            "Neil may miss a prompt of this claude: open the session's terminal when it looks \
             stuck, and update Neil (a newer build knows newer claude screens)",
        ),
    )
}

/// One check as terminal lines: marker, id (padded to `id_width`), first detail line, the
/// other detail lines indented, and a `fix:` line unless the check is ok.
pub fn render_check(c: &Check, id_width: usize) -> String {
    let tag = match c.status {
        Status::Ok => "ok  ",
        Status::Warn => "warn",
        Status::Fail => "fail",
        Status::Skip => "skip",
    };
    let indent = " ".repeat(id_width + 8);
    let mut lines = c.detail.lines();
    let mut out = format!(
        "  {tag} {:<id_width$} {}\n",
        c.id,
        lines.next().unwrap_or("")
    );
    for l in lines {
        out.push_str(&format!("{indent}{l}\n"));
    }
    if let Some(f) = &c.fix
        && c.status != Status::Ok
    {
        out.push_str(&format!("{indent}fix: {f}\n"));
    }
    out
}

/// `neil doctor [--json]`: exit 1 when setup needs attention (a required item is missing or
/// anything is broken) or a machine check failed, else 0.
pub fn run(json: bool, paths: &[PathBuf]) -> ExitCode {
    let Report { checks: cs, list } = report(paths);
    let failed = cs
        .iter()
        .any(|c| c.status == Status::Fail && !COVERED.contains(&c.id));
    let bad = list.needs_attention() || failed;
    if json {
        let mut rows: Vec<serde_json::Value> = cs
            .iter()
            .map(|c| serde_json::to_value(c).unwrap_or_default())
            .collect();
        rows.extend(list.items.iter().map(setup_row));
        match serde_json::to_string_pretty(&rows) {
            Ok(s) => println!("{s}"),
            Err(e) => {
                eprintln!("neil: {e}");
                return ExitCode::from(1);
            }
        }
    } else {
        print!("{}", render_checklist(&list));
        println!("Machine");
        for c in cs.iter().filter(|c| !COVERED.contains(&c.id)) {
            print!("{}", render_check(c, 9));
        }
        if list.needs_attention() {
            println!("\nSetup needs attention: run `neil init`");
        }
    }
    if bad {
        ExitCode::from(1)
    } else {
        ExitCode::SUCCESS
    }
}

// ---------- config explain ----------

fn lev(a: &str, b: &str) -> usize {
    let a: Vec<char> = a.chars().collect();
    let b: Vec<char> = b.chars().collect();
    let mut prev: Vec<usize> = (0..=b.len()).collect();
    for (i, ca) in a.iter().enumerate() {
        let mut cur = vec![i + 1];
        for (j, cb) in b.iter().enumerate() {
            let sub = prev[j] + usize::from(ca != cb);
            cur.push(sub.min(prev[j + 1] + 1).min(cur[j] + 1));
        }
        prev = cur;
    }
    prev[b.len()]
}

/// Documented keys closest to a mistyped one: by shared words, then edit distance.
fn suggestions(key: &str) -> Vec<&'static str> {
    let key = docs::normalize(key);
    let words = |s: &str| -> Vec<String> {
        s.split(['.', '_'])
            .filter(|w| !w.is_empty())
            .map(str::to_string)
            .collect()
    };
    let kw = words(&key);
    let mut v: Vec<(usize, usize, &'static str)> = docs::FIELDS
        .iter()
        .map(|d| {
            let shared = words(d.path).iter().filter(|w| kw.contains(w)).count();
            (shared, lev(&key, d.path), d.path)
        })
        .filter(|(shared, dist, _)| *shared >= 2 || *dist <= 4)
        .collect();
    neil_core::sort::by(&mut v, |a, b| b.0.cmp(&a.0).then(a.1.cmp(&b.1)));
    v.into_iter().take(3).map(|(_, _, p)| p).collect()
}

use neil_ui::configure::layer_value;

fn print_value(d: &FieldDoc, key: &str, origins: &neil_core::config::Origins) {
    match layer_value(origins, key) {
        Some((o, v)) => {
            println!("  current: {v}");
            println!("  set by: {}", o.describe());
        }
        None => {
            println!("  current: {}", d.default);
            println!("  set by: default");
        }
    }
}

fn print_one(d: &FieldDoc, origins: &neil_core::config::Origins) {
    println!("{}", d.path);
    println!("  {}", d.summary);
    println!("  default: {}", d.default);
    print_value(d, d.path, origins);
}

fn list(vs: &[serde_json::Value]) -> String {
    vs.iter()
        .map(|v| v.as_str().map_or_else(|| v.to_string(), str::to_string))
        .collect::<Vec<_>>()
        .join(" | ")
}

/// A property of one `oneOf` branch (`workflow.step.kind`): the constants of that property
/// across all branches.
fn sibling_consts(root: &serde_json::Value, ptr: &str) -> Option<Vec<serde_json::Value>> {
    let (head, prop) = ptr.rsplit_once("/properties/")?;
    let (base, idx) = head.rsplit_once('/')?;
    idx.parse::<usize>().ok()?;
    let arr = root
        .pointer(base)?
        .as_array()
        .filter(|_| base.ends_with("/oneOf"))?;
    let out: Vec<serde_json::Value> = arr
        .iter()
        .filter_map(|b| b.pointer(&format!("/properties/{prop}/const")).cloned())
        .collect();
    (!out.is_empty()).then_some(out)
}

/// One line per `oneOf` branch of a table (or of its items): title, required keys.
fn variants(root: &serde_json::Value, ptr: &str) -> Vec<String> {
    use neil_core::config::spec;
    let (mut dp, mut n) = spec::deref(root, ptr.to_string());
    if n.get("items").is_some() {
        (dp, n) = spec::deref(root, format!("{dp}/items"));
    }
    let _ = dp;
    let Some(arr) = n.get("oneOf").and_then(|a| a.as_array()) else {
        return vec![];
    };
    arr.iter()
        .filter(|b| b.get("properties").is_some())
        .map(|b| {
            let title = b.get("title").and_then(|t| t.as_str()).unwrap_or("variant");
            let keys: Vec<&str> = b
                .get("properties")
                .and_then(|p| p.as_object())
                .map(|p| p.keys().map(String::as_str).collect())
                .unwrap_or_default();
            let req = b
                .get("required")
                .and_then(|r| r.as_array())
                .map(|r| list(r))
                .unwrap_or_default();
            format!("{title}: required {req}; keys {}", keys.join(", "))
        })
        .collect()
}

/// The value of `key` inside the example of its nearest ancestor that has one.
fn from_parent_example(
    root: &serde_json::Value,
    key: &str,
    f: &neil_core::config::spec::Found,
) -> Option<serde_json::Value> {
    use neil_core::config::spec;
    let segs: Vec<&str> = key.split('.').collect();
    for cut in (1..segs.len()).rev() {
        let parent = segs[..cut].join(".");
        let Some(pf) = spec::lookup(root, &parent) else {
            continue;
        };
        let Some(ex) = spec::get(root, &pf.pointer, "examples").and_then(|e| e.get(0)) else {
            continue;
        };
        let rest = &f.trail[pf.trail.len()..];
        if let Some(v) = dig(ex, rest) {
            return Some(v);
        }
    }
    None
}

fn dig(v: &serde_json::Value, rest: &[neil_core::config::spec::Seg]) -> Option<serde_json::Value> {
    let Some((s, tail)) = rest.split_first() else {
        return Some(v.clone());
    };
    match v {
        serde_json::Value::Array(a) => a.iter().find_map(|x| dig(x, rest)),
        serde_json::Value::Object(o) => match o.get(&s.key) {
            Some(x) => dig(x, tail),
            None if s.key.starts_with('<') || !o.is_empty() => o
                .values()
                .find_map(|x| dig(x, tail).filter(|_| x.is_object()))
                .filter(|_| s.key.starts_with('<')),
            None => None,
        },
        _ => None,
    }
}

/// Type, allowed values, keys and an example for `key`, from docs/neil.schema.json.
/// `None` when the schema has no such key.
pub fn schema_lines(key: &str) -> Option<String> {
    use neil_core::config::spec;
    let root = spec::schema();
    let f = spec::lookup(&root, key)?;
    let p = &f.pointer;
    let mut out = String::new();
    if f.workflow {
        out.push_str(
            "  file: a workflow file (<config dir>/workflows/<name>.toml, docs/WORKFLOWS.md)\n",
        );
    }
    out.push_str(&format!("  type: {}\n", spec::type_word(&root, p)));
    let allowed = sibling_consts(&root, p)
        .or_else(|| spec::allowed(&root, p))
        .or_else(|| {
            let (dp, n) = spec::deref(&root, p.clone());
            n.get("items")
                .and_then(|_| spec::allowed(&root, &format!("{dp}/items")))
        });
    if let Some(a) = &allowed {
        out.push_str(&format!("  allowed: {}\n", list(a)));
    }
    let (_, target) = spec::deref(&root, p.clone());
    if let Some(names) = target
        .pointer("/propertyNames/enum")
        .and_then(|e| e.as_array())
    {
        out.push_str(&format!("  names: {}\n", list(names)));
    }
    let variants = variants(&root, p);
    if !variants.is_empty() {
        out.push_str("  variants:\n");
        for v in &variants {
            out.push_str(&format!("    {v}\n"));
        }
    }
    let keys = spec::children(&root, p);
    if !keys.is_empty() && variants.is_empty() {
        out.push_str(&format!("  keys: {}\n", keys.join(", ")));
        let (mut dp, mut n) = spec::deref(&root, p.clone());
        if n.get("items").is_some() {
            (dp, n) = spec::deref(&root, format!("{dp}/items"));
        }
        let _ = dp;
        if let Some(r) = n
            .get("required")
            .and_then(|r| r.as_array())
            .filter(|r| !r.is_empty())
        {
            out.push_str(&format!("  required: {}\n", list(r)));
        }
    }
    let example = spec::get(&root, p, "examples")
        .and_then(|e| e.get(0))
        .cloned()
        .or_else(|| from_parent_example(&root, key, &f))
        .or_else(|| {
            spec::get(&root, p, "default")
                .filter(|d| !d.is_null())
                .cloned()
        })
        .or_else(|| allowed.as_ref().and_then(|a| a.first().cloned()));
    if let Some(t) = example.and_then(|v| spec::as_toml(&f.trail, &v)) {
        out.push_str("  example:\n");
        for l in t.lines() {
            out.push_str(&format!("    {l}\n"));
        }
    }
    Some(out)
}

/// `neil config explain [KEY]`.
pub fn explain(key: Option<&str>, explicit: Option<&Path>) -> ExitCode {
    let layers = wire::config_paths(explicit);
    let origins = neil_core::config::load_outcome(&layers)
        .map(|l| l.origins)
        .unwrap_or_default();
    let Some(key) = key else {
        let mut sections: Vec<&str> = Vec::new();
        for d in docs::FIELDS {
            let s = d.path.split('.').next().unwrap_or(d.path);
            if !sections.contains(&s) {
                sections.push(s);
            }
        }
        for s in sections {
            println!("[{s}]");
            for d in docs::FIELDS
                .iter()
                .filter(|d| d.path.split('.').next() == Some(s))
            {
                println!("{}", d.path);
                println!("  {}", d.summary);
                println!("  default: {}", d.default);
            }
            println!();
        }
        return ExitCode::SUCCESS;
    };
    match docs::get(key) {
        Some(d) => {
            // A concrete key (profiles.work.x) is looked up as typed; a placeholder form is not.
            let concrete = !key.contains('<');
            if concrete && d.path != key {
                println!("{key}");
                println!("  {}", d.summary);
                println!("  default: {}", d.default);
                print_value(d, key, &origins);
            } else {
                print_one(d, &origins);
            }
            print!("{}", schema_lines(key).unwrap_or_default());
            ExitCode::SUCCESS
        }
        None if schema_lines(key).is_some() => {
            let root = neil_core::config::spec::schema();
            let f = neil_core::config::spec::lookup(&root, key);
            println!("{key}");
            if let Some(d) = f.and_then(|f| neil_core::config::spec::description(&root, &f.pointer))
            {
                for l in d.lines() {
                    println!("  {l}");
                }
            }
            print!("{}", schema_lines(key).unwrap_or_default());
            ExitCode::SUCCESS
        }
        None => {
            eprintln!("neil: {key}: unknown setting");
            let s = suggestions(key);
            if !s.is_empty() {
                eprintln!("Did you mean: {}", s.join(", "));
            }
            eprintln!("List every setting with: neil config explain");
            ExitCode::from(2)
        }
    }
}

// ---------- config schema / prompt ----------

/// `neil config schema [--format md|json]`.
pub fn schema(format: &str) -> ExitCode {
    if format == "json-schema" {
        print!("{}", neil_core::config::spec::SCHEMA_JSON);
    } else if format == "json" {
        println!("{:#}", docs::schema_json());
    } else {
        print!("{}", docs::schema_markdown(None));
    }
    ExitCode::SUCCESS
}

/// `neil config prompt [--item ID] [--file PATH]`.
pub fn prompt(item: Option<&str>, file: Option<&Path>, explicit: Option<&Path>) -> ExitCode {
    use neil_core::capabilities;
    let cap = match item {
        None => None,
        Some(id) => match capabilities::find(id) {
            Some(c) => Some(c),
            None => {
                eprintln!("neil: {id}: unknown capability");
                let mut near: Vec<&str> = capabilities::ALL
                    .iter()
                    .map(|c| c.id)
                    .filter(|c| c.contains(id) || id.contains(c) || lev(c, id) <= 4)
                    .collect();
                if near.is_empty() {
                    near = capabilities::ALL.iter().map(|c| c.id).take(8).collect();
                }
                eprintln!("Did you mean: {}", near.join(", "));
                eprintln!("List every capability with: neil capabilities");
                return ExitCode::from(2);
            }
        },
    };
    let env = |k: &str| std::env::var_os(k);
    let target = file
        .map(Path::to_path_buf)
        .or_else(|| user_config_path(&env))
        .unwrap_or_else(|| PathBuf::from("neil.toml"));
    let layers = wire::config_paths(explicit);
    let origins = neil_core::config::load_outcome(&layers)
        .map(|l| l.origins)
        .unwrap_or_default();
    let label = if file.is_some() {
        "chosen file"
    } else {
        "user config"
    };
    print!(
        "{}",
        neil_ui::configure::build_prompt(cap, &target, label, &origins)
    );
    ExitCode::SUCCESS
}

// ---------- config path ----------

/// `neil config path`: every layer, weakest first, and the file `neil init` writes.
pub fn config_path(explicit: Option<&Path>) -> ExitCode {
    let env = |k: &str| std::env::var_os(k);
    let layers = wire::config_paths(explicit);
    let target = explicit
        .map(Path::to_path_buf)
        .or_else(|| {
            env("NEIL_CONFIG")
                .filter(|v| !v.is_empty())
                .map(PathBuf::from)
        })
        .or_else(|| user_config_path(&env));
    for p in &layers {
        let state = if p.exists() { "exists " } else { "missing" };
        let mark = if target.as_ref() == Some(p) {
            "   <- write target (neil init)"
        } else {
            ""
        };
        println!("{state} {}{mark}", p.display());
    }
    if let Some(t) = &target
        && !layers.contains(t)
    {
        let state = if t.exists() { "exists " } else { "missing" };
        println!("{state} {}   <- write target (neil init)", t.display());
    }
    ExitCode::SUCCESS
}

#[cfg(test)]
mod detection_tests {
    use super::*;

    const DAY: i64 = 86_400;

    #[test]
    fn tested_version_and_no_reports_is_ok() {
        let c = detection_check(Some("2.1.335 (Claude Code)"), Some(&[]), 100 * DAY);
        assert_eq!((c.id, c.status), ("detection", Status::Ok));
        assert!(
            c.detail.contains("claude 2.1.335: tested version"),
            "{}",
            c.detail
        );
        assert!(
            c.detail.contains("no hook/scrape disagreement"),
            "{}",
            c.detail
        );
    }

    #[test]
    fn untested_version_warns_and_names_the_tested_ones() {
        let c = detection_check(Some("9.9.9 (Claude Code)"), None, 100 * DAY);
        assert_eq!(c.status, Status::Warn);
        assert!(
            c.detail.contains("claude 9.9.9: untested version"),
            "{}",
            c.detail
        );
        assert!(c.detail.contains("2.1.335"), "{}", c.detail);
        assert!(c.fix.is_some());
    }

    #[test]
    fn counts_the_reports_of_the_last_week_by_reason() {
        let now = 100 * DAY;
        let evs = [
            (now - 60, "hook_only"),
            (now - DAY, "hook_only"),
            (now - 2 * DAY, "silent"),
            (now - 8 * DAY, "silent"),
            (now - 9 * DAY, "hook_only"),
            (now - 5, "something else"),
        ];
        let c = detection_check(Some("2.1.335"), Some(&evs), now);
        assert_eq!(c.status, Status::Warn);
        assert!(
            c.detail
                .contains("last 7 days: 2 hook/scrape disagreements, 1 silent session"),
            "{}",
            c.detail
        );
    }

    #[test]
    fn declared_projects_are_listed_with_name_link_and_repos_only() {
        let mut cfg = Config::default();
        assert!(project_checks(&cfg).is_empty(), "no project, no line");
        cfg.project = vec![
            neil_core::config::ProjectEntry {
                name: "Widgets".into(),
                url: "https://claude.ai/code/proj_acme_widgets".into(),
                repos: vec!["acme/widgets".into(), "acme/api".into()],
                dirs: vec!["~/src/secret-folder".into()],
            },
            neil_core::config::ProjectEntry {
                name: "Bad".into(),
                url: "http://example.com/x".into(),
                repos: vec!["acme/x".into()],
                dirs: vec![],
            },
        ];
        let c = project_checks(&cfg);
        assert_eq!(c[0].status, Status::Ok);
        assert_eq!(
            c[0].detail,
            "project Widgets: https://claude.ai/code/proj_acme_widgets (repos: acme/widgets, acme/api)"
        );
        assert!(
            !c[0].detail.contains("secret-folder"),
            "folders are not listed"
        );
        assert_eq!(c[1].status, Status::Warn);
        assert!(c[1].fix.is_some());
    }

    #[test]
    fn nothing_known_is_skipped() {
        let c = detection_check(None, None, 100 * DAY);
        assert_eq!(c.status, Status::Skip);
        let c = detection_check(None, Some(&[]), 100 * DAY);
        assert_eq!(c.status, Status::Ok);
    }
}
