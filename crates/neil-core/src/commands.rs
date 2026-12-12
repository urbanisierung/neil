//! Saved commands (`[[command]]`, docs/WATCHES.md, docs/design/tui/14-watch-design.md §3).
//!
//! A command is an argv with a name, a folder, a mode and a parser. The `!` palette starts one
//! as a service row. Commands come from the user config (global, or for one project) and,
//! read-only, from [`REPO_FILE`] in the project's checkout. Neil never writes that file.

use crate::config::{CommandEntry, Config};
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
        source,
    })
}

/// The valid commands of the user config (invalid ones are left out; validation names them).
pub fn user(cfg: &Config) -> Vec<Command> {
    (cfg.command.iter())
        .filter_map(|e| of_entry(e, Source::User))
        .collect()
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
}
