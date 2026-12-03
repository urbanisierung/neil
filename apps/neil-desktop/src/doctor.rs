//! `neil doctor`, `neil config explain`, `neil config path` (onboarding spec section 8).

use crate::wire;
use neil_core::config::docs::{self, FieldDoc};
use neil_core::config::{Config, expand_home, user_config_path};
use neil_core::onboard::{
    Claude, Detected, Gh, Limits, Login, SystemProbe, detect,
    detect::{Availability, BuildFeatures},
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
            (check("config", Status::Ok, detail, None), cfg)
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

/// Every check, in a stable order. Never fails; a broken config does not stop the others.
pub fn checks(paths: &[PathBuf]) -> Vec<Check> {
    let (config, cfg) = config_check(paths);
    let home = std::env::var_os("HOME")
        .map(PathBuf::from)
        .unwrap_or_else(|| PathBuf::from("/"));
    let cwd = std::env::current_dir().unwrap_or_else(|_| home.clone());
    let limits = Limits {
        features: BuildFeatures {
            keychain: cfg!(feature = "keychain"),
            os_notify: cfg!(feature = "os-notify"),
            gui: cfg!(feature = "gui"),
        },
        ..Limits::default()
    };
    let det = detect(&SystemProbe, &cfg, &home, &cwd, limits);
    let data = expand_home(&cfg.global.data_dir, Some(&home));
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
                Some(
                    "Install Claude Code (https://claude.com/claude-code), or set global.claude_bin to its path",
                ),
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
        Login::Unknown => check(
            "login",
            Status::Skip,
            "no login file found (it may be in your keychain)",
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

/// `neil doctor [--json]`: exit 0 when no check failed, else 1.
pub fn run(json: bool, paths: &[PathBuf]) -> ExitCode {
    let cs = checks(paths);
    if json {
        match serde_json::to_string_pretty(&cs) {
            Ok(s) => println!("{s}"),
            Err(e) => {
                eprintln!("neil: {e}");
                return ExitCode::from(1);
            }
        }
    } else {
        for c in &cs {
            let tag = match c.status {
                Status::Ok => "ok  ",
                Status::Warn => "warn",
                Status::Fail => "fail",
                Status::Skip => "skip",
            };
            let mut lines = c.detail.lines();
            println!("{tag} {:<9} {}", c.id, lines.next().unwrap_or(""));
            for l in lines {
                println!("{:15}{l}", "");
            }
            if let Some(f) = &c.fix
                && c.status != Status::Ok
            {
                println!("     fix: {f}");
            }
        }
    }
    if cs.iter().any(|c| c.status == Status::Fail) {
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

/// The last layer that contains `key`, with its value there.
fn layer_value(layers: &[PathBuf], key: &str) -> Option<(PathBuf, toml::Value)> {
    layers.iter().rev().find_map(|p| {
        let v: toml::Value = toml::from_str(&std::fs::read_to_string(p).ok()?).ok()?;
        walk(&v, key).map(|x| (p.clone(), x.clone()))
    })
}

fn print_one(d: &FieldDoc, layers: &[PathBuf]) {
    println!("{}", d.path);
    println!("  {}", d.summary);
    println!("  default: {}", d.default);
    match layer_value(layers, d.path) {
        Some((p, v)) => {
            println!("  current: {v}");
            println!("  set by: {}", p.display());
        }
        None => {
            println!("  current: {}", d.default);
            println!("  set by: default");
        }
    }
}

/// `neil config explain [KEY]`.
pub fn explain(key: Option<&str>, explicit: Option<&Path>) -> ExitCode {
    let layers = wire::config_paths(explicit);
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
                match layer_value(&layers, key) {
                    Some((p, v)) => {
                        println!("  current: {v}");
                        println!("  set by: {}", p.display());
                    }
                    None => {
                        println!("  current: {}", d.default);
                        println!("  set by: default");
                    }
                }
            } else {
                print_one(d, &layers);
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
