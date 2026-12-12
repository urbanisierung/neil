//! `neil config check [PATH] [--file CANDIDATE] [--json]`: validate the config (or one
//! candidate file, as a dry run) and report every problem with the key path and a hint,
//! so a person or an agent can fix its own edit in a loop (docs/AGENTS-CONFIG.md).
use crate::wire;
use neil_core::config::{docs, spec, user_config_path};
use neil_core::{ConfigError, Located};
use serde::Serialize;
use std::path::{Path, PathBuf};
use std::process::ExitCode;

/// One problem, as `--json` prints it.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct Issue {
    pub file: Option<String>,
    pub line: Option<usize>,
    pub col: Option<usize>,
    /// Dotted key path (`subscription[gh].kind`, `global.max_sessions`), when known.
    pub path: Option<String>,
    pub message: String,
    /// What to do about it.
    pub hint: String,
}

#[derive(Debug, Serialize)]
struct Report<'a> {
    ok: bool,
    /// `config` or `workflow`.
    kind: &'a str,
    /// The files checked, strongest last.
    files: Vec<String>,
    errors: Vec<Issue>,
    warnings: Vec<String>,
}

/// Strip quotes and spaces from one dotted TOML key (`"a b".c` stays whole per part).
fn key_name(k: &str) -> String {
    k.trim().trim_matches('"').trim_matches('\'').to_string()
}

/// The dotted key at `line` (1-based) of `src`: the last table header above it plus the
/// key on that line (`[global]` + `max_sessions = 3` is `global.max_sessions`).
pub fn key_path_at(src: &str, line: usize) -> Option<String> {
    let mut table = String::new();
    let mut key = None;
    for (i, l) in src.lines().enumerate().take(line) {
        let t = l.split('#').next().unwrap_or("").trim();
        if let Some(h) = t.strip_prefix('[') {
            let h = h.trim_start_matches('[');
            let h = h.split(']').next().unwrap_or("");
            table = h.split('.').map(key_name).collect::<Vec<_>>().join(".");
            key = None;
        } else if i + 1 == line {
            key = t
                .split_once('=')
                .map(|(k, _)| k.split('.').map(key_name).collect::<Vec<_>>().join("."));
        }
    }
    match (table.is_empty(), key) {
        (true, Some(k)) => Some(k),
        (false, Some(k)) => Some(format!("{table}.{k}")),
        (false, None) => Some(table),
        (true, None) => None,
    }
}

/// The word between the first pair of backticks: "unknown field `x`, ..." is `x`.
fn ticked(msg: &str) -> Option<&str> {
    let a = msg.find('`')?;
    let b = msg[a + 1..].find('`')?;
    Some(&msg[a + 1..a + 1 + b])
}

fn explain(path: &str) -> String {
    format!(
        "neil config explain {}",
        docs::normalize(&strip_index(path))
    )
}

fn strip_index(path: &str) -> String {
    let mut out = String::new();
    let mut depth = 0;
    for c in path.chars() {
        match c {
            '[' => depth += 1,
            ']' => depth -= 1,
            _ if depth == 0 => out.push(c),
            _ => {}
        }
    }
    out
}

/// Allowed values of `path` per docs/neil.schema.json, as `a, b, c`.
fn allowed(path: &str) -> Option<String> {
    let root = spec::schema();
    let f = spec::lookup(&root, path)?;
    let (dp, n) = spec::deref(&root, f.pointer.clone());
    let vs = spec::allowed(&root, &f.pointer).or_else(|| {
        n.get("items")
            .and_then(|_| spec::allowed(&root, &format!("{dp}/items")))
    })?;
    Some(
        vs.iter()
            .filter_map(|v| v.as_str())
            .collect::<Vec<_>>()
            .join(", "),
    )
}

/// The hint for one error at `path`.
pub fn hint(err: &ConfigError, path: Option<&str>) -> String {
    let msg = match err {
        ConfigError::Parse { msg, .. } => msg.as_str(),
        ConfigError::Invalid { msg, .. } | ConfigError::WidensGuard { msg, .. } => msg.as_str(),
        ConfigError::Io(_) => return "Check that the file exists and is readable.".into(),
    };
    let see = path.map(explain);
    let tail = |s: String| match &see {
        Some(e) => format!("{s} See: {e}"),
        None => s,
    };
    if msg.contains("secret") {
        return "Remove the value: secrets never go into config. Store it with `neil secret set <name>` (OS keychain) and refer to the name.".into();
    }
    if let ConfigError::WidensGuard { .. } = err {
        return tail(
            "Config may only narrow the built-in guard: remove the key or make it stricter.".into(),
        );
    }
    if msg.starts_with("unknown field") {
        let k = ticked(msg).unwrap_or("the key");
        let parent = path
            .and_then(|p| p.rsplit_once('.').map(|(a, _)| a.to_string()))
            .unwrap_or_default();
        let fix = match msg.split("did you mean ").nth(1) {
            Some(s) => format!("Rename `{k}` to `{}`.", s.trim_end_matches(['?', ')'])),
            None => format!("Remove `{k}` or use one of the keys listed."),
        };
        return if parent.is_empty() {
            fix
        } else {
            format!("{fix} See: {}", explain(&parent))
        };
    }
    if msg.starts_with("missing field") {
        let k = ticked(msg).unwrap_or("it");
        return tail(format!("Add the required key `{k}`."));
    }
    if msg.starts_with("unknown variant")
        || msg.contains("unknown \"")
        || msg.starts_with("unknown kind")
    {
        let vals = path.and_then(allowed).filter(|a| !a.is_empty());
        return tail(match vals {
            Some(a) => format!("Use one of: {a}."),
            None => "Use one of the values listed.".into(),
        });
    }
    if msg.starts_with("invalid type") {
        return tail("Wrong type: the explain command shows the type and an example.".into());
    }
    if msg.contains("duplicate key") || msg.contains("defined multiple times") {
        return "Each key may appear once per table: remove the duplicate.".into();
    }
    tail("Fix the value as the message says.".into())
}

fn issue(l: &Located, srcs: &[(PathBuf, String)]) -> Issue {
    let path = match &l.err {
        ConfigError::Invalid { path, .. } | ConfigError::WidensGuard { path, .. } => {
            Some(path.clone())
        }
        ConfigError::Parse { msg, line, .. } => {
            let src = l
                .file
                .as_ref()
                .and_then(|f| srcs.iter().find(|(p, _)| p == f))
                .map(|(_, s)| s.as_str())
                .unwrap_or("");
            key_path_at(src, *line).map(|p| {
                // A missing key is reported at its table's header.
                match ticked(msg).filter(|_| msg.starts_with("missing field")) {
                    Some(k) => format!("{p}.{k}"),
                    None => p,
                }
            })
        }
        ConfigError::Io(_) => None,
    };
    let message = match &l.err {
        ConfigError::Parse { msg, .. } => msg.clone(),
        ConfigError::Invalid { msg, .. } | ConfigError::WidensGuard { msg, .. } => msg.clone(),
        e @ ConfigError::Io(_) => e.to_string(),
    };
    Issue {
        file: l.file.as_ref().map(|p| p.display().to_string()),
        line: l.line,
        col: l.col,
        hint: hint(&l.err, path.as_deref()),
        path,
        message,
    }
}

/// The layers with `candidate` in place of your user config (appended when the user
/// config is not among them), so references to other layers still resolve.
pub fn with_candidate(layers: &[PathBuf], user: Option<&Path>, candidate: &Path) -> Vec<PathBuf> {
    let mut out: Vec<PathBuf> = layers.to_vec();
    match user.and_then(|u| out.iter().position(|p| p == u)) {
        Some(i) => out[i] = candidate.to_path_buf(),
        None => out.push(candidate.to_path_buf()),
    }
    out
}

/// A workflow file: top-level `name` and `[[step]]` (a config has neither).
pub fn is_workflow(src: &str) -> bool {
    toml::from_str::<toml::Table>(src)
        .map(|t| t.contains_key("step") || (t.contains_key("name") && !t.contains_key("global")))
        .unwrap_or_else(|_| src.lines().any(|l| l.trim() == "[[step]]"))
}

/// Line and column of a `toml` error text ("TOML parse error at line 3, column 1").
fn toml_pos(e: &str) -> (Option<usize>, Option<usize>) {
    let num = |w: &str| {
        e.split(w)
            .nth(1)
            .and_then(|r| r.split(|c: char| !c.is_ascii_digit()).next())
            .and_then(|n| n.parse().ok())
    };
    (num("line "), num("column "))
}

/// The key path a workflow validation message is about (`step fix: ...`).
fn workflow_path(msg: &str) -> Option<String> {
    let mut w = msg.split([' ', ':']);
    let first = w.next()?;
    Some(match first {
        "step" => format!("workflow.step[{}]", w.next()?.trim_matches('"')),
        "schedule" => "workflow.schedule".into(),
        "trigger" => "workflow.trigger".into(),
        "input" | "inputs" => "workflow.inputs".into(),
        "name" => "workflow.name".into(),
        _ => return None,
    })
}

fn check_workflow(file: &Path, cfg_layers: &[PathBuf]) -> (Vec<Issue>, Vec<String>) {
    let shown = Some(file.display().to_string());
    let src = match std::fs::read_to_string(file) {
        Ok(s) => s,
        Err(e) => {
            let err = ConfigError::Io(e.to_string());
            return (
                vec![Issue {
                    file: shown,
                    line: None,
                    col: None,
                    path: None,
                    hint: hint(&err, None),
                    message: err.to_string(),
                }],
                vec![],
            );
        }
    };
    let reg = neil_workflow::Registry::builtin();
    let mut loaded =
        match neil_workflow::load_file(file, neil_workflow::Origin::User, &reg, &|_| None) {
            Ok(l) => vec![l],
            Err(e) => {
                let (line, col) = toml_pos(&e.error);
                let message = e
                    .error
                    .lines()
                    .rev()
                    .find(|l| !l.trim().is_empty())
                    .unwrap_or(&e.error)
                    .trim()
                    .to_string();
                let path = line.and_then(|l| key_path_at(&src, l)).map(|p| {
                    let p = match ticked(&message).filter(|_| message.starts_with("missing field"))
                    {
                        Some(k) if !p.is_empty() => format!("{p}.{k}"),
                        Some(k) => k.to_string(),
                        None => p,
                    };
                    format!("workflow.{p}")
                });
                let err = ConfigError::Parse {
                    line: line.unwrap_or(0),
                    col: col.unwrap_or(0),
                    msg: message.clone(),
                };
                return (
                    vec![Issue {
                        file: shown,
                        line,
                        col,
                        hint: hint(&err, path.as_deref()),
                        path,
                        message,
                    }],
                    vec![],
                );
            }
        };
    let mut warnings = vec![];
    match wire::startup(cfg_layers) {
        wire::Startup::Ready(cfg, _) => crate::workflows::check_profiles(&mut loaded, &cfg),
        wire::Startup::Safe(_) => {
            warnings.push("the config is invalid, so schedule profiles were not checked".into())
        }
    }
    let errors = loaded
        .remove(0)
        .errors
        .into_iter()
        .map(|m| {
            // "step \"a\": unknown field `argv`, ..." is about `workflow.step[a].argv`.
            let rest = m
                .split_once(": ")
                .map_or(m.as_str(), |(_, r)| r)
                .to_string();
            let path = workflow_path(&m).map(|p| {
                match ticked(&rest).filter(|_| rest.starts_with("unknown field")) {
                    Some(k) => format!("{p}.{k}"),
                    None => p,
                }
            });
            let err = ConfigError::invalid(path.clone().unwrap_or_default(), rest);
            Issue {
                file: shown.clone(),
                line: None,
                col: None,
                hint: hint(&err, path.as_deref()),
                path,
                message: m,
            }
        })
        .collect();
    (errors, warnings)
}

fn print(r: &Report, json: bool) -> ExitCode {
    if json {
        println!(
            "{}",
            serde_json::to_string_pretty(r).expect("report serialises")
        );
    } else {
        for w in &r.warnings {
            eprintln!("warning: {w}");
        }
        for e in &r.errors {
            let mut at = String::new();
            if let Some(f) = &e.file {
                at.push_str(f);
                if let Some(l) = e.line {
                    at.push_str(&format!(":{l}"));
                    if let Some(c) = e.col {
                        at.push_str(&format!(":{c}"));
                    }
                }
                at.push_str(": ");
            }
            match &e.path {
                Some(p) if !e.message.contains(p.as_str()) => {
                    eprintln!("{at}{p}: {}", e.message)
                }
                _ => eprintln!("{at}{}", e.message),
            }
            eprintln!("  hint: {}", e.hint);
        }
        if r.ok {
            println!("ok");
        }
    }
    if r.ok {
        ExitCode::SUCCESS
    } else {
        ExitCode::from(2)
    }
}

/// `neil config check --json` and `--file` (the plain form stays in `main`).
pub fn run(
    path: Option<PathBuf>,
    file: Option<PathBuf>,
    json: bool,
    layers: &[PathBuf],
) -> ExitCode {
    let env = |k: &str| std::env::var_os(k);
    let target = file.as_ref().or(path.as_ref());
    if let Some(p) = target
        && !p.exists()
    {
        let r = Report {
            ok: false,
            kind: "config",
            files: vec![p.display().to_string()],
            errors: vec![Issue {
                file: Some(p.display().to_string()),
                line: None,
                col: None,
                path: None,
                message: "no such file".into(),
                hint: "Check the path.".into(),
            }],
            warnings: vec![],
        };
        return print(&r, json);
    }
    if let Some(p) = target
        && let Ok(src) = std::fs::read_to_string(p)
        && is_workflow(&src)
    {
        let (errors, warnings) = check_workflow(p, layers);
        let r = Report {
            ok: errors.is_empty(),
            kind: "workflow",
            files: vec![p.display().to_string()],
            errors,
            warnings,
        };
        return print(&r, json);
    }
    let checked: Vec<PathBuf> = match (&file, &path) {
        (Some(f), _) => with_candidate(layers, user_config_path(&env).as_deref(), f),
        (None, Some(p)) => vec![p.clone()],
        (None, None) => layers.to_vec(),
    };
    let srcs: Vec<(PathBuf, String)> = checked
        .iter()
        .filter_map(|p| Some((p.clone(), std::fs::read_to_string(p).ok()?)))
        .collect();
    let (errors, warnings) = match wire::startup(&checked) {
        wire::Startup::Ready(cfg, _) => (vec![], neil_core::config::warnings(&cfg)),
        wire::Startup::Safe(es) => (es.iter().map(|l| issue(l, &srcs)).collect(), vec![]),
    };
    let r = Report {
        ok: errors.is_empty(),
        kind: "config",
        files: srcs.iter().map(|(p, _)| p.display().to_string()).collect(),
        errors,
        warnings,
    };
    print(&r, json)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn key_paths_from_lines() {
        let src = "[global]\nmax_sessions = 3\n\n[[subscription]]\nid = \"a\"\n[profiles.\"w\"]\ndefault_location = \"moon\"\n";
        assert_eq!(key_path_at(src, 2).as_deref(), Some("global.max_sessions"));
        assert_eq!(key_path_at(src, 4).as_deref(), Some("subscription"));
        assert_eq!(
            key_path_at(src, 7).as_deref(),
            Some("profiles.w.default_location")
        );
        assert_eq!(key_path_at("name = \"x\"\n", 1).as_deref(), Some("name"));
    }

    #[test]
    fn hints() {
        let e = ConfigError::Parse {
            line: 2,
            col: 1,
            msg: "unknown field `max_sessions`, expected one of `data_dir` (did you mean max_concurrent_sessions?)".into(),
        };
        assert_eq!(
            hint(&e, Some("global.max_sessions")),
            "Rename `max_sessions` to `max_concurrent_sessions`. See: neil config explain global"
        );
        let e = ConfigError::invalid(
            "subscription[a].kind",
            "unknown \"gitlab\"; use github or claude",
        );
        assert_eq!(
            hint(&e, Some("subscription[a].kind")),
            "Use one of: github, claude, plugin. See: neil config explain subscription.kind"
        );
        let e = ConfigError::invalid("global.token", "secrets must never appear in config");
        assert!(hint(&e, Some("global.token")).contains("neil secret set"));
    }

    #[test]
    fn candidate_replaces_the_user_layer() {
        let l = vec![
            PathBuf::from("/etc/neil/neil.toml"),
            PathBuf::from("/u/neil.toml"),
        ];
        assert_eq!(
            with_candidate(&l, Some(Path::new("/u/neil.toml")), Path::new("/t/x.toml")),
            vec![
                PathBuf::from("/etc/neil/neil.toml"),
                PathBuf::from("/t/x.toml")
            ]
        );
        assert_eq!(with_candidate(&l, None, Path::new("/t/x.toml")).len(), 3);
    }

    #[test]
    fn workflow_detection() {
        assert!(is_workflow(
            "name = \"x\"\n[[step]]\nid = \"a\"\nkind = \"notify\"\n"
        ));
        assert!(!is_workflow("[global]\nmax_concurrent_sessions = 2\n"));
        assert!(!is_workflow(
            "[[subscription]]\nid = \"a\"\nkind = \"github\"\n"
        ));
    }
}
