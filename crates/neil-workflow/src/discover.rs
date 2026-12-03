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

/// User workflow dirs, first wins on a name clash: `<config dir>/workflows` (the folder of
/// the user `neil.toml`: `$XDG_CONFIG_HOME/neil`, else `~/.config/neil`, `%APPDATA%\neil`),
/// then `~/.neil/workflows`.
pub fn user_dirs() -> Vec<PathBuf> {
    user_dirs_from(&|k| std::env::var_os(k))
}

/// [`user_dirs`] with an explicit environment.
pub fn user_dirs_from(env: &dyn Fn(&str) -> Option<std::ffi::OsString>) -> Vec<PathBuf> {
    let mut v: Vec<PathBuf> = neil_core::config::user_config_path(env)
        .and_then(|p| p.parent().map(|d| d.join("workflows")))
        .into_iter()
        .collect();
    if let Some(h) = env("HOME")
        .filter(|h| !h.is_empty())
        .or_else(|| env("USERPROFILE").filter(|h| !h.is_empty()))
    {
        v.push(PathBuf::from(h).join(".neil").join("workflows"));
    }
    v.dedup();
    v
}

/// `<repo root>/.neil/workflows` for the git repository containing `from`.
pub fn repo_dir(from: &Path) -> Option<PathBuf> {
    from.ancestors()
        .find(|d| d.join(".git").exists())
        .map(|d| d.join(".neil").join("workflows"))
}

/// The `*.toml` files in the repository's `.neil/workflows` (sorted). Neil does not load
/// them: workflows come from your own dirs only ([`user_dirs`]).
pub fn ignored_repo_files(from: &Path) -> Vec<PathBuf> {
    let Some(rd) = repo_dir(from).and_then(|d| std::fs::read_dir(d).ok()) else {
        return vec![];
    };
    let mut v: Vec<PathBuf> = rd
        .flatten()
        .map(|e| e.path())
        .filter(|p| p.extension().is_some_and(|x| x == "toml") && p.is_file())
        .collect();
    v.sort();
    v
}

/// One warning naming repository workflow files that are not loaded, and where to copy
/// them. `None` when there are none.
pub fn repo_files_warning(files: &[PathBuf], user_dir: Option<&Path>) -> Option<String> {
    (!files.is_empty()).then(|| {
        let names: Vec<String> = files.iter().map(|f| f.display().to_string()).collect();
        let to = user_dir
            .map(|d| d.display().to_string())
            .unwrap_or_else(|| "your user workflows dir".into());
        format!(
            "ignored {}: repository workflows are no longer loaded; copy to {to} to use {}",
            names.join(", "),
            if files.len() == 1 { "it" } else { "them" }
        )
    })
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
/// two files with one name in one dir are both reported as errors.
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
                    Some(o) if o.origin == l.origin && o.path.parent() == l.path.parent() => errs
                        .push(LoadError {
                            path: f,
                            error: format!("duplicate workflow name {:?}", l.wf.name),
                        }),
                    Some(_) => {} // earlier dir wins: user over repo, config dir over ~/.neil
                    None => out.push(l),
                },
            }
        }
    }
    (out, errs)
}
