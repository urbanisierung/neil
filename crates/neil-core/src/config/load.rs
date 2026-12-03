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
                if out.is_none() && SECRET_WORDS.iter().any(|w| kl.contains(w)) {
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
}

fn restrict_cwd_layer(c: &mut Config, first: bool) {
    // A `neil.toml` in the working directory (e.g. inside a cloned repository) may not
    // configure programs Neil runs on a key press: browser checks come from your own
    // config (`/etc`, `~/.config` or an explicit `--config`).
    c.integrations.narro = None;
    // Nor which Claude logins exist or where database copies are written.
    c.profiles.clear();
    c.backup = None;
    // As the first layer it may not pick the program or the database location either.
    if first {
        let d = super::schema::Global::default();
        c.global.claude_bin = d.claude_bin;
        c.global.data_dir = d.data_dir;
    }
}

/// Loads every existing layer, collecting one error per broken layer. No file at all yields
/// the built-in defaults. Later paths narrow earlier ones.
pub fn load_outcome(paths: &[PathBuf]) -> Result<Loaded, Vec<Located>> {
    let mut acc: Option<Config> = None;
    let mut layers = Vec::new();
    let mut errs = Vec::new();
    for p in paths {
        let located = |line, col, err| Located {
            file: Some(p.clone()),
            line,
            col,
            err,
        };
        let s = match std::fs::read_to_string(p) {
            Ok(s) => s,
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => continue,
            Err(e) => {
                let err = ConfigError::Io(format!("{}: {e}", p.display()));
                errs.push(located(None, None, err));
                continue;
            }
        };
        let mut c = match load_str(&s) {
            Ok(c) => c,
            Err(err) => {
                let (line, col) = match &err {
                    ConfigError::Parse { line, col, .. } => (Some(*line), Some(*col)),
                    _ => (None, None),
                };
                errs.push(located(line, col, err));
                continue;
            }
        };
        if p.as_path() == Path::new("neil.toml") {
            restrict_cwd_layer(&mut c, acc.is_none());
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
    })
}

/// Id of the wizard Neil provides when the config defines none.
pub const BUILTIN_SPAWN_WIZARD: &str = "spawn";

/// The built-in "New session" wizard: repo, where, task. With no repositories configured
/// the repo is typed (`owner/name`) instead of picked from an empty list.
pub fn builtin_spawn_wizard(cfg: &Config) -> super::schema::Wizard {
    use super::schema::{Wizard, WizardStep};
    let step = |ask: &str, kind: &str, from: Option<&str>| WizardStep {
        ask: ask.into(),
        kind: kind.into(),
        from: from.map(Into::into),
    };
    let repo = if cfg.repos.is_empty() {
        step("repo", "text", None)
    } else {
        step("repo", "choice", Some("repos"))
    };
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
fn user_paths(env: EnvFn<'_>) -> Vec<PathBuf> {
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

/// Layer paths, weakest first: `/etc`, user level, `./neil.toml`, `NEIL_CONFIG`, then the
/// explicit `--config` (which therefore wins).
pub fn default_paths_from(explicit: Option<&Path>, env: EnvFn<'_>) -> Vec<PathBuf> {
    let mut v = vec![PathBuf::from("/etc/neil/neil.toml")];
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
