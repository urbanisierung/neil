//! Find workflow files and decide trust.
use crate::{def::Workflow, kinds::Registry, validate::validate};
use sha2::{Digest, Sha256};
use std::path::{Path, PathBuf};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Origin {
    User,
    Repo,
}

#[derive(Clone, Debug)]
pub struct Loaded {
    pub wf: Workflow,
    pub path: PathBuf,
    pub sha256: String,
    pub origin: Origin,
    /// User files always; repository files only with a matching `neil wf trust` pin.
    pub trusted: bool,
    pub errors: Vec<String>,
}
impl Loaded {
    pub fn runnable(&self) -> bool {
        self.trusted && self.errors.is_empty()
    }
}

#[derive(Clone, Debug)]
pub struct LoadError {
    pub path: PathBuf,
    pub error: String,
}

pub fn sha256_hex(b: &[u8]) -> String {
    hex::encode(Sha256::digest(b))
}

/// `~/.neil/workflows` (HOME, or USERPROFILE on Windows).
pub fn user_dir() -> Option<PathBuf> {
    std::env::var_os("HOME")
        .or_else(|| std::env::var_os("USERPROFILE"))
        .map(|h| PathBuf::from(h).join(".neil").join("workflows"))
}

/// `<repo root>/.neil/workflows` for the git repository containing `from`.
pub fn repo_dir(from: &Path) -> Option<PathBuf> {
    from.ancestors()
        .find(|d| d.join(".git").exists())
        .map(|d| d.join(".neil").join("workflows"))
}

/// Trust key of a file: its canonical path.
pub fn trust_key(p: &Path) -> String {
    std::fs::canonicalize(p)
        .unwrap_or_else(|_| p.to_path_buf())
        .to_string_lossy()
        .into_owned()
}

pub fn load_file(
    path: &Path,
    origin: Origin,
    reg: &Registry,
    pinned: &dyn Fn(&str) -> Option<String>,
) -> Result<Loaded, LoadError> {
    let err = |error: String| LoadError {
        path: path.to_path_buf(),
        error,
    };
    let bytes = std::fs::read(path).map_err(|e| err(e.to_string()))?;
    let src = std::str::from_utf8(&bytes).map_err(|e| err(e.to_string()))?;
    let wf = Workflow::parse(src).map_err(err)?;
    let sha256 = sha256_hex(&bytes);
    let trusted = match origin {
        Origin::User => true,
        Origin::Repo => pinned(&trust_key(path)).as_deref() == Some(sha256.as_str()),
    };
    let errors = validate(&wf, reg);
    Ok(Loaded {
        wf,
        path: path.to_path_buf(),
        sha256,
        origin,
        trusted,
        errors,
    })
}

/// Load every `*.toml` (sorted). A user workflow hides a repository one of the same name;
/// two files with one name in the same place are both reported as errors.
pub fn discover(
    dirs: &[(PathBuf, Origin)],
    reg: &Registry,
    pinned: &dyn Fn(&str) -> Option<String>,
) -> (Vec<Loaded>, Vec<LoadError>) {
    let (mut out, mut errs): (Vec<Loaded>, Vec<LoadError>) = (vec![], vec![]);
    for (dir, origin) in dirs {
        let Ok(rd) = std::fs::read_dir(dir) else {
            continue;
        };
        let mut files: Vec<PathBuf> = rd
            .flatten()
            .map(|e| e.path())
            .filter(|p| p.extension().is_some_and(|x| x == "toml") && p.is_file())
            .collect();
        files.sort();
        for f in files {
            match load_file(&f, *origin, reg, pinned) {
                Err(e) => errs.push(e),
                Ok(l) => match out.iter().find(|o| o.wf.name == l.wf.name) {
                    Some(o) if o.origin == l.origin => errs.push(LoadError {
                        path: f,
                        error: format!("duplicate workflow name {:?}", l.wf.name),
                    }),
                    Some(_) => {} // user wins (user dirs come first)
                    None => out.push(l),
                },
            }
        }
    }
    (out, errs)
}
