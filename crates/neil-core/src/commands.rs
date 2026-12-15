//! Saved commands (`[[command]]`, docs/WATCHES.md, docs/design/tui/14-watch-design.md §3).
//!
//! A command is an argv with a name, a folder, a mode and a parser. The `!` palette starts one
//! as a service row. Commands come from the user config (global, or for one project) and,
//! read-only, from [`REPO_FILE`] in the project's checkout. Neil never writes that file.

use crate::config::{CommandEntry, CommandNotify, Config};
use std::path::{Component, Path};

/// The file a repository may ship its commands in (read only, never written).
pub const REPO_FILE: &str = ".neil/commands.toml";
/// Largest [`REPO_FILE`] Neil reads.
pub const MAX_REPO_FILE: u64 = 64 * 1024;
/// Most commands read from one source.
pub const MAX_COMMANDS: usize = 64;
/// Longest name.
pub const MAX_NAME: usize = 40;

/// How a command runs.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Mode {
    /// Runs until stopped (`kubectl get pods -w`, `tail -f`).
    #[default]
    Watch,
    /// Runs one time; a non-zero exit needs you.
    Once,
}

/// When a command notifies (`notify`).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Notify {
    /// Whenever it needs you (default).
    #[default]
    On,
    /// Never.
    Off,
    /// Only when it failed (state Failed), not when it only waits.
    Fail,
}

/// Shortest `every`.
pub const MIN_EVERY_SECS: u64 = 5;
/// Longest `every`.
pub const MAX_EVERY_SECS: u64 = 24 * 3600;

/// `"10s"`, `"2m"`, `"1h"`, `"1m30s"` as seconds (5 seconds to 24 hours), or a sentence.
pub fn parse_every(s: &str) -> Result<u64, String> {
    let help = || format!("{s:?} must be a time like \"10s\", \"2m\" or \"1h\"");
    let t = s.trim();
    let (mut total, mut digits) = (0u64, String::new());
    if t.is_empty() {
        return Err(help());
    }
    for c in t.chars() {
        if c.is_ascii_digit() {
            digits.push(c);
            if digits.len() > 6 {
                return Err(help());
            }
            continue;
        }
        let unit = match c {
            's' => 1,
            'm' => 60,
            'h' => 3600,
            _ => return Err(help()),
        };
        let n: u64 = digits.parse().map_err(|_| help())?;
        digits.clear();
        total += n * unit;
    }
    if !digits.is_empty() {
        return Err(help());
    }
    if total < MIN_EVERY_SECS {
        return Err(format!("{s:?} is too short: at least {MIN_EVERY_SECS}s"));
    }
    if total > MAX_EVERY_SECS {
        return Err(format!("{s:?} is too long: at most 24h"));
    }
    Ok(total)
}

/// Where a command was found.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Source {
    /// The user config.
    User,
    /// The repository's [`REPO_FILE`] (read only).
    Repo,
}

impl Source {
    pub fn word(self) -> &'static str {
        match self {
            Source::User => "yours",
            Source::Repo => "repo",
        }
    }
}

/// One saved command, checked.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Command {
    pub name: String,
    pub argv: Vec<String>,
    /// A project name or an `owner/name` repository; `None`: every project.
    pub project: Option<String>,
    pub cwd: Option<String>,
    pub mode: Mode,
    /// The parser setting as written (`None`: `auto`).
    pub parser: Option<String>,
    pub ok: Vec<String>,
    pub fail: Vec<String>,
    /// `once` only: seconds between the end of one run and the start of the next.
    pub every: Option<u64>,
    pub notify: Notify,
    pub source: Source,
}

impl Command {
    /// The argv as one line, quoted where a word needs it.
    pub fn line(&self) -> String {
        line(&self.argv)
    }

    /// The activity key of this command's row in project `project` (one row per command).
    pub fn key(&self, project: i64) -> String {
        format!("cmd:{project}:{}", self.name)
    }
}

/// `argv` as one line, quoted like a POSIX shell would need it (for display only).
pub fn line(argv: &[String]) -> String {
    (argv.iter())
        .map(|a| {
            if a.is_empty() || a.chars().any(|c| c.is_whitespace() || "'\"\\".contains(c)) {
                format!("'{}'", a.replace('\'', "'\\''"))
            } else {
                a.clone()
            }
        })
        .collect::<Vec<_>>()
        .join(" ")
}

/// A valid name: 1-40 characters, a letter or digit first, then letters, digits, space,
/// `_ . : -`.
pub fn valid_name(n: &str) -> bool {
    let mut c = n.chars();
    c.next().is_some_and(|f| f.is_alphanumeric())
        && n.chars().count() <= MAX_NAME
        && c.all(|x| x.is_alphanumeric() || " _.:-".contains(x))
}

/// What is wrong with one entry: (field, message).
fn entry_problems(e: &CommandEntry) -> Vec<(&'static str, String)> {
    let mut out = vec![];
    if !valid_name(&e.name) {
        out.push((
            "name",
            format!(
                "{:?} must be 1-{MAX_NAME} letters, digits, spaces or `_ . : -` (a letter or digit first)",
                e.name
            ),
        ));
    }
    if e.argv.first().is_none_or(|p| p.trim().is_empty()) {
        out.push(("argv", "must name a program first".into()));
    }
    if e.argv.iter().any(|a| a.contains('\0')) {
        out.push(("argv", "must not hold a NUL character".into()));
    }
    if let Some(k) = &e.kind
        && k != "watch"
        && k != "once"
    {
        out.push(("kind", format!("{k:?} must be `watch` or `once`")));
    }
    if let Some(p) = &e.parser
        && !crate::watch::Parser::NAMES.contains(&p.as_str())
    {
        out.push((
            "parser",
            format!(
                "{p:?} must be one of {}",
                crate::watch::Parser::NAMES.join(", ")
            ),
        ));
    }
    if let Some(v) = &e.every {
        if e.kind.as_deref() != Some("once") {
            out.push((
                "every",
                "needs kind = \"once\" (a watch runs all the time)".into(),
            ));
        } else if let Err(m) = parse_every(v) {
            out.push(("every", m));
        }
    }
    if let Some(CommandNotify::Word(w)) = &e.notify
        && w != "fail"
    {
        out.push(("notify", format!("{w:?} must be true, false or \"fail\"")));
    }
    for (f, ps) in [("ok", &e.ok), ("fail", &e.fail)] {
        if ps.len() > crate::watch::MAX_PATTERNS {
            out.push((
                f,
                format!("at most {} patterns", crate::watch::MAX_PATTERNS),
            ));
        }
        for p in ps {
            if let Err(m) = crate::watch::compile(p) {
                out.push((f, m));
            }
        }
    }
    out
}

/// Problems of `[[command]]` in `cfg`: (index, field, message). Config validation.
pub fn problems(cfg: &Config) -> Vec<(usize, &'static str, String)> {
    let mut out = vec![];
    let mut seen: Vec<(String, Option<String>)> = vec![];
    for (i, e) in cfg.command.iter().enumerate() {
        out.extend(entry_problems(e).into_iter().map(|(f, m)| (i, f, m)));
        let k = (
            e.name.to_lowercase(),
            e.project.as_deref().map(str::to_lowercase),
        );
        if seen.contains(&k) {
            out.push((i, "name", format!("{:?} is there twice", e.name)));
        }
        seen.push(k);
    }
    if cfg.command.len() > MAX_COMMANDS * 4 {
        out.push((MAX_COMMANDS * 4, "name", "too many commands".into()));
    }
    out
}

fn of_entry(e: &CommandEntry, source: Source) -> Option<Command> {
    if !entry_problems(e).is_empty() {
        return None;
    }
    Some(Command {
        name: e.name.trim().to_string(),
        argv: e.argv.clone(),
        project: e
            .project
            .clone()
            .filter(|p| !p.trim().is_empty() && source == Source::User),
        cwd: e.cwd.clone().filter(|c| !c.trim().is_empty()),
        mode: if e.kind.as_deref() == Some("once") {
            Mode::Once
        } else {
            Mode::Watch
        },
        parser: e.parser.clone(),
        ok: e.ok.clone(),
        fail: e.fail.clone(),
        every: e.every.as_deref().and_then(|v| parse_every(v).ok()),
        notify: match &e.notify {
            Some(CommandNotify::Flag(false)) => Notify::Off,
            Some(CommandNotify::Word(_)) => Notify::Fail,
            _ => Notify::On,
        },
        source,
    })
}

/// The valid commands of the user config (invalid ones are left out; validation names them).
pub fn user(cfg: &Config) -> Vec<Command> {
    (cfg.command.iter())
        .filter_map(|e| of_entry(e, Source::User))
        .collect()
}

/// The user config's `[[command]]` of `text` (a TOML file), valid ones only.
///
/// # Errors
/// `text` does not parse.
pub fn parse_user(text: &str) -> Result<Vec<Command>, String> {
    #[derive(serde::Deserialize)]
    struct Doc {
        #[serde(default)]
        command: Vec<CommandEntry>,
    }
    let d: Doc = toml::from_str(text).map_err(|e| e.to_string())?;
    Ok((d.command.iter())
        .filter_map(|e| of_entry(e, Source::User))
        .collect())
}

/// `every` seconds as the shortest setting that [`parse_every`] reads back.
pub fn every_text(secs: u64) -> String {
    match secs {
        s if s % 3600 == 0 => format!("{}h", s / 3600),
        s if s % 60 == 0 => format!("{}m", s / 60),
        s => format!("{s}s"),
    }
}

/// The entry of `c`, to be checked and written.
fn entry_of(c: &Command) -> CommandEntry {
    CommandEntry {
        name: c.name.trim().to_string(),
        argv: c.argv.clone(),
        project: c.project.clone().filter(|p| !p.trim().is_empty()),
        cwd: c.cwd.clone().filter(|p| !p.trim().is_empty()),
        kind: (c.mode == Mode::Once).then(|| "once".to_string()),
        parser: c.parser.clone(),
        ok: c.ok.clone(),
        fail: c.fail.clone(),
        every: c.every.map(every_text),
        notify: match c.notify {
            Notify::On => None,
            Notify::Off => Some(CommandNotify::Flag(false)),
            Notify::Fail => Some(CommandNotify::Word("fail".into())),
        },
    }
}

fn same(a: Option<&str>, b: Option<&str>) -> bool {
    a.map(str::to_lowercase) == b.map(str::to_lowercase)
}

fn tables(
    doc: &mut toml_edit::DocumentMut,
) -> Result<Option<&mut toml_edit::ArrayOfTables>, String> {
    match doc.get_mut("command") {
        None => Ok(None),
        Some(i) => i
            .as_array_of_tables_mut()
            .map(Some)
            .ok_or_else(|| "`command` is not a list of [[command]] tables".to_string()),
    }
}

fn find(t: &toml_edit::ArrayOfTables, name: &str, project: Option<&str>) -> Option<usize> {
    t.iter().position(|x| {
        same(x.get("name").and_then(|v| v.as_str()), Some(name.trim()))
            && same(
                x.get("project")
                    .and_then(|v| v.as_str())
                    .filter(|p| !p.trim().is_empty()),
                project.filter(|p| !p.trim().is_empty()),
            )
    })
}

/// Sets `key` of `t` to `v`, or removes it; a value that already reads the same is left
/// alone (its comment and spacing stay).
fn put(t: &mut toml_edit::Table, key: &str, v: Option<toml_edit::Value>) {
    let eq = |a: &toml_edit::Value, b: &toml_edit::Value| match (a, b) {
        (toml_edit::Value::String(x), toml_edit::Value::String(y)) => x.value() == y.value(),
        (toml_edit::Value::Boolean(x), toml_edit::Value::Boolean(y)) => x.value() == y.value(),
        (toml_edit::Value::Array(x), toml_edit::Value::Array(y)) => {
            x.len() == y.len()
                && x.iter()
                    .zip(y.iter())
                    .all(|(p, q)| p.as_str().is_some() && p.as_str() == q.as_str())
        }
        _ => false,
    };
    match (v, t.get(key).and_then(|i| i.as_value())) {
        (None, None) => {}
        (None, Some(_)) => {
            t.remove(key);
        }
        (Some(n), Some(o)) if eq(o, &n) => {}
        (Some(n), _) => {
            t.insert(key, toml_edit::Item::Value(n));
        }
    }
}

fn strs(v: &[String]) -> Option<toml_edit::Value> {
    (!v.is_empty()).then(|| {
        v.iter()
            .map(String::as_str)
            .collect::<toml_edit::Array>()
            .into()
    })
}

/// Adds `new` to the `[[command]]` list of the TOML `text`, or replaces `old` (the name and
/// project it had) in place. Only the keys of that table change; comments, other tables and
/// every other byte stay. The command is checked as config validation checks it, and its name
/// must be free (per project).
///
/// # Errors
/// `text` does not parse, `command` is not a list of tables, `old` is not there, the name is
/// taken, or the command is not valid.
pub fn upsert_command(
    text: &str,
    old: Option<(&str, Option<&str>)>,
    new: &Command,
) -> Result<String, String> {
    let e = entry_of(new);
    if let Some((f, m)) = entry_problems(&e).into_iter().next() {
        return Err(format!("{f}: {m}"));
    }
    let mut doc: toml_edit::DocumentMut = text.parse().map_err(|e| format!("{e}"))?;
    let at = match tables(&mut doc)? {
        None => None,
        Some(t) => {
            let at = match old {
                Some((n, p)) => {
                    Some(find(t, n, p).ok_or("that command is no longer in your config")?)
                }
                None => None,
            };
            if let Some(i) = find(t, &e.name, e.project.as_deref())
                && Some(i) != at
            {
                return Err(format!("name: {:?} is there already", e.name));
            }
            at
        }
    };
    if old.is_some() && at.is_none() {
        return Err("that command is no longer in your config".into());
    }
    let v = |s: &str| Some(toml_edit::Value::from(s));
    let fill = |t: &mut toml_edit::Table| {
        put(t, "name", v(&e.name));
        put(t, "argv", strs(&e.argv));
        put(t, "project", e.project.as_deref().and_then(v));
        put(t, "cwd", e.cwd.as_deref().and_then(v));
        put(t, "kind", e.kind.as_deref().and_then(v));
        put(t, "parser", e.parser.as_deref().and_then(v));
        put(t, "ok", strs(&e.ok));
        put(t, "fail", strs(&e.fail));
        put(t, "every", e.every.as_deref().and_then(v));
        put(
            t,
            "notify",
            match &e.notify {
                Some(CommandNotify::Flag(b)) => Some((*b).into()),
                Some(CommandNotify::Word(w)) => v(w),
                None => None,
            },
        );
    };
    match at {
        Some(i) => fill(tables(&mut doc)?.expect("there").get_mut(i).expect("found")),
        None => {
            let mut t = toml_edit::Table::new();
            fill(&mut t);
            let list = doc
                .entry("command")
                .or_insert(toml_edit::Item::ArrayOfTables(Default::default()));
            list.as_array_of_tables_mut()
                .ok_or("`command` is not a list of [[command]] tables")?
                .push(t);
        }
    }
    Ok(doc.to_string())
}

/// Removes the command `name` (of `project`) from the `[[command]]` list of the TOML `text`;
/// everything else stays as it was.
///
/// # Errors
/// `text` does not parse, or the command is not there.
pub fn delete_command(text: &str, name: &str, project: Option<&str>) -> Result<String, String> {
    let mut doc: toml_edit::DocumentMut = text.parse().map_err(|e| format!("{e}"))?;
    let gone = || "that command is no longer in your config".to_string();
    let t = tables(&mut doc)?.ok_or_else(gone)?;
    let i = find(t, name, project).ok_or_else(gone)?;
    t.remove(i);
    if t.is_empty() {
        doc.remove("command");
    }
    Ok(doc.to_string())
}

/// One change to the user config's saved commands.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Edit {
    /// Add a command, or replace `old` (name, project).
    Upsert {
        old: Option<(String, Option<String>)>,
        new: Box<Command>,
    },
    Delete {
        name: String,
        project: Option<String>,
    },
}

impl Edit {
    /// The TOML `text` with the change made ([`upsert_command`], [`delete_command`]).
    ///
    /// # Errors
    /// As those.
    pub fn apply(&self, text: &str) -> Result<String, String> {
        match self {
            Edit::Upsert { old, new } => upsert_command(
                text,
                old.as_ref().map(|(n, p)| (n.as_str(), p.as_deref())),
                new,
            ),
            Edit::Delete { name, project } => delete_command(text, name, project.as_deref()),
        }
    }

    /// What was done, one line.
    pub fn done(&self) -> String {
        match self {
            Edit::Upsert { old: None, new } => format!("Added {}", new.name),
            Edit::Upsert { new, .. } => format!("Saved {}", new.name),
            Edit::Delete { name, .. } => format!("Deleted {name}"),
        }
    }
}

/// Makes `edit` in the user config file (the only file written: never a repository's), read
/// fresh, checked, then written through a temporary file and a rename. BLOCKS: file I/O.
///
/// # Errors
/// No user config path, a file that does not read or parse, an invalid change, or I/O.
pub fn edit_user(
    env: &dyn Fn(&str) -> Option<std::ffi::OsString>,
    edit: &Edit,
) -> Result<String, String> {
    let path = crate::config::user_config_path(env)
        .ok_or("no config file: HOME is not set, so there is nowhere to save")?;
    let text = match std::fs::read_to_string(&path) {
        Ok(t) => t,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => String::new(),
        Err(e) => return Err(format!("{}: {e}", path.display())),
    };
    let out = edit.apply(&text)?;
    crate::onboard::write::write(&path, &out).map_err(|e| e.to_string())?;
    Ok(edit.done())
}

/// The user config's saved commands, read fresh from the file (so a change shows at once,
/// before the hot reload). `None`: no file, or it does not parse.
pub fn read_user(env: &dyn Fn(&str) -> Option<std::ffi::OsString>) -> Option<Vec<Command>> {
    let path = crate::config::user_config_path(env)?;
    parse_user(&std::fs::read_to_string(path).ok()?).ok()
}

/// A repo folder that stays inside the checkout: relative, no `..`, no `~`.
fn inside(cwd: &str) -> bool {
    let p = Path::new(cwd);
    !cwd.starts_with('~')
        && p.components()
            .all(|c| matches!(c, Component::Normal(_) | Component::CurDir))
}

/// The commands of a [`REPO_FILE`] text. `project` is ignored; a `cwd` must stay inside the
/// checkout. Entries with a problem are left out (the error names the first one).
pub fn parse_repo(text: &str) -> (Vec<Command>, Option<String>) {
    #[derive(serde::Deserialize)]
    #[serde(deny_unknown_fields)]
    struct File {
        #[serde(default)]
        command: Vec<CommandEntry>,
    }
    let f: File = match toml::from_str(text) {
        Ok(f) => f,
        Err(e) => return (vec![], Some(format!("{REPO_FILE}: {}", e.message()))),
    };
    let mut err = None;
    let mut out: Vec<Command> = vec![];
    for e in f.command.iter().take(MAX_COMMANDS) {
        if let Some(c) = e.cwd.as_deref()
            && !inside(c)
        {
            err.get_or_insert(format!(
                "{REPO_FILE}: {:?}: cwd must stay inside the repository",
                e.name
            ));
            continue;
        }
        match of_entry(e, Source::Repo) {
            Some(c) if !out.iter().any(|o| o.name.eq_ignore_ascii_case(&c.name)) => out.push(c),
            Some(_) => {}
            None => {
                let m = (entry_problems(e).into_iter().next()).map(|(f, m)| format!("{f}: {m}"));
                err.get_or_insert(format!(
                    "{REPO_FILE}: {:?}: {}",
                    e.name,
                    m.unwrap_or_default()
                ));
            }
        }
    }
    (out, err)
}

/// Reads [`REPO_FILE`] of `checkout`, read only and bounded. No file: no commands, no error.
/// BLOCKS (a file read): never on the UI thread.
pub fn read_repo(checkout: &Path) -> (Vec<Command>, Option<String>) {
    let p = checkout.join(REPO_FILE);
    let Ok(m) = std::fs::metadata(&p) else {
        return (vec![], None);
    };
    if !m.is_file() {
        return (vec![], None);
    }
    if m.len() > MAX_REPO_FILE {
        return (
            vec![],
            Some(format!("{REPO_FILE} is larger than {MAX_REPO_FILE} bytes")),
        );
    }
    match std::fs::read_to_string(&p) {
        Ok(t) => parse_repo(&t),
        Err(e) => (vec![], Some(format!("{REPO_FILE}: {e}"))),
    }
}

/// Whether a user command's `project` names this project (by name, or one of its repos).
fn names(c: &Command, project: &str, repos: &[String]) -> bool {
    c.project.as_deref().is_some_and(|p| {
        p.eq_ignore_ascii_case(project) || repos.iter().any(|r| r.eq_ignore_ascii_case(p))
    })
}

/// The commands of one project, in palette order: the project's own, then the global ones,
/// then the repository's. A name shows once (a user command hides a repo one).
pub fn for_project(
    user: &[Command],
    repo: &[Command],
    project: &str,
    repos: &[String],
) -> Vec<Command> {
    let mut out: Vec<Command> = vec![];
    let mut add = |c: &Command| {
        if !out.iter().any(|o| o.name.eq_ignore_ascii_case(&c.name)) {
            out.push(c.clone());
        }
    };
    user.iter()
        .filter(|c| names(c, project, repos))
        .for_each(&mut add);
    user.iter()
        .filter(|c| c.project.is_none())
        .for_each(&mut add);
    repo.iter().for_each(&mut add);
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    fn entry(name: &str, argv: &[&str]) -> CommandEntry {
        CommandEntry {
            name: name.into(),
            argv: argv.iter().map(|s| s.to_string()).collect(),
            ..Default::default()
        }
    }

    #[test]
    fn config_round_trip_and_problems() {
        let cfg: Config = toml::from_str(
            r#"
[[command]]
name = "pods"
argv = ["kubectl", "get", "pods", "-n", "demo", "-w"]
project = "Widgets"

[[command]]
name = "rollout"
argv = ["kubectl", "rollout", "status", "deploy/widgets-api", "-n", "demo"]
kind = "once"

[[command]]
name = "logs"
argv = ["kubectl", "logs", "-f", "deploy/widgets-api", "-n", "demo"]
parser = "rules"
fail = ["(?i)panic|error"]
"#,
        )
        .unwrap();
        assert!(problems(&cfg).is_empty(), "{:?}", problems(&cfg));
        let u = user(&cfg);
        assert_eq!(u.len(), 3);
        assert_eq!(u[1].mode, Mode::Once);
        assert_eq!(u[0].project.as_deref(), Some("Widgets"));
        assert_eq!(u[0].key(7), "cmd:7:pods");

        let bad = Config {
            command: vec![
                entry("", &["x"]),
                entry("ok", &[]),
                CommandEntry {
                    kind: Some("daily".into()),
                    parser: Some("magic".into()),
                    fail: vec!["(".into()],
                    ..entry("odd", &["x"])
                },
                entry("dup", &["x"]),
                entry("DUP", &["x"]),
            ],
            ..Default::default()
        };
        let p: Vec<(usize, &str)> = problems(&bad).iter().map(|(i, f, _)| (*i, *f)).collect();
        assert_eq!(
            p,
            [
                (0, "name"),
                (1, "argv"),
                (2, "kind"),
                (2, "parser"),
                (2, "fail"),
                (4, "name")
            ]
        );
        assert_eq!(user(&bad).len(), 2);
    }

    #[test]
    fn every_and_notify_are_read_and_checked() {
        for (t, n) in [
            ("10s", 10),
            ("2m", 120),
            ("1h", 3600),
            ("1m30s", 90),
            ("5s", 5),
        ] {
            assert_eq!(parse_every(t), Ok(n), "{t}");
        }
        for t in ["", "4s", "10", "s", "10x", "25h", "-5s", "1.5m"] {
            assert!(parse_every(t).is_err(), "{t}");
        }
        let cfg: Config = toml::from_str(
            r#"
[[command]]
name = "rollout"
argv = ["kubectl", "rollout", "status", "deploy/widgets-api", "-n", "demo"]
kind = "once"
every = "10s"
notify = "fail"

[[command]]
name = "quiet"
argv = ["docker", "compose", "ps"]
kind = "once"
notify = false

[[command]]
name = "loud"
argv = ["x"]
notify = true
"#,
        )
        .unwrap();
        assert!(problems(&cfg).is_empty(), "{:?}", problems(&cfg));
        let u = user(&cfg);
        assert_eq!((u[0].every, u[0].notify), (Some(10), Notify::Fail));
        assert_eq!((u[1].every, u[1].notify), (None, Notify::Off));
        assert_eq!((u[2].every, u[2].notify), (None, Notify::On));
        let bad = |kind: Option<&str>, every: &str, n: Option<CommandNotify>| {
            problems(&Config {
                command: vec![CommandEntry {
                    kind: kind.map(String::from),
                    every: Some(every.into()),
                    notify: n,
                    ..entry("c", &["x"])
                }],
                ..Default::default()
            })
        };
        assert!(bad(Some("once"), "10s", None).is_empty());
        let w = bad(Some("watch"), "10s", None);
        assert_eq!(w[0].1, "every");
        assert!(w[0].2.contains("once"));
        assert_eq!(bad(None, "10s", None)[0].1, "every");
        assert!(bad(Some("once"), "2s", None)[0].2.contains("at least 5s"));
        let n = bad(
            Some("once"),
            "5s",
            Some(CommandNotify::Word("always".into())),
        );
        assert_eq!(n[0].1, "notify");
        assert!(
            toml::from_str::<Config>("[[command]]\nname=\"a\"\nargv=[\"x\"]\nnotify=3").is_err()
        );
    }

    #[test]
    fn repo_file_is_bounded_and_stays_inside() {
        let (c, e) = parse_repo(
            r#"
[[command]]
name = "compose"
argv = ["docker", "compose", "ps"]
project = "Other"
cwd = "deploy"

[[command]]
name = "escape"
argv = ["ls"]
cwd = "../.."
"#,
        );
        assert_eq!(c.len(), 1);
        assert_eq!(c[0].source, Source::Repo);
        assert_eq!(c[0].project, None, "a repo file cannot pick a project");
        assert!(e.unwrap().contains("inside the repository"));
        assert!(parse_repo("[[nope]]").1.is_some());
    }

    #[test]
    fn read_repo_never_writes() {
        let d = tempfile::tempdir().unwrap();
        assert_eq!(read_repo(d.path()), (vec![], None));
        std::fs::create_dir(d.path().join(".neil")).unwrap();
        let f = d.path().join(REPO_FILE);
        std::fs::write(
            &f,
            "[[command]]\nname = \"ps\"\nargv = [\"docker\", \"ps\"]\n",
        )
        .unwrap();
        let before = std::fs::metadata(&f).unwrap().modified().unwrap();
        let (c, e) = read_repo(d.path());
        assert_eq!((c.len(), e), (1, None));
        assert_eq!(std::fs::metadata(&f).unwrap().modified().unwrap(), before);
        assert_eq!(
            std::fs::read_dir(d.path().join(".neil")).unwrap().count(),
            1
        );
        std::fs::write(&f, "#".repeat(MAX_REPO_FILE as usize + 1)).unwrap();
        assert!(read_repo(d.path()).1.unwrap().contains("larger"));
    }

    #[test]
    fn project_order_and_override() {
        let mk = |n: &str, p: Option<&str>, s: Source| Command {
            name: n.into(),
            argv: vec!["x".into()],
            project: p.map(String::from),
            cwd: None,
            mode: Mode::Watch,
            parser: None,
            ok: vec![],
            fail: vec![],
            every: None,
            notify: Notify::On,
            source: s,
        };
        let user = [
            mk("global", None, Source::User),
            mk("pods", Some("acme/widgets"), Source::User),
            mk("other", Some("Elsewhere"), Source::User),
        ];
        let repo = [
            mk("pods", None, Source::Repo),
            mk("compose", None, Source::Repo),
        ];
        let v = for_project(&user, &repo, "Widgets", &["acme/widgets".into()]);
        let n: Vec<(&str, Source)> = v.iter().map(|c| (c.name.as_str(), c.source)).collect();
        assert_eq!(
            n,
            [
                ("pods", Source::User),
                ("global", Source::User),
                ("compose", Source::Repo)
            ]
        );
    }

    #[test]
    fn names_and_lines() {
        assert!(valid_name("pods"));
        assert!(valid_name("api logs: prod-1"));
        assert!(!valid_name("-x"));
        assert!(!valid_name(&"a".repeat(41)));
        assert_eq!(
            line(&["sh".into(), "-c".into(), "kubectl get pods | grep x".into()]),
            "sh -c 'kubectl get pods | grep x'"
        );
    }

    const FILE: &str = "# my config\n[global]\nx = 1 # keep\n\n# the pods\n[[command]]\nname = \"pods\"   # why\nargv = [\"kubectl\", \"get\", \"pods\"]\n\n[[command]]\nname = \"logs\"\nargv = [\"kubectl\", \"logs\"]\n\n[notify]\na = 2\n";

    fn cmd(name: &str, argv: &[&str]) -> Command {
        of_entry(&entry(name, argv), Source::User).unwrap()
    }

    #[test]
    fn upsert_adds_at_the_end_and_keeps_every_other_byte() {
        let out = upsert_command(FILE, None, &cmd("new one", &["ls", "-l"])).unwrap();
        // Placed with the other commands; the rest is byte for byte as it was.
        let add = "[[command]]\nname = \"new one\"\nargv = [\"ls\", \"-l\"]\n\n";
        assert_eq!(out.replacen(add, "", 1), FILE, "{out}");
        assert_eq!(parse_user(&out).unwrap().len(), 3);
        let first = upsert_command("", None, &cmd("a", &["ls"])).unwrap();
        assert_eq!(parse_user(&first).unwrap()[0].name, "a");
    }

    #[test]
    fn upsert_edits_only_the_changed_keys_in_place() {
        let mut c = cmd("pods", &["kubectl", "get", "pods", "-w"]);
        c.mode = Mode::Once;
        c.every = Some(120);
        c.notify = Notify::Fail;
        let out = upsert_command(FILE, Some(("pods", None)), &c).unwrap();
        assert!(out.contains("name = \"pods\"   # why\n"), "{out}");
        assert!(out.contains("# the pods\n[[command]]"), "{out}");
        assert!(out.contains("kind = \"once\""), "{out}");
        assert!(out.contains("every = \"2m\""), "{out}");
        assert!(out.contains("notify = \"fail\""), "{out}");
        assert!(out.contains("x = 1 # keep") && out.ends_with("[notify]\na = 2\n"));
        let back = parse_user(&out).unwrap();
        assert_eq!(back[0].argv.len(), 4);
        assert_eq!(back[1].name, "logs");
        // Back to defaults removes the keys again.
        let mut d = c.clone();
        (d.mode, d.every, d.notify) = (Mode::Watch, None, Notify::On);
        let again = upsert_command(&out, Some(("pods", None)), &d).unwrap();
        assert!(!again.contains("kind =") && !again.contains("notify = \"fail\""));
        // Saving what is there changes nothing.
        let same = upsert_command(
            FILE,
            Some(("pods", None)),
            &cmd("pods", &["kubectl", "get", "pods"]),
        )
        .unwrap();
        assert_eq!(same, FILE);
    }

    #[test]
    fn upsert_refuses_bad_names_twins_and_missing_originals() {
        assert!(
            upsert_command(FILE, None, &cmd("logs", &["ls"]))
                .unwrap_err()
                .contains("already")
        );
        assert!(upsert_command(FILE, Some(("pods", None)), &cmd("LOGS", &["ls"])).is_err());
        assert!(upsert_command(FILE, Some(("nope", None)), &cmd("x", &["ls"])).is_err());
        let mut bad = cmd("ok", &["ls"]);
        bad.name = "-bad".into();
        assert!(
            upsert_command(FILE, None, &bad)
                .unwrap_err()
                .starts_with("name:")
        );
        let mut e = cmd("ok", &["ls"]);
        e.every = Some(60);
        assert!(
            upsert_command(FILE, None, &e)
                .unwrap_err()
                .starts_with("every:")
        );
        assert!(upsert_command("[[", None, &cmd("a", &["ls"])).is_err());
        assert!(upsert_command("command = 3\n", None, &cmd("a", &["ls"])).is_err());
    }

    #[test]
    fn delete_removes_one_command_and_the_empty_list() {
        let out = delete_command(FILE, "pods", None).unwrap();
        assert!(!out.contains("pods") || out.contains("# the pods"));
        assert!(out.contains("name = \"logs\"") && out.contains("x = 1 # keep"));
        assert_eq!(parse_user(&out).unwrap().len(), 1);
        let one = "[[command]]\nname = \"a\"\nargv = [\"ls\"]\n";
        assert_eq!(delete_command(one, "a", None).unwrap(), "");
        assert!(delete_command(FILE, "nope", None).is_err());
    }

    #[test]
    fn edit_user_writes_the_user_file_atomically() {
        let d = tempfile::tempdir().unwrap();
        let home = d.path().to_path_buf();
        let env = move |k: &str| (k == "HOME").then(|| home.clone().into_os_string());
        assert!(read_user(&env).is_none());
        let add = Edit::Upsert {
            old: None,
            new: Box::new(cmd("a", &["ls"])),
        };
        assert_eq!(edit_user(&env, &add).unwrap(), "Added a");
        let f = d.path().join(".config/neil/neil.toml");
        assert!(
            std::fs::read_to_string(&f)
                .unwrap()
                .contains("name = \"a\"")
        );
        assert!(!d.path().join(".config/neil/neil.toml.tmp").exists());
        assert_eq!(read_user(&env).unwrap().len(), 1);
        assert!(edit_user(&env, &add).is_err());
        let del = Edit::Delete {
            name: "a".into(),
            project: None,
        };
        edit_user(&env, &del).unwrap();
        assert!(read_user(&env).unwrap().is_empty());
    }
}
