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

fn check(id: &'static str, status: Status, detail: impl Into<String>, fix: Option<&str>) -> Check {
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

/// Keys a working-directory `./neil.toml` may not set (binary paths, data dirs, bridges,
/// surfaces, ...): ignored, and named here.
fn local_check(paths: &[PathBuf]) -> Option<Check> {
    wire::local_note(paths).map(|n| {
        check(
            "local",
            Status::Warn,
            n,
            Some("Move these settings to your own config (neil config path)"),
        )
    })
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
            gui: cfg!(feature = "gui"),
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
    let log = crate::detach::log_file(&data);
    let rows = crate::detach::path_rows(
        crate::detach::config_file(paths).as_deref(),
        &log.display().to_string(),
    );
    let files = check(
        "files",
        Status::Ok,
        crate::detach::render_rows(&rows, false)
            .lines()
            .map(str::trim_start)
            .collect::<Vec<_>>()
            .join("\n"),
        None,
    );
    let mut v = vec![config, files];
    v.extend(local_check(paths));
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
    ]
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
            let tag = match c.status {
                Status::Ok => "ok  ",
                Status::Warn => "warn",
                Status::Fail => "fail",
                Status::Skip => "skip",
            };
            let mut lines = c.detail.lines();
            println!("  {tag} {:<9} {}", c.id, lines.next().unwrap_or(""));
            for l in lines {
                println!("{:17}{l}", "");
            }
            if let Some(f) = &c.fix
                && c.status != Status::Ok
            {
                println!("{:17}fix: {f}", "");
            }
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
    v.sort_by(|a, b| b.0.cmp(&a.0).then(a.1.cmp(&b.1)));
    v.into_iter().take(3).map(|(_, _, p)| p).collect()
}

fn walk<'a>(v: &'a toml::Value, key: &str) -> Option<&'a toml::Value> {
    let mut cur = v;
    for seg in key.split('.') {
        cur = cur.as_table()?.get(seg)?;
    }
    Some(cur)
}

/// The origin of `key` (the layer whose value is effective) and its value there.
fn layer_value(
    origins: &neil_core::config::Origins,
    key: &str,
) -> Option<(neil_core::config::Origin, toml::Value)> {
    let o = origins.of(key);
    let p = o.path.clone()?;
    let v: toml::Value = toml::from_str(&std::fs::read_to_string(p).ok()?).ok()?;
    let x = walk(&v, key)?.clone();
    Some((o, x))
}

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
    if format == "json" {
        println!("{:#}", docs::schema_json());
    } else {
        print!("{}", docs::schema_markdown(None));
    }
    ExitCode::SUCCESS
}

fn secret_like(key: &str) -> bool {
    let k = key.to_ascii_lowercase();
    [
        "token", "secret", "password", "passwd", "api_key", "api-key", "apikey",
    ]
    .iter()
    .any(|w| k.contains(w))
}

/// Effective values of the given sections, like `neil config explain`, secret-like keys as "set".
fn current_values(sections: Option<&[&str]>, origins: &neil_core::config::Origins) -> String {
    let mut out = String::new();
    for d in docs::FIELDS.iter().filter(|d| {
        sections.is_none_or(|s| s.contains(&d.path.split('.').next().unwrap_or(d.path)))
    }) {
        let (val, by) = match layer_value(origins, d.path) {
            Some((o, v)) => (v.to_string(), o.describe()),
            None => (d.default.to_string(), "default".to_string()),
        };
        let val = if secret_like(d.path) && by != "default" {
            "\"set\"".to_string()
        } else {
            val
        };
        out.push_str(&format!("{} = {val}  (set by: {by})\n", d.path));
    }
    out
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
    let sections = cap.map(|c| c.sections);
    let label = if file.is_some() {
        "chosen file"
    } else {
        "user config"
    };
    let text = capabilities::claude_prompt(
        cap,
        &target,
        label,
        &docs::schema_markdown(sections),
        &current_values(sections, &origins),
    );
    print!("{}", neil_runner::Redactor::default().redact(&text));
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
