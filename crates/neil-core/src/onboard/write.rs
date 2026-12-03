//! Config writer (onboarding D6): renders the minimal `neil.toml` edits setup wants, keeping
//! an existing file's comments and order, and writes it atomically with a backup.
//!
//! [`render`] is pure; [`write`] does the I/O and returns an [`Undo`].

use crate::config::{Config, docs, load_str};
use crate::error::ConfigError;
use std::io::Write as _;
use std::path::{Path, PathBuf};
use toml_edit::{ArrayOfTables, DocumentMut, Item, Table, TableLike, Value};

/// Header written at the top of a new file.
pub const HEADER: &str =
    "# Neil configuration. Only settings that differ from the defaults are listed here.\n";

const SECRET_WORDS: [&str; 4] = ["token", "secret", "password", "api_key"];

/// The changes setup wants to make. `Answers::to_edits()` produces one.
#[derive(Debug, Clone, Default, PartialEq, serde::Serialize)]
pub struct Edits {
    /// Dotted key path (`profiles.default.work_dirs`) and the value to set.
    pub sets: Vec<(String, toml::Value)>,
    /// Repository slugs to add as `[[repos]]` blocks.
    pub add_repos: Vec<String>,
    /// Repository slugs to remove, only blocks that setup wrote.
    pub remove_repos: Vec<String>,
    /// Local checkout of an added repository (`slug`, path), written as its `path`.
    pub repo_paths: Vec<(String, String)>,
    /// Dotted key paths to remove (`global.bogus`, `repos[1].what`), applied first. A path
    /// that does not exist is a conflict.
    pub remove: Vec<String>,
}

/// How [`render`] treats an existing file.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Mode {
    /// No file yet: start from the header.
    New,
    /// Edit an existing file in place; given values win.
    Edit,
    /// Edit an existing file but never change a key that exists.
    Merge,
    /// Ignore the existing file and start over.
    Replace,
}

#[derive(Debug, thiserror::Error)]
pub enum WriteError {
    #[error("existing config does not parse: {0}")]
    Parse(String),
    #[error("refusing to write {0}: secrets must never appear in config")]
    Secret(String),
    #[error("cannot set {0}: {1}")]
    Conflict(String, String),
    #[error("result is not a valid config: {}", .0.iter().map(ToString::to_string).collect::<Vec<_>>().join("; "))]
    Invalid(Vec<ConfigError>),
    #[error("io: {0}")]
    Io(String),
}

fn io(e: std::io::Error) -> WriteError {
    WriteError::Io(e.to_string())
}

pub(crate) fn is_secret(seg: &str) -> bool {
    let s = seg.to_lowercase();
    SECRET_WORDS.iter().any(|w| s.contains(w))
}

fn check_secret_value(path: &str, v: &toml::Value) -> Result<(), WriteError> {
    match v {
        toml::Value::Table(t) => t.iter().try_for_each(|(k, v)| {
            let p = format!("{path}.{k}");
            if is_secret(k) {
                return Err(WriteError::Secret(p));
            }
            check_secret_value(&p, v)
        }),
        toml::Value::Array(a) => a.iter().try_for_each(|v| check_secret_value(path, v)),
        _ => Ok(()),
    }
}

fn to_edit(v: &toml::Value) -> Value {
    match v {
        toml::Value::String(s) => Value::from(s.as_str()),
        toml::Value::Integer(i) => Value::from(*i),
        toml::Value::Float(f) => Value::from(*f),
        toml::Value::Boolean(b) => Value::from(*b),
        toml::Value::Datetime(d) => d
            .to_string()
            .parse::<Value>()
            .unwrap_or_else(|_| Value::from(d.to_string())),
        toml::Value::Array(a) => Value::Array(a.iter().map(to_edit).collect()),
        toml::Value::Table(t) => {
            let mut it = toml_edit::InlineTable::new();
            for (k, v) in t {
                it.insert(k, to_edit(v));
            }
            Value::InlineTable(it)
        }
    }
}

fn comment(path: &str) -> String {
    docs::get(path).map_or_else(String::new, |d| format!("# {}\n", d.summary))
}

fn set_key(
    doc: &mut DocumentMut,
    path: &str,
    v: &toml::Value,
    merge: bool,
) -> Result<(), WriteError> {
    let conflict = |m: &str| WriteError::Conflict(path.to_string(), m.to_string());
    let segs: Vec<&str> = path.split('.').collect();
    let (last, parents) = segs.split_last().ok_or_else(|| conflict("empty path"))?;
    if parents.is_empty() {
        return Err(conflict("a key needs a table"));
    }
    let mut table: &mut Table = doc.as_table_mut();
    for (i, seg) in parents.iter().enumerate() {
        let is_last_parent = i + 1 == parents.len();
        if let (name, Some(ix)) = segment(seg) {
            table = table
                .get_mut(name)
                .and_then(Item::as_array_of_tables_mut)
                .and_then(|a| a.get_mut(ix))
                .ok_or_else(|| conflict(&format!("no {seg}")))?;
            continue;
        }
        if !table.contains_key(seg) {
            let mut t = Table::new();
            t.set_implicit(!is_last_parent);
            table.insert(seg, Item::Table(t));
        }
        table = table
            .get_mut(seg)
            .and_then(Item::as_table_mut)
            .ok_or_else(|| conflict(&format!("{seg} is not a table")))?;
        if is_last_parent {
            table.set_implicit(false);
        }
    }
    let mut nv = to_edit(v);
    match table.get_mut(last) {
        Some(_) if merge => {}
        Some(item) => {
            let Some(old) = item.as_value() else {
                return Err(conflict("existing key is a table"));
            };
            *nv.decor_mut() = old.decor().clone();
            *item = Item::Value(nv);
        }
        None => {
            table.insert(last, Item::Value(nv));
            let c = comment(path);
            if !c.is_empty()
                && let Some(mut k) = table.key_mut(last)
            {
                k.leaf_decor_mut().set_prefix(c);
            }
        }
    }
    Ok(())
}

/// `repos[1]` -> (`repos`, Some(1)); `global` -> (`global`, None).
fn segment(seg: &str) -> (&str, Option<usize>) {
    seg.strip_suffix(']')
        .and_then(|s| s.split_once('['))
        .and_then(|(n, i)| Some((n, Some(i.parse().ok()?))))
        .unwrap_or((seg, None))
}

fn remove_key(doc: &mut DocumentMut, path: &str) -> Result<(), WriteError> {
    let missing = || WriteError::Conflict(path.to_string(), "no such key".into());
    let segs: Vec<&str> = path.split('.').collect();
    let (last, parents) = segs.split_last().ok_or_else(missing)?;
    let mut t: &mut dyn TableLike = doc.as_table_mut();
    for seg in parents {
        let (name, ix) = segment(seg);
        let item = t.get_mut(name).ok_or_else(missing)?;
        t = match ix {
            Some(i) => item
                .as_array_of_tables_mut()
                .and_then(|a| a.get_mut(i))
                .map(|t| t as &mut dyn TableLike),
            None => item.as_table_like_mut(),
        }
        .ok_or_else(missing)?;
    }
    match segment(last) {
        (name, Some(i)) => {
            let a = t
                .get_mut(name)
                .and_then(Item::as_array_of_tables_mut)
                .filter(|a| i < a.len())
                .ok_or_else(missing)?;
            a.remove(i);
        }
        (name, None) => {
            t.remove(name).ok_or_else(missing)?;
        }
    }
    Ok(())
}

/// Whether `path` (as [`Edits::remove`] takes it) names a key of `text`.
pub fn has_key(text: &str, path: &str) -> bool {
    text.parse::<DocumentMut>()
        .is_ok_and(|mut d| remove_key(&mut d, path).is_ok())
}

/// Every key of `t` under `prefix`, depth first, with its span.
fn key_spans(t: &dyn TableLike, prefix: &str, out: &mut Vec<(String, std::ops::Range<usize>)>) {
    for (name, item) in t.iter() {
        let p = if prefix.is_empty() {
            name.to_string()
        } else {
            format!("{prefix}.{name}")
        };
        if let Some(span) = t.get_key_value(name).and_then(|(k, _)| k.span()) {
            out.push((p.clone(), span));
        }
        if let Some(a) = item.as_array_of_tables() {
            for (i, sub) in a.iter().enumerate() {
                key_spans(sub, &format!("{p}[{i}]"), out);
            }
        } else if let Some(sub) = item.as_table_like() {
            key_spans(sub, &p, out);
        }
    }
}

/// The dotted path (`repos[1].what`) of the key at a 1-based `line`/`col`, as a parse error
/// reports it: the key whose name covers the position, else the last key starting before it
/// on that line.
pub fn key_path_at(text: &str, line: usize, col: usize) -> Option<String> {
    let doc = toml_edit::Document::parse(text).ok()?;
    let start = text
        .split_inclusive('\n')
        .take(line.checked_sub(1)?)
        .map(str::len)
        .sum::<usize>();
    let line_text = text.get(start..)?.lines().next().unwrap_or("");
    let off = start
        + line_text
            .char_indices()
            .nth(col.saturating_sub(1))
            .map_or(line_text.len(), |(i, _)| i);
    let end = start + line_text.len();
    let mut keys = Vec::new();
    key_spans(doc.as_table(), "", &mut keys);
    if let Some((p, _)) = keys.iter().find(|(_, s)| s.contains(&off)) {
        return Some(p.clone());
    }
    keys.into_iter()
        .filter(|(_, s)| s.start >= start && s.start <= off.min(end))
        .max_by_key(|(_, s)| s.start)
        .map(|(p, _)| p)
}

fn slug_of(t: &Table) -> Option<&str> {
    t.get("slug").and_then(Item::as_str)
}

fn written_by_setup(t: &Table) -> bool {
    let marker = docs::get("repos.slug").map_or("", |d| d.summary);
    t.decor()
        .prefix()
        .and_then(|p| p.as_str())
        .is_some_and(|p| !marker.is_empty() && p.contains(marker))
}

/// Slugs of the `[[repos]]` blocks setup wrote (the only ones [`Edits::remove_repos`] removes).
pub fn setup_repos(text: &str) -> Vec<String> {
    let Ok(doc) = text.parse::<DocumentMut>() else {
        return vec![];
    };
    doc.get("repos")
        .and_then(Item::as_array_of_tables)
        .map(|a| {
            a.iter()
                .filter(|t| written_by_setup(t))
                .filter_map(slug_of)
                .map(String::from)
                .collect()
        })
        .unwrap_or_default()
}

/// Pure: compute the new file text. `validate` is injected so core does not depend on the
/// rule compiler; it runs on the parsed result.
///
/// # Errors
/// Secret-like keys, an unparsable existing file, conflicting key kinds, or a result that
/// fails to load or validate.
pub fn render(
    existing: Option<&str>,
    edits: &Edits,
    mode: Mode,
    validate: &dyn Fn(&Config) -> Result<(), Vec<ConfigError>>,
) -> Result<String, WriteError> {
    let text = apply(existing, edits, mode)?;
    let cfg = load_str(&text).map_err(|e| WriteError::Invalid(vec![e]))?;
    validate(&cfg).map_err(WriteError::Invalid)?;
    Ok(text)
}

/// Like [`render`] in [`Mode::Edit`], for repairs: the result may still be invalid, as long as
/// it has no problem `existing` did not have (compared without line and column).
///
/// # Errors
/// As [`render`]; `Invalid` lists only the new problems.
pub fn render_repair(
    existing: &str,
    edits: &Edits,
    validate: &dyn Fn(&Config) -> Result<(), Vec<ConfigError>>,
) -> Result<String, WriteError> {
    let text = apply(Some(existing), edits, Mode::Edit)?;
    let before: std::collections::HashSet<String> = problems(existing, validate)
        .into_iter()
        .map(|(k, _)| k)
        .collect();
    let new: Vec<ConfigError> = problems(&text, validate)
        .into_iter()
        .filter(|(k, _)| !before.contains(k))
        .map(|(_, e)| e)
        .collect();
    if new.is_empty() {
        Ok(text)
    } else {
        Err(WriteError::Invalid(new))
    }
}

/// Every problem of `text`, keyed without position. A parse stops at the first unknown key,
/// so each one found is removed from a scratch copy and the parse retried.
fn problems(
    text: &str,
    validate: &dyn Fn(&Config) -> Result<(), Vec<ConfigError>>,
) -> Vec<(String, ConfigError)> {
    const MAX: usize = 64;
    let mut t = text.to_string();
    let mut out = Vec::new();
    for _ in 0..MAX {
        let err = match load_str(&t) {
            Ok(cfg) => {
                let es = validate(&cfg).err().unwrap_or_default();
                out.extend(es.into_iter().map(|e| (e.to_string(), e)));
                break;
            }
            Err(e) => e,
        };
        let (key, removable) = match &err {
            ConfigError::Parse { line, col, msg } => {
                let k = key_path_at(&t, *line, *col);
                let unknown = msg.starts_with("unknown field");
                (
                    format!("{}: {msg}", k.as_deref().unwrap_or("")),
                    k.filter(|_| unknown),
                )
            }
            ConfigError::Invalid { path, .. } => (err.to_string(), Some(path.clone())),
            e => (e.to_string(), None),
        };
        out.push((key, err));
        let Some(mut doc) = removable.and_then(|k| {
            let mut d: DocumentMut = t.parse().ok()?;
            remove_key(&mut d, &k).ok()?;
            Some(d)
        }) else {
            break;
        };
        t = std::mem::take(&mut doc).to_string();
    }
    out
}

/// Apply `edits` to the document text, without loading or validating the result.
fn apply(existing: Option<&str>, edits: &Edits, mode: Mode) -> Result<String, WriteError> {
    for (p, v) in &edits.sets {
        if p.split('.').any(is_secret) {
            return Err(WriteError::Secret(p.clone()));
        }
        check_secret_value(p, v)?;
    }
    // A new file starts empty; the header is prepended at the end so it stays on top.
    let fresh = !matches!((mode, existing), (Mode::Edit | Mode::Merge, Some(_)));
    let base = match (mode, existing) {
        (Mode::Edit | Mode::Merge, Some(t)) => t.to_string(),
        _ => String::new(),
    };
    let mut doc: DocumentMut = base
        .parse()
        .map_err(|e: toml_edit::TomlError| WriteError::Parse(e.to_string()))?;
    let merge = mode == Mode::Merge;
    if !merge {
        for p in &edits.remove {
            remove_key(&mut doc, p)?;
        }
    }

    if !merge
        && !edits.remove_repos.is_empty()
        && let Some(arr) = doc.get_mut("repos").and_then(Item::as_array_of_tables_mut)
    {
        let mut i = 0;
        while i < arr.len() {
            let t = arr.get(i).expect("index in range");
            if slug_of(t).is_some_and(|s| edits.remove_repos.iter().any(|r| r == s))
                && written_by_setup(t)
            {
                arr.remove(i);
            } else {
                i += 1;
            }
        }
        if arr.is_empty() {
            doc.remove("repos");
        }
    }
    for (p, v) in &edits.sets {
        set_key(&mut doc, p, v, merge)?;
    }
    if !edits.add_repos.is_empty() {
        if !doc.contains_key("repos") {
            doc.insert("repos", Item::ArrayOfTables(ArrayOfTables::new()));
        }
        let arr = doc
            .get_mut("repos")
            .and_then(Item::as_array_of_tables_mut)
            .ok_or_else(|| WriteError::Conflict("repos".into(), "not an array of tables".into()))?;
        for slug in &edits.add_repos {
            if arr.iter().any(|t| slug_of(t) == Some(slug)) {
                continue;
            }
            let mut t = Table::new();
            t.insert("slug", Item::Value(Value::from(slug.as_str())));
            if let Some((_, p)) = edits.repo_paths.iter().find(|(s, _)| s == slug) {
                t.insert("path", Item::Value(Value::from(p.as_str())));
            }
            t.decor_mut()
                .set_prefix(format!("\n{}", comment("repos.slug")));
            arr.push(t);
        }
    }

    let body = doc.to_string();
    let text = if fresh {
        format!("{HEADER}{}", body.trim_start_matches('\n'))
    } else {
        body
    };
    Ok(text)
}

pub(crate) fn sibling(path: &Path, suffix: &str) -> PathBuf {
    let mut n = path.file_name().unwrap_or_default().to_os_string();
    n.push(suffix);
    path.with_file_name(n)
}

pub(crate) fn write_atomic(path: &Path, bytes: &[u8]) -> Result<(), WriteError> {
    let tmp = sibling(path, ".tmp");
    let mut opts = std::fs::OpenOptions::new();
    opts.write(true).create(true).truncate(true);
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt;
        opts.mode(0o600);
    }
    let res = (|| {
        let mut f = opts.open(&tmp)?;
        f.write_all(bytes)?;
        f.sync_all()?;
        std::fs::rename(&tmp, path)
    })();
    if res.is_err() {
        let _ = std::fs::remove_file(&tmp);
    }
    res.map_err(io)
}

/// What [`write`] did, so it can be reverted.
#[derive(Debug)]
pub struct Undo {
    path: PathBuf,
    previous: Option<Vec<u8>>,
}

impl Undo {
    /// Remove a file that was created, or restore the exact previous bytes. A `.bak` copy
    /// stays.
    ///
    /// # Errors
    /// I/O failures.
    pub fn apply(self) -> Result<(), WriteError> {
        match self.previous {
            None => match std::fs::remove_file(&self.path) {
                Err(e) if e.kind() != std::io::ErrorKind::NotFound => Err(io(e)),
                _ => Ok(()),
            },
            Some(bytes) => write_atomic(&self.path, &bytes),
        }
    }
}

/// Write `text` to `path`: create the parent directory, copy an existing file to `.bak`, write
/// `.tmp` (mode 0600) and rename it into place.
///
/// # Errors
/// I/O failures.
pub fn write(path: &Path, text: &str) -> Result<Undo, WriteError> {
    if let Some(dir) = path.parent().filter(|d| !d.as_os_str().is_empty()) {
        std::fs::create_dir_all(dir).map_err(io)?;
    }
    let previous = match std::fs::read(path) {
        Ok(b) => Some(b),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => None,
        Err(e) => return Err(io(e)),
    };
    if let Some(b) = &previous {
        write_atomic(&sibling(path, ".bak"), b)?;
    }
    write_atomic(path, text.as_bytes())?;
    Ok(Undo {
        path: path.to_path_buf(),
        previous,
    })
}
