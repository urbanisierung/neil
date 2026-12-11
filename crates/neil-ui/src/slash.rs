//! Claude slash commands: the built-in list and the project / user commands and skills found
//! on disk. Pure and `std::fs` only. Only the front matter of `.md` files under
//! `.claude/commands` and `.claude/skills/*/SKILL.md` is read (at most 4 KiB per file, 300
//! entries); never settings, credentials or any other file.
use std::{
    collections::HashSet,
    fs,
    io::Read,
    path::{Path, PathBuf},
};

/// Most entries discovered from disk.
pub const MAX_ENTRIES: usize = 300;
/// Most bytes read of one file.
pub const MAX_READ: u64 = 4096;
/// Deepest sub-folder of `commands/` that is scanned.
pub const MAX_DEPTH: usize = 3;
const MAX_DESC: usize = 120;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Source {
    Builtin,
    Project,
    User,
    ProjectSkill,
    UserSkill,
}

impl Source {
    pub fn label(self) -> &'static str {
        match self {
            Source::Builtin => "built-in",
            Source::Project => "project",
            Source::User => "user",
            Source::ProjectSkill => "project skill",
            Source::UserSkill => "user skill",
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SlashCmd {
    /// Without the leading `/`; `dir:name` for a command in a sub-folder.
    pub name: String,
    pub description: String,
    pub arg_hint: Option<String>,
    pub source: Source,
    /// Confirmation text when the command cannot be undone from here.
    pub danger: Option<&'static str>,
    /// The command opens an interactive menu in the terminal.
    pub menu: bool,
}

impl SlashCmd {
    /// The line sent for it (no arguments).
    pub fn line(&self) -> String {
        format!("/{}", self.name)
    }
    /// Whether it takes arguments (the prompt opens, filled with `/name `).
    pub fn takes_args(&self) -> bool {
        self.arg_hint.is_some()
    }
    /// Second column text of a palette item.
    pub fn detail(&self) -> String {
        let mut d = format!("claude · {}", self.source.label());
        if !self.description.is_empty() {
            d.push_str(" · ");
            d.push_str(&self.description);
        }
        if self.menu {
            d.push_str(" · opens a menu in the terminal");
        }
        d
    }
}

/// Confirmation text of a command that cannot be undone, by name (aliases included).
pub fn danger_of(name: &str) -> Option<&'static str> {
    match name {
        "clear" | "reset" | "new" => {
            Some("Clears the conversation: the context of this session is lost.")
        }
        "exit" | "quit" => Some("Ends the Claude session in the terminal."),
        "logout" => Some("Signs Claude out on this machine."),
        "rewind" => Some("Rewinds the conversation (and optionally the code) to an earlier point."),
        _ => None,
    }
}

const MENUS: &[&str] = &[
    "model",
    "config",
    "agents",
    "mcp",
    "permissions",
    "hooks",
    "resume",
    "rewind",
    "memory",
    "export",
    "login",
    "logout",
    "status",
];

fn b(name: &str, desc: &str, arg: Option<&str>) -> SlashCmd {
    SlashCmd {
        name: name.into(),
        description: desc.into(),
        arg_hint: arg.map(Into::into),
        source: Source::Builtin,
        danger: danger_of(name),
        menu: MENUS.contains(&name),
    }
}

pub fn builtins() -> Vec<SlashCmd> {
    vec![
        b(
            "compact",
            "Summarize the conversation to free context",
            Some("[instructions]"),
        ),
        b("clear", "Start over with an empty conversation", None),
        b("cost", "Show token usage and cost of this session", None),
        b("context", "Show what fills the context window", None),
        b("review", "Review a pull request", Some("[pr]")),
        b("init", "Create a CLAUDE.md for this repository", None),
        b("memory", "Edit the memory files (CLAUDE.md)", None),
        b("model", "Choose the model", None),
        b("config", "Open the settings", None),
        b("agents", "Manage sub-agents", None),
        b("mcp", "Manage MCP servers", None),
        b("permissions", "Manage tool permissions", None),
        b("hooks", "Manage hooks", None),
        b("resume", "Resume an earlier conversation", None),
        b(
            "rewind",
            "Rewind the conversation to an earlier point",
            None,
        ),
        b("export", "Export the conversation", None),
        b("status", "Show version, model and account status", None),
        b("help", "Show the help and the command list", None),
        b("usage", "Show plan usage and limits", None),
        b("todos", "Show the current to-do list", None),
        b("add-dir", "Add a working directory", Some("<path>")),
        b(
            "pr-comments",
            "Show the comments of a pull request",
            Some("[pr]"),
        ),
        b(
            "security-review",
            "Review the pending changes for security issues",
            None,
        ),
        b("doctor", "Check the installation", None),
        b("exit", "Leave Claude Code", None),
        b("logout", "Sign out of Claude", None),
    ]
}

/// Front matter fields `(description, argument-hint, name)` of a Markdown file. Only a block
/// opened by a `---` first line and closed by a second `---` is read; values may be quoted.
pub fn parse_frontmatter(text: &str) -> (Option<String>, Option<String>, Option<String>) {
    let mut lines = text.lines();
    if lines.next().map(str::trim) != Some("---") {
        return (None, None, None);
    }
    let (mut desc, mut hint, mut name) = (None, None, None);
    for l in lines {
        if l.trim() == "---" {
            break;
        }
        let Some((k, v)) = l.split_once(':') else {
            continue;
        };
        let v = clean(v.trim().trim_matches(|c| c == '"' || c == '\''));
        if v.is_empty() {
            continue;
        }
        match k.trim() {
            "description" => desc = Some(v),
            "argument-hint" | "argument_hint" => hint = Some(v),
            "name" => name = Some(v),
            _ => {}
        }
    }
    (desc, hint, name)
}

/// Control characters out, whitespace collapsed, at most 120 characters.
fn clean(s: &str) -> String {
    let s: String = s
        .chars()
        .map(|c| if c.is_control() { ' ' } else { c })
        .collect();
    let s = s.split_whitespace().collect::<Vec<_>>().join(" ");
    if s.chars().count() > MAX_DESC {
        let mut t: String = s.chars().take(MAX_DESC - 1).collect();
        t.push('…');
        t
    } else {
        s
    }
}

/// A name is safe to type after `/`: no whitespace or control characters.
fn name_ok(n: &str) -> bool {
    !n.is_empty() && n.chars().all(|c| !c.is_whitespace() && !c.is_control())
}

fn read_head(p: &Path) -> Option<String> {
    let f = fs::File::open(p).ok()?;
    let mut buf = Vec::new();
    f.take(MAX_READ).read_to_end(&mut buf).ok()?;
    Some(String::from_utf8_lossy(&buf).into_owned())
}

fn entry(name: String, text: &str, source: Source, fallback_name: bool) -> Option<SlashCmd> {
    let (desc, hint, fm_name) = parse_frontmatter(text);
    let name = if fallback_name {
        fm_name.filter(|n| name_ok(n)).unwrap_or(name)
    } else {
        name
    };
    name_ok(&name).then(|| SlashCmd {
        danger: None,
        menu: false,
        description: desc.unwrap_or_default(),
        arg_hint: hint,
        name,
        source,
    })
}

fn scan_commands(dir: &Path, prefix: &str, depth: usize, src: Source, out: &mut Vec<SlashCmd>) {
    let Ok(rd) = fs::read_dir(dir) else { return };
    let mut items: Vec<_> = rd.flatten().collect();
    neil_core::sort::by_key(&mut *items, |e| e.file_name());
    for e in items {
        if out.len() >= MAX_ENTRIES {
            return;
        }
        let name = e.file_name().to_string_lossy().into_owned();
        // `file_type` does not follow symbolic links: a link is skipped, not read.
        let Ok(ft) = e.file_type() else { continue };
        if ft.is_dir() && depth < MAX_DEPTH {
            let p = format!("{prefix}{name}:");
            scan_commands(&e.path(), &p, depth + 1, src, out);
        } else if ft.is_file()
            && let Some(stem) = name.strip_suffix(".md")
            && let Some(text) = read_head(&e.path())
            && let Some(c) = entry(format!("{prefix}{stem}"), &text, src, false)
        {
            out.push(c);
        }
    }
}

fn scan_skills(dir: &Path, src: Source, out: &mut Vec<SlashCmd>) {
    let Ok(rd) = fs::read_dir(dir) else { return };
    let mut items: Vec<_> = rd.flatten().collect();
    neil_core::sort::by_key(&mut *items, |e| e.file_name());
    for e in items {
        if out.len() >= MAX_ENTRIES {
            return;
        }
        if !e.file_type().is_ok_and(|t| t.is_dir()) {
            continue;
        }
        let md = e.path().join("SKILL.md");
        if !md.symlink_metadata().is_ok_and(|m| m.is_file()) {
            continue;
        }
        if let Some(text) = read_head(&md)
            && let Some(c) = entry(
                e.file_name().to_string_lossy().into_owned(),
                &text,
                src,
                true,
            )
        {
            out.push(c);
        }
    }
}

/// Built-ins, then project commands and skills, then user ones. A project entry shadows a
/// user entry (and a built-in) of the same name.
pub fn discover(work_dir: Option<&Path>, home: Option<&Path>) -> Vec<SlashCmd> {
    let mut found: Vec<SlashCmd> = vec![];
    let mut scan = |root: Option<&Path>, cmds: Source, skills: Source| {
        let Some(root) = root else { return };
        let mut v = vec![];
        scan_commands(&root.join(".claude/commands"), "", 1, cmds, &mut v);
        scan_skills(&root.join(".claude/skills"), skills, &mut v);
        found.extend(v);
    };
    scan(work_dir, Source::Project, Source::ProjectSkill);
    // The same folder twice (work dir = home) is read once.
    if work_dir != home {
        scan(home, Source::User, Source::UserSkill);
    }
    let mut seen: HashSet<String> = HashSet::new();
    let mut out = vec![];
    for c in found {
        if seen.insert(c.name.clone()) && out.len() < MAX_ENTRIES {
            out.push(c);
        }
    }
    // Built-ins are listed first; an on-disk command of the same name replaces its entry.
    let mut all: Vec<SlashCmd> = builtins()
        .into_iter()
        .filter(|c| !seen.contains(&c.name))
        .collect();
    all.extend(out);
    all
}

/// `~` and `~/x` of a session's directory, with `home` for the tilde.
pub fn expand_home(p: &str, home: Option<&Path>) -> Option<PathBuf> {
    match p.strip_prefix('~') {
        Some("") => home.map(Path::to_path_buf),
        Some(rest) if rest.starts_with('/') => home.map(|h| h.join(rest.trim_start_matches('/'))),
        Some(_) => None,
        None => Some(PathBuf::from(p)),
    }
}

/// One command by name in a list.
pub fn find<'a>(list: &'a [SlashCmd], name: &str) -> Option<&'a SlashCmd> {
    list.iter().find(|c| c.name == name)
}

/// The home folder of this user, from the environment.
pub fn home_dir() -> Option<PathBuf> {
    std::env::var_os("HOME")
        .filter(|h| !h.is_empty())
        .map(PathBuf::from)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn tmp(tag: &str) -> PathBuf {
        let p = std::env::temp_dir().join(format!("neil-slash-{tag}-{}", std::process::id()));
        let _ = fs::remove_dir_all(&p);
        fs::create_dir_all(&p).unwrap();
        p
    }
    fn write(p: &Path, text: &str) {
        fs::create_dir_all(p.parent().unwrap()).unwrap();
        fs::write(p, text).unwrap();
    }

    #[test]
    fn frontmatter_fields() {
        let t = "---\ndescription: \"Fix it\"\nargument-hint: [issue]\nname: x\n---\nbody: no";
        assert_eq!(
            parse_frontmatter(t),
            (
                Some("Fix it".into()),
                Some("[issue]".into()),
                Some("x".into())
            )
        );
        assert_eq!(parse_frontmatter("no front\n---\n"), (None, None, None));
        assert_eq!(
            parse_frontmatter("---\ndescription: a\x1b[31mb\n"),
            (Some("a [31mb".into()), None, None)
        );
    }

    #[test]
    fn description_is_trimmed() {
        let long = "x".repeat(300);
        let (d, _, _) = parse_frontmatter(&format!("---\ndescription: {long}\n---\n"));
        assert_eq!(d.unwrap().chars().count(), MAX_DESC);
    }

    #[test]
    fn builtins_flags() {
        let b = builtins();
        assert!(find(&b, "compact").unwrap().takes_args());
        assert!(find(&b, "clear").unwrap().danger.is_some());
        assert!(find(&b, "model").unwrap().menu);
        assert!(
            find(&b, "model")
                .unwrap()
                .detail()
                .contains("opens a menu in the terminal")
        );
        assert!(find(&b, "cost").unwrap().danger.is_none());
        assert!(danger_of("reset").is_some() && danger_of("quit").is_some());
    }

    #[test]
    fn discovers_commands_and_skills_and_shadows() {
        let proj = tmp("proj");
        let home = tmp("home");
        write(
            &proj.join(".claude/commands/fix.md"),
            "---\ndescription: P fix\nargument-hint: <n>\n---\n",
        );
        write(
            &proj.join(".claude/commands/git/sync.md"),
            "no front matter",
        );
        write(
            &proj.join(".claude/skills/deploy/SKILL.md"),
            "---\nname: deploy\ndescription: Ship\n---\n",
        );
        write(
            &home.join(".claude/commands/fix.md"),
            "---\ndescription: U fix\n---\n",
        );
        write(
            &home.join(".claude/commands/mine.md"),
            "---\ndescription: Mine\n---\n",
        );
        write(&home.join(".claude/settings.json"), "{\"secret\": 1}");
        write(&proj.join(".claude/commands/a/b/c/d/deep.md"), "x");
        let v = discover(Some(&proj), Some(&home));
        let fix = find(&v, "fix").unwrap();
        assert_eq!(
            (fix.source, fix.description.as_str()),
            (Source::Project, "P fix")
        );
        assert_eq!(fix.arg_hint.as_deref(), Some("<n>"));
        assert!(find(&v, "git:sync").is_some());
        assert_eq!(find(&v, "deploy").unwrap().source, Source::ProjectSkill);
        assert_eq!(find(&v, "mine").unwrap().source, Source::User);
        assert!(find(&v, "a:b:c:deep").is_none() && find(&v, "a:b:c:d:deep").is_none());
        assert!(find(&v, "compact").is_some());
        assert_eq!(v.iter().filter(|c| c.name == "fix").count(), 1);
        let _ = fs::remove_dir_all(&proj);
        let _ = fs::remove_dir_all(&home);
    }

    #[test]
    fn caps_entries_and_reads_little() {
        let p = tmp("cap");
        for i in 0..350 {
            write(
                &p.join(format!(".claude/commands/c{i:03}.md")),
                "---\ndescription: d\n---\n",
            );
        }
        let big = format!("---\ndescription: ok\n{}", "z".repeat(100_000));
        write(&p.join(".claude/commands/big.md"), &big);
        let v = discover(Some(&p), None);
        assert!(v.iter().filter(|c| c.source == Source::Project).count() <= MAX_ENTRIES);
        let _ = fs::remove_dir_all(&p);
    }

    #[test]
    fn home_expansion() {
        let h = PathBuf::from("/h");
        assert_eq!(expand_home("~/x", Some(&h)), Some(PathBuf::from("/h/x")));
        assert_eq!(expand_home("~", Some(&h)), Some(h.clone()));
        assert_eq!(expand_home("/a", None), Some(PathBuf::from("/a")));
        assert_eq!(expand_home("~bob", Some(&h)), None);
    }
}
