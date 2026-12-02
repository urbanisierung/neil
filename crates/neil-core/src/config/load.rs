use super::{narrow::merge_narrowing, schema::Config};
use crate::error::ConfigError;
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

fn parse_err(src: &str, e: toml::de::Error) -> ConfigError {
    let off = e.span().map_or(0, |s| s.start).min(src.len());
    let before = &src[..off];
    let line = before.matches('\n').count() + 1;
    let col = before.rsplit('\n').next().map_or(0, |l| l.chars().count()) + 1;
    ConfigError::Parse {
        line,
        col,
        msg: e.message().to_string(),
    }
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

/// Missing files skipped; at least one must exist. Later paths narrow earlier ones.
pub fn load_layered(paths: &[PathBuf]) -> Result<Config, ConfigError> {
    let mut acc: Option<Config> = None;
    for p in paths {
        let s = match std::fs::read_to_string(p) {
            Ok(s) => s,
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => continue,
            Err(e) => return Err(ConfigError::Io(format!("{}: {e}", p.display()))),
        };
        let mut c = load_str(&s)?;
        // A `neil.toml` in the working directory (e.g. inside a cloned repository) may not
        // configure programs Neil runs on a key press: browser checks come from your own
        // config (`/etc`, `~/.config` or an explicit `--config`).
        if p.as_path() == Path::new("neil.toml") {
            c.integrations.narro = None;
            // Nor which Claude logins exist or where database copies are written.
            c.profiles.clear();
            c.backup = None;
            // As the first layer it may not pick the program or the database location either.
            if acc.is_none() {
                let d = super::schema::Global::default();
                c.global.claude_bin = d.claude_bin;
                c.global.data_dir = d.data_dir;
            }
        }
        acc = Some(match acc {
            Some(b) => merge_narrowing(b, c),
            None => c,
        });
    }
    acc.ok_or_else(|| ConfigError::Io("no config file found".into()))
}

pub fn default_paths(explicit: Option<&Path>) -> Vec<PathBuf> {
    let mut v = vec![PathBuf::from("/etc/neil/neil.toml")];
    if let Some(h) = std::env::var_os("HOME") {
        v.push(PathBuf::from(h).join(".config/neil/neil.toml"));
    }
    v.push(PathBuf::from("neil.toml"));
    if let Some(e) = explicit {
        v.push(e.to_path_buf());
    }
    v
}
