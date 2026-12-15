//! Claude Code projects you declare (`[[project]]`, docs/PROJECTS.md).
//!
//! Claude Code Projects (claude.ai/code) have no public API: Neil cannot list or read them,
//! never reads a token, and uses no compliance interface. A project here is only a link you
//! wrote: a name, the page's address, and the repositories and folders that belong to it.
//! Sessions whose repository or folder matches group under it in the Left column, and the
//! palette opens the page in your browser. Pure: no I/O.
use crate::config::{Config, ProjectEntry};
use std::path::Path;

/// Most projects a config may declare.
pub const MAX_PROJECTS: usize = 64;
/// Most repositories or folders one project may list.
pub const MAX_MEMBERS: usize = 256;
/// Longest name.
pub const MAX_NAME: usize = 40;

/// A valid name: 1-40 characters, a letter or digit first, then letters, digits, space,
/// `_ . : -`.
pub fn valid_name(n: &str) -> bool {
    let mut c = n.chars();
    c.next().is_some_and(|f| f.is_alphanumeric())
        && n.chars().count() <= MAX_NAME
        && c.all(|x| x.is_alphanumeric() || " _.:-".contains(x))
}

/// `owner/name` of a repository (a shared check with the repository slug).
fn valid_repo(r: &str) -> bool {
    r.parse::<crate::ids::RepoSlug>().is_ok()
}

/// A folder entry: absolute or `~/…`, no NUL, no `..` part.
fn valid_dir(d: &str) -> bool {
    let rest = d.strip_prefix("~/").unwrap_or(d);
    (d.starts_with("~/") || d.starts_with('/'))
        && !d.contains('\0')
        && !rest.split('/').any(|p| p == "..")
}

/// What is wrong with one entry: (field, message).
fn entry_problems(e: &ProjectEntry) -> Vec<(&'static str, String)> {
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
    if let Err(m) = crate::claude_ai::check_project_url(&e.url) {
        out.push(("url", format!("{:?} {m}", e.url)));
    }
    if e.repos.is_empty() && e.dirs.is_empty() {
        out.push((
            "repos",
            "needs at least one repository (or a folder in `dirs`)".into(),
        ));
    }
    if e.repos.len() > MAX_MEMBERS {
        out.push(("repos", format!("at most {MAX_MEMBERS} repositories")));
    }
    for r in &e.repos {
        if !valid_repo(r) {
            out.push(("repos", format!("{r:?} must be owner/name")));
        }
    }
    if e.dirs.len() > MAX_MEMBERS {
        out.push(("dirs", format!("at most {MAX_MEMBERS} folders")));
    }
    for d in &e.dirs {
        if !valid_dir(d) {
            out.push((
                "dirs",
                format!("{d:?} must be an absolute path or start with ~/ (no `..`)"),
            ));
        }
    }
    out
}

/// Problems of `[[project]]` in `cfg`: (index, field, message). Config validation.
pub fn problems(cfg: &Config) -> Vec<(usize, &'static str, String)> {
    let mut out = vec![];
    let mut seen: Vec<String> = vec![];
    for (i, e) in cfg.project.iter().enumerate() {
        out.extend(entry_problems(e).into_iter().map(|(f, m)| (i, f, m)));
        let k = e.name.to_lowercase();
        if seen.contains(&k) {
            out.push((i, "name", format!("{:?} is there twice", e.name)));
        }
        seen.push(k);
    }
    if cfg.project.len() > MAX_PROJECTS {
        out.push((MAX_PROJECTS, "name", "too many projects".into()));
    }
    out
}

/// The valid entries of `cfg`, in file order (an entry with a problem is left out: the
/// config check reports it; nothing here can open a link that failed it).
pub fn all(cfg: &Config) -> impl Iterator<Item = &ProjectEntry> {
    cfg.project
        .iter()
        .take(MAX_PROJECTS)
        .filter(|e| entry_problems(e).is_empty())
}

/// The project named `name` (ignoring case).
pub fn by_name<'a>(cfg: &'a Config, name: &str) -> Option<&'a ProjectEntry> {
    all(cfg).find(|e| e.name.eq_ignore_ascii_case(name))
}

/// Expands a leading `~/` with `home`.
fn expand(d: &str, home: Option<&Path>) -> Option<std::path::PathBuf> {
    match d.strip_prefix("~/") {
        Some(rest) => home.map(|h| h.join(rest)),
        None => Some(d.into()),
    }
}

impl ProjectEntry {
    /// True when `repo` (`owner/name`, any case) is one of its repositories.
    pub fn has_repo(&self, repo: &str) -> bool {
        self.repos.iter().any(|r| r.eq_ignore_ascii_case(repo))
    }

    /// True when `dir` is one of its folders or inside one (whole path parts, never a
    /// text prefix: `/w/app` does not cover `/w/app2`).
    pub fn has_dir(&self, dir: &str, home: Option<&Path>) -> bool {
        let d = Path::new(dir);
        self.dirs
            .iter()
            .filter_map(|x| expand(x, home))
            .any(|x| d.starts_with(x))
    }

    /// True when a session of `repo`, working in `dir`, belongs to this project.
    pub fn matches(&self, repo: Option<&str>, dir: Option<&str>, home: Option<&Path>) -> bool {
        repo.is_some_and(|r| self.has_repo(r)) || dir.is_some_and(|d| self.has_dir(d, home))
    }

    /// The page to open: the link, only when it passes [`crate::claude_ai::project_url`].
    pub fn open_url(&self) -> Option<String> {
        crate::claude_ai::project_url(&self.url)
    }
}

/// The first project a session belongs to (file order), by repository or folder.
pub fn of_session<'a>(
    cfg: &'a Config,
    repo: Option<&str>,
    dir: Option<&str>,
    home: Option<&Path>,
) -> Option<&'a ProjectEntry> {
    all(cfg).find(|p| p.matches(repo, dir, home))
}

/// The project a pasted session link belongs to, when that is clear: the project named by
/// `hint` (a filter the user set), else the one project whose repositories list `repo`. More
/// than one match, or none, gives `None`: the row stays untagged (nothing is asked).
pub fn pick<'a>(
    cfg: &'a Config,
    hint: Option<&str>,
    repo: Option<&str>,
) -> Option<&'a ProjectEntry> {
    if let Some(p) = hint.and_then(|h| by_name(cfg, h)) {
        return Some(p);
    }
    let repo = repo.filter(|r| !r.is_empty())?;
    let mut hits = all(cfg).filter(|p| p.has_repo(repo));
    let first = hits.next()?;
    hits.next().is_none().then_some(first)
}

/// The repository of a project that names exactly one: what a row filed there can use as
/// its repository.
pub fn only_repo(p: &ProjectEntry) -> Option<&str> {
    match p.repos.as_slice() {
        [r] => Some(r.as_str()),
        _ => None,
    }
}

/// `other_id` of the link row that tags a row with project `name` (kind `project`).
pub fn tag_id(name: &str) -> String {
    format!("project:{name}")
}

/// The project name in a tag's `other_id`.
pub fn tag_name(other_id: &str) -> Option<&str> {
    other_id.strip_prefix("project:").filter(|n| !n.is_empty())
}

/// One line per project for `neil doctor`: name, link, repositories. Nothing else is shown.
pub fn doctor_lines(cfg: &Config) -> Vec<String> {
    cfg.project
        .iter()
        .map(|p| {
            let bad = entry_problems(p);
            let repos = if p.repos.is_empty() {
                "-".to_string()
            } else {
                p.repos.join(", ")
            };
            let mut l = format!("{}  {}  repos: {repos}", p.name, p.url);
            if !p.dirs.is_empty() {
                l.push_str(&format!("  dirs: {}", p.dirs.len()));
            }
            if let Some((f, m)) = bad.first() {
                l.push_str(&format!("  INVALID {f}: {m}"));
            }
            l
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn p(name: &str, url: &str, repos: &[&str]) -> ProjectEntry {
        ProjectEntry {
            name: name.into(),
            url: url.into(),
            repos: repos.iter().map(|s| s.to_string()).collect(),
            dirs: vec![],
        }
    }

    fn cfg(v: Vec<ProjectEntry>) -> Config {
        Config {
            project: v,
            ..Default::default()
        }
    }

    const URL: &str = "https://claude.ai/code/proj_acme_widgets";

    #[test]
    fn a_good_entry_has_no_problem() {
        assert!(problems(&cfg(vec![p("Widgets", URL, &["acme/widgets"])])).is_empty());
    }

    #[test]
    fn urls_must_be_https_claude_ai() {
        for bad in [
            "http://claude.ai/code/x",
            "https://claude.ai.evil.com/code/x",
            "https://evil.com/code/x",
            "https://user@claude.ai/code/x",
            "https://claude.ai:8443/code/x",
            "https://claude.ai/code/",
            "https://claude.ai/code",
            "https://claude.ai/code/x?y=1",
            "https://claude.ai/code/x#f",
            "https://claude.ai/code/../x",
            "https://claude.ai/code/a/b/c/d",
            "https://claude.ai/code/x y",
            "javascript:alert(1)",
            "",
        ] {
            let c = cfg(vec![p("W", bad, &["a/b"])]);
            assert!(
                problems(&c).iter().any(|(_, f, _)| *f == "url"),
                "{bad:?} must be refused"
            );
            assert!(all(&c).next().is_none(), "{bad:?}");
        }
        for good in [
            URL,
            "https://claude.ai/code/projects/abc-1",
            "https://claude.ai/code/a/b/c",
        ] {
            assert!(
                problems(&cfg(vec![p("W", good, &["a/b"])])).is_empty(),
                "{good}"
            );
        }
    }

    #[test]
    fn names_are_unique_ignoring_case_and_checked() {
        let c = cfg(vec![
            p("Widgets", URL, &["acme/widgets"]),
            p("widgets", URL, &["acme/other"]),
            p("", URL, &["acme/x"]),
        ]);
        let ps = problems(&c);
        assert!(
            ps.iter()
                .any(|(i, f, m)| *i == 1 && *f == "name" && m.contains("twice"))
        );
        assert!(ps.iter().any(|(i, f, _)| *i == 2 && *f == "name"));
    }

    #[test]
    fn repos_and_dirs_are_checked() {
        let mut e = p("W", URL, &["not a repo"]);
        e.dirs = vec!["relative/dir".into(), "/ok/dir".into(), "~/x/../y".into()];
        let ps = problems(&cfg(vec![e]));
        assert_eq!(ps.iter().filter(|(_, f, _)| *f == "repos").count(), 1);
        assert_eq!(ps.iter().filter(|(_, f, _)| *f == "dirs").count(), 2);
        let none = p("W", URL, &[]);
        assert!(
            problems(&cfg(vec![none]))
                .iter()
                .any(|(_, f, _)| *f == "repos")
        );
    }

    #[test]
    fn matching_by_repo_and_by_whole_path_parts() {
        let mut e = p("W", URL, &["acme/widgets"]);
        e.dirs = vec!["/w/app".into(), "~/code/gadgets".into()];
        let home = Path::new("/home/u");
        assert!(e.matches(Some("ACME/Widgets"), None, None));
        assert!(!e.matches(Some("acme/widgets2"), None, None));
        assert!(e.matches(None, Some("/w/app"), None));
        assert!(e.matches(None, Some("/w/app/src"), None));
        assert!(!e.matches(None, Some("/w/app2"), None));
        assert!(e.matches(None, Some("/home/u/code/gadgets/x"), Some(home)));
        // `~/` cannot expand without a home: no match, never a guess.
        assert!(!e.matches(None, Some("/home/u/code/gadgets"), None));
        assert!(!e.matches(None, None, Some(home)));
    }

    #[test]
    fn the_first_project_in_file_order_wins() {
        let c = cfg(vec![
            p("A", URL, &["acme/widgets"]),
            p("B", URL, &["acme/widgets"]),
        ]);
        assert_eq!(
            of_session(&c, Some("acme/widgets"), None, None)
                .unwrap()
                .name,
            "A"
        );
        assert!(of_session(&c, Some("acme/none"), None, None).is_none());
        assert_eq!(by_name(&c, "b").unwrap().name, "B");
    }

    #[test]
    fn doctor_lines_show_name_link_and_repos_only() {
        let c = cfg(vec![
            p("Widgets", URL, &["acme/widgets"]),
            p("Bad", "http://x", &["a/b"]),
        ]);
        let l = doctor_lines(&c);
        assert_eq!(l[0], format!("Widgets  {URL}  repos: acme/widgets"));
        assert!(l[1].contains("INVALID url"));
    }

    #[test]
    fn pick_is_by_hint_then_a_single_repo_match() {
        let c = cfg(vec![
            p("Widgets", URL, &["acme/widgets"]),
            p("Gadgets", URL, &["acme/gadgets", "acme/shared"]),
            p("Other", URL, &["acme/shared"]),
        ]);
        let name = |h, r| pick(&c, h, r).map(|p| p.name.as_str());
        assert_eq!(name(Some("gadgets"), None), Some("Gadgets"));
        assert_eq!(name(None, Some("ACME/widgets")), Some("Widgets"));
        assert_eq!(name(None, Some("acme/shared")), None, "ambiguous");
        assert_eq!(name(None, Some("acme/none")), None);
        assert_eq!(name(None, None), None);
        assert_eq!(name(Some("nope"), Some("acme/widgets")), Some("Widgets"));
        assert_eq!(only_repo(&c.project[0]), Some("acme/widgets"));
        assert_eq!(only_repo(&c.project[1]), None);
        assert_eq!(tag_name(&tag_id("Widgets")), Some("Widgets"));
        assert_eq!(tag_name("pr:3"), None);
    }
}
