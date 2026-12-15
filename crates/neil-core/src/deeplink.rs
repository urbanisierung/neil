//! Deep links: `neil://session/<id>`, `neil://pr/<owner>/<repo>/<number>`, `neil://view/<name>`,
//! `neil://project/<id>` (each optionally `?instance=NAME`), and the inbox a running instance reads them from.
//!
//! A link only says WHAT TO SHOW. Parsing accepts nothing that could start, stop, send or
//! delete: the opener (`neil open`, a browser handing over a `neil://` URL, a notification)
//! never makes the app do more than select a session, or show a view filtered to a PR.
//! Anything else is refused with a reason. A link names an instance, never a data dir; the
//! data dir comes from the instance name, so a link cannot make a second instance start on
//! data that is in use (the lock still decides, see `neil open`).
use std::{
    fmt, fs, io,
    path::{Path, PathBuf},
};

pub const SCHEME: &str = "neil://";
/// Views a link may name (the config names of `registry::ViewId`).
pub const VIEWS: [&str; 6] = ["sessions", "prs", "feed", "ledger", "diary", "settings"];
/// A request older than this is dropped unread (nobody is waiting for it any more).
pub const MAX_AGE_SECS: u64 = 300;
/// Longest link accepted.
pub const MAX_LEN: usize = 300;

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Target {
    /// A session id, or the unique prefix of one (hex and `-`).
    Session(String),
    Pr {
        repo: String,
        number: u64,
    },
    View(String),
    /// A project page, by project id.
    Project(i64),
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Link {
    pub instance: Option<String>,
    pub target: Target,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct LinkError(pub String);

impl fmt::Display for LinkError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.0)
    }
}
impl std::error::Error for LinkError {}

fn err<T>(m: impl Into<String>) -> Result<T, LinkError> {
    Err(LinkError(m.into()))
}

fn name_ok(s: &str) -> bool {
    !s.is_empty()
        && s.len() <= 100
        && s.bytes()
            .all(|c| c.is_ascii_alphanumeric() || matches!(c, b'-' | b'_' | b'.'))
        && s != "."
        && s != ".."
}

impl Link {
    /// Parse a `neil://` URL, a GitHub pull request URL, or a bare session id.
    pub fn parse(input: &str) -> Result<Link, LinkError> {
        let s = input.trim();
        if s.is_empty() || s.len() > MAX_LEN || s.chars().any(char::is_control) {
            return err("not a Neil link");
        }
        if let Some(rest) = s.strip_prefix(SCHEME) {
            return Self::parse_neil(rest);
        }
        if let Some(rest) = s
            .strip_prefix("https://github.com/")
            .or_else(|| s.strip_prefix("http://github.com/"))
        {
            let p: Vec<&str> = rest
                .split(['?', '#'])
                .next()
                .unwrap_or("")
                .split('/')
                .collect();
            if let [o, r, "pull", n, ..] = p.as_slice()
                && name_ok(o)
                && name_ok(r)
                && let Ok(number) = n.parse::<u64>()
            {
                return Ok(Link {
                    instance: None,
                    target: Target::Pr {
                        repo: format!("{o}/{r}"),
                        number,
                    },
                });
            }
            return err(
                "only pull request links (github.com/<owner>/<repo>/pull/<n>) are understood",
            );
        }
        if session_ok(s) {
            return Ok(Link {
                instance: None,
                target: Target::Session(s.to_ascii_lowercase()),
            });
        }
        err(
            "not a Neil link: use neil://session/<id>, neil://pr/<owner>/<repo>/<n>, neil://view/<name>, neil://project/<id>, a pull request URL or a session id",
        )
    }

    fn parse_neil(rest: &str) -> Result<Link, LinkError> {
        let (path, query) = rest.split_once('?').unwrap_or((rest, ""));
        let path = path.trim_end_matches('/');
        let mut instance = None;
        for kv in query.split('&').filter(|k| !k.is_empty()) {
            match kv.split_once('=') {
                Some(("instance", n)) => {
                    if !crate::config::valid_instance_name(n) {
                        return err(format!("invalid instance name {n:?}"));
                    }
                    instance = Some(n.to_string());
                }
                _ => {
                    return err(format!(
                        "unknown link parameter {:?}",
                        kv.split('=').next().unwrap_or("")
                    ));
                }
            }
        }
        let p: Vec<&str> = path.split('/').collect();
        let target = match p.as_slice() {
            ["session", id] if session_ok(id) => Target::Session(id.to_ascii_lowercase()),
            ["pr", o, r, n] if name_ok(o) && name_ok(r) => match n.parse::<u64>() {
                Ok(number) if number > 0 => Target::Pr {
                    repo: format!("{o}/{r}"),
                    number,
                },
                _ => return err("a pull request number is a positive integer"),
            },
            ["view", v] if VIEWS.contains(v) => Target::View((*v).to_string()),
            ["project", id] => match id.parse::<i64>() {
                Ok(n) if n > 0 && !id.starts_with('+') => Target::Project(n),
                _ => return err("a project id is a positive integer"),
            },
            ["session", _] => {
                return err("a session id is hex digits and `-` (8 to 64 characters)");
            }
            _ => {
                return err(
                    "unknown link: only session/<id>, pr/<owner>/<repo>/<n>, view/<name> and project/<id> open",
                );
            }
        };
        Ok(Link { instance, target })
    }

    /// The canonical `neil://` URL.
    pub fn url(&self) -> String {
        let body = match &self.target {
            Target::Session(id) => format!("session/{id}"),
            Target::Pr { repo, number } => format!("pr/{repo}/{number}"),
            Target::View(v) => format!("view/{v}"),
            Target::Project(id) => format!("project/{id}"),
        };
        match &self.instance {
            Some(n) => format!("{SCHEME}{body}?instance={n}"),
            None => format!("{SCHEME}{body}"),
        }
    }

    /// The same link for instance `name` (a link made inside a named instance names it).
    pub fn for_instance(mut self, name: Option<&str>) -> Link {
        self.instance = name.map(str::to_string);
        self
    }
}

fn session_ok(s: &str) -> bool {
    (8..=64).contains(&s.len()) && s.bytes().all(|c| c.is_ascii_hexdigit() || c == b'-')
}

/// Where requests for the instance whose data dir is `data_dir` wait.
pub fn inbox_dir(data_dir: &Path) -> PathBuf {
    data_dir.join("open-requests")
}

/// Leave `link` for the instance that owns `data_dir` (atomic: tmp file, then rename).
pub fn post(data_dir: &Path, link: &Link, now: u64) -> io::Result<PathBuf> {
    let dir = inbox_dir(data_dir);
    fs::create_dir_all(&dir)?;
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        fs::set_permissions(&dir, fs::Permissions::from_mode(0o700))?;
    }
    let stem = format!("{now}-{}-{}", std::process::id(), nonce());
    let (tmp, done) = (
        dir.join(format!("{stem}.tmp")),
        dir.join(format!("{stem}.link")),
    );
    fs::write(&tmp, link.url())?;
    fs::rename(&tmp, &done)?;
    Ok(done)
}

fn nonce() -> u64 {
    use std::sync::atomic::{AtomicU64, Ordering::Relaxed};
    static N: AtomicU64 = AtomicU64::new(0);
    N.fetch_add(1, Relaxed)
}

/// Take the waiting requests, oldest first (each file is deleted whatever it held). Files
/// older than [`MAX_AGE_SECS`], oversized files and unparsable ones are dropped; at most 16
/// are returned per call. `now` is Unix seconds. A missing inbox is no requests.
pub fn take(data_dir: &Path, now: u64) -> Vec<Link> {
    let Ok(rd) = fs::read_dir(inbox_dir(data_dir)) else {
        return vec![];
    };
    let mut files: Vec<(String, PathBuf)> = rd
        .flatten()
        .filter(|e| e.path().extension().is_some_and(|x| x == "link"))
        .map(|e| (e.file_name().to_string_lossy().into_owned(), e.path()))
        .collect();
    files.sort();
    let mut out = vec![];
    for (name, path) in files {
        let posted = name.split('-').next().and_then(|t| t.parse::<u64>().ok());
        let fresh = posted.is_some_and(|t| now.saturating_sub(t) <= MAX_AGE_SECS);
        let small = fs::metadata(&path).is_ok_and(|m| m.len() <= MAX_LEN as u64 * 2);
        let text = (fresh && small)
            .then(|| fs::read_to_string(&path).ok())
            .flatten();
        let _ = fs::remove_file(&path);
        if out.len() < 16
            && let Some(l) = text.and_then(|t| Link::parse(&t).ok())
        {
            out.push(l);
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    const ID: &str = "0193a1b2-c3d4-7e5f-8a9b-0c1d2e3f4a5b";

    #[test]
    fn parses_every_form_and_round_trips() {
        for (s, t) in [
            (format!("neil://session/{ID}"), Target::Session(ID.into())),
            (
                "neil://pr/acme/api/12".into(),
                Target::Pr {
                    repo: "acme/api".into(),
                    number: 12,
                },
            ),
            (
                "https://github.com/acme/api/pull/12/files".into(),
                Target::Pr {
                    repo: "acme/api".into(),
                    number: 12,
                },
            ),
            ("neil://view/feed".into(), Target::View("feed".into())),
            ("neil://project/3".into(), Target::Project(3)),
            ("neil://project/42/".into(), Target::Project(42)),
            (ID.to_uppercase(), Target::Session(ID.into())),
        ] {
            let l = Link::parse(&s).unwrap_or_else(|e| panic!("{s}: {e}"));
            assert_eq!(l.target, t, "{s}");
            assert_eq!(Link::parse(&l.url()).unwrap(), l);
        }
    }

    #[test]
    fn names_an_instance() {
        let l = Link::parse(&format!("neil://session/{ID}?instance=work")).unwrap();
        assert_eq!(l.instance.as_deref(), Some("work"));
        assert_eq!(l.url(), format!("neil://session/{ID}?instance=work"));
        assert!(Link::parse("neil://view/prs?instance=../x").is_err());
        assert!(Link::parse("neil://view/prs?instance=").is_err());
    }

    #[test]
    fn refuses_anything_that_is_not_navigation() {
        for s in [
            "",
            "neil://",
            "neil://terminate/abc12345",
            "neil://session/abc12345/archive",
            "neil://session/not-hex-id!",
            "neil://session/abc12345?run=rm",
            "neil://view/../etc",
            "neil://view/nope",
            "neil://pr/acme/api/0",
            "neil://pr/acme/api/x",
            "neil://project/0",
            "neil://project/-1",
            "neil://project/+3",
            "neil://project/x",
            "neil://project/3/rm",
            "neil://project/3?delete=1",
            "neil://project/99999999999999999999",
            "neil://pr/../api/1",
            "neil://session/abc123\n45",
            "https://github.com/acme/api/issues/3",
            "https://evil.example/acme/api/pull/3",
            "file:///etc/passwd",
            "rm -rf /",
        ] {
            assert!(Link::parse(s).is_err(), "{s:?} must be refused");
        }
        assert!(Link::parse(&"a".repeat(MAX_LEN + 1)).is_err());
    }

    #[test]
    fn inbox_delivers_in_order_once_and_drops_old_or_bad_files() {
        let d = tempfile::tempdir().unwrap();
        let a = Link::parse("neil://view/prs").unwrap();
        let b = Link::parse("neil://view/feed").unwrap();
        post(d.path(), &a, 1000).unwrap();
        post(d.path(), &b, 1001).unwrap();
        post(d.path(), &a, 10).unwrap(); // stale
        fs::write(inbox_dir(d.path()).join("1002-1-0.link"), "neil://kill/all").unwrap();
        fs::write(inbox_dir(d.path()).join("1003-1-0.link"), "x".repeat(5000)).unwrap();
        assert_eq!(take(d.path(), 1100), vec![a, b]);
        assert!(take(d.path(), 1100).is_empty(), "taken once");
        assert!(take(&d.path().join("none"), 1100).is_empty());
    }
}
