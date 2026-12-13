use super::{narrow::merge_narrowing, schema::Config};
use crate::error::{ConfigError, Located};
use std::ffi::OsString;
use std::path::{Path, PathBuf};

const SECRET_WORDS: [&str; 4] = ["token", "secret", "password", "api_key"];

fn scan_secrets(v: &toml::Value, path: &str, out: &mut Option<ConfigError>) {
    match v {
        toml::Value::Table(t) => {
            for (k, v) in t {
                let p = if path.is_empty() {
                    k.clone()
                } else {
                    format!("{path}.{k}")
                };
                let kl = k.to_lowercase();
                // `needs_secrets = true|false` ([[repos]]) is a yes/no flag, not a secret.
                let flag = kl == "needs_secrets" && v.is_bool();
                if out.is_none() && !flag && SECRET_WORDS.iter().any(|w| kl.contains(w)) {
                    *out = Some(ConfigError::invalid(
                        p.clone(),
                        "secrets must never appear in config",
                    ));
                }
                scan_secrets(v, &p, out);
            }
        }
        toml::Value::Array(a) => a.iter().for_each(|x| scan_secrets(x, path, out)),
        _ => {}
    }
}

/// Edit distance (enough for typo suggestions).
fn lev(a: &str, b: &str) -> usize {
    let a: Vec<char> = a.chars().collect();
    let b: Vec<char> = b.chars().collect();
    let mut prev: Vec<usize> = (0..=b.len()).collect();
    for (i, ca) in a.iter().enumerate() {
        let mut cur = vec![i + 1];
        for (j, cb) in b.iter().enumerate() {
            let sub = prev[j] + usize::from(ca != cb);
            cur.push(sub.min(prev[j + 1] + 1).min(cur[j] + 1));
        }
        prev = cur;
    }
    prev[b.len()]
}

/// Table path of the last `[a.b]` / `[[a.b]]` header within the first `line` lines.
/// Empty for the root table. Quoted key segments are not interpreted.
fn table_path_at(src: &str, line: usize) -> Vec<String> {
    let mut path = Vec::new();
    for l in src.lines().take(line) {
        let t = l.trim();
        if t.starts_with('[') {
            let inner = t.trim_start_matches('[');
            let inner = inner.split(']').next().unwrap_or("");
            path = inner
                .split('.')
                .map(|s| s.trim().trim_matches('"').to_string())
                .collect();
        }
    }
    path
}

fn sibling_keys(path: &[String]) -> Vec<String> {
    let Ok(mut v) = toml::Value::try_from(Config::default()) else {
        return Vec::new();
    };
    for seg in path {
        if let toml::Value::Array(a) = &v {
            match a.first() {
                Some(f) => v = f.clone(),
                None => return Vec::new(),
            }
        }
        let next = match &v {
            toml::Value::Table(t) => t.get(seg).cloned(),
            _ => None,
        };
        match next {
            Some(n) => v = n,
            // Map-typed tables (profiles.<p>, flow.<n>, ...) have no static sibling list.
            None => return Vec::new(),
        }
    }
    match v {
        toml::Value::Table(t) => t.keys().cloned().collect(),
        _ => Vec::new(),
    }
}

/// The closest known key for a serde "unknown field `k`" message at `line`, if within 2 edits or sharing all its words.
fn suggestion(msg: &str, src: &str, line: usize) -> Option<String> {
    let key = msg.strip_prefix("unknown field `")?.split('`').next()?;
    let mut cands = sibling_keys(&table_path_at(src, line));
    // serde also lists the accepted fields: "expected one of `a`, `b`".
    if let Some((_, rest)) = msg.split_once("expected ") {
        cands.extend(rest.split('`').skip(1).step_by(2).map(str::to_string));
    }
    // Close by edit distance, else a longer name that contains every word of the typo
    // (`max_sessions` -> `max_concurrent_sessions`).
    let words: Vec<&str> = key.split('_').filter(|w| !w.is_empty()).collect();
    cands
        .into_iter()
        .filter_map(|c| {
            let d = lev(key, &c);
            if d <= 2 {
                return Some((d, c));
            }
            let cw: Vec<&str> = c.split('_').collect();
            (words.len() > 1 && words.iter().all(|w| cw.contains(w))).then_some((3, c))
        })
        .min_by_key(|(d, _)| *d)
        .map(|(_, c)| c)
}

fn parse_err(src: &str, e: toml::de::Error) -> ConfigError {
    let off = e.span().map_or(0, |s| s.start).min(src.len());
    let before = &src[..off];
    let line = before.matches('\n').count() + 1;
    let col = before.rsplit('\n').next().map_or(0, |l| l.chars().count()) + 1;
    let mut msg = e.message().to_string();
    if let Some(s) = suggestion(&msg, src, line) {
        msg = format!("{msg} (did you mean {s}?)");
    }
    ConfigError::Parse { line, col, msg }
}

pub fn load_str(src: &str) -> Result<Config, ConfigError> {
    let val: toml::Value = toml::from_str(src).map_err(|e| parse_err(src, e))?;
    let mut bad = None;
    scan_secrets(&val, "", &mut bad);
    if let Some(e) = bad {
        return Err(e);
    }
    toml::from_str(src).map_err(|e| parse_err(src, e))
}

/// Where the effective config came from.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Source {
    /// No layer file exists: built-in defaults.
    Defaults,
    /// At least one layer file was loaded.
    Files,
}

/// A successful load: the merged config, the layer files that contributed, and the source.
#[derive(Clone, Debug, PartialEq)]
pub struct Loaded {
    pub cfg: Config,
    pub layers: Vec<PathBuf>,
    pub source: Source,
    /// Keys of a working-directory `neil.toml` that were ignored (see [`CWD_ALLOWED`]).
    pub ignored: Vec<String>,
    /// Which layer set each key (see [`super::origin::Origins`]).
    pub origins: super::origin::Origins,
    /// A project `./neil.toml` that was skipped (unreadable, too large, not a regular file,
    /// invalid): one line each. A broken project file never stops Neil.
    pub warnings: Vec<String>,
}

/// Largest project `./neil.toml` that is read.
pub const PROJECT_MAX_BYTES: u64 = 256 * 1024;

/// What a `neil.toml` in the working directory (e.g. inside a cloned repository) may set:
/// display and narrowing settings only (never `notify` or `attention`, which decide what
/// interrupts you, and never `subscription`/`source`). Everything else (programs Neil runs, the data and
/// backup dirs, logins, prompts, bridges, network surfaces, keys, wizards, sources, writes,
/// repositories) comes from your own config (`/etc`, `~/.config` or `--config`) and is
/// ignored here with a warning ([`Loaded::ignored`]). `prefix.*` allows the whole table.
pub const CWD_ALLOWED: &[&str] = &[
    "global.max_concurrent_sessions",
    "light.*",
    // `thresholds.*` is not allowed: no direction is safe for every field (poll_secs = 0
    // spins, auto_archive_after_secs = 0 rewrites states), so only your own config sets them.
    "overlay.*",
    "state.*",
    "flow.*",
    "queue.*",
    "group.*",
    "web.*",
    "update.auto",
];

pub(crate) fn cwd_allowed(path: &str) -> bool {
    CWD_ALLOWED.iter().any(|a| match a.strip_suffix(".*") {
        Some(t) => path == t || path.starts_with(&format!("{t}.")),
        None => path == *a,
    })
}

/// True when some allowed path lies below `path` (its table is partly allowed).
fn cwd_partly_allowed(path: &str) -> bool {
    let pre = format!("{path}.");
    CWD_ALLOWED.iter().any(|a| a.starts_with(&pre))
}

/// Copies the keys of `src` the working-directory file may set onto `dst`; records the rest.
fn overlay_cwd(dst: &mut toml::Table, src: toml::Table, prefix: &str, out: &mut Vec<String>) {
    for (k, v) in src {
        let p = if prefix.is_empty() {
            k.clone()
        } else {
            format!("{prefix}.{k}")
        };
        if cwd_allowed(&p) {
            dst.insert(k, v);
            continue;
        }
        match v {
            toml::Value::Table(sub) if cwd_partly_allowed(&p) => {
                let d = dst
                    .entry(k)
                    .or_insert_with(|| toml::Value::Table(toml::Table::new()));
                if let toml::Value::Table(d) = d {
                    overlay_cwd(d, sub, &p, out);
                }
            }
            _ => out.push(p),
        }
    }
}

/// A working-directory layer (already known to load) reduced to [`CWD_ALLOWED`]: every other
/// key keeps the value of `base` (the layers below it; defaults when there are none), so it
/// is ignored rather than reset. Returns that config and the ignored key paths.
pub fn restrict_cwd(
    src: &str,
    base: Option<&Config>,
) -> Result<(Config, Vec<String>), ConfigError> {
    let bad = |m: &str| ConfigError::invalid("neil.toml", m.to_string());
    let t: toml::Table = toml::from_str(src).map_err(|e| parse_err(src, e))?;
    let base = base.cloned().unwrap_or_default();
    let mut out = match toml::Value::try_from(base) {
        Ok(toml::Value::Table(t)) => t,
        Ok(_) => toml::Table::new(),
        Err(e) => return Err(bad(&e.to_string())),
    };
    let mut ignored = Vec::new();
    overlay_cwd(&mut out, t, "", &mut ignored);
    // Through text, not `Value::try_into`: one deserializer of the whole `Config` tree in
    // the binary (the one `load_str` uses) instead of two, -405 KB (docs/design/size-2026-12.md).
    let text = toml::to_string(&out).map_err(|e| bad(&e.to_string()))?;
    let c = toml::from_str(&text).map_err(|e: toml::de::Error| bad(e.message()))?;
    Ok((c, ignored))
}

/// One line naming what a working-directory `neil.toml` tried to set and Neil ignored.
/// `user_config` (a path only) says where to put them instead.
pub fn ignored_note(ignored: &[String], user_config: Option<&Path>) -> Option<String> {
    (!ignored.is_empty()).then(|| {
        let own = match user_config {
            Some(p) => format!("your user config {}", p.display()),
            None => "your user config".to_string(),
        };
        format!(
            "./neil.toml: ignored {} (a project file may only change display settings; put these in {own})",
            ignored.join(", ")
        )
    })
}

/// Loads every existing layer, collecting one error per broken layer. No file at all yields
/// the built-in defaults. Later paths narrow earlier ones.
pub fn load_outcome(paths: &[PathBuf]) -> Result<Loaded, Vec<Located>> {
    load_outcome_with(paths, &|k| std::env::var_os(k))
}

/// [`load_outcome`] with an explicit environment (decides which layer each path is).
pub fn load_outcome_with(paths: &[PathBuf], env: EnvFn<'_>) -> Result<Loaded, Vec<Located>> {
    load_inner(paths, env, false)
}

/// [`load_outcome_with`] plus a check of the merged config. When the check fails only
/// because of the project `./neil.toml`, that layer is skipped with a warning instead.
pub fn load_outcome_checked(
    paths: &[PathBuf],
    env: EnvFn<'_>,
    check: &dyn Fn(&Config) -> Result<(), Vec<ConfigError>>,
) -> Result<Loaded, Vec<Located>> {
    let l = load_inner(paths, env, false)?;
    let project = l.layers.iter().any(|p| p == Path::new("neil.toml"));
    let Err(es) = check(&l.cfg) else { return Ok(l) };
    if !project {
        return Ok(l);
    }
    let without = load_inner(paths, env, true)?;
    if check(&without.cfg).is_err() {
        // Not the project file's doing: report the real problems.
        return Ok(l);
    }
    let mut without = without;
    without.warnings.push(format!(
        "./neil.toml: skipped, it makes the config invalid ({})",
        es.first().map(|e| e.to_string()).unwrap_or_default()
    ));
    Ok(without)
}

/// Reads a project file only when it is a regular file (a symlink to one is fine) of at
/// most [`PROJECT_MAX_BYTES`]. `Ok(None)` = absent. Never opens a FIFO or device.
fn read_project(p: &Path) -> Result<Option<String>, String> {
    use std::io::Read;
    let md = match std::fs::metadata(p) {
        Ok(m) => m,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(None),
        Err(e) => return Err(format!("unreadable ({e})")),
    };
    if !md.is_file() {
        return Err("not a regular file".into());
    }
    if md.len() > PROJECT_MAX_BYTES {
        return Err(format!("too large (over {} KiB)", PROJECT_MAX_BYTES / 1024));
    }
    let mut buf = Vec::new();
    std::fs::File::open(p)
        .and_then(|f| f.take(PROJECT_MAX_BYTES + 1).read_to_end(&mut buf))
        .map_err(|e| format!("unreadable ({e})"))?;
    if buf.len() as u64 > PROJECT_MAX_BYTES {
        return Err(format!("too large (over {} KiB)", PROJECT_MAX_BYTES / 1024));
    }
    String::from_utf8(buf)
        .map(Some)
        .map_err(|_| "not UTF-8".into())
}

fn load_inner(
    paths: &[PathBuf],
    env: EnvFn<'_>,
    skip_project: bool,
) -> Result<Loaded, Vec<Located>> {
    let kinds = super::origin::classify_paths(paths, env);
    let mut origins = super::origin::Origins::default();
    let mut acc: Option<Config> = None;
    let mut layers = Vec::new();
    let mut errs = Vec::new();
    let mut ignored = Vec::new();
    let mut warnings = Vec::new();
    for (p, kind) in paths.iter().zip(kinds) {
        let project = p.as_path() == Path::new("neil.toml");
        if project && skip_project {
            continue;
        }
        let located = |line, col, err| Located {
            file: Some(p.clone()),
            line,
            col,
            err,
        };
        // A broken project file is a warning, any other layer an error.
        let mut fail = |loc: Located| {
            if project {
                warnings.push(format!("./neil.toml: skipped ({loc})"));
            } else {
                errs.push(loc);
            }
        };
        let s = if project {
            match read_project(p) {
                Ok(Some(s)) => s,
                Ok(None) => continue,
                Err(m) => {
                    warnings.push(format!("./neil.toml: skipped, {m}"));
                    continue;
                }
            }
        } else {
            match std::fs::read_to_string(p) {
                Ok(s) => s,
                Err(e) if e.kind() == std::io::ErrorKind::NotFound => continue,
                Err(e) => {
                    let err = ConfigError::Io(format!("{}: {e}", p.display()));
                    fail(located(None, None, err));
                    continue;
                }
            }
        };
        let mut c = match load_str(&s) {
            Ok(c) => c,
            Err(err) => {
                let (line, col) = match &err {
                    ConfigError::Parse { line, col, .. } => (Some(*line), Some(*col)),
                    _ => (None, None),
                };
                fail(located(line, col, err));
                continue;
            }
        };
        if project {
            match restrict_cwd(&s, acc.as_ref()) {
                Ok((r, ig)) => {
                    c = r;
                    ignored.extend(ig);
                }
                Err(err) => {
                    fail(located(None, None, err));
                    continue;
                }
            }
        }
        if let Ok(t) = toml::from_str::<toml::Table>(&s) {
            origins.push(kind, p.clone(), t);
        }
        layers.push(p.clone());
        acc = Some(match acc {
            Some(b) => merge_narrowing(b, c),
            None => c,
        });
    }
    if !errs.is_empty() {
        return Err(errs);
    }
    let (mut cfg, source) = match acc {
        Some(cfg) => (cfg, Source::Files),
        None => (Config::default(), Source::Defaults),
    };
    ensure_spawn_wizard(&mut cfg);
    Ok(Loaded {
        cfg,
        layers,
        source,
        ignored,
        origins,
        warnings,
    })
}

/// Id of the wizard Neil provides when the config defines none.
pub const BUILTIN_SPAWN_WIZARD: &str = "spawn";

/// The built-in "New session" form: repo, where, agent, directory (optional), task. The repo step is a picker
/// over the configured repositories that also searches (and takes a typed `owner/name`).
pub fn builtin_spawn_wizard(cfg: &Config) -> super::schema::Wizard {
    use super::schema::{Wizard, WizardStep};
    let step = |ask: &str, kind: &str, from: Option<&str>| WizardStep {
        ask: ask.into(),
        kind: kind.into(),
        from: from.map(Into::into),
    };
    let repo = step("repo", "choice", Some("repos"));
    // Its key must not clash with a `[[bind]]` (duplicates are config errors).
    let norm = |k: &str| k.to_lowercase().replace(' ', "");
    let key = ["ctrl+k", "ctrl+o", "ctrl+shift+n"]
        .into_iter()
        .find(|k| !cfg.bind.iter().any(|b| norm(&b.key) == *k))
        .unwrap_or("ctrl+alt+shift+n");
    Wizard {
        id: BUILTIN_SPAWN_WIZARD.into(),
        key: key.into(),
        steps: vec![
            repo,
            step("where", "choice", Some("locations")),
            step("agent", "choice", Some("agents")),
            // Optional: empty = the repository's checkout (local sessions only).
            step("dir", "text", None),
            step("task", "text", None),
        ],
        run: "spawn".into(),
    }
}

/// Keys, the palette and the empty fleet open the `spawn` wizard: a config that defines no
/// wizard (or no config at all) gets the built-in one, so "New session" always works.
pub fn ensure_spawn_wizard(cfg: &mut Config) {
    if cfg.wizard.is_empty() {
        let w = builtin_spawn_wizard(cfg);
        cfg.wizard.push(w);
    }
}

/// Missing files skipped; no file at all gives the built-in defaults. Later paths narrow
/// earlier ones. Reports the first error only; use [`load_outcome`] for all of them.
pub fn load_layered(paths: &[PathBuf]) -> Result<Config, ConfigError> {
    load_outcome(paths)
        .map(|l| l.cfg)
        .map_err(|mut e| e.remove(0).err)
}

type EnvFn<'a> = &'a dyn Fn(&str) -> Option<OsString>;

/// Non-empty and absolute only: relative values are ignored (XDG base directory spec).
fn non_empty(env: EnvFn<'_>, k: &str) -> Option<PathBuf> {
    env(k)
        .filter(|v| !v.is_empty())
        .map(PathBuf::from)
        .filter(|p| p.is_absolute())
}

/// User-level config candidates in precedence order (weakest first).
pub(crate) fn user_paths(env: EnvFn<'_>) -> Vec<PathBuf> {
    let mut v = Vec::new();
    if let Some(x) = non_empty(env, "XDG_CONFIG_HOME") {
        v.push(x.join("neil/neil.toml"));
    }
    if let Some(h) = non_empty(env, "HOME") {
        v.push(h.join(".config/neil/neil.toml"));
    }
    if cfg!(windows)
        && let Some(a) = non_empty(env, "APPDATA")
    {
        v.push(a.join("neil").join("neil.toml"));
    }
    v.dedup();
    v
}

/// The file setup writes: the first user-level path (XDG, else HOME, else AppData).
pub fn user_config_path(env: EnvFn<'_>) -> Option<PathBuf> {
    user_paths(env).into_iter().next()
}

/// Layer paths, weakest first: `/etc` (Unix only), user level, `./neil.toml`, `NEIL_CONFIG`, then the
/// explicit `--config` (which therefore wins).
pub fn default_paths_from(explicit: Option<&Path>, env: EnvFn<'_>) -> Vec<PathBuf> {
    layer_paths(cfg!(unix), explicit, env)
}

/// [`default_paths_from`] for a given OS family. The `/etc` layer is Unix only: on Windows
/// `\etc\neil` is a plain folder any user can create, and the first layer wins `claude_bin`.
pub(crate) fn layer_paths(unix: bool, explicit: Option<&Path>, env: EnvFn<'_>) -> Vec<PathBuf> {
    let mut v = Vec::new();
    if unix {
        v.push(PathBuf::from("/etc/neil/neil.toml"));
    }
    v.extend(user_paths(env));
    v.push(PathBuf::from("neil.toml"));
    if let Some(c) = env("NEIL_CONFIG").filter(|v| !v.is_empty()) {
        v.push(PathBuf::from(c));
    }
    if let Some(e) = explicit {
        v.push(e.to_path_buf());
    }
    v
}

pub fn default_paths(explicit: Option<&Path>) -> Vec<PathBuf> {
    default_paths_from(explicit, &|k| std::env::var_os(k))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn system_layer_is_unix_only() {
        let env = |k: &str| (k == "HOME").then(|| OsString::from("/h"));
        let etc = PathBuf::from("/etc/neil/neil.toml");
        assert_eq!(layer_paths(true, None, &env).first(), Some(&etc));
        let w = layer_paths(false, None, &env);
        assert!(!w.contains(&etc), "{w:?}");
        assert!(w.contains(&PathBuf::from("neil.toml")));
    }
}
