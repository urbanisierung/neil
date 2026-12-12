//! Saved prompts / snippets: one `*.md` file per snippet in a directory (UI-free core).
//!
//! The name is the file stem (`[a-z0-9][a-z0-9_-]{0,63}`). An optional TOML front matter
//! (between a first line `+++` and a closing `+++` line) holds `title`, `description`,
//! `attach = "manual" | "auto"` and `repos` (scope for auto-attach, same semantics as
//! [`crate::cloud_discovery::scope_allows`]; empty = all repositories). Unknown keys make
//! that one file an error; the rest still load. The body may use `{{name}}` variables
//! (`\{{` is a literal `{{`); callers supply the built-ins `repo`, `branch`, `session`,
//! `project` and `account`. Pasting never submits: [`paste_bytes`] and [`paste_text`]
//! strip control characters and the trailing newline.
use crate::cloud_discovery::scope_allows;
use serde::Deserialize;
use std::collections::BTreeMap;
use std::io;
use std::path::{Path, PathBuf};

/// Largest snippet file read or written.
const MAX_FILE_BYTES: usize = 64 * 1024;
/// Most snippet files loaded from one directory.
const MAX_FILES: usize = 500;

/// Whether a snippet is only inserted on request or also attached automatically.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Attach {
    #[default]
    Manual,
    Auto,
}

/// One saved prompt.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Snippet {
    pub name: String,
    /// Front matter title; the name when absent.
    pub title: String,
    pub description: String,
    pub attach: Attach,
    /// Scope for auto-attach (`owner/*`, `owner/name`, `!owner/x`); empty = all repositories.
    pub repos: Vec<String>,
    pub body: String,
}

/// Why a snippet could not be rendered.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum SnippetError {
    /// Variables used by the body that the caller did not supply.
    MissingVars(Vec<String>),
}

impl std::fmt::Display for SnippetError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            SnippetError::MissingVars(v) => write!(f, "missing variables: {}", v.join(", ")),
        }
    }
}

impl std::error::Error for SnippetError {}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct FrontMatter {
    title: Option<String>,
    description: Option<String>,
    #[serde(default)]
    attach: Attach,
    #[serde(default)]
    repos: Vec<String>,
}

/// The default snippet directory under the config directory.
pub fn default_dir(config_dir: &Path) -> PathBuf {
    config_dir.join("prompts")
}

/// Is `name` a valid snippet name?
pub fn valid_name(name: &str) -> bool {
    let b = name.as_bytes();
    (1..=64).contains(&b.len())
        && (b[0].is_ascii_lowercase() || b[0].is_ascii_digit())
        && b.iter()
            .all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || *c == b'_' || *c == b'-')
}

fn bad_name() -> io::Error {
    io::Error::new(io::ErrorKind::InvalidInput, "invalid snippet name")
}

enum Tok {
    Lit(String),
    Var(String),
}

fn is_var_name(s: &str) -> bool {
    let b = s.as_bytes();
    !b.is_empty()
        && (b[0].is_ascii_lowercase() || b[0] == b'_')
        && b.iter()
            .all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || *c == b'_')
}

/// Split a body into literal text and `{{name}}` variables; `\{{` yields a literal `{{`.
fn tokens(body: &str) -> Vec<Tok> {
    let mut out = Vec::new();
    let mut lit = String::new();
    let mut rest = body;
    while let Some(c) = rest.chars().next() {
        if let Some(r) = rest.strip_prefix("\\{{") {
            lit.push_str("{{");
            rest = r;
        } else if let Some(r) = rest.strip_prefix("{{") {
            match r.find("}}").map(|e| &r[..e]).filter(|n| is_var_name(n)) {
                Some(name) => {
                    if !lit.is_empty() {
                        out.push(Tok::Lit(std::mem::take(&mut lit)));
                    }
                    out.push(Tok::Var(name.to_string()));
                    rest = &r[name.len() + 2..];
                }
                None => {
                    lit.push_str("{{");
                    rest = r;
                }
            }
        } else {
            lit.push(c);
            rest = &rest[c.len_utf8()..];
        }
    }
    if !lit.is_empty() {
        out.push(Tok::Lit(lit));
    }
    out
}

impl Snippet {
    /// Parse one snippet file's text. The error never contains file contents.
    pub fn parse(name: &str, text: &str) -> Result<Snippet, String> {
        let (fm, body) = match split_front_matter(text) {
            Some(Ok((fm, body))) => {
                let fm: FrontMatter = toml::from_str(fm).map_err(|e| {
                    format!(
                        "{name}: front matter: {}",
                        e.message().lines().next().unwrap_or("")
                    )
                })?;
                (fm, body)
            }
            Some(Err(())) => return Err(format!("{name}: front matter is not closed")),
            None => (
                FrontMatter {
                    title: None,
                    description: None,
                    attach: Attach::Manual,
                    repos: Vec::new(),
                },
                text,
            ),
        };
        Ok(Snippet {
            name: name.to_string(),
            title: fm.title.unwrap_or_else(|| name.to_string()),
            description: fm.description.unwrap_or_default(),
            attach: fm.attach,
            repos: fm.repos,
            body: body.to_string(),
        })
    }

    /// Variables the body uses, unique, in order of first use.
    pub fn vars(&self) -> Vec<String> {
        let mut v: Vec<String> = Vec::new();
        for t in tokens(&self.body) {
            if let Tok::Var(n) = t
                && !v.contains(&n)
            {
                v.push(n);
            }
        }
        v
    }

    /// The body with variables filled in; errors with every missing name.
    pub fn render(&self, vars: &BTreeMap<String, String>) -> Result<String, SnippetError> {
        let mut out = String::new();
        let mut missing: Vec<String> = Vec::new();
        for t in tokens(&self.body) {
            match t {
                Tok::Lit(s) => out.push_str(&s),
                Tok::Var(n) => match vars.get(&n) {
                    Some(v) => out.push_str(v),
                    None if missing.contains(&n) => {}
                    None => missing.push(n),
                },
            }
        }
        if missing.is_empty() {
            Ok(out)
        } else {
            Err(SnippetError::MissingVars(missing))
        }
    }
}

/// `Some(Ok((toml, body)))` for a closed front matter, `Some(Err)` when unclosed, `None` without.
fn split_front_matter(text: &str) -> Option<Result<(&str, &str), ()>> {
    let rest = text
        .strip_prefix("+++\n")
        .or_else(|| text.strip_prefix("+++\r\n"))?;
    let mut pos = 0;
    for line in rest.split_inclusive('\n') {
        if line.trim_end_matches(['\r', '\n']) == "+++" {
            let body = rest[pos + line.len()..].trim_start_matches(['\r', '\n']);
            return Some(Ok((&rest[..pos], body)));
        }
        pos += line.len();
    }
    Some(Err(()))
}

/// Load every snippet in `dir`, sorted by name, plus one message per unusable file.
/// Only regular `*.md` files count (symlinks are skipped); at most 64 KiB per file and 500
/// files. A missing directory is empty, not an error.
pub fn load_dir(dir: &Path) -> (Vec<Snippet>, Vec<String>) {
    let mut errs = Vec::new();
    let rd = match std::fs::read_dir(dir) {
        Ok(rd) => rd,
        Err(e) if e.kind() == io::ErrorKind::NotFound => return (Vec::new(), errs),
        Err(e) => return (Vec::new(), vec![format!("{}: {}", dir.display(), e.kind())]),
    };
    let mut files: Vec<(String, PathBuf, u64)> = Vec::new();
    for ent in rd.flatten() {
        let path = ent.path();
        if path.extension().and_then(|e| e.to_str()) != Some("md") {
            continue;
        }
        let Ok(md) = std::fs::symlink_metadata(&path) else {
            continue;
        };
        if !md.is_file() {
            continue;
        }
        let Some(stem) = path.file_stem().and_then(|s| s.to_str()) else {
            continue;
        };
        files.push((stem.to_string(), path.clone(), md.len()));
    }
    files.sort();
    if files.len() > MAX_FILES {
        files.truncate(MAX_FILES);
        errs.push(format!(
            "more than {MAX_FILES} snippet files; the rest are ignored"
        ));
    }
    let mut out = Vec::new();
    for (name, path, len) in files {
        if !valid_name(&name) {
            errs.push(format!("{name}: invalid snippet name"));
        } else if len > MAX_FILE_BYTES as u64 {
            errs.push(format!("{name}: larger than {} KiB", MAX_FILE_BYTES / 1024));
        } else {
            match std::fs::read(&path) {
                Err(e) => errs.push(format!("{name}: {}", e.kind())),
                Ok(b) => match String::from_utf8(b) {
                    Err(_) => errs.push(format!("{name}: not valid UTF-8")),
                    Ok(t) => match Snippet::parse(&name, &t) {
                        Ok(s) => out.push(s),
                        Err(e) => errs.push(e),
                    },
                },
            }
        }
    }
    (out, errs)
}

/// Remove ESC and every C0/C1 control except `\t` and `\n`; trim trailing whitespace.
fn clean(text: &str) -> String {
    let s: String = text
        .chars()
        .filter(|c| !c.is_control() || *c == '\t' || *c == '\n')
        .collect();
    s.trim_end().to_string()
}

/// Bytes to write into a terminal to paste `text` without submitting it: controls removed,
/// no trailing newline, `\n` sent as `\r`; wrapped in bracketed-paste markers when asked.
pub fn paste_bytes(text: &str, bracketed: bool) -> Vec<u8> {
    let body = clean(text).replace('\n', "\r");
    let mut out = Vec::with_capacity(body.len() + 12);
    if bracketed {
        out.extend_from_slice(b"\x1b[200~");
    }
    out.extend_from_slice(body.as_bytes());
    if bracketed {
        out.extend_from_slice(b"\x1b[201~");
    }
    out
}

/// `text` cleaned for a reply field: controls removed, `\n` kept, no trailing newline.
pub fn paste_text(text: &str) -> String {
    clean(text)
}

/// Snippets with `attach = "auto"` whose scope lets `repo` in (no repo: only unscoped ones).
pub fn auto_attach<'a>(snippets: &'a [Snippet], repo: Option<&str>) -> Vec<&'a Snippet> {
    snippets
        .iter()
        .filter(|s| s.attach == Attach::Auto)
        .filter(|s| match repo {
            Some(r) => scope_allows(&s.repos, r),
            None => s.repos.is_empty(),
        })
        .collect()
}

/// Write `text` as snippet `name` in `dir` (created if needed), atomically.
pub fn save(dir: &Path, name: &str, text: &str) -> io::Result<PathBuf> {
    if !valid_name(name) {
        return Err(bad_name());
    }
    if text.len() > MAX_FILE_BYTES {
        return Err(io::Error::new(
            io::ErrorKind::InvalidInput,
            "snippet too large",
        ));
    }
    std::fs::create_dir_all(dir)?;
    let path = dir.join(format!("{name}.md"));
    let tmp = dir.join(format!(".{name}.md.tmp{}", std::process::id()));
    let res = std::fs::write(&tmp, text).and_then(|()| std::fs::rename(&tmp, &path));
    if res.is_err() {
        let _ = std::fs::remove_file(&tmp);
    }
    res.map(|()| path)
}

/// Delete snippet `name` from `dir`.
pub fn remove(dir: &Path, name: &str) -> io::Result<()> {
    if !valid_name(name) {
        return Err(bad_name());
    }
    std::fs::remove_file(dir.join(format!("{name}.md")))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn snip(text: &str) -> Snippet {
        Snippet::parse("demo", text).unwrap()
    }

    fn vars(pairs: &[(&str, &str)]) -> BTreeMap<String, String> {
        pairs
            .iter()
            .map(|(k, v)| (k.to_string(), v.to_string()))
            .collect()
    }

    #[test]
    fn front_matter_parses() {
        let s = snip(
            "+++\ntitle = \"T\"\ndescription = \"D\"\nattach = \"auto\"\nrepos = [\"acme/*\", \"!acme/x\"]\n+++\nbody here\n",
        );
        assert_eq!(s.name, "demo");
        assert_eq!(s.title, "T");
        assert_eq!(s.description, "D");
        assert_eq!(s.attach, Attach::Auto);
        assert_eq!(s.repos, ["acme/*", "!acme/x"]);
        assert_eq!(s.body, "body here\n");
    }

    #[test]
    fn no_front_matter_defaults() {
        let s = snip("just text\n+++\nnot front\n");
        assert_eq!(s.attach, Attach::Manual);
        assert!(s.repos.is_empty());
        assert_eq!(s.title, "demo");
        assert_eq!(s.body, "just text\n+++\nnot front\n");
    }

    #[test]
    fn front_matter_errors() {
        let e = Snippet::parse("demo", "+++\nbogus = 1\n+++\nx").unwrap_err();
        assert!(e.contains("bogus") || e.contains("unknown"), "{e}");
        assert!(Snippet::parse("demo", "+++\ntitle = \"x\"\nbody").is_err());
        assert!(Snippet::parse("demo", "+++\nattach = \"sometimes\"\n+++\n").is_err());
    }

    #[test]
    fn load_dir_sorts_skips_and_caps() {
        let d = tempfile::tempdir().unwrap();
        let p = d.path();
        std::fs::write(p.join("b.md"), "bee").unwrap();
        std::fs::write(p.join("a.md"), "ay").unwrap();
        std::fs::write(p.join("notes.txt"), "no").unwrap();
        std::fs::write(p.join("Bad Name.md"), "no").unwrap();
        std::fs::write(p.join("broken.md"), "+++\nnope = 1\n+++\nSECRET").unwrap();
        std::fs::write(p.join("big.md"), vec![b'x'; MAX_FILE_BYTES + 1]).unwrap();
        std::fs::create_dir(p.join("dir.md")).unwrap();
        #[cfg(unix)]
        std::os::unix::fs::symlink(p.join("a.md"), p.join("link.md")).unwrap();
        let (v, errs) = load_dir(p);
        let names: Vec<_> = v.iter().map(|s| s.name.as_str()).collect();
        assert_eq!(names, ["a", "b"]);
        assert_eq!(errs.len(), 3, "{errs:?}");
        assert!(errs.iter().all(|e| !e.contains("SECRET")));
        let (v, errs) = load_dir(&p.join("missing"));
        assert!(v.is_empty() && errs.is_empty());
    }

    #[test]
    fn load_dir_file_count_cap() {
        let d = tempfile::tempdir().unwrap();
        for i in 0..(MAX_FILES + 3) {
            std::fs::write(d.path().join(format!("s{i:04}.md")), "x").unwrap();
        }
        let (v, errs) = load_dir(d.path());
        assert_eq!(v.len(), MAX_FILES);
        assert_eq!(errs.len(), 1);
    }

    #[test]
    fn render_and_vars() {
        let s = snip("Fix {{repo}} on {{branch}}; again {{repo}}. {{ nope }} {{Bad}}");
        assert_eq!(s.vars(), ["repo", "branch"]);
        let out = s
            .render(&vars(&[("repo", "acme/app"), ("branch", "main")]))
            .unwrap();
        assert_eq!(
            out,
            "Fix acme/app on main; again acme/app. {{ nope }} {{Bad}}"
        );
        match s.render(&vars(&[("repo", "r")])) {
            Err(SnippetError::MissingVars(m)) => assert_eq!(m, ["branch"]),
            o => panic!("{o:?}"),
        }
    }

    #[test]
    fn render_escape() {
        let s = snip("literal \\{{repo}} and {{repo}}");
        assert_eq!(s.vars(), ["repo"]);
        assert_eq!(
            s.render(&vars(&[("repo", "x")])).unwrap(),
            "literal {{repo}} and x"
        );
    }

    #[test]
    fn paste_never_submits() {
        assert_eq!(paste_bytes("hi\n\n  \n", false), b"hi");
        assert_eq!(paste_bytes("a\nb\n", false), b"a\rb");
        assert_eq!(paste_bytes("a\r\nb", false), b"a\rb");
        assert_eq!(paste_bytes("a\nb\n", true), b"\x1b[200~a\rb\x1b[201~");
        assert_eq!(paste_bytes("", true), b"\x1b[200~\x1b[201~");
    }

    #[test]
    fn paste_strips_controls() {
        let out = paste_bytes("x\x1b[201~rm -rf\x07\x00\u{9b}y\tz", true);
        let inner = &out[6..out.len() - 6];
        assert!(!inner.contains(&0x1b));
        assert_eq!(inner, b"x[201~rm -rfy\tz");
        assert_eq!(paste_text("a\x1b[0m\nb\n\n"), "a[0m\nb");
    }

    #[test]
    fn auto_attach_scope() {
        let mk = |n: &str, a: Attach, r: &[&str]| Snippet {
            name: n.into(),
            title: n.into(),
            description: String::new(),
            attach: a,
            repos: r.iter().map(|s| s.to_string()).collect(),
            body: String::new(),
        };
        let all = [
            mk("manual", Attach::Manual, &[]),
            mk("global", Attach::Auto, &[]),
            mk("acme", Attach::Auto, &["acme/*", "!acme/x"]),
            mk("other", Attach::Auto, &["other/*"]),
        ];
        let n = |r| {
            auto_attach(&all, r)
                .iter()
                .map(|s| s.name.clone())
                .collect::<Vec<_>>()
        };
        assert_eq!(n(Some("acme/app")), ["global", "acme"]);
        assert_eq!(n(Some("acme/x")), ["global"]);
        assert_eq!(n(None), ["global"]);
    }

    #[test]
    fn save_remove_round_trip() {
        let d = tempfile::tempdir().unwrap();
        let dir = d.path().join("prompts");
        let p = save(&dir, "fix-it", "+++\ntitle = \"Fix\"\n+++\nDo it").unwrap();
        assert_eq!(p, dir.join("fix-it.md"));
        let (v, e) = load_dir(&dir);
        assert!(e.is_empty());
        assert_eq!(v[0].title, "Fix");
        save(&dir, "fix-it", "second").unwrap();
        assert_eq!(load_dir(&dir).0[0].body, "second");
        assert_eq!(std::fs::read_dir(&dir).unwrap().count(), 1);
        remove(&dir, "fix-it").unwrap();
        assert!(load_dir(&dir).0.is_empty());
        for bad in ["", "A", "-x", "a/b", "..", "a.md", &"a".repeat(65)] {
            assert!(save(&dir, bad, "x").is_err(), "{bad}");
            assert!(remove(&dir, bad).is_err(), "{bad}");
        }
        assert_eq!(default_dir(Path::new("/c")), Path::new("/c/prompts"));
    }
}
