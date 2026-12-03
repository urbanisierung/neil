//! The draft: edits to the user config file held in memory until `ctrl+s` (plan 3 §3.7).
//! Pure: rendering goes through the writer (`onboard::write::render`), which keeps comments
//! and order and refuses secret-named keys; nothing here touches a file.
use neil_core::ConfigError;
use neil_core::config::{Config, load_str};
use neil_core::onboard::write::{self, Edits, Mode, Op, Section};
use std::sync::Arc;

pub type ValidateFn = dyn Fn(&Config) -> Result<(), Vec<ConfigError>> + Send + Sync;

/// The app's validator (`config::validate` with its guard ceiling and rule compiler).
#[derive(Clone)]
pub struct Validator(pub Arc<ValidateFn>);

impl Validator {
    pub fn check(&self, c: &Config) -> Result<(), Vec<ConfigError>> {
        (self.0)(c)
    }
}

impl Default for Validator {
    /// Accepts every config that loads (until the app hands in its own).
    fn default() -> Self {
        Validator(Arc::new(|_| Ok(())))
    }
}

impl PartialEq for Validator {
    fn eq(&self, _: &Self) -> bool {
        true
    }
}

impl std::fmt::Debug for Validator {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("Validator")
    }
}

/// How many changes the draft holds (header and footer).
pub fn changes(e: &Edits) -> usize {
    e.sets.len() + e.remove.len() + e.ops.len()
}

/// Set a key outside the keyed sections (`global.default_environment`).
pub fn set(e: &mut Edits, path: &str, v: toml::Value) {
    // A key below a table this draft adds (`ledger.prices.<model>`): part of that table.
    for (p, t) in &mut e.sets {
        if let (Some(rest), toml::Value::Table(t)) = (
            path.strip_prefix(p.as_str())
                .and_then(|r| r.strip_prefix('.')),
            t,
        ) && !rest.contains('.')
        {
            t.insert(rest.to_string(), v);
            return;
        }
    }
    e.sets.retain(|(p, _)| p != path);
    e.remove.retain(|p| p != path);
    e.sets.push((path.to_string(), v));
}

/// Remove a key (`x`): drops a pending set; removes the key when the file has it.
pub fn unset(e: &mut Edits, base: Option<&str>, path: &str) {
    for (p, t) in &mut e.sets {
        if let (Some(rest), toml::Value::Table(t)) = (
            path.strip_prefix(p.as_str())
                .and_then(|r| r.strip_prefix('.')),
            t,
        ) && !rest.contains('.')
        {
            t.remove(rest);
            return;
        }
    }
    e.sets.retain(|(p, _)| p != path);
    if base.is_some_and(|t| write::has_key(t, path)) && !e.remove.iter().any(|p| p == path) {
        e.remove.push(path.to_string());
    }
}

/// Remove a table and every key below it (`ledger.prices.<model>`).
pub fn unset_tree(e: &mut Edits, base: Option<&str>, path: &str) {
    let below = format!("{path}.");
    e.sets.retain(|(p, _)| p != path && !p.starts_with(&below));
    e.remove.retain(|p| !p.starts_with(&below));
    if base.is_some_and(|t| write::has_key(t, path)) && !e.remove.iter().any(|p| p == path) {
        e.remove.push(path.to_string());
    }
}

/// Set (`Some`) or remove (`None`) one field of an entry. A pending change of the same field
/// is replaced; `present`: the field is in the draft as rendered now (only then is a removal
/// written).
pub fn field(
    e: &mut Edits,
    section: Section,
    id: &str,
    name: &str,
    v: Option<toml::Value>,
    present: bool,
) {
    for op in &mut e.ops {
        if let Op::Update {
            section: s,
            id: i,
            set,
            unset,
        } = op
            && *s == section
            && i == id
        {
            set.retain(|(f, _)| f != name);
            unset.retain(|f| f != name);
        }
        if let Op::Add {
            section: s,
            id: i,
            fields,
        } = op
            && *s == section
            && i == id
        {
            // A field of an entry added in this draft: change the addition itself.
            fields.retain(|(f, _)| f != name);
            if let Some(v) = v {
                fields.push((name.to_string(), v));
            }
            return;
        }
    }
    e.ops.retain(
        |op| !matches!(op, Op::Update { set, unset, .. } if set.is_empty() && unset.is_empty()),
    );
    let (set, unset) = match v {
        Some(v) => (vec![(name.to_string(), v)], vec![]),
        None if present => (vec![], vec![name.to_string()]),
        None => return,
    };
    if let Some(Op::Update {
        section: s,
        id: i,
        set: s2,
        unset: u2,
    }) = e.ops.last_mut()
        && *s == section
        && i == id
    {
        s2.extend(set);
        u2.extend(unset);
        return;
    }
    e.ops.push(Op::Update {
        section,
        id: id.to_string(),
        set,
        unset,
    });
}

/// The user file with the draft applied, as text and as a config (not yet validated).
#[derive(Clone, Debug, PartialEq)]
pub struct Rendered {
    pub text: String,
    pub cfg: Config,
}

/// Apply the draft to `base` (the user file's text; `None`: no file yet). A result that does
/// not load (a value of the wrong type, a secret-named key) is an error.
pub fn render(base: Option<&str>, e: &Edits) -> Result<Rendered, String> {
    let mode = if base.is_some() {
        Mode::Edit
    } else {
        Mode::New
    };
    let text = write::render(base, e, mode, &|_| Ok(())).map_err(|x| x.to_string())?;
    let cfg = load_str(&text).map_err(|x| x.to_string())?;
    Ok(Rendered { text, cfg })
}

/// The validator's messages for a rendered draft (empty: valid).
pub fn problems(cfg: &Config, v: &Validator) -> Vec<String> {
    v.check(cfg)
        .err()
        .unwrap_or_default()
        .iter()
        .map(ToString::to_string)
        .collect()
}

/// What `ctrl+s` would write: the full check (`render`), or in safe mode `render_repair`
/// (no problem the file did not already have).
pub fn save_text(
    base: Option<&str>,
    e: &Edits,
    v: &Validator,
    repair: bool,
) -> Result<String, String> {
    let check = |c: &Config| v.check(c);
    match (repair, base) {
        (true, Some(b)) => write::render_repair(b, e, &check),
        _ => {
            let mode = if base.is_some() {
                Mode::Edit
            } else {
                Mode::New
            };
            write::render(base, e, mode, &check)
        }
    }
    .map_err(|x| x.to_string())
}

/// Lines that differ, `-old` / `+new`, between the unchanged head and tail.
pub fn diff(old: &str, new: &str) -> Vec<String> {
    let a: Vec<&str> = old.lines().collect();
    let b: Vec<&str> = new.lines().collect();
    let head = a.iter().zip(&b).take_while(|(x, y)| x == y).count();
    let tail = a[head..]
        .iter()
        .rev()
        .zip(b[head..].iter().rev())
        .take_while(|(x, y)| x == y)
        .count();
    let mut out: Vec<String> = a[head..a.len() - tail]
        .iter()
        .map(|l| format!("-{l}"))
        .collect();
    out.extend(b[head..b.len() - tail].iter().map(|l| format!("+{l}")));
    out
}
