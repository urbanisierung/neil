//! Settings lens (4.5): every config key, edited in place and saved on each edit.
//!
//! Sections and fields come from the schema (`config::docs::FIELDS`, see [`DEFS`]); each
//! kind has a control ([`form::control`]). The data is the hub's (`HubHooks::load` of
//! `ViewId::Settings`, run by [`crate::app::Jobs`] off the loop thread). A committed edit is
//! rendered by the writer, checked with the app's validator and posted as
//! `io::Request::Save`; the next load carries it out. An invalid edit is never written: its
//! problem shows under the field. `u` / `ctrl+z` undo the last save (`io::Request::Undo`).
//! A new entry that needs more fields stays an unsaved draft until it is valid; `a` on an
//! array section opens a form of its required fields (probed from the schema). `E` opens the
//! file in `$EDITOR`. While open, a job checks the file every 2 s (and the hub's `changed`
//! channel): it reloads, or with an edit open it only says so.

use crate::rt::{Fx, MouseAct, MouseIn};
use crate::ui::form::{self, Control, Ed, Items, Line};
use crate::ui::vlist::{ListState, nav};
use crate::ui::{Node, RenderCx, Role, Text, Widget, col, modal, row, text};
use crate::{App, Msg as RootMsg};
use neil_core::config::docs::{self, FieldDoc, FieldKind};
use neil_core::config::{Config, load_str, schema::NOTIFY_KINDS};
use neil_core::onboard::write::{self, Edits, Op, Section};
use neil_ui::prefs::{self, Prefs};
use neil_ui::views::settings::{Data, draft, form as gform, io};
use ratatui::buffer::Buffer;
use ratatui::crossterm::event::{KeyCode, KeyEvent, KeyModifiers};
use ratatui::layout::{Direction, Rect};
use std::rc::Rc;
use std::sync::Arc;
use toml::Value;

/// How the entries of a section are found.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Shape {
    /// One table (`notify`).
    Single,
    /// A map of entries (`profiles.<p>`); fixed ids, or (empty) the config's keys.
    Map(&'static [&'static str]),
    /// An array of tables, identified by this field.
    Array(&'static str),
}

/// One section of the list: a config table and the schema paths below `doc`.
#[derive(Debug)]
pub struct Def {
    pub key: &'static str,
    pub label: &'static str,
    pub doc: &'static str,
    pub shape: Shape,
    /// The writer's keyed section (add, delete, rename keep references right).
    pub writer: Option<Section>,
}

const fn d(
    key: &'static str,
    label: &'static str,
    doc: &'static str,
    shape: Shape,
    writer: Option<Section>,
) -> Def {
    Def {
        key,
        label,
        doc,
        shape,
        writer,
    }
}

const S: Shape = Shape::Single;
const M: Shape = Shape::Map(&[]);

/// Every section, in list order. Each schema path belongs to the def with the longest
/// matching `doc` prefix ([`def_of`]).
pub const DEFS: &[Def] = &[
    d("global", "General", "global.", S, None),
    d(
        "profiles",
        "Profiles",
        "profiles.<p>.",
        M,
        Some(Section::Profiles),
    ),
    d(
        "environments",
        "Environments",
        "environments.",
        Shape::Array("id"),
        Some(Section::Environments),
    ),
    d(
        "repos",
        "Repositories",
        "repos.",
        Shape::Array("slug"),
        Some(Section::Repos),
    ),
    d(
        "subscription",
        "Subscriptions",
        "subscription.",
        Shape::Array("id"),
        Some(Section::Subscription),
    ),
    d(
        "source",
        "Sources",
        "source.",
        Shape::Array("id"),
        Some(Section::Source),
    ),
    d("notify", "Notifications", "notify.", S, None),
    d(
        "notify.kinds",
        "Notification kinds",
        "notify.kinds.<kind>.",
        Shape::Map(&NOTIFY_KINDS),
        None,
    ),
    d("prompts", "Prompts", "prompts.", S, None),
    d("thresholds", "Thresholds", "thresholds.", S, None),
    d("ui", "Interface", "ui.", S, None),
    d("rail", "Rail", "rail.", S, None),
    d("open", "Browser", "open.", S, None),
    d("keys", "Keys", "keys.", S, None),
    d("shell", "Shell", "shell.", S, None),
    d("allow_rules", "Allow rules", "allow_rules.", S, None),
    d("agent", "Agents", "agent.", Shape::Array("name"), None),
    d(
        "command",
        "Saved commands",
        "command.",
        Shape::Array("name"),
        None,
    ),
    d(
        "project",
        "Claude projects",
        "project.",
        Shape::Array("name"),
        None,
    ),
    d("ledger", "Ledger", "ledger.", S, None),
    d("limits", "Plan limits", "limits.", S, None),
    d("ledger.prices", "Prices", "ledger.prices.<model>.", M, None),
    d("diary", "Diary", "diary.", S, None),
    d("organize", "Organize", "organize.", S, None),
    d("notes", "Notes", "notes.", S, None),
    d("config_agent", "Config agent", "config_agent.", S, None),
    d("grants", "Session grants", "grants.", S, None),
    d("retention", "Retention", "retention.", S, None),
    d("backup", "Backup", "backup.", S, None),
    d("update", "Updates", "update.", S, None),
    d("surface", "Web and remote", "surface.", S, None),
    d("integrations", "Integrations", "integrations.", S, None),
    d("plugins", "Plugins", "plugins.", Shape::Array("name"), None),
    d("bridges", "Bridges", "bridges.", S, None),
    d("overlay", "Overlay", "overlay.", S, None),
    d("light", "Light", "light.", S, None),
    d("group", "Groups", "group.<id>.", M, None),
    d(
        "bind",
        "Key bindings",
        "bind.",
        Shape::Array("key"),
        Some(Section::Bind),
    ),
    d(
        "state",
        "States",
        "state.",
        Shape::Array("name"),
        Some(Section::State),
    ),
    d("flow", "Flows", "flow.<n>.", M, None),
    d(
        "attention",
        "Attention",
        "attention.",
        Shape::Array("name"),
        Some(Section::Attention),
    ),
    d(
        "queue",
        "Queues",
        "queue.",
        Shape::Array("name"),
        Some(Section::Queue),
    ),
    d(
        "wizard",
        "Wizards",
        "wizard.",
        Shape::Array("id"),
        Some(Section::Wizard),
    ),
    d("write", "Writes", "write.<n>.", M, None),
    d(
        "web.view",
        "Web views",
        "web.view.",
        Shape::Array("id"),
        Some(Section::WebView),
    ),
    d("device", "This device", "device.", S, None),
    d("review_loop", "Review loop", "review_loop.", S, None),
    d("mentions", "Mentions", "mentions.", S, None),
    d("focus", "Focus", "focus.", S, None),
];

/// The page the Plugins rows open (`Enter` on `docs`).
pub const PLUGINS_DOCS_URL: &str =
    "https://github.com/urbanisierung/neil/blob/main/docs/PLUGINS.md";
/// Why a plugin row cannot be edited here.
const PLUGINS_LOCK: &str = "managed with `neil plugin` (install, enable, remove)";

/// The rows of "Plugins": one entry per installed plugin, read-only (`neil plugin` changes
/// them, never this lens). `docs` opens [`PLUGINS_DOCS_URL`].
pub static PLUGIN_DOCS: [FieldDoc; 5] = [
    dev(
        "plugins.enabled",
        "Whether the plugin runs. Turn it on with `neil plugin enable <name>`.",
        "`false`",
        FieldKind::Bool,
    ),
    dev(
        "plugins.version",
        "The installed version.",
        "—",
        FieldKind::Text,
    ),
    dev(
        "plugins.granted",
        "The capabilities you granted it; it can use nothing else.",
        "—",
        FieldKind::Text,
    ),
    dev(
        "plugins.description",
        "What the plugin says it does.",
        "—",
        FieldKind::Text,
    ),
    dev(
        "plugins.docs",
        "Press Enter to open the plugin guide in your browser.",
        "—",
        FieldKind::Text,
    ),
];

/// The "Plugins" table: the installed plugins as the rows read them.
fn plugins_table(d: &Data) -> Value {
    Value::Array(
        (d.plugins.iter())
            .map(|p| {
                let mut t = toml::Table::new();
                t.insert("name".into(), Value::String(p.name.clone()));
                t.insert("enabled".into(), Value::Boolean(p.enabled));
                t.insert("version".into(), Value::String(p.version.clone()));
                t.insert("granted".into(), Value::String(p.granted.clone()));
                t.insert("description".into(), Value::String(p.description.clone()));
                t.insert("docs".into(), Value::String(PLUGINS_DOCS_URL.into()));
                Value::Table(t)
            })
            .collect(),
    )
}

/// The rows of "This device": the keys of `ui-prefs.toml`, shown and written through
/// `neil_ui::prefs` (never through the config writer, never synced).
pub static DEVICE_DOCS: [FieldDoc; 5] = [
    dev(
        "device.theme",
        "Colours for a light or dark terminal. Not synced.",
        "`dark`",
        FieldKind::Enum(prefs::DEVICE[0].1),
    ),
    dev(
        "device.auto_advance",
        "Move to the next item after an answer: `auto`, `key` or `off`. Not synced.",
        "`auto`",
        FieldKind::Enum(prefs::DEVICE[1].1),
    ),
    dev(
        "device.send_delay_s",
        "Seconds you can cancel a send; 0 sends at once. Not synced.",
        "`0`",
        FieldKind::Int {
            min: 0,
            max: neil_ui::stage::send_delay::MAX_DELAY_S as i64,
        },
    ),
    dev(
        "device.group_by",
        "Group the sidebar by `repo` or `status`; `config` follows neil.toml. Not synced.",
        "`config`",
        FieldKind::Enum(prefs::DEVICE[3].1),
    ),
    dev(
        "device.intro",
        "Show the first-run card on Stage. Not synced.",
        "`on`",
        FieldKind::Enum(prefs::DEVICE[4].1),
    ),
];

const fn dev(
    path: &'static str,
    summary: &'static str,
    default: &'static str,
    kind: FieldKind,
) -> FieldDoc {
    FieldDoc {
        path,
        summary,
        default,
        tier: neil_core::config::docs::Tier::Later,
        step: None,
        kind,
    }
}

/// The def a schema path belongs to (the longest `doc` prefix).
pub fn def_of(path: &str) -> Option<usize> {
    DEFS.iter()
        .enumerate()
        .filter(|(_, d)| path.starts_with(d.doc))
        .max_by_key(|(_, d)| d.doc.len())
        .map(|(i, _)| i)
}

/// The row name of a schema path in its def, and whether it is a composite: a value with
/// user-named keys or nested tables (`flow.<n>.stage`), edited as one TOML value.
pub fn name_of(def: &Def, doc: &'static FieldDoc) -> (&'static str, bool) {
    let rest = &doc.path[def.doc.len()..];
    let nested = rest.contains('<')
        || doc.path.starts_with("wizard.steps.")
        || doc.path.starts_with("flow.<n>.problems.");
    if nested {
        (rest.split('.').next().unwrap_or(rest), true)
    } else {
        (rest, false)
    }
}

/// One field of one entry.
#[derive(Clone, Debug)]
pub struct Row {
    pub doc: &'static FieldDoc,
    pub name: &'static str,
    pub ctl: Control,
    /// The schema path this row covers (`flow.<n>.stage` covers `flow.<n>.stage.<s>.when`).
    pub covers: String,
    pub entry: usize,
    /// The key in the user file (`None`: no entry yet, or set in another layer only).
    pub path: Option<String>,
    /// The value in effect.
    pub value: Option<Value>,
    /// The user file sets it.
    pub user: bool,
    /// A stronger layer decides it: who.
    pub lock: Option<String>,
}

impl Row {
    /// The id of this row for errors and selection.
    pub fn key(&self) -> &str {
        self.path.as_deref().unwrap_or(&self.covers)
    }
}

#[derive(Clone, Debug)]
pub struct Entry {
    pub id: String,
    /// Its table in the user file (`profiles.work`, `source[1]`).
    pub at: Option<String>,
    pub lock: Option<String>,
    pub default: bool,
    /// No entry exists: the rows show the schema only.
    pub template: bool,
}

#[derive(Clone, Debug)]
pub enum Item {
    Entry(usize),
    Row(Box<Row>),
}

#[derive(Clone, Debug)]
pub struct Sec {
    pub def: usize,
    pub entries: Vec<Entry>,
    pub items: Vec<Item>,
}

/// Sections, entries and rows of one load (built once per load, shared by the view).
#[derive(Debug, Default)]
pub struct Model {
    pub secs: Vec<Sec>,
    /// The config the pickers read their options from.
    pub cfg: Option<Config>,
}

impl Model {
    pub fn rows(&self) -> impl Iterator<Item = &Row> {
        self.secs.iter().flat_map(|s| {
            s.items.iter().filter_map(|i| match i {
                Item::Row(r) => Some(&**r),
                Item::Entry(_) => None,
            })
        })
    }
}

/// The value at a dotted path; `name[i]` indexes an array.
fn walk<'a>(v: &'a Value, path: &str) -> Option<&'a Value> {
    path.split('.').try_fold(v, |cur, seg| {
        match seg
            .strip_suffix(']')
            .and_then(|s| s.split_once('['))
            .and_then(|(n, i)| Some((n, i.parse::<usize>().ok()?)))
        {
            Some((n, i)) => cur.get(n)?.get(i),
            None => cur.get(seg),
        }
    })
}

fn stronger(o: &neil_core::config::Origins, key: &str) -> Option<String> {
    gform::stronger(o, key)
}

/// Builds the model from a load (and the unsaved draft, rendered, when there is one).
pub fn build(d: &Data, draft: Option<&draft::Rendered>) -> Model {
    build_with(d, draft, &Prefs::default())
}

/// The "This device" table: the prefs as the rows read them.
fn device_table(p: &Prefs) -> Value {
    let mut t = toml::Table::new();
    for (k, _) in prefs::DEVICE {
        let v = p.device_get(k).unwrap_or_default();
        t.insert(
            (*k).into(),
            match v.parse::<i64>() {
                Ok(n) if k == "send_delay_s" => Value::Integer(n),
                _ => Value::String(v),
            },
        );
    }
    Value::Table(t)
}

/// [`build`] with this device's preferences.
pub fn build_with(d: &Data, draft: Option<&draft::Rendered>, p: &Prefs) -> Model {
    let text = draft.map(|r| r.text.as_str()).or(d.text.as_deref());
    let user = text
        .and_then(|t| t.parse::<toml::Table>().ok())
        .map_or_else(|| Value::Table(toml::Table::new()), Value::Table);
    let cfg = draft
        .map(|r| r.cfg.clone())
        .or_else(|| d.layered.as_deref().cloned())
        .or_else(|| text.and_then(|t| load_str(t).ok()));
    let mut user = user;
    let mut eff = cfg
        .as_ref()
        .and_then(gform::tree)
        .unwrap_or_else(|| user.clone());
    for v in [&mut user, &mut eff] {
        if let Value::Table(t) = v {
            t.insert("device".into(), device_table(p));
        }
    }
    if let Value::Table(t) = &mut eff {
        t.insert("plugins".into(), plugins_table(d));
    }
    let none = Value::Table(toml::Table::new());
    let (dp, de) = cfg.as_ref().map_or((None, None), |c| {
        (
            Some(c.global.default_profile.clone()),
            c.global.default_environment.clone(),
        )
    });
    let mut fields: Vec<Vec<&'static FieldDoc>> = vec![vec![]; DEFS.len()];
    for f in (docs::FIELDS.iter())
        .chain(DEVICE_DOCS.iter())
        .chain(PLUGIN_DOCS.iter())
    {
        if let Some(i) = def_of(f.path) {
            fields[i].push(f);
        }
    }
    let mut secs = Vec::with_capacity(DEFS.len());
    for (di, def) in DEFS.iter().enumerate() {
        let e_all = walk(&eff, def.key);
        let u_all = walk(&user, def.key);
        // (entry, its value in effect, in the user file)
        let mut ents: Vec<(Entry, Option<&Value>, Option<&Value>)> = vec![];
        let ent = |id: String, at, lock| Entry {
            default: (def.key == "profiles" && dp.as_deref() == Some(id.as_str()))
                || (def.key == "environments" && de.as_deref() == Some(id.as_str())),
            id,
            at,
            lock,
            template: false,
        };
        match def.shape {
            Shape::Single => ents.push((
                ent(def.key.into(), Some(def.key.into()), None),
                e_all,
                u_all,
            )),
            Shape::Map(fixed) => {
                let mut ids: Vec<String> = fixed.iter().map(|s| (*s).to_string()).collect();
                if fixed.is_empty() {
                    for t in [e_all, u_all].into_iter().flatten() {
                        for k in t.as_table().into_iter().flat_map(|t| t.keys()) {
                            if !ids.contains(k) {
                                ids.push(k.clone());
                            }
                        }
                    }
                }
                for id in ids {
                    let lock = stronger(&d.origins, &format!("{}:{id}", def.key));
                    let (e, u) = (
                        e_all.and_then(|t| t.get(&id)),
                        u_all.and_then(|t| t.get(&id)),
                    );
                    let at = format!("{}.{id}", def.key);
                    ents.push((ent(id, Some(at), lock), e, u));
                }
            }
            Shape::Array(idf) => {
                let us = u_all.and_then(Value::as_array);
                for e in e_all.and_then(Value::as_array).into_iter().flatten() {
                    let id = e.get(idf).map(gform::show).unwrap_or_default();
                    let ix = us.and_then(|a| {
                        a.iter()
                            .position(|u| u.get(idf).map(gform::show).as_deref() == Some(&id))
                    });
                    let item = format!("{}:{id}", def.key);
                    let lock = match ix {
                        _ if def.key == "plugins" => Some(PLUGINS_LOCK.to_string()),
                        Some(_) => stronger(&d.origins, &item),
                        None => Some(d.origins.of(&item).describe()),
                    };
                    let u = ix.and_then(|i| us?.get(i));
                    let at = ix.map(|i| format!("{}[{i}]", def.key));
                    ents.push((ent(id, at, lock), Some(e), u));
                }
            }
        }
        if ents.is_empty() {
            let mut e = ent("(none yet)".into(), None, None);
            e.template = true;
            ents.push((e, None, None));
        }
        let mut items = vec![];
        for (ei, (e, ev, uv)) in ents.iter().enumerate() {
            if def.shape != Shape::Single {
                items.push(Item::Entry(ei));
            }
            let mut last = "";
            for f in &fields[di] {
                let (name, composite) = name_of(def, f);
                if composite && name == last {
                    continue;
                }
                last = name;
                let path = e.at.as_ref().map(|a| format!("{a}.{name}"));
                let lock = e.lock.clone().or_else(|| {
                    (def.shape != Shape::Single || e.at.is_some())
                        .then(|| path.as_deref().and_then(|p| stronger(&d.origins, p)))
                        .flatten()
                        .filter(|_| !matches!(def.shape, Shape::Array(_)))
                });
                items.push(Item::Row(Box::new(Row {
                    doc: f,
                    name,
                    ctl: if composite {
                        Control::Toml
                    } else {
                        form::control(f.kind)
                    },
                    covers: format!("{}{name}", def.doc),
                    entry: ei,
                    value: walk(ev.unwrap_or(&none), name).cloned(),
                    user: uv.and_then(|u| walk(u, name)).is_some(),
                    path,
                    lock,
                })));
            }
        }
        secs.push(Sec {
            def: di,
            entries: ents.into_iter().map(|(e, _, _)| e).collect(),
            items,
        });
    }
    Model { secs, cfg }
}

/// Every term of `q` is in the row's path, entry or summary, or (fuzzy) a subsequence of
/// its path.
pub fn matches(q: &str, r: &Row, entry: &str) -> bool {
    let path = r.path.as_deref().unwrap_or(&r.covers).to_lowercase();
    let hay = format!("{} {entry} {path} {}", r.covers, r.doc.summary).to_lowercase();
    q.to_lowercase().split_whitespace().all(|t| {
        let mut it = path.chars();
        hay.contains(t) || t.chars().all(|c| it.any(|h| h == c))
    })
}

/// Loads the settings data inline (tests): the seq of the pending request, if any.
pub type LoadFn = dyn Fn(Option<u64>) -> Option<Data>;

#[derive(Clone, Debug)]
pub enum Ask {
    Add,
    Rename(String),
}

/// The open popup (one at a time).
#[derive(Clone, Debug)]
pub enum Pop {
    /// One value of fixed options (`ticks`: several).
    Pick {
        opts: Vec<String>,
        sel: usize,
        ticks: Option<Vec<bool>>,
    },
    /// A list of free values.
    List {
        items: Vec<String>,
        sel: usize,
        edit: Option<Line>,
    },
    /// Read-only lines: the structured view of a value, or the diff of the last save.
    View {
        title: String,
        lines: Vec<String>,
        sel: usize,
    },
    Prompt {
        ask: Ask,
        line: Line,
    },
    Confirm {
        text: String,
        edits: Box<Edits>,
    },
    /// A new array entry: its id, then its required fields.
    Form {
        section: Section,
        fields: Vec<(&'static FieldDoc, Line)>,
        sel: usize,
        err: Option<String>,
    },
}

/// The search: the query and the matching rows (section, item).
#[derive(Clone, Debug, Default)]
pub struct Search {
    pub line: Line,
    pub typing: bool,
    pub hits: Rc<Vec<(usize, usize)>>,
}

/// The Settings lens state (`App::settings`).
#[derive(Default)]
pub struct State {
    pub open: bool,
    pub data: Option<Arc<Data>>,
    pub model: Rc<Model>,
    /// The selected section.
    pub sec: usize,
    /// The selected item of the fields pane.
    pub sel: usize,
    /// Keys go to the fields pane (else the section list).
    pub fields: bool,
    pub search: Option<Search>,
    /// The inline editor of the selected row.
    pub edit: Option<Line>,
    pub pop: Option<Pop>,
    /// A problem of a row: (row key, message). Shown under that row.
    pub err: Option<(String, String)>,
    pub msg: Option<String>,
    /// The last load failed: why (shown in `danger`, `r` retries).
    pub fail: Option<String>,
    /// This device's preferences (`ui-prefs.toml`), once read.
    pub prefs: Prefs,
    pub prefs_ok: bool,
    /// The request a load must answer.
    pub pending: Option<u64>,
    saving: Option<String>,
    /// A new entry that is not valid yet (not written).
    pub draft: Edits,
    /// Sections that wait for a restart after a save.
    pub restart: Vec<String>,
    pub last_diff: Vec<String>,
    /// Tests: load inline instead of through the app's jobs.
    pub loader: Option<Rc<LoadFn>>,
    /// `E` opens the file here (tests fake it).
    pub editor: crate::views::dialogs::memory::Editor,
    /// How the disk check looks at the file (tests fake it: no clock, no sleeping).
    pub stat: Stat,
    /// The 2 s disk check is armed.
    polling: bool,
    disk: Arc<std::sync::Mutex<Probe>>,
    secs_list: Rc<ListState>,
    items_list: Rc<ListState>,
}

/// Looks at the file: given the mtime seen last, the mtime now and, when it differs, the
/// file's `content_hash`.
pub type StatFn = dyn Fn(
        &std::path::Path,
        Option<std::time::SystemTime>,
    ) -> (Option<std::time::SystemTime>, Option<String>)
    + Send
    + Sync;

#[derive(Clone)]
pub struct Stat(pub Arc<StatFn>);

impl Default for Stat {
    fn default() -> Self {
        Self(Arc::new(|path, last| {
            let m = std::fs::metadata(path).and_then(|m| m.modified()).ok();
            let hash =
                (m != last).then(|| write::content_hash(std::fs::read(path).ok().as_deref()));
            (m, hash)
        }))
    }
}

/// What the disk check saw last: the file's mtime, the hub's `changed` receiver.
#[derive(Default)]
struct Probe {
    mtime: Option<std::time::SystemTime>,
    rx: Option<tokio::sync::broadcast::Receiver<neil_ui::registry::ViewId>>,
}

/// Messages of the Settings lens.
#[derive(Clone, Debug)]
pub enum Msg {
    Open,
    Close,
    Reload,
    Loaded(Option<Arc<Data>>),
    /// This device's preferences were read (`None`: not readable here).
    Device(Option<Box<Prefs>>),
    /// The file changed on disk (its `content_hash`), or the hub says so (`None`).
    Disk(Option<String>),
    /// Time for the next disk check.
    Poll,
    Paste(String),
    Key(KeyEvent),
    Click(String, Option<usize>),
    Wheel(String, i32),
    /// A line for the status row (a job's answer).
    Say(String),
}

fn root(m: Msg) -> RootMsg {
    RootMsg::Lens(super::Msg::Settings(m))
}

/// The open key (`ctrl+6`, as the GUI's `GoView(Settings)`; `ctrl+,` where the terminal
/// sends it) and, while open, every key but `ctrl+q`. `None`: not this lens's key.
pub fn key(app: &App, k: &KeyEvent) -> Option<Option<RootMsg>> {
    let ctrl = k.modifiers.contains(KeyModifiers::CONTROL);
    if !app.settings.open {
        return (ctrl && matches!(k.code, KeyCode::Char('6' | ','))).then(|| Some(root(Msg::Open)));
    }
    if ctrl && k.code == KeyCode::Char('q') {
        return None;
    }
    Some(Some(root(Msg::Key(*k))))
}

/// Mouse while open: clicks select (a second click on the selection activates it), the
/// wheel scrolls. Never needed: every action has a key.
pub fn mouse(_app: &App, ev: &MouseIn) -> Option<RootMsg> {
    let t = ev.target.as_ref()?;
    let id = t.id.to_string();
    match ev.act {
        MouseAct::Click { .. } => Some(root(Msg::Click(id, t.item))),
        MouseAct::Wheel(n) => Some(root(Msg::Wheel(id, i32::from(n) * 3))),
        _ => None,
    }
}

/// Paste while open: into the line being edited.
pub fn paste(app: &App, t: String) -> Option<RootMsg> {
    app.settings.open.then(|| root(Msg::Paste(t)))
}

fn paste_into(s: &mut State, t: &str) {
    let l = match &mut s.pop {
        Some(
            Pop::Prompt { line, .. }
            | Pop::List {
                edit: Some(line), ..
            },
        ) => Some(line),
        Some(Pop::Form {
            fields, sel, err, ..
        }) => {
            *err = None;
            fields.get_mut(*sel).map(|f| &mut f.1)
        }
        Some(_) => None,
        None => s
            .edit
            .as_mut()
            .or(s.search.as_mut().filter(|q| q.typing).map(|q| &mut q.line)),
    };
    if let Some(l) = l {
        l.insert(t);
        if s.edit.is_none() && s.pop.is_none() {
            rehit(s);
        }
    }
}

/// One disk check off the loop (the file's mtime, then its hash; the hub's `changed`), and
/// the next one in 2 s while the lens is open.
fn poll(app: &mut App) {
    let s = &mut app.settings;
    let Some(j) = app.jobs.as_ref().filter(|_| s.open) else {
        s.polling = false;
        return;
    };
    let path = s.data.as_ref().and_then(|d| d.path.clone());
    let (probe, stat) = (s.disk.clone(), s.stat.clone());
    j.blocking(move |h| {
        let mut p = probe.lock().unwrap_or_else(|e| e.into_inner());
        if p.rx.is_none() {
            p.rx = h.hub.as_ref().map(|x| x.changed.subscribe());
        }
        let mut hub = false;
        while let Some(Ok(v)) = p.rx.as_mut().map(|r| r.try_recv()) {
            hub |= v == neil_ui::registry::ViewId::Settings;
        }
        look(&mut p, std::path::Path::new(&path?), &stat, hub)
    });
    j.after(std::time::Duration::from_secs(2), || root(Msg::Poll));
}

/// One look at the file: its new hash when the mtime moved, else the hub's word, else nothing.
fn look(p: &mut Probe, path: &std::path::Path, stat: &Stat, hub: bool) -> Option<RootMsg> {
    let (m, hash) = (stat.0)(path, p.mtime);
    if m != p.mtime {
        p.mtime = m;
        return Some(root(Msg::Disk(hash)));
    }
    hub.then(|| root(Msg::Disk(None)))
}

/// One disk check now, without the hub (tests drive the 2 s poll through this).
pub fn check_disk(s: &State) -> Option<RootMsg> {
    let path = s.data.as_ref()?.path.clone()?;
    let mut p = s.disk.lock().unwrap_or_else(|e| e.into_inner());
    look(&mut p, std::path::Path::new(&path), &s.stat, false)
}

/// The file changed: reload, unless an edit is in progress (then only say so).
fn disk(app: &mut App, hash: Option<String>) {
    let s = &mut app.settings;
    let same = matches!((&hash, &s.data), (Some(h), Some(d)) if *h == d.hash);
    if !s.open || s.pending.is_some() || same {
        return;
    }
    if s.edit.is_some() || s.pop.is_some() || draft::changes(&s.draft) > 0 {
        return say(s, "The file changed on disk: r to reload.");
    }
    say(s, "The file changed on disk: reloaded.");
    load(app);
}

fn compact(app: &App) -> bool {
    app.cols < 100
}

/// The current list: (section, item) pairs of the fields pane.
fn list_len(s: &State) -> usize {
    match &s.search {
        Some(q) => q.hits.len(),
        None => s.model.secs.get(s.sec).map_or(0, |x| x.items.len()),
    }
}

fn at(s: &State, i: usize) -> Option<(usize, usize)> {
    match &s.search {
        Some(q) => q.hits.get(i).copied(),
        None => (i < list_len(s)).then_some((s.sec, i)),
    }
}

fn cur(s: &State) -> Option<(usize, &Item)> {
    let (si, ii) = at(s, s.sel)?;
    Some((si, s.model.secs.get(si)?.items.get(ii)?))
}

fn cur_row(s: &State) -> Option<(usize, Row)> {
    match cur(s)? {
        (si, Item::Row(r)) => Some((si, (**r).clone())),
        _ => None,
    }
}

/// The entry the selection is on (header or one of its rows).
fn cur_entry(s: &State) -> Option<(usize, Entry)> {
    let (si, it) = cur(s)?;
    let ei = match it {
        Item::Entry(e) => *e,
        Item::Row(r) => r.entry,
    };
    Some((si, s.model.secs[si].entries.get(ei)?.clone()))
}

fn rehit(s: &mut State) {
    if let Some(q) = &mut s.search {
        let mut hits = vec![];
        if !q.line.text.trim().is_empty() {
            for (si, sec) in s.model.secs.iter().enumerate() {
                for (ii, it) in sec.items.iter().enumerate() {
                    if let Item::Row(r) = it
                        && matches(&q.line.text, r, &sec.entries[r.entry].id)
                    {
                        hits.push((si, ii));
                    }
                }
            }
        }
        q.hits = Rc::new(hits);
    }
    s.sel = s.sel.min(list_len(s).saturating_sub(1));
}

fn rebuild(s: &mut State) {
    let Some(d) = s.data.clone() else {
        s.model = Rc::new(build_with(&Data::default(), None, &s.prefs));
        return;
    };
    let r = (draft::changes(&s.draft) > 0)
        .then(|| draft::render(d.text.as_deref(), &s.draft).ok())
        .flatten();
    s.model = Rc::new(build_with(&d, r.as_ref(), &s.prefs));
    s.sec = s.sec.min(s.model.secs.len().saturating_sub(1));
    rehit(s);
}

fn load(app: &mut App) {
    let seq = app.settings.pending;
    if let Some(f) = app.settings.loader.clone() {
        let d = f(seq).map(Arc::new);
        loaded(app, d);
        return;
    }
    let Some(j) = &app.jobs else {
        app.settings.fail = Some("Settings are not available here (no app)".into());
        return;
    };
    j.blocking(move |h| {
        let d = h
            .hub
            .as_ref()
            .and_then(|hub| (hub.load)(neil_ui::registry::ViewId::Settings))
            .and_then(|v| match v {
                neil_ui::views::ViewData::Settings(d) => Some(Arc::new(d)),
                _ => None,
            });
        Some(root(Msg::Loaded(d)))
    });
}

/// Reads this device's preferences on a job (the file is never read on the loop).
fn load_prefs(app: &mut App) {
    if app.settings.prefs_ok {
        return;
    }
    if let Some(j) = &app.jobs {
        j.blocking(|h| {
            let p = h.prefs_dir.as_deref().map(|d| Box::new(prefs::load(d)));
            Some(root(Msg::Device(p)))
        });
    }
}

/// Writes one "This device" row: the new value is shown at once, the file is written on a
/// job. Not synced, not the config writer.
fn set_device(app: &mut App, key: &str, v: Option<Value>) -> bool {
    let name = key.strip_prefix("device.").unwrap_or(key);
    let s = &mut app.settings;
    let new = match v {
        Some(v) => s.prefs.device_set(name, &gform::show(&v)),
        None => s.prefs.device_set(name, device_default(name)),
    };
    match new {
        Ok(p) => {
            s.prefs = p;
            s.err = None;
            say(s, "Saved on this device (not synced).");
            rebuild(s);
            if let Some(j) = &app.jobs {
                j.blocking(move |h| {
                    let dir = h.prefs_dir.as_deref()?;
                    // The file also holds the live view state; keep what is there.
                    let mut now = prefs::load(dir);
                    for (k, _) in prefs::DEVICE {
                        if let Some(v) = p.device_get(k) {
                            now = now.device_set(k, &v).unwrap_or(now);
                        }
                    }
                    let _ = prefs::save(dir, now);
                    None
                });
            }
            true
        }
        Err(m) => {
            s.err = Some((key.into(), m));
            false
        }
    }
}

fn device_default(name: &str) -> &'static str {
    match name {
        "theme" => "dark",
        "auto_advance" => "auto",
        "send_delay_s" => "0",
        "group_by" => "config",
        _ => "on",
    }
}

fn loaded(app: &mut App, d: Option<Arc<Data>>) {
    let s = &mut app.settings;
    let Some(d) = d else {
        s.fail = Some("the app gave no settings".into());
        s.pending = None;
        return;
    };
    s.fail = None;
    if let (Some(_), Some(done)) = (s.pending, d.done.as_deref()) {
        s.pending = None;
        let key = s.saving.take();
        s.msg = Some(match &done.outcome {
            io::Outcome::Saved { restart } => {
                for r in restart {
                    if !s.restart.contains(r) {
                        s.restart.push(r.clone());
                    }
                }
                if restart.is_empty() {
                    "Saved.".into()
                } else {
                    format!("Saved. Restart Neil to apply: {}.", restart.join(", "))
                }
            }
            io::Outcome::Undone => {
                s.last_diff.clear();
                "Undone: the file is as it was before the last save.".into()
            }
            io::Outcome::Changed => "The file changed on disk: reloaded, try again.".into(),
            io::Outcome::Failed(m) => {
                s.err = key.map(|k| (k, m.clone()));
                format!("Not saved: {m}")
            }
            o => format!("{o:?}"),
        });
    } else if s.pending.is_some() && d.done.is_none() {
        s.pending = None;
    }
    s.data = Some(d);
    rebuild(s);
}

fn say(s: &mut State, m: impl Into<String>) {
    s.msg = Some(m.into());
}

/// Applies one change: saved when valid, else refused under the row (`key`). A new entry
/// that is not valid yet stays in the draft.
fn commit(app: &mut App, key: &str, f: impl FnOnce(&mut Edits, Option<&str>)) -> bool {
    let s = &mut app.settings;
    let Some(d) = s.data.clone() else {
        say(s, "Settings are not loaded yet.");
        return false;
    };
    if let Some(why) = &d.read_only {
        s.err = Some((key.into(), format!("Read-only: {why}")));
        return false;
    }
    if s.pending.is_some() {
        say(s, "Saving… one moment.");
        return false;
    }
    let mut e = s.draft.clone();
    f(&mut e, d.text.as_deref());
    if draft::changes(&e) == 0 {
        say(s, "Nothing to change.");
        return false;
    }
    if let Err(m) = draft::render(d.text.as_deref(), &e) {
        s.err = Some((key.into(), m));
        return false;
    }
    let repair = d.layered.is_none() || !d.problems.is_empty();
    match draft::save_text(d.text.as_deref(), &e, &d.validator, repair) {
        Ok(new) => {
            s.last_diff = draft::diff(d.text.as_deref().unwrap_or(""), &new);
            let seq = io::next_seq();
            io::post(io::Request::Save {
                seq,
                edits: e,
                base_hash: d.hash.clone(),
                repair,
            });
            s.draft = Edits::default();
            s.pending = Some(seq);
            s.saving = Some(key.into());
            s.err = None;
            s.edit = None;
            s.pop = None;
            say(s, "Saving…");
            load(app);
            true
        }
        Err(m) if e.ops.iter().any(|o| matches!(o, Op::Add { .. })) => {
            s.draft = e;
            s.err = None;
            s.edit = None;
            s.pop = None;
            say(
                s,
                format!("Not saved yet: {m} Fill in the new entry; u drops it."),
            );
            rebuild(s);
            true
        }
        Err(m) => {
            s.err = Some((key.into(), m));
            false
        }
    }
}

/// Sets (`Some`) or resets (`None`) the value of a row.
fn set_value(app: &mut App, si: usize, r: &Row, v: Option<Value>) -> bool {
    let def = &DEFS[app.settings.model.secs[si].def];
    let ent = app.settings.model.secs[si].entries[r.entry].clone();
    let key = r.key().to_string();
    if def.key == "device" {
        return set_device(app, &key, v);
    }
    if ent.template {
        let how = if def.writer.is_some() || def.shape == M {
            "a adds one"
        } else {
            "add one in the config file"
        };
        say(&mut app.settings, format!("No {} yet: {how}.", def.label));
        return false;
    }
    if let Some(l) = &r.lock {
        app.settings.err = Some((key, format!("Set by {l}: change it there.")));
        return false;
    }
    let Some(path) = r.path.clone() else {
        return false;
    };
    if let (Some(section), Shape::Array(idf)) = (def.writer, def.shape)
        && r.name == idf
    {
        let Some(to) = v.as_ref().map(gform::show) else {
            app.settings.err = Some((key, "An entry needs its id.".into()));
            return false;
        };
        return commit(app, &key, |e, _| {
            e.ops.push(Op::Rename {
                section,
                from: ent.id.clone(),
                to,
            });
        });
    }
    commit(app, &key, |e, base| match v {
        Some(v @ (Value::Table(_) | Value::Array(_)))
            if base.is_some_and(|b| write::has_key(b, &path)) =>
        {
            e.remove.push(path.clone());
            e.sets.push((path, v));
        }
        Some(v) => draft::set(e, &path, v),
        None => draft::unset(e, base, &path),
    })
}

fn opts(s: &State, kind: FieldKind) -> Vec<String> {
    s.model
        .cfg
        .as_ref()
        .map(|c| gform::options(kind, c))
        .unwrap_or_else(|| gform::options(kind, &Config::default()))
}

fn edit_text(r: &Row) -> String {
    match (r.ctl, &r.value) {
        (Control::Toml, Some(v)) => v.to_string(),
        (Control::MultiText, v) => gform::edit_text(v.as_ref()).replace('\n', "\\n"),
        (_, v) => gform::edit_text(v.as_ref()),
    }
}

fn parse(r: &Row, t: &str) -> Result<Option<Value>, String> {
    match r.ctl {
        Control::Toml if t.trim().is_empty() => Ok(None),
        Control::Toml => format!("v = {t}")
            .parse::<toml::Table>()
            .map_err(|e| format!("not a TOML value: {}", e.message()))
            .map(|mut t| t.remove("v")),
        Control::MultiText => gform::parse(r.doc.kind, &t.replace("\\n", "\n")),
        _ => gform::parse(r.doc.kind, t),
    }
}

/// `Enter` on the selection.
fn activate(app: &mut App) {
    let s = &mut app.settings;
    let Some((si, it)) = cur(s) else { return };
    let r = match it {
        Item::Entry(_) => {
            s.sel += 1;
            return;
        }
        Item::Row(r) => (**r).clone(),
    };
    if r.doc.path == "plugins.docs" {
        open_plugin_docs(app);
        return;
    }
    if r.lock.is_some() || r.path.is_none() {
        set_value(app, si, &r, None);
        return;
    }
    if r.doc.path == CHROME_FIELD && chrome_pick(s, &r) {
        return;
    }
    match r.ctl {
        Control::Toggle => toggle(app),
        Control::Cycle | Control::Pick => {
            let mut o = vec!["(default)".to_string()];
            o.extend(opts(s, r.doc.kind));
            let now = r.value.as_ref().map(gform::show);
            let sel = o.iter().position(|x| Some(x) == now.as_ref()).unwrap_or(0);
            s.pop = Some(Pop::Pick {
                opts: o,
                sel,
                ticks: None,
            });
        }
        Control::Ticks => {
            let o = opts(s, r.doc.kind);
            let now: Vec<String> = r
                .value
                .as_ref()
                .and_then(Value::as_array)
                .map(|a| a.iter().map(gform::show).collect())
                .unwrap_or_default();
            let ticks = o.iter().map(|x| now.contains(x)).collect();
            s.pop = Some(Pop::Pick {
                opts: o,
                sel: 0,
                ticks: Some(ticks),
            });
        }
        Control::List => {
            let items = r
                .value
                .as_ref()
                .and_then(Value::as_array)
                .map(|a| a.iter().map(gform::show).collect())
                .unwrap_or_default();
            s.pop = Some(Pop::List {
                items,
                sel: 0,
                edit: None,
            });
        }
        Control::Toml => {
            s.pop = Some(Pop::View {
                title: r.key().to_string(),
                lines: gform::toml_lines(r.value.as_ref(), r.name),
                sel: 0,
            });
        }
        _ => s.edit = Some(Line::new(edit_text(&r))),
    }
}

/// Opens the plugin guide in the browser (a job; the hook is the integrations hub's).
fn open_plugin_docs(app: &mut App) {
    let Some(j) = &app.jobs else {
        say(&mut app.settings, "Open it yourself: docs/PLUGINS.md");
        return;
    };
    say(&mut app.settings, format!("Opening {PLUGINS_DOCS_URL}"));
    j.blocking(|h| {
        let f = h.integrations.as_ref()?.open_url.clone();
        f(PLUGINS_DOCS_URL).err().map(|e| root(Msg::Say(e)))
    });
}

/// The field whose Enter lists the Chrome profiles (name and folder) to choose from.
const CHROME_FIELD: &str = "open.chrome_profile";

/// Open the Chrome profile picker. `false`: no profiles to list (Chrome absent), so the
/// field takes typed text; while the list is still being read, says so and keeps the keys.
fn chrome_pick(s: &mut State, r: &Row) -> bool {
    let Some(list) = neil_core::browser::chrome_profiles_cached() else {
        s.err = Some((
            r.key().to_string(),
            "Reading Chrome's profiles: press Enter again".into(),
        ));
        return true;
    };
    if list.is_empty() {
        return false;
    }
    let mut o = vec!["(default)".to_string()];
    o.extend(neil_core::browser::chrome_pick_options(&list));
    let now = r.value.as_ref().and_then(Value::as_str).unwrap_or_default();
    let sel = o
        .iter()
        .position(|x| !now.is_empty() && neil_core::browser::chrome_dir_of(x) == now)
        .unwrap_or(0);
    s.pop = Some(Pop::Pick {
        opts: o,
        sel,
        ticks: None,
    });
    true
}

fn toggle(app: &mut App) {
    let Some((si, r)) = cur_row(&app.settings) else {
        return;
    };
    let v = match r.ctl {
        Control::Toggle => {
            let now = r.value.as_ref().and_then(Value::as_bool).unwrap_or(false);
            Value::Boolean(!now)
        }
        Control::Cycle => {
            let o = opts(&app.settings, r.doc.kind);
            let now = r.value.as_ref().map(gform::show);
            let i = o
                .iter()
                .position(|x| Some(x) == now.as_ref())
                .map_or(0, |i| (i + 1) % o.len());
            Value::String(o[i].clone())
        }
        _ => return activate(app),
    };
    set_value(app, si, &r, Some(v));
}

fn step(app: &mut App, by: i64) {
    let Some((si, r)) = cur_row(&app.settings) else {
        return;
    };
    let now = r.value.as_ref().and_then(Value::as_integer).unwrap_or(0);
    let n = match r.ctl {
        Control::Int { min, max } => (now + by).clamp(min, max),
        Control::Seconds => (now + by).max(0),
        _ => return,
    };
    set_value(app, si, &r, Some(Value::Integer(n)));
}

fn list_values(r: &Row, items: &[String]) -> Result<Option<Value>, String> {
    let FieldKind::List(inner) = r.doc.kind else {
        return Err("not a list".into());
    };
    let scope = r.covers.starts_with("profiles.<p>.") && matches!(r.name, "cloud_scope" | "repos");
    let mut out = vec![];
    for it in items.iter().map(|s| s.trim()).filter(|s| !s.is_empty()) {
        if scope && !neil_core::cloud_discovery::valid_scope(it) {
            return Err(format!(
                "{it:?}: use owner/*, owner/name, or ! before either"
            ));
        }
        out.extend(gform::parse(*inner, it)?);
    }
    Ok((!out.is_empty()).then_some(Value::Array(out)))
}

fn entry_op(app: &mut App, c: char) {
    let s = &mut app.settings;
    let Some((si, e)) = cur_entry(s) else { return };
    let def = &DEFS[s.model.secs[si].def];
    let section = def.writer;
    let label = def.label;
    match c {
        'a' => {
            if let (Some(section), Shape::Array(idf)) = (section, def.shape) {
                let mut fields: Vec<_> = docs::get(&format!("{}{idf}", def.doc))
                    .into_iter()
                    .chain(required(def, idf))
                    .map(|f| (f, Line::default()))
                    .collect();
                if fields.is_empty() {
                    return;
                }
                fields.truncate(12);
                s.pop = Some(Pop::Form {
                    section,
                    fields,
                    sel: 0,
                    err: None,
                });
            } else if section.is_some() || (def.shape == M) {
                s.pop = Some(Pop::Prompt {
                    ask: Ask::Add,
                    line: Line::default(),
                });
            } else if matches!(def.shape, Shape::Map(f) if !f.is_empty()) {
                say(s, format!("{label}: the entries are fixed."));
            } else {
                say(
                    s,
                    format!("{label}: add a new entry in the config file; edit it here after."),
                );
            }
        }
        _ if e.template => say(s, format!("No {label} yet.")),
        _ if e.lock.is_some() => say(
            s,
            format!("Set by {}: change it there.", e.lock.unwrap_or_default()),
        ),
        'R' => match section {
            Some(_) => {
                s.pop = Some(Pop::Prompt {
                    ask: Ask::Rename(e.id.clone()),
                    line: Line::new(e.id),
                })
            }
            None => say(s, "Entries of this section do not rename."),
        },
        '*' => {
            let k = match def.key {
                "profiles" => "global.default_profile",
                "environments" => "global.default_environment",
                _ => return say(s, "Only a profile or an environment can be the default."),
            };
            let id = e.id.clone();
            commit(app, k, |x, _| draft::set(x, k, Value::String(id)));
        }
        'd' => {
            let mut x = Edits::default();
            let base = s.data.as_ref().and_then(|d| d.text.clone());
            let what;
            if let Some(section) = section {
                let refs = base
                    .as_deref()
                    .and_then(|t| write::references(t, section, &e.id).ok())
                    .unwrap_or_default();
                let other = s.model.secs[si]
                    .entries
                    .iter()
                    .find(|o| o.id != e.id && !o.template)
                    .map(|o| o.id.clone());
                if !refs.is_empty() && other.is_none() {
                    return say(
                        s,
                        format!(
                            "{} is used by {}: change those first.",
                            e.id,
                            refs.join(", ")
                        ),
                    );
                }
                let reassign_to = other.filter(|_| !refs.is_empty());
                what = match &reassign_to {
                    Some(o) => format!("Delete {}? Its references move to {o}.", e.id),
                    None => format!("Delete {}?", e.id),
                };
                x.ops.push(Op::Remove {
                    section,
                    id: e.id.clone(),
                    reassign_to,
                });
            } else if let Some(at) = &e.at {
                if matches!(def.shape, Shape::Array(_)) {
                    x.remove.push(at.clone());
                } else {
                    draft::unset_tree(&mut x, base.as_deref(), at);
                }
                what = format!("Delete {} {}?", label, e.id);
            } else {
                return;
            }
            if draft::changes(&x) == 0 {
                return say(s, "Nothing in your file to delete.");
            }
            s.pop = Some(Pop::Confirm {
                text: what,
                edits: Box::new(x),
            });
        }
        _ => {}
    }
}

fn prompt_done(app: &mut App, ask: Ask, id: String) {
    let s = &mut app.settings;
    let Some((si, _)) = cur(s).map(|(si, _)| (si, ())) else {
        return;
    };
    let def = &DEFS[s.model.secs[si].def];
    let id = id.trim().to_string();
    if id.is_empty() || id.contains(['.', '"', ' ', '[', ']']) {
        return say(s, "An id without dots, quotes, brackets or spaces.");
    }
    let (section, key) = (def.writer, def.key);
    let ok = match (ask, section) {
        (Ask::Add, Some(section)) => {
            add_entry(app, si, section, id, vec![]);
            return;
        }
        (Ask::Add, None) => commit(app, key, |e, _| {
            draft::set(e, &format!("{key}.{id}"), Value::Table(toml::Table::new()))
        }),
        (Ask::Rename(from), Some(section)) => commit(app, key, |e, _| {
            e.ops.push(Op::Rename {
                section,
                from,
                to: id.clone(),
            })
        }),
        _ => false,
    };
    if ok {
        select_entry(app, si, &id);
    }
}

/// Adds an entry through the writer and selects it.
fn add_entry(
    app: &mut App,
    si: usize,
    section: Section,
    id: String,
    mut fields: Vec<(String, Value)>,
) -> bool {
    let key = DEFS[app.settings.model.secs[si].def].key;
    let first_env = key == "environments"
        && app.settings.model.secs[si]
            .entries
            .iter()
            .all(|e| e.template);
    if section == Section::Subscription && !fields.iter().any(|(k, _)| k == "kind") {
        fields.push(("kind".into(), Value::String("github".into())));
    }
    let ok = commit(app, key, |e, _| {
        e.ops.push(Op::Add {
            section,
            id: id.clone(),
            fields,
        });
        if first_env {
            draft::set(e, "global.default_environment", Value::String(id.clone()));
        }
    });
    if ok {
        select_entry(app, si, &id);
    }
    ok
}

/// The fields a new `[[def]]` entry must have besides its id: what the loader reports
/// missing, one at a time (a sample value fills each in for the next try).
fn required(def: &Def, idf: &str) -> Vec<&'static FieldDoc> {
    let mut entry = vec![(idf, Value::String("x".into()))];
    let mut out = vec![];
    for _ in 0..12 {
        let body: String = entry.iter().map(|(k, v)| format!("{k} = {v}\n")).collect();
        let Err(neil_core::ConfigError::Parse { msg, .. }) =
            load_str(&format!("[[{}]]\n{body}", def.key))
        else {
            break;
        };
        let Some(f) = msg
            .strip_prefix("missing field `")
            .and_then(|m| m.split('`').next())
            .and_then(|n| docs::get(&format!("{}{n}", def.doc)))
        else {
            break;
        };
        let v = match f.kind {
            FieldKind::Bool => Value::Boolean(false),
            FieldKind::Int { min, .. } => Value::Integer(min),
            FieldKind::Duration => Value::Integer(60),
            FieldKind::Float => Value::Float(0.0),
            FieldKind::List(_) => Value::Array(vec![]),
            _ => Value::String("x".into()),
        };
        entry.push((&f.path[def.doc.len()..], v));
        out.push(f);
    }
    out
}

/// The form's answer: the id and the other fields (all required); `Err`: what is wrong.
fn form_done(
    fields: &[(&'static FieldDoc, Line)],
) -> Result<(String, Vec<(String, Value)>), String> {
    let mut out = vec![];
    for (f, l) in fields {
        let t = l.text.trim();
        let name = f.path.rsplit('.').next().unwrap_or(f.path);
        let v = match form::control(f.kind) {
            _ if t.is_empty() => return Err(format!("{name} is required.")),
            Control::Toml => Some(
                format!("v = {t}")
                    .parse::<toml::Table>()
                    .ok()
                    .and_then(|mut x| x.remove("v"))
                    .unwrap_or_else(|| Value::String(t.into())),
            ),
            _ => gform::parse(f.kind, t).map_err(|m| format!("{name}: {m}"))?,
        };
        out.extend(v.map(|v| (name.to_string(), v)));
    }
    let id = out.first().map(|(_, v)| gform::show(v)).unwrap_or_default();
    Ok((id, out.split_off(1.min(out.len()))))
}

fn select_entry(app: &mut App, si: usize, id: &str) {
    let s = &mut app.settings;
    s.pop = None;
    if let Some(sec) = s.model.secs.get(si)
        && let Some(i) = sec
            .items
            .iter()
            .position(|it| matches!(it, Item::Entry(e) if sec.entries[*e].id == id))
    {
        s.search = None;
        s.sec = si;
        s.sel = i;
        s.fields = true;
        s.items_list.follow();
    }
}

fn undo(app: &mut App) {
    let s = &mut app.settings;
    if draft::changes(&s.draft) > 0 {
        s.draft = Edits::default();
        say(s, "Dropped the unsaved new entry.");
        rebuild(s);
        return;
    }
    if s.pending.is_some() {
        return say(s, "Saving… one moment.");
    }
    if !s.data.as_ref().is_some_and(|d| d.can_undo) {
        return say(s, "Nothing to undo.");
    }
    let seq = io::next_seq();
    io::post(io::Request::Undo { seq });
    s.pending = Some(seq);
    say(s, "Undoing…");
    load(app);
}

/// What a key in a popup asks for, once the popup is back in its place.
enum Do {
    Keep,
    Close,
    Prompt(Ask, String),
    Commit(Box<Edits>),
    Set(Option<Value>),
    List(Vec<String>),
    EditToml,
}

fn pop_key(app: &mut App, k: &KeyEvent) {
    let Some(mut pop) = app.settings.pop.take() else {
        return;
    };
    let ch = match k.code {
        KeyCode::Char(c) if !k.modifiers.contains(KeyModifiers::CONTROL) => Some(c),
        _ => None,
    };
    let todo = match &mut pop {
        Pop::Prompt { ask, line } => match line.key(k) {
            Ed::Submit => Do::Prompt(ask.clone(), line.text.clone()),
            Ed::Cancel => Do::Close,
            _ => Do::Keep,
        },
        Pop::Confirm { edits, .. } => match (k.code, ch) {
            (KeyCode::Enter, _) | (_, Some('y' | 'd')) => Do::Commit(edits.clone()),
            (KeyCode::Esc, _) | (_, Some('n' | 'q')) => Do::Close,
            _ => Do::Keep,
        },
        Pop::View { lines, sel, .. } => {
            if let Some(n) = nav(k, *sel, lines.len(), 10) {
                *sel = n;
                Do::Keep
            } else if ch == Some('e') {
                Do::EditToml
            } else if matches!(k.code, KeyCode::Esc | KeyCode::Enter) || ch == Some('q') {
                Do::Close
            } else {
                Do::Keep
            }
        }
        Pop::Pick { opts, sel, ticks } => {
            if let Some(n) = nav(k, *sel, opts.len(), 10) {
                *sel = n;
                Do::Keep
            } else if let (KeyCode::Char(' '), Some(t)) = (k.code, ticks.as_mut()) {
                t[*sel] = !t[*sel];
                Do::Keep
            } else if k.code == KeyCode::Enter {
                Do::Set(match ticks {
                    Some(t) => {
                        let a: Vec<Value> = opts
                            .iter()
                            .zip(t.iter())
                            .filter(|(_, on)| **on)
                            .map(|(o, _)| Value::String(o.clone()))
                            .collect();
                        (!a.is_empty()).then_some(Value::Array(a))
                    }
                    None => (*sel > 0).then(|| Value::String(opts[*sel].clone())),
                })
            } else if k.code == KeyCode::Esc {
                Do::Close
            } else {
                Do::Keep
            }
        }
        Pop::List { items, sel, edit } => list_key(k, ch, items, sel, edit),
        Pop::Form {
            fields, sel, err, ..
        } => {
            let n = fields.len();
            match k.code {
                KeyCode::Down => *sel = (*sel + 1) % n,
                KeyCode::Up => *sel = (*sel + n - 1) % n,
                _ => match fields[*sel].1.key(k) {
                    Ed::Submit => return form_submit(app, pop),
                    Ed::Cancel => return,
                    _ => *err = None,
                },
            }
            Do::Keep
        }
    };
    let s = &mut app.settings;
    match todo {
        Do::Keep => s.pop = Some(pop),
        Do::Close => {}
        Do::Prompt(ask, id) => {
            s.pop = Some(pop);
            prompt_done(app, ask, id);
        }
        Do::Commit(e) => {
            let key = cur(s).map_or("", |(si, _)| DEFS[s.model.secs[si].def].key);
            commit(app, key, |x, _| {
                x.sets.extend(e.sets);
                x.remove.extend(e.remove);
                x.ops.extend(e.ops);
            });
        }
        Do::Set(v) => {
            if let Some((si, r)) = cur_row(s) {
                // A Chrome profile option reads `folder — name`: the folder is the value.
                let v = match v {
                    Some(Value::String(t)) if r.doc.path == CHROME_FIELD => Some(Value::String(
                        neil_core::browser::chrome_dir_of(&t).to_string(),
                    )),
                    v => v,
                };
                set_value(app, si, &r, v);
            }
        }
        Do::List(items) => {
            s.pop = Some(pop);
            if let Some((si, r)) = cur_row(s) {
                match list_values(&r, &items) {
                    Ok(v) => {
                        set_value(app, si, &r, v);
                    }
                    Err(m) => s.err = Some((r.key().to_string(), m)),
                }
            }
        }
        Do::EditToml => {
            if let Some((_, r)) = cur_row(s) {
                s.edit = Some(Line::new(edit_text(&r)));
            }
        }
    }
}

fn form_submit(app: &mut App, pop: Pop) {
    let Pop::Form {
        section,
        ref fields,
        ..
    } = pop
    else {
        return;
    };
    let r = form_done(fields);
    let s = &mut app.settings;
    s.pop = Some(pop);
    let m = match (r, cur(s).map(|(si, _)| si)) {
        (Ok((id, f)), Some(si)) => {
            if add_entry(app, si, section, id, f) {
                return;
            }
            let s = &mut app.settings;
            s.err.take().map(|e| e.1).or_else(|| s.msg.clone())
        }
        (Err(m), _) => Some(m),
        _ => None,
    };
    if let Some(Pop::Form { err, .. }) = &mut app.settings.pop {
        *err = m;
    }
}

/// Keys of the list editor: items stay local until `Enter` saves the list.
fn list_key(
    k: &KeyEvent,
    ch: Option<char>,
    items: &mut Vec<String>,
    sel: &mut usize,
    edit: &mut Option<Line>,
) -> Do {
    if let Some(l) = edit {
        if matches!(l.key(k), Ed::Submit | Ed::Cancel) {
            if k.code == KeyCode::Enter && !l.text.trim().is_empty() {
                items[*sel] = l.text.trim().to_string();
            } else if items[*sel].is_empty() {
                items.remove(*sel);
                *sel = sel.saturating_sub(1);
            }
            *edit = None;
        }
        return Do::Keep;
    }
    if let Some(n) = nav(k, *sel, items.len(), 10) {
        *sel = n;
        return Do::Keep;
    }
    match (k.code, ch) {
        (_, Some('a' | 'o')) => {
            items.push(String::new());
            *sel = items.len() - 1;
            *edit = Some(Line::default());
        }
        (_, Some('e')) if !items.is_empty() => *edit = Some(Line::new(items[*sel].clone())),
        (_, Some('d' | 'x')) if !items.is_empty() => {
            items.remove(*sel);
            *sel = (*sel).min(items.len().saturating_sub(1));
        }
        (_, Some('K')) if *sel > 0 => {
            items.swap(*sel, *sel - 1);
            *sel -= 1;
        }
        (_, Some('J')) if *sel + 1 < items.len() => {
            items.swap(*sel, *sel + 1);
            *sel += 1;
        }
        (KeyCode::Enter, _) => return Do::List(items.clone()),
        (KeyCode::Esc, _) => return Do::Close,
        _ => {}
    }
    Do::Keep
}

fn edit_key(app: &mut App, k: &KeyEvent) {
    let s = &mut app.settings;
    let Some(l) = s.edit.as_mut() else { return };
    match l.key(k) {
        Ed::Submit => {
            let t = l.text.clone();
            let Some((si, r)) = cur_row(s) else {
                s.edit = None;
                return;
            };
            match parse(&r, &t) {
                Ok(v) => {
                    if set_value(app, si, &r, v) {
                        app.settings.edit = None;
                    }
                }
                Err(m) => s.err = Some((r.key().to_string(), m)),
            }
        }
        Ed::Cancel => {
            s.edit = None;
            s.err = None;
        }
        _ => {}
    }
}

fn search_key(s: &mut State, k: &KeyEvent) {
    let Some(q) = s.search.as_mut() else { return };
    match q.line.key(k) {
        Ed::Submit => {
            q.typing = false;
            s.fields = true;
        }
        Ed::Cancel => {
            s.search = None;
            s.sel = 0;
        }
        Ed::Changed => {
            s.sel = 0;
            s.items_list.follow();
            rehit(s);
        }
        _ => {}
    }
}

fn main_key(app: &mut App, k: &KeyEvent, fx: &mut Fx) {
    let rail_cols: u16 = if compact(app) { 1 } else { 2 };
    let ctrl = k.modifiers.contains(KeyModifiers::CONTROL);
    let s = &mut app.settings;
    let page = s.items_list.rows();
    if !ctrl
        && s.fields
        && let Some(n) = nav(k, s.sel, list_len(s), page)
    {
        s.sel = n;
        s.items_list.follow();
        s.err = None;
        return;
    }
    if !ctrl
        && !s.fields
        && let Some(n) = nav(
            k,
            s.sec,
            s.model.secs.len() + ACTIONS.len(),
            s.secs_list.rows() * rail_cols,
        )
    {
        s.sec = n;
        s.sel = 0;
        s.secs_list.follow();
        s.items_list.follow();
        return;
    }
    let c = match k.code {
        KeyCode::Char(c) if !ctrl => c,
        KeyCode::Char('z') if ctrl => 'u',
        KeyCode::Char('r') if ctrl => 'r',
        KeyCode::Enter => '\n',
        KeyCode::Esc => '\x1b',
        KeyCode::Left => 'h',
        KeyCode::Right => 'l',
        KeyCode::Backspace | KeyCode::Delete => 'x',
        _ => return,
    };
    match c {
        '\x1b' | 'q' => {
            if s.search.is_some() {
                s.search = None;
                s.sel = 0;
            } else if s.fields {
                s.fields = false;
            } else {
                s.open = false;
                fx.focus = Some(crate::views::stage::ID.into());
            }
        }
        '/' => {
            s.search = Some(Search {
                typing: true,
                ..Default::default()
            });
            s.fields = true;
            s.sel = 0;
        }
        'h' => s.fields = false,
        '\n' | 'l' if !s.fields && action_at(s).is_some() => {
            if let Some(i) = action_at(s) {
                run_action_row(app, i, fx);
            }
        }
        'l' | '\n' if !s.fields => s.fields = list_len(s) > 0,
        '\n' => activate(app),
        ' ' => toggle(app),
        'e' => {
            if let Some((_, r)) = cur_row(s) {
                if r.path.is_some() && r.lock.is_none() {
                    s.edit = Some(Line::new(edit_text(&r)));
                } else {
                    activate(app);
                }
            }
        }
        'x' => {
            if let Some((si, r)) = cur_row(s) {
                set_value(app, si, &r, None);
            }
        }
        '+' | '=' => step(app, 1),
        '-' => step(app, -1),
        'a' | 'd' | 'R' | '*' => entry_op(app, c),
        'u' => undo(app),
        'E' => {
            let Some(p) = s.data.as_ref().and_then(|d| d.path.clone()) else {
                return say(s, "No config file path here.");
            };
            if s.pending.is_some() {
                return say(s, "Saving… one moment.");
            }
            let ed = s.editor.clone();
            match (ed.0)(std::path::Path::new(&p)) {
                Ok(()) => {
                    say(s, "Reloaded after the editor.");
                    load(app);
                }
                Err(e) => say(s, format!("Editor: {e}")),
            }
        }
        'r' => {
            say(s, "Reloading…");
            load(app);
        }
        'D' => {
            let lines = if s.last_diff.is_empty() {
                vec!["No save in this session yet.".to_string()]
            } else {
                s.last_diff.clone()
            };
            s.pop = Some(Pop::View {
                title: "Last save".into(),
                lines,
                sel: 0,
            });
        }
        _ => {}
    }
}

fn click(app: &mut App, id: &str, item: Option<usize>, fx: &mut Fx) {
    let s = &mut app.settings;
    match (id, item) {
        (SECS, Some(i)) if s.pop.is_none() => {
            s.search = None;
            s.sec = i.min((s.model.secs.len() + ACTIONS.len()).saturating_sub(1));
            s.sel = 0;
            s.fields = false;
            s.edit = None;
            if let Some(a) = action_at(s) {
                run_action_row(app, a, fx);
            }
        }
        (ITEMS, Some(i)) if s.pop.is_none() => {
            s.edit = None;
            if s.fields && s.sel == i {
                if cur_row(s)
                    .is_some_and(|(_, r)| matches!(r.ctl, Control::Toggle | Control::Cycle))
                {
                    toggle(app);
                } else {
                    activate(app);
                }
            } else {
                s.sel = i;
                s.fields = true;
                s.err = None;
            }
        }
        (POP, Some(i)) => {
            let enter = KeyEvent::new(KeyCode::Enter, KeyModifiers::NONE);
            let again = match s.pop.as_mut() {
                Some(Pop::Pick { sel, ticks, .. }) => {
                    if let Some(t) = ticks
                        && i < t.len()
                    {
                        t[i] = !t[i];
                        *sel = i;
                        false
                    } else {
                        std::mem::replace(sel, i) == i
                    }
                }
                Some(
                    Pop::List {
                        sel, edit: None, ..
                    }
                    | Pop::View { sel, .. },
                ) => {
                    *sel = i;
                    false
                }
                _ => false,
            };
            if again {
                pop_key(app, &enter);
            }
        }
        _ => {}
    }
}

pub fn update(app: &mut App, m: Msg, fx: &mut Fx) {
    match m {
        Msg::Open => {
            // Read Chrome's profile list in the background for the guided picker.
            neil_core::browser::chrome_profiles_prefetch();
            let s = &mut app.settings;
            s.open = true;
            let arm = !std::mem::replace(&mut s.polling, true);
            if s.data.is_none() {
                // Never empty (E2): every section and row exists at once, values read `…`.
                s.model = Rc::new(build_with(&Data::default(), None, &s.prefs));
                s.sec = s.sec.min(s.model.secs.len().saturating_sub(1));
            }
            load_prefs(app);
            load(app);
            if arm {
                poll(app);
            }
        }
        Msg::Poll => poll(app),
        Msg::Say(m) => say(&mut app.settings, m),
        Msg::Disk(h) => disk(app, h),
        Msg::Paste(t) => paste_into(&mut app.settings, &t),
        Msg::Close => {
            app.settings.open = false;
            fx.focus = Some(crate::views::stage::ID.into());
        }
        Msg::Reload => load(app),
        Msg::Loaded(d) => loaded(app, d),
        Msg::Device(p) => {
            let s = &mut app.settings;
            if let Some(p) = p {
                s.prefs = *p;
                s.prefs_ok = true;
            }
            rebuild(s);
        }
        Msg::Key(k) => {
            let s = &app.settings;
            if s.pop.is_some() {
                pop_key(app, &k);
            } else if s.edit.is_some() {
                edit_key(app, &k);
            } else if s.search.as_ref().is_some_and(|q| q.typing) {
                search_key(&mut app.settings, &k);
            } else {
                main_key(app, &k, fx);
            }
        }
        Msg::Click(id, item) => click(app, &id, item, fx),
        Msg::Wheel(id, n) => match id.as_str() {
            SECS => app.settings.secs_list.scroll(n),
            ITEMS => app.settings.items_list.scroll(n),
            _ => {}
        },
    }
}

const SECS: &str = "settings.sections";

/// Action rows after the sections (06-setup, 09-config-sync): they open a layer, not a section.
const ACTIONS: [(&str, &str); 3] = [
    (
        "Setup repositories...",
        "Choose which repositories Neil may use (profiles.<p>.repos and cloud_scope).",
    ),
    (
        "Config sync...",
        "Keep neil.toml, prompts and profiles in a private git repository (auto commit, pull, push).",
    ),
    (
        "Reset Neil...",
        "Start from scratch: how `neil reset` moves the data folder aside.",
    ),
];

/// The action row the section cursor is on, when it is past the last section.
fn action_at(s: &State) -> Option<usize> {
    s.sec
        .checked_sub(s.model.secs.len())
        .filter(|i| *i < ACTIONS.len())
}

/// Opens the layer of action row `i`.
fn run_action_row(app: &mut App, i: usize, fx: &mut Fx) {
    // The layers are drawn over the shell, not over this lens: it closes first.
    app.settings.open = false;
    fx.focus = Some(crate::views::stage::ID.into());
    match i {
        0 => crate::views::layers::run_action(app, neil_ui::keymap::Action::OpenScopeSetup, fx),
        1 => crate::views::layers::run_action(app, neil_ui::keymap::Action::OpenConfigSync, fx),
        _ => app.rt(
            crate::rt::RtMsg::OpenLayer(crate::views::layers::Layer::Reset),
            fx,
        ),
    }
}
const ITEMS: &str = "settings.fields";
const POP: &str = "settings.pop";

fn role(cx: &RenderCx<'_>, r: Role) -> ratatui::style::Style {
    cx.style().fg(cx.theme.color(r))
}

fn show(r: &Row) -> String {
    match (&r.value, r.ctl) {
        (Some(Value::String(s)), _) if s.is_empty() => "—".into(),
        (Some(Value::Array(a)), _) if a.is_empty() => "—".into(),
        (None, _) => "—".into(),
        (Some(v), Control::Toml) => v.to_string(),
        (Some(Value::String(s)), Control::MultiText) => s.replace('\n', "⏎"),
        (Some(v), _) => gform::show(v),
    }
}

/// Paints a field row: name, value (or the editor), origin; then summary and default, the
/// lock note or the problem.
#[allow(clippy::too_many_arguments)]
fn paint_row(
    r: &Row,
    a: Rect,
    b: &mut Buffer,
    cx: &RenderCx<'_>,
    full: bool,
    edit: Option<&Line>,
    err: Option<&str>,
    wait: bool,
) {
    let w = a.width.saturating_sub(1);
    let name = if full { r.key() } else { r.name };
    let nw = (w / 3).clamp(10, 34);
    let origin = match (&r.lock, r.user) {
        (Some(_), _) => "locked",
        (None, true) => "user",
        (None, false) => "default",
    };
    let ow = 8;
    form::put(b, a.x + 1, a.y, nw.saturating_sub(1), name, cx.style());
    let vx = a.x + 1 + nw;
    let vw = w.saturating_sub(nw + ow + 2);
    match edit {
        Some(l) => form::paint_line(
            b,
            Rect::new(vx, a.y, vw, 1),
            l,
            role(cx, Role::Fg).bg(cx.theme.color(Role::Surface2)),
        ),
        None => {
            let st = if r.value.is_none() {
                role(cx, Role::Muted)
            } else if r.user {
                role(cx, Role::Accent)
            } else {
                cx.style()
            };
            let v = if wait { "…".to_string() } else { show(r) };
            form::put(b, vx, a.y, vw, &v, st);
        }
    }
    let or = if r.lock.is_some() {
        Role::Warning
    } else {
        Role::Muted
    };
    form::put(b, a.x + w.saturating_sub(ow), a.y, ow, origin, role(cx, or));
    if a.height < 2 {
        return;
    }
    let (t, rl) = match (err, &r.lock) {
        (Some(e), _) => (format!("! {e}"), Role::Danger),
        (None, Some(l)) => (format!("locked: set by {l}"), Role::Warning),
        (None, None) => (
            format!("{} · default {}", r.doc.summary, r.doc.default).replace('`', ""),
            Role::Muted,
        ),
    };
    form::put(b, a.x + 3, a.y + 1, w.saturating_sub(3), &t, role(cx, rl));
}

fn paint_entry(def: &Def, e: &Entry, a: Rect, b: &mut Buffer, cx: &RenderCx<'_>) {
    let mut t = format!("▾ {}", e.id);
    if e.default {
        t.push_str("  (default)");
    }
    form::put(
        b,
        a.x + 1,
        a.y,
        a.width.saturating_sub(2),
        &t,
        cx.style().add_modifier(ratatui::style::Modifier::BOLD),
    );
    let (note, rl) = match (&e.lock, e.template) {
        (_, true) if def.writer.is_some() || def.shape == M => {
            ("none yet · a adds one".to_string(), Role::Muted)
        }
        (_, true) => (
            "none yet · add one in the config file".to_string(),
            Role::Muted,
        ),
        (Some(l), _) => (format!("locked: set by {l}"), Role::Warning),
        (None, _) => {
            let mut n = vec![];
            if def.writer.is_some() || def.shape == M {
                n.push("a add");
            }
            n.push("d delete");
            if def.writer.is_some() {
                n.push("R rename");
            }
            if matches!(def.key, "profiles" | "environments") {
                n.push("* default");
            }
            (n.join(" · "), Role::Muted)
        }
    };
    if a.height > 1 {
        form::put(
            b,
            a.x + 3,
            a.y + 1,
            a.width.saturating_sub(4),
            &note,
            role(cx, rl),
        );
    }
}

/// A one-line editor leaf (prompts, search).
struct Input(Line);

impl<M> Widget<M> for Input {
    fn render(&self, area: Rect, buf: &mut Buffer, cx: &RenderCx<'_>) {
        form::paint_line(buf, area, &self.0, cx.style());
    }
    fn intrinsic(&self, axis: Direction) -> u16 {
        u16::from(axis == Direction::Vertical)
    }
}

/// The new-entry form: one line per field (the selected one edits), then a note.
struct FormW {
    rows: Vec<(&'static str, Line)>,
    sel: usize,
    note: (String, Role),
}

impl<M> Widget<M> for FormW {
    fn render(&self, a: Rect, b: &mut Buffer, cx: &RenderCx<'_>) {
        let nw = 14.min(a.width / 3);
        for (i, (n, l)) in self.rows.iter().enumerate().take(usize::from(a.height)) {
            let y = a.y + i as u16;
            let vr = Rect::new(a.x + nw, y, a.width.saturating_sub(nw), 1);
            if i == self.sel {
                form::put(
                    b,
                    a.x,
                    y,
                    nw,
                    n,
                    cx.style().add_modifier(ratatui::style::Modifier::BOLD),
                );
                form::paint_line(
                    b,
                    vr,
                    l,
                    role(cx, Role::Fg).bg(cx.theme.color(Role::Surface2)),
                );
            } else {
                form::put(b, a.x, y, nw, n, role(cx, Role::Muted));
                form::put(b, vr.x, y, vr.width, &l.text, cx.style());
            }
        }
        let y = a.y + self.rows.len() as u16;
        if y < a.bottom() {
            form::put(b, a.x, y, a.width, &self.note.0, role(cx, self.note.1));
        }
    }
    fn intrinsic(&self, axis: Direction) -> u16 {
        if axis == Direction::Vertical {
            self.rows.len() as u16 + 1
        } else {
            0
        }
    }
}

fn hints(s: &State) -> &'static str {
    match (&s.pop, &s.edit) {
        (Some(Pop::Pick { ticks: Some(_), .. }), _) => {
            " j/k move · Space tick · Enter save · Esc cancel"
        }
        (Some(Pop::Pick { .. }), _) => " j/k move · Enter choose · Esc cancel",
        (Some(Pop::List { edit: Some(_), .. }), _) => " Enter keep · Esc cancel",
        (Some(Pop::List { .. }), _) => {
            " a add · e edit · d delete · J/K move · Enter save · Esc cancel"
        }
        (Some(Pop::View { .. }), _) => " j/k scroll · e edit as TOML · Esc close",
        (Some(Pop::Prompt { .. }), _) => " Enter ok · Esc cancel",
        (Some(Pop::Confirm { .. }), _) => " y/Enter confirm · n/Esc cancel",
        (Some(Pop::Form { .. }), _) => " ↓/↑ field · Enter add · Esc cancel",
        (None, Some(_)) => " Enter save · Esc cancel · Ctrl+U clear · Ctrl+Q quit",
        _ if s.search.as_ref().is_some_and(|q| q.typing) => {
            " type to narrow · Enter results · Esc clear"
        }
        _ if !s.fields => {
            " j/k move · Enter/l fields · / search · u undo · D last save · Esc close · Ctrl+Q quit"
        }
        _ => match cur_row(s).map(|(_, r)| r.ctl) {
            Some(c) => match c {
                Control::Toggle => {
                    " Space toggle · x reset · / search · u undo · h sections · Shift+E edit file · Esc back"
                }
                Control::Int { .. } | Control::Seconds => {
                    " Enter edit · +/- step · x reset · / search · u undo · Shift+E edit file · Esc back"
                }
                Control::Cycle => {
                    " Space next · Enter pick · x reset · / search · u undo · Shift+E edit file · Esc back"
                }
                Control::Toml => {
                    " Enter view · e edit TOML · x reset · / search · u undo · Shift+E edit file · Esc back"
                }
                _ => " Enter edit · x reset · / search · u undo · Shift+E edit file · Esc back",
            },
            None => " a add · d delete · R rename · * default · / search · Esc back",
        },
    }
}

fn line(t: impl Into<String>, class: &str) -> Node<RootMsg> {
    let t: Text = text(t.into()).class(class);
    row("h-1", [Node::from(t)])
}

/// The lens body (full screen until the Stage mounts lenses).
pub fn view(app: &App) -> Node<RootMsg> {
    let s = &app.settings;
    let model = s.model.clone();
    let compact = compact(app);
    // Wide screens lay the rail out in two columns so every section shows at once.
    let cols: u16 = if compact { 1 } else { 2 };
    let status = match &s.data {
        None if s.fail.is_some() => "could not read".to_string(),
        None => "reading…".to_string(),
        Some(_) if s.pending.is_some() => "saving…".into(),
        Some(_) if draft::changes(&s.draft) > 0 => "unsaved new entry".into(),
        Some(d) => match &d.read_only {
            Some(w) => format!("read-only: {w}"),
            None => "saved on each edit".into(),
        },
    };
    let path = s
        .data
        .as_ref()
        .and_then(|d| d.path.clone())
        .unwrap_or_default();
    let mut root = vec![line(
        format!(" Settings · {path} · {status}"),
        "truncate text-muted",
    )];

    let restart = Rc::new(s.restart.clone());
    let m2 = model.clone();
    let rail = s.secs_list.clone();
    let rail_len = model.secs.len() + ACTIONS.len();
    let secs_paint = Rc::new(
        move |i: usize, a: Rect, b: &mut Buffer, cx: &RenderCx<'_>, _| {
            let cue = role(cx, Role::Warning);
            if i >= m2.secs.len() {
                let label = ACTIONS.get(i - m2.secs.len()).map_or("", |x| x.0);
                form::put(
                    b,
                    a.x + 1,
                    a.y,
                    a.width.saturating_sub(1),
                    label,
                    cx.style(),
                );
                rail_cue(&rail, rail_len, cols, i, a, b, cue);
                return;
            }
            let def = &DEFS[m2.secs[i].def];
            let n = form::put(
                b,
                a.x + 1,
                a.y,
                a.width.saturating_sub(3),
                def.label,
                cx.style(),
            );
            let key = def.key.split('.').next().unwrap_or(def.key);
            if restart.iter().any(|r| r == key) {
                form::put(b, a.x + 2 + n, a.y, 2, "↻", role(cx, Role::Warning));
            }
            rail_cue(&rail, rail_len, cols, i, a, b, cue);
        },
    );
    let secs = Node::leaf(
        "grow",
        Items {
            id: SECS,
            len: model.secs.len() + ACTIONS.len(),
            h: 1,
            cols,
            selected: s.sec,
            active: !s.fields,
            state: s.secs_list.clone(),
            paint: secs_paint,
        },
    );
    let full = s.search.is_some();
    let hits = s.search.as_ref().map(|q| q.hits.clone());
    let sec_ix = s.sec;
    let edit = s.edit.clone();
    let err = s.err.clone();
    let sel = s.sel;
    let m3 = model.clone();
    let (cfg_wait, dev_wait) = (s.data.is_none(), !s.prefs_ok);
    let items_paint = Rc::new(
        move |i: usize, a: Rect, b: &mut Buffer, cx: &RenderCx<'_>, is_sel: bool| {
            let (si, ii) = match &hits {
                Some(h) => h[i],
                None => (sec_ix, i),
            };
            let sec = &m3.secs[si];
            match &sec.items[ii] {
                Item::Entry(e) => paint_entry(&DEFS[sec.def], &sec.entries[*e], a, b, cx),
                Item::Row(r) => {
                    let er = err
                        .as_ref()
                        .filter(|(k, _)| k == r.key())
                        .map(|(_, m)| m.as_str());
                    let ed = edit.as_ref().filter(|_| is_sel && i == sel);
                    let wait = if r.covers.starts_with("device.") {
                        dev_wait
                    } else {
                        cfg_wait
                    };
                    paint_row(r, a, b, cx, full, ed, er, wait);
                }
            }
        },
    );
    let items = Node::leaf(
        "grow",
        Items {
            id: ITEMS,
            len: list_len(s),
            h: 2,
            cols: 1,
            selected: s.sel,
            active: s.fields,
            state: s.items_list.clone(),
            paint: items_paint,
        },
    );
    let title = match &s.search {
        Some(q) => format!("Search: {} match(es)", q.hits.len()),
        None if action_at(s).is_some() => "Setup".to_string(),
        None => model
            .secs
            .get(s.sec)
            .map_or("Settings".into(), |x| match DEFS[x.def].key {
                "device" => "This device (not synced)".to_string(),
                _ => DEFS[x.def].label.to_string(),
            }),
    };
    let mut right = vec![];
    if let Some(q) = &s.search {
        right.push(Node::leaf("h-1", Input(q.line.clone())));
    }
    if let Some(i) = action_at(s) {
        right.push(line(format!(" {}", ACTIONS[i].1), "text-muted"));
        right.push(line(" Enter opens it.", "text-muted"));
    } else {
        if s.data.is_none() {
            match &s.fail {
                Some(why) => right.push(line(
                    format!(" Could not read settings. Press r to try again. ({why})"),
                    "text-danger",
                )),
                None => right.push(line(" Reading settings…", "text-muted")),
            }
        }
        right.push(items);
    }
    let on = s.pop.is_none();
    let fr = crate::ui::theme::frame;
    let left = col(
        &format!(
            "{} {}",
            if compact { "grow" } else { "w-46 shrink-0" },
            fr(on && !s.fields)
        ),
        [secs],
    )
    .title("Sections");
    let right = col(&format!("grow {}", fr(on && s.fields)), right).title(&title);
    let body = match (compact, s.fields) {
        (false, _) => vec![left, right],
        (true, false) => vec![left],
        (true, true) => vec![right],
    };
    root.push(row("grow", body));
    let (m, class) = match (&s.err, &s.msg) {
        (Some((_, e)), _) => (format!(" ! {e}"), "truncate text-danger"),
        (None, Some(m)) => (format!(" {m}"), "truncate"),
        _ => (String::new(), "truncate"),
    };
    root.push(line(m, class));
    let hint = neil_ui::stage::keys::lanes::fit_str(hints(s), usize::from(app.cols));
    root.push(line(hint, "truncate text-muted"));
    if let Some(p) = &s.pop {
        let name = cur_row(s)
            .map(|(_, r)| r.key().to_string())
            .unwrap_or_default();
        root.push(popup(p, &name));
    }
    col("", root)
}

/// Scroll cue of the section rail: the first visible cell shows `↑ n` when sections are above
/// it and the last shows `↓ n` when sections are below, right-aligned over the cell. `cols` is
/// the rail's cells per row (the list scrolls by rows).
fn rail_cue(
    list: &ListState,
    len: usize,
    cols: u16,
    i: usize,
    a: Rect,
    b: &mut Buffer,
    style: ratatui::style::Style,
) {
    let cols = usize::from(cols.max(1));
    let (top, rows) = (list.top(), usize::from(list.rows()));
    let (first, end) = (top * cols, ((top + rows) * cols).min(len));
    let text = if i == first && top > 0 {
        format!("↑{first}")
    } else if rows > 0 && i + 1 == end && end < len {
        format!("↓{}", len - end)
    } else {
        return;
    };
    let w = text.chars().count() as u16 + 1;
    if a.width > w {
        form::put(b, a.x + a.width - w, a.y, w, &format!("{text} "), style);
    }
}

fn popup(p: &Pop, name: &str) -> Node<RootMsg> {
    let esc = root(Msg::Key(KeyEvent::new(KeyCode::Esc, KeyModifiers::NONE)));
    let lines = |title: &str, rows: Vec<String>, sel: usize, n: u16| {
        let rows = Rc::new(rows);
        let r2 = rows.clone();
        let paint = Rc::new(
            move |i: usize, a: Rect, b: &mut Buffer, cx: &RenderCx<'_>, _| {
                form::put(
                    b,
                    a.x + 1,
                    a.y,
                    a.width.saturating_sub(2),
                    &r2[i],
                    cx.style(),
                );
            },
        );
        let h = (rows.len() as u16).clamp(1, n);
        modal(
            title,
            col(
                &format!("w-60 h-{h}"),
                [Node::leaf(
                    "grow",
                    Items {
                        id: POP,
                        len: rows.len(),
                        h: 1,
                        cols: 1,
                        selected: sel,
                        active: true,
                        state: ListState::new(),
                        paint,
                    },
                )],
            ),
            esc.clone(),
        )
    };
    match p {
        Pop::Pick { opts, sel, ticks } => {
            let rows = opts
                .iter()
                .enumerate()
                .map(|(i, o)| match ticks {
                    Some(t) => format!("[{}] {o}", if t[i] { "x" } else { " " }),
                    None => o.clone(),
                })
                .collect();
            lines(name, rows, *sel, 14)
        }
        Pop::List { items, sel, edit } => {
            let mut rows: Vec<String> = items.iter().map(|i| format!("• {i}")).collect();
            if rows.is_empty() {
                rows.push("(empty: a adds an item)".into());
            }
            let list = lines(name, rows, *sel, 12);
            match edit {
                Some(l) => modal(
                    "Item",
                    col("w-60 h-1", [Node::leaf("h-1", Input(l.clone()))]),
                    esc,
                ),
                None => list,
            }
        }
        Pop::View {
            title,
            lines: l,
            sel,
        } => lines(title, l.clone(), *sel, 16),
        Pop::Prompt { ask, line } => {
            let t = match ask {
                Ask::Add => "New id".to_string(),
                Ask::Rename(id) => format!("Rename {id} to"),
            };
            modal(
                &t,
                col("w-40 h-1", [Node::leaf("h-1", Input(line.clone()))]),
                esc,
            )
        }
        Pop::Form {
            section,
            fields,
            sel,
            err,
        } => {
            let label = DEFS
                .iter()
                .find(|d| d.writer == Some(*section))
                .map_or("entry", |d| d.label);
            let note = match err {
                Some(e) => (format!("! {e}"), Role::Danger),
                None => (fields[*sel].0.summary.replace('`', ""), Role::Muted),
            };
            let h = fields.len() + 1;
            let rows = fields
                .iter()
                .map(|(f, l)| (f.path.rsplit('.').next().unwrap_or(f.path), l.clone()))
                .collect();
            modal(
                &format!("New {label}"),
                col(
                    &format!("w-60 h-{h}"),
                    [Node::leaf(
                        "grow",
                        FormW {
                            rows,
                            sel: *sel,
                            note,
                        },
                    )],
                ),
                esc,
            )
        }
        Pop::Confirm { text: t, .. } => modal(
            "Confirm",
            col("w-60 h-1", [Node::from(text(t.clone()).class("truncate"))]),
            esc,
        ),
    }
}
