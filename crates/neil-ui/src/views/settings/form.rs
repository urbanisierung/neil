//! Sections, entries and fields of the Settings view, computed from the rendered draft and
//! the layered config. Renderer-free.
use neil_core::config::docs::{self, FieldDoc, FieldKind};
use neil_core::config::{Config, Layer, Origins};
use neil_core::onboard::write::{RefKind, Section};

/// A row of the section list.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub enum Sec {
    #[default]
    GetStarted,
    Profiles,
    Environments,
    Repos,
    Integrations,
    ConfigFile,
}

impl Sec {
    pub const ALL: [Sec; 6] = [
        Sec::GetStarted,
        Sec::Profiles,
        Sec::Environments,
        Sec::Repos,
        Sec::Integrations,
        Sec::ConfigFile,
    ];
    pub fn key(self) -> &'static str {
        match self {
            Sec::GetStarted => "setup",
            Sec::Profiles => "profiles",
            Sec::Environments => "environments",
            Sec::Repos => "repos",
            Sec::Integrations => "integrations",
            Sec::ConfigFile => "config",
        }
    }
    pub fn label(self) -> &'static str {
        match self {
            Sec::GetStarted => "Get started",
            Sec::Profiles => "Profiles",
            Sec::Environments => "Environments",
            Sec::Repos => "Repositories",
            Sec::Integrations => "Integrations",
            Sec::ConfigFile => "Config file",
        }
    }
    pub fn parse(k: &str) -> Option<Sec> {
        Self::ALL.into_iter().find(|s| s.key() == k)
    }
    /// The writer's keyed section behind a list + form section.
    pub fn section(self) -> Option<Section> {
        match self {
            Sec::Profiles => Some(Section::Profiles),
            Sec::Environments => Some(Section::Environments),
            Sec::Repos => Some(Section::Repos),
            _ => None,
        }
    }
    /// Prefix of this section's `FieldDoc` paths.
    fn prefix(self) -> &'static str {
        match self {
            Sec::Profiles => "profiles.<p>.",
            Sec::Environments => "environments.",
            Sec::Repos => "repos.",
            _ => "",
        }
    }
    /// The global key `*` sets to an entry's id.
    pub fn default_key(self) -> Option<&'static str> {
        match self {
            Sec::Profiles => Some("global.default_profile"),
            Sec::Environments => Some("global.default_environment"),
            _ => None,
        }
    }
}

/// One editable field of an entry: its name below the entry (`review_flow.auto_merge`) and
/// its docs.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Field {
    pub name: &'static str,
    pub doc: &'static FieldDoc,
}

/// The fields a section's form shows, in table order (the id is the entry's title and is
/// changed with rename).
pub fn fields(sec: Sec) -> Vec<Field> {
    let p = sec.prefix();
    if p.is_empty() {
        return vec![];
    }
    docs::FIELDS
        .iter()
        .filter_map(|d| {
            let name = d.path.strip_prefix(p)?;
            (!matches!(name, "id" | "slug")).then_some(Field { name, doc: d })
        })
        .collect()
}

/// An entry's ids in a config, in file order (profiles by name).
pub fn ids(sec: Sec, c: &Config) -> Vec<String> {
    match sec {
        Sec::Profiles => c.profiles.keys().cloned().collect(),
        Sec::Environments => c.environments.iter().map(|e| e.id.clone()).collect(),
        Sec::Repos => c.repos.iter().map(|r| r.slug.to_string()).collect(),
        _ => vec![],
    }
}

/// An entry as a TOML value.
pub fn entry(sec: Sec, c: &Config, id: &str) -> Option<toml::Value> {
    match sec {
        Sec::Profiles => c
            .profiles
            .get(id)
            .and_then(|p| toml::Value::try_from(p).ok()),
        Sec::Environments => c
            .environments
            .iter()
            .find(|e| e.id == id)
            .and_then(|e| toml::Value::try_from(e).ok()),
        Sec::Repos => c
            .repos
            .iter()
            .find(|r| r.slug.to_string() == id)
            .and_then(|r| toml::Value::try_from(r).ok()),
        _ => None,
    }
}

/// A field's value inside an entry (`None`: not set).
pub fn value(entry: &toml::Value, name: &str) -> Option<toml::Value> {
    let mut cur = entry;
    for seg in name.split('.') {
        cur = cur.get(seg)?;
    }
    match cur {
        toml::Value::Array(a) if a.is_empty() => None,
        toml::Value::String(s) if s.is_empty() => None,
        v => Some(v.clone()),
    }
}

/// A value as people read it (`cloud_env_id` in full: it is an identifier, D10).
pub fn show(v: &toml::Value) -> String {
    match v {
        toml::Value::String(s) => s.clone(),
        toml::Value::Boolean(b) => if *b { "on" } else { "off" }.into(),
        toml::Value::Array(a) => a.iter().map(show).collect::<Vec<_>>().join(", "),
        v => v.to_string(),
    }
}

/// The text a field's editor starts with.
pub fn edit_text(v: Option<&toml::Value>) -> String {
    v.map(show).unwrap_or_default()
}

/// Parse what was typed for a field of this kind. Empty: remove the key (`None`).
///
/// # Errors
/// A message for the row when the text is not a value of that kind.
pub fn parse(kind: FieldKind, text: &str) -> Result<Option<toml::Value>, String> {
    let t = text.trim();
    if t.is_empty() {
        return Ok(None);
    }
    let v = match kind {
        FieldKind::Bool => match t {
            "on" | "true" | "yes" => toml::Value::Boolean(true),
            "off" | "false" | "no" => toml::Value::Boolean(false),
            _ => return Err("on or off".into()),
        },
        FieldKind::Int { min, max } => {
            let n: i64 = t.parse().map_err(|_| "a whole number".to_string())?;
            if n < min || n > max {
                return Err(format!("between {min} and {max}"));
            }
            toml::Value::Integer(n)
        }
        FieldKind::Duration => {
            let n: i64 = t
                .parse()
                .map_err(|_| "seconds, a whole number".to_string())?;
            if n < 0 {
                return Err("seconds, 0 or more".into());
            }
            toml::Value::Integer(n)
        }
        FieldKind::Float => toml::Value::Float(t.parse().map_err(|_| "a number".to_string())?),
        FieldKind::Time => {
            let ok = t.split_once(':').is_some_and(|(h, m)| {
                h.len() == 2
                    && m.len() == 2
                    && h.parse::<u8>().is_ok_and(|h| h < 24)
                    && m.parse::<u8>().is_ok_and(|m| m < 60)
            });
            if !ok {
                return Err("a time of day as HH:MM".into());
            }
            toml::Value::String(t.into())
        }
        FieldKind::Enum(vals) => {
            if !vals.contains(&t) {
                return Err(format!("one of {}", vals.join(", ")));
            }
            toml::Value::String(t.into())
        }
        FieldKind::List(inner) => {
            let items = t
                .split(',')
                .map(str::trim)
                .filter(|s| !s.is_empty())
                .filter_map(|s| parse(*inner, s).transpose())
                .collect::<Result<Vec<_>, _>>()?;
            toml::Value::Array(items)
        }
        FieldKind::Opaque => return Err("edit this in the file (ctrl+e) or ask Claude (c)".into()),
        FieldKind::Text | FieldKind::MultiText | FieldKind::Path | FieldKind::Ref(_) => {
            toml::Value::String(t.into())
        }
    };
    Ok(Some(v))
}

/// The ids a reference may name, from the draft (`default` when no environment exists).
pub fn ref_options(k: RefKind, c: &Config) -> Vec<String> {
    match k {
        RefKind::Environment => neil_core::config::profile::environment_names(c),
        RefKind::Profile => c.profiles.keys().cloned().collect(),
        RefKind::Repo => c.repos.iter().map(|r| r.slug.to_string()).collect(),
    }
}

/// The origin key of an entry (`environments:<id>`, `profiles:<p>`, `repos:<slug>`).
pub fn origin_key(sec: Sec, id: &str) -> String {
    format!("{}:{id}", sec.key())
}

/// `Some(where)` when a layer stronger than the user file decides `key`: shown read-only.
pub fn stronger(origins: &Origins, key: &str) -> Option<String> {
    let o = origins.of(key);
    (o.layer > Layer::User).then(|| o.describe())
}

/// A field shows a picker (`Ref`, `Enum`, tick lists of them) rather than a line editor.
pub fn picks(kind: FieldKind) -> bool {
    match kind {
        FieldKind::Ref(_) | FieldKind::Enum(_) => true,
        FieldKind::List(k) => matches!(k, FieldKind::Ref(_) | FieldKind::Enum(_)),
        _ => false,
    }
}

/// The options of a picker field.
pub fn options(kind: FieldKind, c: &Config) -> Vec<String> {
    match kind {
        FieldKind::Ref(k) => ref_options(k, c),
        FieldKind::Enum(v) => v.iter().map(|s| (*s).to_string()).collect(),
        FieldKind::List(k) => options(*k, c),
        _ => vec![],
    }
}
