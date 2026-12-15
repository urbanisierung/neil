//! Which layer set a config key: computed from the raw TOML of each layer.
use super::load::cwd_allowed;
use std::ffi::OsString;
use std::path::{Path, PathBuf};

/// A config layer, weakest first.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum Layer {
    Default,
    System,
    User,
    Project,
    Env,
    Explicit,
}

impl Layer {
    pub fn label(self) -> &'static str {
        match self {
            Layer::Default => "default",
            Layer::System => "system",
            Layer::User => "user",
            Layer::Project => "project",
            Layer::Env => "env",
            Layer::Explicit => "--config",
        }
    }
}

/// The layer (and file) that decided a key.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Origin {
    pub layer: Layer,
    pub path: Option<PathBuf>,
}

impl Origin {
    fn default_() -> Self {
        Origin {
            layer: Layer::Default,
            path: None,
        }
    }
    /// `user (/home/x/.config/neil/neil.toml)`, or just `default`.
    pub fn describe(&self) -> String {
        match &self.path {
            Some(p) => format!("{} ({})", self.layer.label(), p.display()),
            None => self.layer.label().to_string(),
        }
    }
}

#[derive(Clone, Debug, PartialEq)]
struct RawLayer {
    layer: Layer,
    path: PathBuf,
    table: toml::Table,
}

/// Raw layer tables, weakest first.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Origins {
    layers: Vec<RawLayer>,
}

/// Classifies each path of [`super::load::default_paths_from`]: `/etc/neil/neil.toml` is
/// system, `neil.toml` project, the `NEIL_CONFIG` value env, user-level candidates user, and
/// anything else was given with `--config`.
pub fn classify_paths(paths: &[PathBuf], env: &dyn Fn(&str) -> Option<OsString>) -> Vec<Layer> {
    let user = super::load::user_paths(env);
    let neil_config = env("NEIL_CONFIG")
        .filter(|v| !v.is_empty())
        .map(PathBuf::from);
    paths
        .iter()
        .map(|p| {
            if p == Path::new("/etc/neil/neil.toml") {
                Layer::System
            } else if p == Path::new("neil.toml") {
                Layer::Project
            } else if neil_config.as_ref() == Some(p) {
                Layer::Env
            } else if user.contains(p) {
                Layer::User
            } else {
                Layer::Explicit
            }
        })
        .collect()
}

impl Origins {
    pub fn push(&mut self, layer: Layer, path: PathBuf, table: toml::Table) {
        self.layers.push(RawLayer { layer, path, table });
    }

    fn origin_of(l: &RawLayer) -> Origin {
        Origin {
            layer: l.layer,
            path: Some(l.path.clone()),
        }
    }

    /// Layers that may speak for `path` (a project file only for [`super::load::CWD_ALLOWED`]).
    fn eligible<'a>(&'a self, allowed_path: &'a str) -> impl Iterator<Item = &'a RawLayer> + 'a {
        self.layers
            .iter()
            .rev()
            .filter(move |l| l.layer != Layer::Project || cwd_allowed(allowed_path))
    }

    /// The last layer defining `key`: a scalar path (`notify.sound`) or an item key
    /// (`repos:<slug>`, `source:<id>`, `profiles:<p>`, `environments:<id>`, `wizard:<id>`,
    /// `bind:<key>`, `state:<n>`, `attention:<n>`, `queue:<n>`, `flow:<n>`, `group:<id>`,
    /// `write:<n>`). Keys no layer defines (or only an ignored project key) are `Default`.
    pub fn of(&self, key: &str) -> Origin {
        let found = match key.split_once(':') {
            Some((kind, id)) => self.of_item(kind, id),
            None => self
                .eligible(key)
                .find(|l| walk(&l.table, key).is_some())
                .map(Self::origin_of),
        };
        found.unwrap_or_else(Origin::default_)
    }

    fn of_item(&self, kind: &str, id: &str) -> Option<Origin> {
        // (is an array of tables, identifying field)
        let (array, field) = match kind {
            "repos" => (true, "slug"),
            "source" | "environments" | "wizard" => (true, "id"),
            "bind" => (true, "key"),
            "state" | "attention" | "queue" => (true, "name"),
            "profiles" | "flow" | "group" | "write" => (false, ""),
            _ => return None,
        };
        let has = |t: &toml::Table| -> bool {
            if array {
                items(t, kind)
                    .iter()
                    .any(|i| str_field(i, field) == Some(id))
            } else {
                t.get(kind)
                    .and_then(toml::Value::as_table)
                    .is_some_and(|m| m.contains_key(id))
            }
        };
        let allowed = if array {
            kind.to_string()
        } else {
            format!("{kind}.{id}")
        };
        // These lists are replaced as a whole by the last layer defining any entry.
        if matches!(kind, "state" | "attention" | "queue") {
            let last = self
                .eligible(&allowed)
                .find(|l| !items(&l.table, kind).is_empty())?;
            return has(&last.table).then(|| Self::origin_of(last));
        }
        self.eligible(&allowed)
            .find(|l| has(&l.table))
            .map(Self::origin_of)
    }
}

fn items<'a>(t: &'a toml::Table, kind: &str) -> &'a [toml::Value] {
    t.get(kind)
        .and_then(toml::Value::as_array)
        .map_or(&[][..], Vec::as_slice)
}

fn str_field<'a>(v: &'a toml::Value, field: &str) -> Option<&'a str> {
    v.get(field).and_then(toml::Value::as_str)
}

fn walk<'a>(t: &'a toml::Table, key: &str) -> Option<&'a toml::Value> {
    let mut it = key.split('.');
    let mut cur = t.get(it.next()?)?;
    for seg in it {
        cur = cur.as_table()?.get(seg)?;
    }
    Some(cur)
}
