//! Session profiles: how a local Claude session starts, as one `*.md` file per profile in
//! [`dir`] (docs/design/tui/05-lanes.md L14). UI-free core.
//!
//! The name is the file stem (same rule as saved prompts). The body is the instructions,
//! handed to `claude --append-system-prompt` (never written into a repository). An optional
//! TOML front matter (between a first line `+++` and a closing `+++` line) holds `model`,
//! `permission_mode`, `allowed_tools`, `add_dirs` and `work_dir`. Unknown keys make that one
//! file an error; the rest still load. Plain files, so a synced config folder carries them.
use crate::local::PermissionMode;
use serde::{Deserialize, Serialize};
use std::io;
use std::path::{Path, PathBuf};

/// Largest profile file read or written.
const MAX_FILE_BYTES: usize = 64 * 1024;
/// Most profile files loaded from one directory.
const MAX_FILES: usize = 200;

/// Name of the example profile [`ensure_example`] writes.
pub const EXAMPLE: &str = "investigate";

const EXAMPLE_BODY: &str = "You are helping with an investigation, not a code change.\n\
\n\
- Read and search first; do not edit files unless asked.\n\
- Keep notes of what you checked and what you found.\n\
- End with a short summary: findings, open questions, next steps.\n";

/// One session profile.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct SessionProfile {
    pub name: String,
    /// The instructions (`--append-system-prompt`); empty: none.
    pub instructions: String,
    /// `--model` (`None`: Claude's default).
    pub model: Option<String>,
    /// `--permission-mode` (`None`: the account's).
    pub permission_mode: Option<PermissionMode>,
    /// `--allowedTools` rules.
    pub allowed_tools: Vec<String>,
    /// `--add-dir` folders (absolute or `~/…`).
    pub add_dirs: Vec<String>,
    /// Working folder (absolute or `~/…`); `None`: a fresh scratch folder per session.
    pub work_dir: Option<String>,
}

#[derive(Default, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
struct FrontMatter {
    #[serde(skip_serializing_if = "Option::is_none")]
    model: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    permission_mode: Option<PermissionMode>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    allowed_tools: Vec<String>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    add_dirs: Vec<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    work_dir: Option<String>,
}

/// The profiles folder under Neil's config folder (the one place that decides it).
pub fn dir(config_dir: &Path) -> PathBuf {
    config_dir.join("session-profiles")
}

/// Where profiled sessions without a working folder get a fresh one (`<data_dir>/scratch`).
/// A profiled session may run there (spawn and resume accept it as a work folder).
pub fn scratch_root(data_dir: &Path) -> PathBuf {
    data_dir.join("scratch")
}

/// Is `name` a valid profile name (`[a-z0-9][a-z0-9_-]{0,63}`)?
pub fn valid_name(name: &str) -> bool {
    crate::snippets::valid_name(name)
}

fn bad_name() -> io::Error {
    io::Error::new(
        io::ErrorKind::InvalidInput,
        "a profile name is 1-64 of a-z 0-9 _ - (starting with a letter or digit)",
    )
}

/// Parses one profile file's text.
pub fn parse(name: &str, text: &str) -> Result<SessionProfile, String> {
    let (fm, body) = match text.strip_prefix("+++\n") {
        Some(rest) => {
            let end = rest
                .find("\n+++")
                .map(|i| i + 1)
                .or_else(|| rest.starts_with("+++").then_some(0))
                .ok_or("front matter: no closing +++")?;
            let fm: FrontMatter =
                toml::from_str(&rest[..end]).map_err(|e| format!("front matter: {e}"))?;
            let after = &rest[end + 3..];
            (fm, after.strip_prefix('\n').unwrap_or(after))
        }
        None => (FrontMatter::default(), text),
    };
    let clean = |v: Vec<String>| -> Vec<String> {
        v.into_iter()
            .map(|s| s.trim().to_string())
            .filter(|s| !s.is_empty())
            .collect()
    };
    Ok(SessionProfile {
        name: name.into(),
        instructions: body.trim_end().to_string(),
        model: fm
            .model
            .map(|m| m.trim().to_string())
            .filter(|m| !m.is_empty()),
        permission_mode: fm.permission_mode,
        allowed_tools: clean(fm.allowed_tools),
        add_dirs: clean(fm.add_dirs),
        work_dir: fm
            .work_dir
            .map(|d| d.trim().to_string())
            .filter(|d| !d.is_empty()),
    })
}

/// The file text of `p` (front matter only when something is set).
pub fn render(p: &SessionProfile) -> String {
    let fm = FrontMatter {
        model: p.model.clone(),
        permission_mode: p.permission_mode,
        allowed_tools: p.allowed_tools.clone(),
        add_dirs: p.add_dirs.clone(),
        work_dir: p.work_dir.clone(),
    };
    let head = toml::to_string(&fm).unwrap_or_default();
    let mut s = String::new();
    if !head.trim().is_empty() {
        s.push_str("+++\n");
        s.push_str(&head);
        if !head.ends_with('\n') {
            s.push('\n');
        }
        s.push_str("+++\n");
    }
    s.push_str(p.instructions.trim_end());
    s.push('\n');
    s
}

/// Every profile in `dir`, by name. Missing folder: none. A bad file is an error line
/// (`name: why`) and the rest still load.
pub fn load_dir(dir: &Path) -> (Vec<SessionProfile>, Vec<String>) {
    let mut out = vec![];
    let mut errs = vec![];
    let Ok(rd) = std::fs::read_dir(dir) else {
        return (out, errs);
    };
    let mut files: Vec<PathBuf> = rd
        .filter_map(|e| e.ok().map(|e| e.path()))
        .filter(|p| p.extension().is_some_and(|x| x == "md"))
        .collect();
    files.sort();
    for p in files.into_iter().take(MAX_FILES) {
        let Some(name) = p.file_stem().and_then(|s| s.to_str()) else {
            continue;
        };
        if !valid_name(name) {
            continue;
        }
        match read(&p) {
            Ok(t) => match parse(name, &t) {
                Ok(x) => out.push(x),
                Err(e) => errs.push(format!("{name}: {e}")),
            },
            Err(e) => errs.push(format!("{name}: {e}")),
        }
    }
    (out, errs)
}

fn read(p: &Path) -> io::Result<String> {
    let m = std::fs::metadata(p)?;
    if m.len() as usize > MAX_FILE_BYTES {
        return Err(io::Error::other("file too large"));
    }
    std::fs::read_to_string(p)
}

/// The file of profile `name` in `dir`.
pub fn path(dir: &Path, name: &str) -> io::Result<PathBuf> {
    if !valid_name(name) {
        return Err(bad_name());
    }
    Ok(dir.join(format!("{name}.md")))
}

/// Writes profile `p` (replacing one of that name); creates the folder.
pub fn save(dir: &Path, p: &SessionProfile) -> io::Result<PathBuf> {
    let f = path(dir, &p.name)?;
    let text = render(p);
    if text.len() > MAX_FILE_BYTES {
        return Err(io::Error::other("profile too large"));
    }
    std::fs::create_dir_all(dir)?;
    std::fs::write(&f, text)?;
    Ok(f)
}

/// Creates an empty profile `name` (instructions to fill in); refuses an existing one.
pub fn create(dir: &Path, name: &str) -> io::Result<PathBuf> {
    let f = path(dir, name)?;
    if f.exists() {
        return Err(io::Error::new(
            io::ErrorKind::AlreadyExists,
            format!("profile {name} already exists"),
        ));
    }
    save(
        dir,
        &SessionProfile {
            name: name.into(),
            instructions: "Instructions for this kind of session.".into(),
            ..Default::default()
        },
    )
}

/// Renames profile `from` to `to`; refuses when `to` exists.
pub fn rename(dir: &Path, from: &str, to: &str) -> io::Result<()> {
    let (a, b) = (path(dir, from)?, path(dir, to)?);
    if b.exists() {
        return Err(io::Error::new(
            io::ErrorKind::AlreadyExists,
            format!("profile {to} already exists"),
        ));
    }
    std::fs::rename(a, b)
}

/// Deletes profile `name` (a missing file is fine).
pub fn remove(dir: &Path, name: &str) -> io::Result<()> {
    match std::fs::remove_file(path(dir, name)?) {
        Err(e) if e.kind() != io::ErrorKind::NotFound => Err(e),
        _ => Ok(()),
    }
}

/// Writes the [`EXAMPLE`] profile when `dir` holds no profile at all. Returns whether it did.
pub fn ensure_example(dir: &Path) -> io::Result<bool> {
    let any = std::fs::read_dir(dir).is_ok_and(|rd| {
        rd.filter_map(|e| e.ok())
            .any(|e| e.path().extension().is_some_and(|x| x == "md"))
    });
    if any {
        return Ok(false);
    }
    save(
        dir,
        &SessionProfile {
            name: EXAMPLE.into(),
            instructions: EXAMPLE_BODY.into(),
            permission_mode: Some(PermissionMode::Plan),
            ..Default::default()
        },
    )?;
    Ok(true)
}

/// `profiles` with those named in `recent` (most recent first) at the front.
pub fn by_recent(mut profiles: Vec<SessionProfile>, recent: &[String]) -> Vec<SessionProfile> {
    let rank = |n: &str| recent.iter().position(|r| r == n).unwrap_or(usize::MAX);
    profiles.sort_by(|a, b| rank(&a.name).cmp(&rank(&b.name)).then(a.name.cmp(&b.name)));
    profiles
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn round_trips_through_the_file() {
        let p = SessionProfile {
            name: "triage".into(),
            instructions: "Look at acme/widgets issues.\n\nBe brief.".into(),
            model: Some("sonnet".into()),
            permission_mode: Some(PermissionMode::Plan),
            allowed_tools: vec!["Read".into(), "Grep".into()],
            add_dirs: vec!["~/notes".into()],
            work_dir: Some("~/scratch".into()),
        };
        let t = render(&p);
        assert!(t.starts_with("+++\n"), "{t}");
        assert_eq!(parse("triage", &t).unwrap(), p);
    }

    #[test]
    fn plain_body_needs_no_front_matter() {
        let p = parse("x", "just text\n").unwrap();
        assert_eq!(p.instructions, "just text");
        assert_eq!(p.model, None);
        assert_eq!(render(&p), "just text\n");
    }

    #[test]
    fn unknown_key_is_an_error() {
        assert!(parse("x", "+++\nnope = 1\n+++\nbody").is_err());
        assert!(parse("x", "+++\nmodel = \"a\"\nbody").is_err());
    }

    #[test]
    fn example_only_when_none_exist() {
        let t = tempfile::tempdir().unwrap();
        let d = dir(t.path());
        assert!(ensure_example(&d).unwrap());
        assert!(!ensure_example(&d).unwrap());
        remove(&d, EXAMPLE).unwrap();
        create(&d, "mine").unwrap();
        assert!(!ensure_example(&d).unwrap());
        let (v, e) = load_dir(&d);
        assert!(e.is_empty());
        assert_eq!(v.len(), 1);
        assert_eq!(v[0].name, "mine");
    }

    #[test]
    fn create_rename_remove() {
        let t = tempfile::tempdir().unwrap();
        let d = t.path();
        create(d, "a").unwrap();
        assert!(create(d, "a").is_err());
        assert!(create(d, "Bad Name").is_err());
        create(d, "b").unwrap();
        assert!(rename(d, "a", "b").is_err());
        rename(d, "a", "c").unwrap();
        remove(d, "c").unwrap();
        remove(d, "c").unwrap();
        let names: Vec<String> = load_dir(d).0.into_iter().map(|p| p.name).collect();
        assert_eq!(names, ["b"]);
    }

    #[test]
    fn recent_ones_come_first() {
        let mk = |n: &str| SessionProfile {
            name: n.into(),
            ..Default::default()
        };
        let v = by_recent(vec![mk("a"), mk("b"), mk("c")], &["c".into(), "a".into()]);
        let n: Vec<&str> = v.iter().map(|p| p.name.as_str()).collect();
        assert_eq!(n, ["c", "a", "b"]);
    }
}
