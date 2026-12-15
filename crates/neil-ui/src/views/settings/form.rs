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
    Subscriptions,
    Workflows,
    Notifications,
    Integrations,
    Plugins,
    Keys,
    Ledger,
    Web,
    Backup,
    Updates,
    Advanced,
    ConfigFile,
}

/// How a section is edited.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Shape {
    /// `enter` opens an existing overlay or the file.
    Overlay,
    /// Entries of a keyed section of the writer (list + form).
    Keyed,
    /// Groups of plain keys (one form per group, see [`groups`]).
    Flat,
    /// A read-only list (Keys, Workflows, Plugins).
    List,
}

impl Sec {
    pub const ALL: [Sec; 16] = [
        Sec::GetStarted,
        Sec::Profiles,
        Sec::Environments,
        Sec::Repos,
        Sec::Subscriptions,
        Sec::Workflows,
        Sec::Notifications,
        Sec::Integrations,
        Sec::Plugins,
        Sec::Keys,
        Sec::Ledger,
        Sec::Web,
        Sec::Backup,
        Sec::Updates,
        Sec::Advanced,
        Sec::ConfigFile,
    ];
    pub fn key(self) -> &'static str {
        match self {
            Sec::GetStarted => "setup",
            Sec::Profiles => "profiles",
            Sec::Environments => "environments",
            Sec::Repos => "repos",
            Sec::Subscriptions => "subscriptions",
            Sec::Workflows => "workflows",
            Sec::Notifications => "notifications",
            Sec::Integrations => "integrations",
            Sec::Plugins => "plugins",
            Sec::Keys => "keys",
            Sec::Ledger => "ledger",
            Sec::Web => "web",
            Sec::Backup => "backup",
            Sec::Updates => "updates",
            Sec::Advanced => "advanced",
            Sec::ConfigFile => "config",
        }
    }
    pub fn label(self) -> &'static str {
        match self {
            Sec::GetStarted => "Get started",
            Sec::Profiles => "Profiles",
            Sec::Environments => "Environments",
            Sec::Repos => "Repositories",
            Sec::Subscriptions => "Subscriptions",
            Sec::Workflows => "Workflows",
            Sec::Notifications => "Notifications",
            Sec::Integrations => "Integrations",
            Sec::Plugins => "Plugins",
            Sec::Keys => "Keys",
            Sec::Ledger => "Ledger",
            Sec::Web => "Web",
            Sec::Backup => "Backup",
            Sec::Updates => "Updates",
            Sec::Advanced => "Advanced",
            Sec::ConfigFile => "Config file",
        }
    }
    pub fn parse(k: &str) -> Option<Sec> {
        Self::ALL.into_iter().find(|s| s.key() == k)
    }
    pub fn shape(self) -> Shape {
        match self {
            Sec::GetStarted | Sec::Integrations | Sec::ConfigFile => Shape::Overlay,
            Sec::Profiles | Sec::Environments | Sec::Repos | Sec::Subscriptions => Shape::Keyed,
            Sec::Keys | Sec::Workflows | Sec::Plugins => Shape::List,
            _ => Shape::Flat,
        }
    }
    /// The writer's keyed section behind a list + form section.
    pub fn section(self) -> Option<Section> {
        match self {
            Sec::Profiles => Some(Section::Profiles),
            Sec::Environments => Some(Section::Environments),
            Sec::Repos => Some(Section::Repos),
            Sec::Subscriptions => Some(Section::Subscription),
            _ => None,
        }
    }
    /// Prefix of this section's `FieldDoc` paths.
    fn prefix(self) -> &'static str {
        match self {
            Sec::Profiles => "profiles.<p>.",
            Sec::Environments => "environments.",
            Sec::Repos => "repos.",
            Sec::Subscriptions => "subscription.",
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
        Sec::Subscriptions => c.subscription.iter().map(|s| s.id.clone()).collect(),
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
        Sec::Subscriptions => c
            .subscription
            .iter()
            .find(|s| s.id == id)
            .and_then(|s| toml::Value::try_from(s).ok()),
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

/// [`parse`] for the field `name`: a profile's `cloud_scope` and `repos` take patterns
/// separated by commas or spaces, each `owner/*` or `owner/name`, with `!` before either to
/// exclude it; everything else is parsed by its kind.
///
/// # Errors
/// A message for the row when the text is not a value of that field.
pub fn parse_field(
    sec: super::Sec,
    name: &str,
    kind: FieldKind,
    text: &str,
) -> Result<Option<toml::Value>, String> {
    if !(sec == super::Sec::Profiles && matches!(name, "cloud_scope" | "repos")) {
        return parse(kind, text);
    }
    let mut items: Vec<&str> = vec![];
    for p in text
        .split(|c: char| c == ',' || c.is_whitespace())
        .filter(|s| !s.is_empty())
    {
        if !neil_core::cloud_discovery::valid_scope(p) {
            return Err(format!(
                "{p:?}: use owner/*, owner/name, or ! before either"
            ));
        }
        if !items.contains(&p) {
            items.push(p);
        }
    }
    Ok((!items.is_empty()).then(|| {
        toml::Value::Array(
            items
                .into_iter()
                .map(|p| toml::Value::String(p.into()))
                .collect(),
        )
    }))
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

/// Subscription fields that only one kind reads.
const GITHUB_ONLY: &[&str] = &["repos", "events", "labels", "ignore_authors"];
const CLAUDE_ONLY: &[&str] = &[
    "connector",
    "target",
    "tools",
    "model",
    "max_budget_usd",
    "max_runs_per_day",
];

/// The fields of a subscription of this kind (`github`, `claude`; another: all).
pub fn sub_fields(kind: &str) -> Vec<Field> {
    let other: &[&str] = match kind {
        "github" => CLAUDE_ONLY,
        "claude" => GITHUB_ONLY,
        _ => &[],
    };
    fields(Sec::Subscriptions)
        .into_iter()
        .filter(|f| !other.contains(&f.name))
        .collect()
}

/// A form of plain keys in a flat section: a table of the config (`notify`,
/// `notify.kinds.ci_failed`, `ledger.prices.<model>`) or a rule table shown read-only.
#[derive(Clone, Debug, PartialEq)]
pub struct Group {
    pub id: String,
    /// Config path of the table.
    pub path: String,
    /// Prefix of its `FieldDoc` paths; empty: no form (shown as TOML, read-only).
    pub doc: &'static str,
    /// Field names under `doc` that belong to other groups.
    pub skip: &'static [&'static str],
    /// `d` removes the whole table (a price override).
    pub removable: bool,
}

fn g(id: &str, path: &str, doc: &'static str, skip: &'static [&'static str]) -> Group {
    Group {
        id: id.into(),
        path: path.into(),
        doc,
        skip,
        removable: false,
    }
}

/// Tables shown read-only in Advanced: rule tables and lists with no form.
const RAW: &[&str] = &[
    "light",
    "source",
    "state",
    "flow",
    "attention",
    "queue",
    "group",
    "bind",
    "wizard",
    "write",
    "web",
    "bridges",
];

/// The groups of a flat section (the price overrides of `c` in Ledger).
pub fn groups(sec: Sec, c: &Config) -> Vec<Group> {
    match sec {
        Sec::Notifications => {
            let mut v = vec![g("general", "notify", "notify.", &["kinds.", "rules."])];
            v.extend(neil_core::config::schema::NOTIFY_KINDS.iter().map(|k| {
                g(
                    &format!("kind: {k}"),
                    &format!("notify.kinds.{k}"),
                    "notify.kinds.<kind>.",
                    &[],
                )
            }));
            v.push(g("rules", "notify.rules", "", &[]));
            v
        }
        Sec::Ledger => {
            let mut v = vec![
                g("general", "ledger", "ledger.", &["prices."]),
                g("plan limits", "limits", "limits.", &[]),
            ];
            v.extend(c.ledger.prices.keys().map(|m| Group {
                removable: true,
                ..g(
                    &format!("price: {m}"),
                    &format!("ledger.prices.{m}"),
                    "ledger.prices.<model>.",
                    &[],
                )
            }));
            v
        }
        Sec::Web => vec![
            g("web page", "surface.web", "surface.web.", &[]),
            g("remote control", "surface.remote", "surface.remote.", &[]),
        ],
        Sec::Backup => vec![g("backup", "backup", "backup.", &[])],
        Sec::Updates => vec![g("updates", "update", "update.", &[])],
        Sec::Advanced => {
            let mut v = vec![
                g("global", "global", "global.", &[]),
                g("thresholds", "thresholds", "thresholds.", &[]),
                g("overlay", "overlay", "overlay.", &[]),
                g("prompts", "prompts", "prompts.", &[]),
                g("diary", "diary", "diary.", &[]),
                g("organize", "organize", "organize.", &[]),
                g("rail", "rail", "rail.", &[]),
                g("open", "open", "open.", &[]),
                g("narro", "integrations.narro", "integrations.narro.", &[]),
            ];
            v.extend(RAW.iter().map(|r| g(r, r, "", &[])));
            v
        }
        _ => vec![],
    }
}

/// The fields of a group, in table order.
pub fn group_fields(gr: &Group) -> Vec<Field> {
    if gr.doc.is_empty() {
        return vec![];
    }
    docs::FIELDS
        .iter()
        .filter_map(|d| {
            let name = d.path.strip_prefix(gr.doc)?;
            (!gr.skip.iter().any(|s| name.starts_with(s))).then_some(Field { name, doc: d })
        })
        .collect()
}

/// The config as one TOML value (what the flat forms read).
pub fn tree(c: &Config) -> Option<toml::Value> {
    toml::Value::try_from(c).ok()
}

/// The value at a dotted path.
pub fn walk<'a>(v: &'a toml::Value, path: &str) -> Option<&'a toml::Value> {
    path.split('.').try_fold(v, |cur, seg| cur.get(seg))
}

/// A table of the config as TOML lines under its own header (read-only groups).
pub fn toml_lines(v: Option<&toml::Value>, path: &str) -> Vec<String> {
    let Some(v) = v else {
        return vec!["(not set)".into()];
    };
    let mut cur = v.clone();
    for seg in path.rsplit('.') {
        let mut t = toml::Table::new();
        t.insert(seg.to_string(), cur);
        cur = toml::Value::Table(t);
    }
    let text = toml::to_string_pretty(&cur).unwrap_or_default();
    let v: Vec<String> = text.lines().map(String::from).collect();
    if v.iter().all(|l| l.trim().is_empty() || l.starts_with('[')) {
        return vec!["(not set)".into()];
    }
    v
}

#[cfg(test)]
mod scope_tests {
    use super::*;
    use crate::views::settings::Sec;
    use neil_core::config::docs::FieldKind;

    #[test]
    fn scopes_take_excludes_and_say_how_to_write_them() {
        let k = FieldKind::List(&FieldKind::Text);
        for name in ["cloud_scope", "repos"] {
            let v = parse_field(Sec::Profiles, name, k, "acme/* !acme/secret").unwrap();
            assert_eq!(v.unwrap().as_array().unwrap().len(), 2);
            for bad in ["!", "!!a/b"] {
                let e = parse_field(Sec::Profiles, name, k, bad).unwrap_err();
                assert!(e.contains("! before either"), "{e}");
            }
        }
    }
}
