//! Settings view (plan 3 §3.7): the user config file read and edited by keyboard, through a
//! validated draft. Sections are a list; a typed section (Profiles, Environments,
//! Repositories, Subscriptions) opens its entries, an entry its fields; a flat section
//! (Notifications, Ledger, Web, Backup, Updates, Advanced) opens groups of plain keys; Keys
//! and Workflows are read-only lists. Every edit changes the in-memory
//! draft ([`draft`]); `ctrl+s` hands it to the app, which writes the user file only, through
//! `onboard::write::write_user` ([`io`]). Get started and Integrations open the existing
//! overlays (D19); the config file opens with the OS opener.
pub mod draft;
pub mod form;
pub mod io;

use super::list::{self, Row};
use crate::actions::{Cmd, ReduceCtx};
use crate::keymap::{Action, KeyChord, Keymap};
use crate::lineedit::{LineEdit, Outcome as EditOutcome};
use crate::model::{Mode, UiState};
use crate::registry::{ActionSpec, Scope, ViewId};
use crate::view::{EmptyState, Hint};
use draft::{Rendered, Validator};
use form::{Field, Sec};
use neil_core::config::docs::FieldKind;
use neil_core::config::{Config, Origins};
use neil_core::onboard::write::{self, Edits, Op};
use std::collections::BTreeSet;

pub const VIEW: ViewId = ViewId::Settings;

/// This view's actions (D15), carried by `Action::Settings`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Act {
    /// `a`: add an entry to the section.
    Add,
    /// `d`: delete the entry (asks; offers "reassign and delete" when it is in use).
    Delete,
    /// `shift+r`: rename the entry; references follow in the same save.
    Rename,
    /// `*`: make the entry the default (`global.default_environment` / `default_profile`).
    MakeDefault,
    /// `x`: reset the field (removes the key); in the leave prompt, discard the draft.
    Reset,
    /// `space`: toggle a switch, cycle a choice, tick a list item.
    Toggle,
    /// `shift+d`: show the draft as a diff of the file.
    Diff,
    /// `ctrl+s`: save the draft.
    Save,
    /// `ctrl+z`: put back the file as it was before the last save.
    Undo,
    /// `c`: "Configure with Claude" (the existing local session).
    AskClaude,
    /// `ctrl+e`: open the user config file with the OS opener.
    OpenFile,
    /// `m`: pause or resume the subscription (Subscriptions).
    Pause,
    /// `t`: send the test notification (Notifications) / check cloud sync (Profiles).
    Test,
    /// "Go to Settings → <section>" (palette).
    Go(Sec),
}

const FORM: Option<&str> = Some("a key of the Settings form; its footer and help list it");

/// This view's action specs; the registry appends them to its table.
pub const SPECS: &[ActionSpec] = &[
    crate::action_spec!(
        Action::Settings(Act::Add),
        "settings.add",
        "add an entry",
        &["a"],
        Scope::View(VIEW),
        false,
        Some("Settings"),
        None,
        FORM
    ),
    crate::action_spec!(
        Action::Settings(Act::Delete),
        "settings.delete",
        "delete the entry (asks)",
        &["d"],
        Scope::View(VIEW),
        false,
        Some("Settings"),
        None,
        FORM
    ),
    crate::action_spec!(
        Action::Settings(Act::Rename),
        "settings.rename",
        "rename the entry (references follow)",
        &["shift+r"],
        Scope::View(VIEW),
        false,
        Some("Settings"),
        None,
        FORM
    ),
    crate::action_spec!(
        Action::Settings(Act::MakeDefault),
        "settings.make_default",
        "make the entry the default",
        &["*"],
        Scope::View(VIEW),
        false,
        Some("Settings"),
        None,
        FORM
    ),
    crate::action_spec!(
        Action::Settings(Act::Reset),
        "settings.reset",
        "reset the field (removes the key)",
        &["x"],
        Scope::View(VIEW),
        false,
        Some("Settings"),
        None,
        FORM
    ),
    crate::action_spec!(
        Action::Settings(Act::Toggle),
        "settings.toggle",
        "toggle / cycle / tick",
        &[" "],
        Scope::View(VIEW),
        false,
        Some("Settings"),
        None,
        FORM
    ),
    crate::action_spec!(
        Action::Settings(Act::Diff),
        "settings.diff",
        "show the draft as a diff",
        &["shift+d"],
        Scope::View(VIEW),
        false,
        Some("Settings"),
        None,
        FORM
    ),
    crate::action_spec!(
        Action::Settings(Act::Save),
        "settings.save",
        "save the draft",
        &["ctrl+s"],
        Scope::View(VIEW),
        false,
        Some("Settings"),
        None,
        FORM
    ),
    crate::action_spec!(
        Action::Settings(Act::Undo),
        "settings.undo",
        "undo the last save",
        &["ctrl+z"],
        Scope::View(VIEW),
        false,
        Some("Settings"),
        None,
        FORM
    ),
    crate::action_spec!(
        Action::Settings(Act::AskClaude),
        "settings.ask_claude",
        "configure with Claude",
        &["c"],
        Scope::View(VIEW),
        false,
        Some("Settings"),
        None,
        FORM
    ),
    crate::action_spec!(
        Action::Settings(Act::OpenFile),
        "settings.open_file",
        "open the config file",
        &["ctrl+e"],
        Scope::View(VIEW),
        false,
        Some("Settings"),
        None,
        FORM
    ),
    crate::action_spec!(
        Action::Settings(Act::Pause),
        "settings.pause",
        "pause / resume the subscription",
        &["m"],
        Scope::View(VIEW),
        false,
        Some("Settings"),
        None,
        FORM
    ),
    crate::action_spec!(
        Action::Settings(Act::Test),
        "settings.test",
        "send a test notification (Notifications) or check cloud sync (Profiles)",
        &["t"],
        Scope::View(VIEW),
        false,
        Some("Settings"),
        None,
        FORM
    ),
    crate::action_spec!(
        Action::Settings(Act::Go(Sec::Environments)),
        "",
        "",
        &[],
        Scope::View(VIEW),
        false,
        None,
        None,
        Some("offered per section by the view's palette entries (Go to Settings → …)")
    ),
];

/// Where the keys go.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Focus {
    /// The section list.
    #[default]
    Sections,
    /// The entries of a typed section.
    Entries,
    /// The fields of the selected entry.
    Fields,
}

/// What the line editor changes.
#[derive(Clone, Debug, PartialEq)]
pub enum Target {
    Field {
        sec: Sec,
        id: String,
        field: Field,
    },
    /// The id of a new entry.
    NewId(Sec),
    /// A new id for an entry.
    Rename(Sec, String),
    /// The text filter of the Keys table (`/`).
    KeyFilter,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Editor {
    pub target: Target,
    pub line: LineEdit,
    /// Why the text was not taken (shown on the row).
    pub error: Option<String>,
}

/// A choice among ids or values (`Ref`, `Enum`), or a tick list of them.
#[derive(Clone, Debug, PartialEq)]
pub struct Picker {
    pub sec: Sec,
    pub id: String,
    pub field: Field,
    pub options: Vec<String>,
    pub sel: usize,
    /// A tick list (`List(Ref)`, `List(Enum)`): the ticked options.
    pub ticks: Option<BTreeSet<String>>,
}

/// A question in the detail pane.
#[derive(Clone, Debug, PartialEq)]
pub enum Prompt {
    /// `esc` at section level with a draft: `ctrl+s` save, `x` discard, `esc` keep editing.
    Leave,
    /// Delete an unused entry: `d` again deletes, `esc` keeps it.
    Delete { sec: Sec, id: String },
    /// The entry is in use: pick the id its users move to, `enter` reassigns and deletes.
    Reassign {
        sec: Sec,
        id: String,
        refs: Vec<String>,
        options: Vec<String>,
        sel: usize,
    },
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct State {
    pub list: list::ListState,
    pub focus: Focus,
    /// Selected entry and field of the open section.
    pub entry: usize,
    pub field: usize,
    /// The draft (nothing is written before `ctrl+s`).
    pub edits: Edits,
    pub editor: Option<Editor>,
    pub picker: Option<Picker>,
    pub prompt: Option<Prompt>,
    /// One line for the user: a refusal, a result.
    pub msg: Option<String>,
    /// The request the app is carrying out.
    pub pending: Option<u64>,
    /// Saved sections that wait for a restart.
    pub restart: Vec<String>,
    /// `shift+d`: the detail shows the draft as a diff.
    pub diff: bool,
    /// The file changed on disk under the draft: `r` reloads and re-applies it.
    pub stale: bool,
    /// The text filter of the Keys table.
    pub keys_filter: String,
    /// The cloud sync check of the Profiles section (`t`): running, or its lines.
    pub cloud: Option<Cloud>,
}

/// The state of the cloud sync check.
#[derive(Clone, Debug, PartialEq)]
pub enum Cloud {
    Running,
    Done(Vec<io::CheckLine>),
}

/// A workflow file as the Workflows section lists it (read-only).
#[derive(Clone, Debug, Default, PartialEq)]
pub struct WorkflowRow {
    pub name: String,
    pub path: String,
    /// `cron 0 3 * * * UTC`, `every 6h`, or empty.
    pub schedule: String,
    /// Status and start of the newest run, or empty.
    pub last_run: String,
    /// `user` (your own dirs are trusted).
    pub trust: String,
    /// Why it cannot run.
    pub errors: Vec<String>,
}

/// An installed plugin as the Plugins section lists it (read-only; `neil plugin` manages them).
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct PluginRow {
    pub name: String,
    pub version: String,
    pub description: String,
    /// Turned on (a plugin runs only when it is enabled).
    pub enabled: bool,
    /// The capabilities you granted, comma separated; empty when none.
    pub granted: String,
}

/// What the app loads for this view (`hub::settings::load`).
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Data {
    pub loaded: bool,
    /// The user config file (the only file written).
    pub path: Option<String>,
    /// Its text (`None`: no file yet; the first `ctrl+s` creates it, mode 0600).
    pub text: Option<String>,
    /// `content_hash` of that text, for the writer's "changed on disk" check.
    pub hash: String,
    /// The layered config in effect (`None`: it does not load, safe mode).
    pub layered: Option<Box<Config>>,
    pub origins: Box<Origins>,
    /// Keys a project `./neil.toml` tried to set (ignored).
    pub ignored: Vec<String>,
    /// Why the layered config does not load.
    pub problems: Vec<String>,
    /// Why the file cannot be written (forms are read-only).
    pub read_only: Option<String>,
    pub validator: Validator,
    /// The outcome of the last request.
    pub done: Option<Box<io::Done>>,
    /// The last save can be undone.
    pub can_undo: bool,
    /// The workflow files of your workflow dirs.
    pub workflows: Vec<WorkflowRow>,
    /// The installed plugins.
    pub plugins: Vec<PluginRow>,
}

pub const MODES: usize = 1;

fn st(ui: &UiState) -> &State {
    &ui.hub.settings
}

fn data(ui: &UiState) -> &Data {
    &ui.hub.data.settings
}

/// The draft in effect: empty once the app reports it saved (before the next key reconciles
/// the state).
pub fn edits(ui: &UiState) -> Edits {
    let s = st(ui);
    match (data(ui).done.as_deref(), s.pending) {
        (Some(d), Some(p)) if d.seq == p && matches!(d.outcome, io::Outcome::Saved { .. }) => {
            Edits::default()
        }
        _ => s.edits.clone(),
    }
}

/// The user file with the draft applied.
pub fn rendered(ui: &UiState) -> Result<Rendered, String> {
    draft::render(data(ui).text.as_deref(), &edits(ui))
}

fn base(ui: &UiState) -> Option<Config> {
    draft::render(data(ui).text.as_deref(), &Edits::default())
        .ok()
        .map(|r| r.cfg)
}

/// The validator's messages for the draft (empty: it may be saved).
pub fn problems(ui: &UiState) -> Vec<String> {
    match rendered(ui) {
        Ok(r) => draft::problems(&r.cfg, &data(ui).validator),
        Err(e) => vec![e],
    }
}

/// Throw the draft away and read the file again. The classic leave prompt (`x`) and the
/// Settings lens (`Shift+X`, after its confirm) both end here.
pub fn discard(ui: &mut UiState) -> Vec<Cmd> {
    let s = &mut ui.hub.settings;
    s.edits = Edits::default();
    s.prompt = None;
    s.stale = false;
    s.msg = Some("Draft discarded.".into());
    vec![Cmd::ReloadView(VIEW)]
}

/// Number of changes in the draft.
pub fn changes(ui: &UiState) -> usize {
    draft::changes(&edits(ui))
}

fn safe(ui: &UiState) -> bool {
    ui.safe_mode.is_some() || !data(ui).problems.is_empty()
}

/// Take the app's outcome of a pending request.
fn sync(ui: &mut UiState) {
    let Some(p) = ui.hub.settings.pending else {
        return;
    };
    let Some(d) = ui
        .hub
        .data
        .settings
        .done
        .as_deref()
        .cloned()
        .filter(|d| d.seq == p)
    else {
        return;
    };
    let s = &mut ui.hub.settings;
    s.pending = None;
    s.msg = Some(match d.outcome {
        io::Outcome::Saved { restart } => {
            s.edits = Edits::default();
            s.stale = false;
            s.diff = false;
            s.restart = restart;
            if s.restart.is_empty() {
                "Saved. It applies now.".into()
            } else {
                format!("Saved. Restart to apply: {}.", s.restart.join(", "))
            }
        }
        io::Outcome::Undone => {
            s.restart.clear();
            "The last save is undone.".into()
        }
        io::Outcome::Changed => {
            s.stale = true;
            "The file changed on disk: r reloads it and re-applies your draft, x discards the draft."
                .into()
        }
        io::Outcome::Notified(Ok(())) => "Test notification sent.".into(),
        io::Outcome::Notified(Err(e)) => format!("No test notification: {e}"),
        io::Outcome::CloudChecked(lines) => {
            let n = |l: io::Level| lines.iter().filter(|c| c.level == l).count();
            let m = format!(
                "Cloud sync check: {} ok, {} warn, {} fail.",
                n(io::Level::Ok),
                n(io::Level::Warn),
                n(io::Level::Fail)
            );
            s.cloud = Some(Cloud::Done(lines));
            m
        }
        io::Outcome::Opened => "Opened.".into(),
        io::Outcome::Failed(m) => m,
    });
}

pub fn rows(ui: &UiState) -> Vec<Row> {
    let setup = match ui.setup.as_ref().map(crate::model::SetupInfo::left) {
        Some(0) => "complete".to_string(),
        Some(n) => format!("{n} open"),
        None => "the first-run checklist".into(),
    };
    let hub = match ui.integrations.as_ref().map(|h| h.need_you) {
        Some(0) | None => "GitHub, notifications, tools".to_string(),
        Some(n) => format!("{n} need you"),
    };
    let cfg = rendered(ui).ok().map(|r| r.cfg);
    let count = |s: Sec| {
        cfg.as_ref()
            .map(|c| form::ids(s, c).len().to_string())
            .unwrap_or_default()
    };
    Sec::ALL
        .into_iter()
        .map(|s| {
            let detail = match s {
                Sec::GetStarted => setup.clone(),
                Sec::Integrations => hub.clone(),
                Sec::ConfigFile => data(ui)
                    .path
                    .as_deref()
                    .map(|p| {
                        let home = std::env::var("HOME").ok();
                        short_path(p, home.as_deref(), CONFIG_PATH_COLS)
                    })
                    .unwrap_or_else(|| "open neil.toml in the editor".into()),
                Sec::Workflows => data(ui).workflows.len().to_string(),
                Sec::Plugins => data(ui).plugins.len().to_string(),
                Sec::Notifications => cfg
                    .as_ref()
                    .map(|c| if c.notify.enabled { "on" } else { "off" }.to_string())
                    .unwrap_or_default(),
                s if s.shape() == form::Shape::Keyed => count(s),
                _ => String::new(),
            };
            Row {
                detail,
                ..Row::new(s.key(), s.label())
            }
        })
        .collect()
}

/// The section the list has selected.
pub fn section(ui: &UiState) -> Sec {
    list::selected(&rows(ui), &st(ui).list)
        .and_then(|r| Sec::parse(&r.key))
        .unwrap_or_default()
}

/// How an entry compares with the file as saved.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Mark {
    Same,
    New,
    Changed,
    Removed,
}

/// One entry of a typed section.
#[derive(Clone, Debug, PartialEq)]
pub struct Entry {
    pub id: String,
    pub mark: Mark,
    /// Set by a stronger layer: read-only, and where it is set.
    pub read_only: Option<String>,
    pub default: bool,
}

/// The entries of `sec`: the draft's, the ones the draft deletes, and the ones another layer
/// adds (read-only).
pub fn entries(ui: &UiState, sec: Sec) -> Vec<Entry> {
    match sec.shape() {
        form::Shape::Keyed => keyed_entries(ui, sec),
        form::Shape::Flat => flat_entries(ui, sec),
        form::Shape::List => list_entries(ui, sec)
            .into_iter()
            .map(|id| Entry {
                id,
                mark: Mark::Same,
                read_only: None,
                default: false,
            })
            .collect(),
        form::Shape::Overlay => vec![],
    }
}

/// The groups of a flat section in the draft, and the removable ones the draft deletes.
fn flat_groups(ui: &UiState, sec: Sec) -> Vec<(form::Group, Mark)> {
    let Ok(now) = rendered(ui) else {
        return vec![];
    };
    let before = base(ui);
    let (tn, tb) = (form::tree(&now.cfg), before.as_ref().and_then(form::tree));
    let at = |t: &Option<toml::Value>, p: &str| t.as_ref().and_then(|t| form::walk(t, p)).cloned();
    let mut out: Vec<(form::Group, Mark)> = form::groups(sec, &now.cfg)
        .into_iter()
        .map(|g| {
            let (a, b) = (at(&tb, &g.path), at(&tn, &g.path));
            let mark = if g.removable && a.is_none() {
                Mark::New
            } else if a != b && before.is_some() {
                Mark::Changed
            } else {
                Mark::Same
            };
            (g, mark)
        })
        .collect();
    if let Some(b) = &before {
        for g in form::groups(sec, b) {
            if !out.iter().any(|(x, _)| x.id == g.id) {
                out.push((g, Mark::Removed));
            }
        }
    }
    out
}

fn flat_entries(ui: &UiState, sec: Sec) -> Vec<Entry> {
    flat_groups(ui, sec)
        .into_iter()
        .map(|(g, mark)| Entry {
            id: g.id,
            mark,
            read_only: None,
            default: false,
        })
        .collect()
}

fn group(ui: &UiState, sec: Sec, id: &str) -> Option<form::Group> {
    flat_groups(ui, sec)
        .into_iter()
        .map(|(g, _)| g)
        .find(|g| g.id == id)
}

/// The rows of a read-only list (Keys: action names, filtered; Workflows: names).
fn list_entries(ui: &UiState, sec: Sec) -> Vec<String> {
    match sec {
        Sec::Keys => {
            let s = st(ui);
            let f = match &s.editor {
                Some(Editor {
                    target: Target::KeyFilter,
                    line,
                    ..
                }) => line.text.clone(),
                _ => s.keys_filter.clone(),
            }
            .to_lowercase();
            crate::registry::SPECS
                .iter()
                .filter(|x| !x.name.is_empty())
                .filter(|x| {
                    f.is_empty()
                        || x.name.contains(&f)
                        || x.label.to_lowercase().contains(&f)
                        || x.default_chords.iter().any(|c| c.contains(&f))
                })
                .map(|x| x.name.to_string())
                .collect()
        }
        Sec::Workflows => data(ui).workflows.iter().map(|w| w.name.clone()).collect(),
        Sec::Plugins => data(ui).plugins.iter().map(|p| p.name.clone()).collect(),
        _ => vec![],
    }
}

/// The fields of an entry's form (a subscription's by its kind, a group's by its table).
pub fn entry_fields(ui: &UiState, sec: Sec, id: &str) -> Vec<Field> {
    match sec.shape() {
        form::Shape::Keyed if sec == Sec::Subscriptions => {
            let kind = form::fields(sec)
                .into_iter()
                .find(|f| f.name == "kind")
                .and_then(|f| field_value(ui, sec, id, &f))
                .map(|v| form::show(&v))
                .unwrap_or_default();
            form::sub_fields(&kind)
        }
        form::Shape::Keyed => form::fields(sec),
        form::Shape::Flat => group(ui, sec, id)
            .map(|g| form::group_fields(&g))
            .unwrap_or_default(),
        _ => vec![],
    }
}

/// The full config path of a field of a flat group.
fn flat_path(ui: &UiState, sec: Sec, id: &str, f: &Field) -> Option<String> {
    (sec.shape() == form::Shape::Flat)
        .then(|| group(ui, sec, id))
        .flatten()
        .map(|g| format!("{}.{}", g.path, f.name))
}

/// Where a field is set when a stronger layer decides it (read-only).
fn field_ro(ui: &UiState, sec: Sec, e: &Entry, f: &Field) -> Option<String> {
    e.read_only.clone().or_else(|| {
        flat_path(ui, sec, &e.id, f).and_then(|p| form::stronger(&data(ui).origins, &p))
    })
}

fn keyed_entries(ui: &UiState, sec: Sec) -> Vec<Entry> {
    let Ok(now) = rendered(ui) else {
        return vec![];
    };
    let before = base(ui);
    let d = data(ui);
    let def = sec.default_key().map(|k| match k {
        "global.default_profile" => now.cfg.global.default_profile.clone(),
        _ => now
            .cfg
            .global
            .default_environment
            .clone()
            .unwrap_or_default(),
    });
    let mut out: Vec<Entry> = form::ids(sec, &now.cfg)
        .into_iter()
        .map(|id| {
            let old = before.as_ref().and_then(|b| form::entry(sec, b, &id));
            let mark = match old {
                None => Mark::New,
                Some(o) if Some(&o) != form::entry(sec, &now.cfg, &id).as_ref() => Mark::Changed,
                Some(_) => Mark::Same,
            };
            Entry {
                read_only: form::stronger(&d.origins, &form::origin_key(sec, &id)),
                default: def.as_deref() == Some(id.as_str()),
                mark,
                id,
            }
        })
        .collect();
    if let Some(b) = &before {
        for id in form::ids(sec, b) {
            if !out.iter().any(|e| e.id == id) {
                out.push(Entry {
                    id,
                    mark: Mark::Removed,
                    read_only: None,
                    default: false,
                });
            }
        }
    }
    if let Some(l) = &d.layered {
        for id in form::ids(sec, l) {
            if !out.iter().any(|e| e.id == id) {
                let o = d.origins.of(&form::origin_key(sec, &id)).describe();
                out.push(Entry {
                    id,
                    mark: Mark::Same,
                    read_only: Some(o),
                    default: false,
                });
            }
        }
    }
    out
}

fn sel_entry(ui: &UiState, sec: Sec) -> Option<Entry> {
    let e = entries(ui, sec);
    let i = st(ui).entry.min(e.len().saturating_sub(1));
    e.into_iter().nth(i)
}

fn sel_field(ui: &UiState, sec: Sec) -> Option<Field> {
    let f = sel_entry(ui, sec)
        .map(|e| entry_fields(ui, sec, &e.id))
        .unwrap_or_default();
    let i = st(ui).field.min(f.len().saturating_sub(1));
    f.into_iter().nth(i)
}

/// The value of a field of an entry in the draft (or the layered config for a read-only
/// entry).
fn field_value(ui: &UiState, sec: Sec, id: &str, f: &Field) -> Option<toml::Value> {
    let now = rendered(ui).ok()?;
    if sec.shape() == form::Shape::Flat {
        let g = group(ui, sec, id)?;
        let at = |c: &Config| {
            form::tree(c)
                .and_then(|t| form::walk(&t, &g.path).cloned())
                .and_then(|t| form::value(&t, f.name))
        };
        return at(&now.cfg).or_else(|| at(data(ui).layered.as_ref()?));
    }
    let e = form::entry(sec, &now.cfg, id)
        .or_else(|| form::entry(sec, data(ui).layered.as_ref()?, id))?;
    form::value(&e, f.name)
}

fn say(ui: &mut UiState, m: impl Into<String>) {
    ui.hub.settings.msg = Some(m.into());
}

/// Change the draft; a result that does not render (wrong type, a secret-named key) is
/// refused with the writer's text and leaves the draft as it was.
fn change(ui: &mut UiState, f: impl FnOnce(&mut Edits, Option<&str>)) -> bool {
    if let Some(why) = &data(ui).read_only {
        let m = format!("Read-only: {why}");
        say(ui, m);
        return false;
    }
    let mut e = edits(ui);
    f(&mut e, data(ui).text.as_deref());
    match draft::render(data(ui).text.as_deref(), &e) {
        Ok(_) => {
            let s = &mut ui.hub.settings;
            s.edits = e;
            s.msg = None;
            true
        }
        Err(m) => {
            say(ui, m);
            false
        }
    }
}

fn set_field(ui: &mut UiState, sec: Sec, id: &str, f: Field, v: Option<toml::Value>) -> bool {
    if let Some(path) = flat_path(ui, sec, id, &f) {
        return change(ui, |e, base| match v {
            Some(v) => draft::set(e, &path, v),
            None => draft::unset(e, base, &path),
        });
    }
    let Some(section) = sec.section() else {
        return false;
    };
    let present = field_value(ui, sec, id, &f).is_some();
    change(ui, |e, _| draft::field(e, section, id, f.name, v, present))
}

/// Start the line editor (`Mode::ViewEdit`).
fn open_editor(ui: &mut UiState, target: Target, text: &str, multiline: bool) {
    ui.hub.settings.editor = Some(Editor {
        target,
        line: LineEdit::with_text(text, multiline),
        error: None,
    });
    ui.mode = Mode::ViewEdit;
}

/// The field that lists the Chrome profiles instead of taking typed text.
const CHROME_FIELD: &str = "open.chrome_profile";

/// Open the guided Chrome profile picker (`folder — name`). `false`: there are none to
/// list (or still being read), so the field takes typed text.
fn chrome_picker(
    ui: &mut UiState,
    sec: Sec,
    id: &str,
    f: Field,
    cur: Option<&toml::Value>,
) -> bool {
    let Some(list) = neil_core::browser::chrome_profiles_cached() else {
        say(
            ui,
            "Reading Chrome's profile list: press enter again in a moment.",
        );
        return true;
    };
    if list.is_empty() {
        say(
            ui,
            "No Chrome profiles found: type the profile folder, such as Profile 2.",
        );
        return false;
    }
    let mut options = vec![String::new()];
    options.extend(neil_core::browser::chrome_pick_options(&list));
    let cur = cur.and_then(toml::Value::as_str).unwrap_or_default();
    let sel = options
        .iter()
        .position(|o| !cur.is_empty() && neil_core::browser::chrome_dir_of(o) == cur)
        .unwrap_or(0);
    ui.hub.settings.picker = Some(Picker {
        sec,
        id: id.to_string(),
        field: f,
        options,
        sel,
        ticks: None,
    });
    true
}

/// `enter` on a field: toggle a switch, open a picker, or edit the text.
fn edit_field(ui: &mut UiState, sec: Sec) {
    let (Some(e), Some(f)) = (sel_entry(ui, sec), sel_field(ui, sec)) else {
        return;
    };
    if let Some(o) = field_ro(ui, sec, &e, &f) {
        let m = format!("Set in {o}: change it there.");
        say(ui, m);
        return;
    }
    if e.mark == Mark::Removed {
        say(ui, "This entry is deleted in the draft.");
        return;
    }
    let cur = field_value(ui, sec, &e.id, &f);
    if f.doc.path == CHROME_FIELD && chrome_picker(ui, sec, &e.id, f, cur.as_ref()) {
        return;
    }
    match f.doc.kind {
        FieldKind::Bool => {
            let on = cur.and_then(|v| v.as_bool()).unwrap_or(false);
            set_field(ui, sec, &e.id, f, Some(toml::Value::Boolean(!on)));
        }
        FieldKind::Opaque => say(
            ui,
            "This setting has no form: edit the file (ctrl+e) or ask Claude (c).",
        ),
        k if form::picks(k) => {
            let Ok(now) = rendered(ui) else { return };
            let options = form::options(k, &now.cfg);
            let ticks = matches!(k, FieldKind::List(_)).then(|| {
                cur.as_ref()
                    .and_then(toml::Value::as_array)
                    .map(|a| {
                        a.iter()
                            .filter_map(|v| v.as_str().map(String::from))
                            .collect()
                    })
                    .unwrap_or_default()
            });
            let mut opts = options;
            if ticks.is_none() {
                // Unset first: "inherit" removes the key.
                opts.insert(0, String::new());
            }
            let cur_s = cur.as_ref().map(form::show).unwrap_or_default();
            let sel = opts.iter().position(|o| *o == cur_s).unwrap_or(0);
            ui.hub.settings.picker = Some(Picker {
                sec,
                id: e.id,
                field: f,
                options: opts,
                sel,
                ticks,
            });
        }
        k => {
            let text = form::edit_text(cur.as_ref());
            open_editor(
                ui,
                Target::Field {
                    sec,
                    id: e.id,
                    field: f,
                },
                &text,
                k == FieldKind::MultiText,
            );
        }
    }
}

/// The Stage layout's field (B53): `text` is the editor's text, committed as `enter` in
/// the editor commits it. `Err`: refused, with the reason; the editor stays open. No
/// editor open: nothing to do.
pub fn commit_text(ui: &mut UiState, text: &str) -> Result<(), String> {
    let Some(e) = ui.hub.settings.editor.as_mut() else {
        return Ok(());
    };
    let multi = e.line.multiline;
    e.line = LineEdit::with_text(text, multi);
    if commit_editor(ui) {
        return Ok(());
    }
    let why = (ui.hub.settings.editor.as_ref()).and_then(|e| e.error.clone());
    Err(why.unwrap_or_else(|| "This value is not taken".into()))
}

/// Commit the editor's text. `false`: refused, the editor stays open with the reason.
fn commit_editor(ui: &mut UiState) -> bool {
    let Some(ed) = ui.hub.settings.editor.clone() else {
        return true;
    };
    let text = ed.line.text.trim().to_string();
    let ok = match &ed.target {
        Target::Field { sec, id, field } => {
            match form::parse_field(*sec, field.name, field.doc.kind, &ed.line.text) {
                Ok(v) => set_field(ui, *sec, id, *field, v),
                Err(m) => {
                    if let Some(e) = ui.hub.settings.editor.as_mut() {
                        e.error = Some(m);
                    }
                    return false;
                }
            }
        }
        Target::NewId(sec) => add_entry(ui, *sec, &text),
        Target::KeyFilter => {
            let s = &mut ui.hub.settings;
            s.keys_filter = text.clone();
            s.entry = 0;
            true
        }
        Target::Rename(sec, from) => {
            let Some(section) = sec.section() else {
                return true;
            };
            if text.is_empty() || text == *from {
                true
            } else {
                change(ui, |e, _| {
                    e.ops.push(Op::Rename {
                        section,
                        from: from.clone(),
                        to: text.clone(),
                    });
                })
            }
        }
    };
    if !ok {
        let m = ui.hub.settings.msg.clone();
        if let Some(e) = ui.hub.settings.editor.as_mut() {
            e.error = m;
        }
        return false;
    }
    ui.hub.settings.editor = None;
    true
}

/// Add an entry; the first environment becomes the default (plan 3 §3.7, the trap fix).
fn add_entry(ui: &mut UiState, sec: Sec, id: &str) -> bool {
    if id.is_empty() {
        say(ui, "Type an id first.");
        return false;
    }
    if sec == Sec::Ledger {
        // A price override: an empty `[ledger.prices.<model>]` (the built-in price until set).
        if id.contains(['.', '"', ' ']) {
            say(ui, "A model name without dots, quotes or spaces.");
            return false;
        }
        let path = format!("ledger.prices.{id}");
        let ok = change(ui, |e, _| {
            draft::set(e, &path, toml::Value::Table(toml::Table::new()))
        });
        if ok {
            select(ui, sec, &format!("price: {id}"));
        }
        return ok;
    }
    let Some(section) = sec.section() else {
        return true;
    };
    // A subscription needs its kind; GitHub first (`kind` is a choice in the form).
    let fields = if sec == Sec::Subscriptions {
        vec![("kind".to_string(), toml::Value::String("github".into()))]
    } else {
        vec![]
    };
    let first_env = sec == Sec::Environments
        && rendered(ui).is_ok_and(|r| r.cfg.environments.is_empty())
        && data(ui)
            .layered
            .as_ref()
            .is_none_or(|l| l.environments.is_empty());
    let ok = change(ui, |e, _| {
        e.ops.push(Op::Add {
            section,
            id: id.to_string(),
            fields,
        });
        if first_env {
            draft::set(
                e,
                "global.default_environment",
                toml::Value::String(id.into()),
            );
        }
    });
    if ok {
        select(ui, sec, id);
    }
    ok
}

/// Open the form of entry `id`.
fn select(ui: &mut UiState, sec: Sec, id: &str) {
    let i = entries(ui, sec)
        .iter()
        .position(|e| e.id == id)
        .unwrap_or(0);
    let s = &mut ui.hub.settings;
    s.entry = i;
    s.field = 0;
    s.focus = Focus::Fields;
}

fn delete(ui: &mut UiState, sec: Sec) {
    let Some(e) = sel_entry(ui, sec) else { return };
    if sec.shape() == form::Shape::Flat {
        let Some(g) = group(ui, sec, &e.id).filter(|g| g.removable) else {
            return;
        };
        if e.mark == Mark::Removed {
            return;
        }
        if matches!(&ui.hub.settings.prompt, Some(Prompt::Delete { id, .. }) if *id == e.id) {
            ui.hub.settings.prompt = None;
            change(ui, |x, base| draft::unset_tree(x, base, &g.path));
        } else {
            ui.hub.settings.prompt = Some(Prompt::Delete { sec, id: e.id });
        }
        return;
    }
    let Some(section) = sec.section() else { return };
    if let Some(o) = &e.read_only {
        let m = format!("Set in {o}: remove it there.");
        say(ui, m);
        return;
    }
    if e.mark == Mark::Removed {
        return;
    }
    if let Some(Prompt::Delete { id, .. }) = &ui.hub.settings.prompt
        && *id == e.id
    {
        ui.hub.settings.prompt = None;
        change(ui, |x, _| {
            x.ops.push(Op::Remove {
                section,
                id: e.id.clone(),
                reassign_to: None,
            });
        });
        return;
    }
    let Ok(now) = rendered(ui) else { return };
    let refs = write::references(&now.text, section, &e.id).unwrap_or_default();
    ui.hub.settings.prompt = Some(if refs.is_empty() {
        Prompt::Delete { sec, id: e.id }
    } else {
        let options: Vec<String> = form::ids(sec, &now.cfg)
            .into_iter()
            .filter(|i| *i != e.id)
            .collect();
        if options.is_empty() {
            let m = format!(
                "{} is used by {}: change those first (nothing to reassign them to).",
                e.id,
                refs.join(", ")
            );
            say(ui, m);
            return;
        }
        Prompt::Reassign {
            sec,
            id: e.id,
            refs,
            options,
            sel: 0,
        }
    });
}

fn save(ui: &mut UiState) -> Vec<Cmd> {
    let d = data(ui);
    if let Some(why) = &d.read_only {
        let m = format!("Read-only: {why}");
        say(ui, m);
        return vec![];
    }
    let e = edits(ui);
    if draft::changes(&e) == 0 {
        say(ui, "Nothing to save.");
        return vec![];
    }
    if ui.hub.settings.stale {
        say(
            ui,
            "The file changed on disk: r reloads it and re-applies your draft first.",
        );
        return vec![];
    }
    let repair = safe(ui);
    if let Err(m) = draft::save_text(d.text.as_deref(), &e, &d.validator, repair) {
        say(ui, format!("Not saved: {m}"));
        return vec![];
    }
    let seq = io::next_seq();
    io::post(io::Request::Save {
        seq,
        edits: e,
        base_hash: d.hash.clone(),
        repair,
    });
    let s = &mut ui.hub.settings;
    s.pending = Some(seq);
    s.prompt = None;
    s.msg = Some("Saving…".into());
    vec![Cmd::ReloadView(VIEW)]
}

/// The Stage layout's save (`undo: false`) and undo of the last save, after its confirm
/// (B53): the same checks and the same writer as `ctrl+s` and `ctrl+z` here.
pub fn write(ui: &mut UiState, undo: bool) -> Vec<Cmd> {
    act(ui, if undo { Act::Undo } else { Act::Save })
}

fn go(ui: &mut UiState, sec: Sec) {
    super::switch(ui, VIEW);
    let rows = rows(ui);
    let vis = list::visible(&rows, &ui.hub.settings.list);
    let s = &mut ui.hub.settings;
    if let Some(i) = vis.iter().position(|r| r.key == sec.key()) {
        s.list.sel = i;
    } else {
        s.list.filter = LineEdit::default();
        s.list.sel = Sec::ALL.iter().position(|x| *x == sec).unwrap_or(0);
    }
    s.focus = if sec.shape() == form::Shape::Overlay {
        Focus::Sections
    } else {
        Focus::Entries
    };
    s.entry = 0;
    s.field = 0;
}

fn act(ui: &mut UiState, a: Act) -> Vec<Cmd> {
    let sec = section(ui);
    let focus = ui.hub.settings.focus;
    match a {
        Act::Go(s) => go(ui, s),
        Act::Save => return save(ui),
        Act::Undo => {
            if !data(ui).can_undo {
                say(ui, "No save to undo.");
                return vec![];
            }
            let seq = io::next_seq();
            io::post(io::Request::Undo { seq });
            ui.hub.settings.pending = Some(seq);
            return vec![Cmd::ReloadView(VIEW)];
        }
        Act::AskClaude => return vec![Cmd::ConfigureWithClaude(None)],
        Act::OpenFile => {
            let wf = (sec == Sec::Workflows && focus != Focus::Sections)
                .then(|| sel_entry(ui, sec))
                .flatten()
                .and_then(|e| data(ui).workflows.iter().find(|w| w.name == e.id).cloned());
            return match wf {
                Some(w) => request(ui, |seq| io::Request::OpenFile { seq, path: w.path }),
                None => vec![Cmd::OpenConfigFile(None)],
            };
        }
        Act::Test if sec == Sec::Notifications => {
            return request(ui, |seq| io::Request::TestNotify { seq });
        }
        Act::Test if sec == Sec::Profiles => {
            if ui.hub.settings.pending.is_some() {
                say(ui, "Wait for the running request.");
                return vec![];
            }
            ui.hub.settings.cloud = Some(Cloud::Running);
            return request(ui, |seq| io::Request::CloudDoctor { seq });
        }
        Act::Pause if sec == Sec::Subscriptions && focus != Focus::Sections => {
            if let Some(e) = sel_entry(ui, sec) {
                match ui.subs.iter().find(|x| x.id == e.id) {
                    Some(x) => return vec![Cmd::SubPause(e.id, !x.paused)],
                    None => say(
                        ui,
                        format!("{} is not running: save it, then restart Neil.", e.id),
                    ),
                }
            }
        }
        Act::Diff => {
            let s = &mut ui.hub.settings;
            s.diff = !s.diff;
        }
        Act::Reset => {
            if matches!(ui.hub.settings.prompt, Some(Prompt::Leave)) || ui.hub.settings.stale {
                return discard(ui);
            }
            if focus == Focus::Fields
                && let (Some(e), Some(f)) = (sel_entry(ui, sec), sel_field(ui, sec))
            {
                match field_ro(ui, sec, &e, &f) {
                    Some(o) => say(ui, format!("Set in {o}: change it there.")),
                    None => {
                        set_field(ui, sec, &e.id, f, None);
                    }
                }
            }
        }
        Act::Add if sec.section().is_some() || sec == Sec::Ledger => {
            ui.hub.settings.focus = Focus::Entries;
            open_editor(ui, Target::NewId(sec), "", false);
        }
        Act::Delete if focus != Focus::Sections => delete(ui, sec),
        Act::Rename if focus != Focus::Sections && sec.section().is_some() => {
            if let Some(e) = sel_entry(ui, sec) {
                if let Some(o) = e.read_only {
                    say(ui, format!("Set in {o}: rename it there."));
                } else if e.mark != Mark::Removed {
                    let id = e.id.clone();
                    open_editor(ui, Target::Rename(sec, e.id), &id, false);
                }
            }
        }
        Act::MakeDefault if focus != Focus::Sections => {
            if let (Some(k), Some(e)) = (sec.default_key(), sel_entry(ui, sec)) {
                if let Some(o) = form::stronger(&data(ui).origins, k) {
                    say(ui, format!("The default is set in {o}: change it there."));
                } else if e.mark != Mark::Removed {
                    change(ui, |x, _| {
                        draft::set(x, k, toml::Value::String(e.id.clone()))
                    });
                }
            }
        }
        Act::Toggle => {
            if let Some(p) = ui.hub.settings.picker.as_mut() {
                if let (Some(t), Some(o)) = (p.ticks.as_mut(), p.options.get(p.sel)) {
                    if !t.remove(o) {
                        t.insert(o.clone());
                    }
                } else {
                    p.sel = (p.sel + 1) % p.options.len().max(1);
                }
            } else if focus == Focus::Fields {
                edit_field(ui, sec);
            }
        }
        _ => {}
    }
    vec![]
}

/// Hand a request to the app and reload the view to take its outcome.
fn request(ui: &mut UiState, r: impl FnOnce(u64) -> io::Request) -> Vec<Cmd> {
    let seq = io::next_seq();
    io::post(r(seq));
    ui.hub.settings.pending = Some(seq);
    vec![Cmd::ReloadView(VIEW)]
}

/// Choose in the open picker.
fn pick(ui: &mut UiState) {
    let Some(p) = ui.hub.settings.picker.take() else {
        return;
    };
    let v = match &p.ticks {
        Some(t) => {
            // Keep the options' order.
            let items: Vec<toml::Value> = p
                .options
                .iter()
                .filter(|o| t.contains(*o))
                .map(|o| toml::Value::String(o.clone()))
                .collect();
            (!items.is_empty()).then_some(toml::Value::Array(items))
        }
        None => p.options.get(p.sel).filter(|o| !o.is_empty()).map(|o| {
            let o = if p.field.doc.path == CHROME_FIELD {
                neil_core::browser::chrome_dir_of(o)
            } else {
                o
            };
            toml::Value::String(o.to_string())
        }),
    };
    set_field(ui, p.sec, &p.id, p.field, v);
}

pub fn reduce(ui: &mut UiState, a: &Action, _ctx: &ReduceCtx) -> Option<Vec<Cmd>> {
    // Read Chrome's profile list in the background, ready for the guided picker.
    neil_core::browser::chrome_profiles_prefetch();
    sync(ui);
    if ui.hub.settings.editor.is_some() && !matches!(ui.mode, Mode::ViewEdit) {
        ui.hub.settings.editor = None;
    }
    if let Action::Settings(x) = a {
        return Some(act(ui, *x));
    }
    let sec = section(ui);
    // A question first.
    if let Some(p) = ui.hub.settings.prompt.clone() {
        match (a, p) {
            (Action::Cancel, _) => {
                ui.hub.settings.prompt = None;
                return Some(vec![]);
            }
            (Action::SelectDown | Action::SelectUp, Prompt::Reassign { options, .. }) => {
                if let Some(Prompt::Reassign { sel, .. }) = ui.hub.settings.prompt.as_mut() {
                    *sel = if matches!(a, Action::SelectDown) {
                        (*sel + 1).min(options.len().saturating_sub(1))
                    } else {
                        sel.saturating_sub(1)
                    };
                }
                return Some(vec![]);
            }
            (
                Action::AnswerEnter | Action::Submit,
                Prompt::Reassign {
                    sec,
                    id,
                    options,
                    sel,
                    ..
                },
            ) => {
                ui.hub.settings.prompt = None;
                if let (Some(section), Some(to)) = (sec.section(), options.get(sel)) {
                    change(ui, |x, _| {
                        x.ops.push(Op::Remove {
                            section,
                            id,
                            reassign_to: Some(to.clone()),
                        });
                    });
                }
                return Some(vec![]);
            }
            _ => return Some(vec![]),
        }
    }
    if ui.hub.settings.picker.is_some() {
        match a {
            Action::SelectDown | Action::SelectUp => {
                if let Some(p) = ui.hub.settings.picker.as_mut() {
                    let n = p.options.len().saturating_sub(1);
                    p.sel = if matches!(a, Action::SelectDown) {
                        (p.sel + 1).min(n)
                    } else {
                        p.sel.saturating_sub(1)
                    };
                }
            }
            Action::AnswerEnter | Action::Submit => pick(ui),
            Action::Cancel | Action::FoldTree => ui.hub.settings.picker = None,
            _ => {}
        }
        return Some(vec![]);
    }
    let focus = ui.hub.settings.focus;
    let open = matches!(a, Action::AnswerEnter | Action::Submit | Action::UnfoldTree);
    let back = matches!(a, Action::Cancel | Action::FoldTree);
    let mv = match a {
        Action::SelectDown => Some(1i64),
        Action::SelectUp => Some(-1),
        Action::SelectBy(d) => Some(i64::from(*d)),
        _ => None,
    };
    match focus {
        Focus::Sections => {
            if matches!(a, Action::Refresh) {
                ui.hub.settings.stale = false;
                return Some(vec![Cmd::ReloadView(VIEW)]);
            }
            if open {
                let s = &mut ui.hub.settings;
                s.msg = None;
                return Some(match sec {
                    Sec::GetStarted => vec![Cmd::OpenSetup(None)],
                    Sec::Integrations => vec![Cmd::OpenIntegrations(None)],
                    Sec::ConfigFile => vec![Cmd::OpenConfigFile(None)],
                    _ => {
                        s.keys_filter.clear();
                        s.focus = Focus::Entries;
                        s.entry = 0;
                        s.field = 0;
                        vec![]
                    }
                });
            }
            if matches!(a, Action::Cancel)
                && ui.hub.settings.list.filter.text.is_empty()
                && changes(ui) > 0
            {
                ui.hub.settings.prompt = Some(Prompt::Leave);
                return Some(vec![]);
            }
            super::list_reduce(ui, VIEW, &rows(ui), a, MODES)
        }
        Focus::Entries | Focus::Fields => {
            if matches!(a, Action::Refresh) {
                ui.hub.settings.stale = false;
                return Some(vec![Cmd::ReloadView(VIEW)]);
            }
            if let Some(d) = mv {
                let n = if focus == Focus::Entries {
                    entries(ui, sec).len()
                } else {
                    sel_entry(ui, sec)
                        .map(|e| entry_fields(ui, sec, &e.id).len())
                        .unwrap_or(0)
                };
                let s = &mut ui.hub.settings;
                let cur = if focus == Focus::Entries {
                    &mut s.entry
                } else {
                    &mut s.field
                };
                *cur = (*cur as i64 + d).clamp(0, n.saturating_sub(1) as i64) as usize;
                return Some(vec![]);
            }
            if back {
                let s = &mut ui.hub.settings;
                s.focus = if focus == Focus::Fields {
                    Focus::Entries
                } else {
                    Focus::Sections
                };
                return Some(vec![]);
            }
            if open {
                if focus == Focus::Entries {
                    open_entry(ui, sec);
                } else {
                    edit_field(ui, sec);
                }
                return Some(vec![]);
            }
            if matches!(a, Action::Filter) && sec == Sec::Keys {
                let f = ui.hub.settings.keys_filter.clone();
                open_editor(ui, Target::KeyFilter, &f, false);
                return Some(vec![]);
            }
            // The list keys are the section list's; nothing else here.
            Some(vec![])
        }
    }
}

/// `enter` on an entry: its form; a workflow's run log; a table with no form says how to
/// change it.
fn open_entry(ui: &mut UiState, sec: Sec) {
    let Some(e) = sel_entry(ui, sec) else { return };
    match sec {
        Sec::Workflows => ui.wf_log_open = true,
        Sec::Keys => say(
            ui,
            "Your own keys go in [[bind]] (ctrl+e or ask Claude with c).",
        ),
        Sec::Plugins => say(
            ui,
            "Managed with `neil plugin` (install, enable, remove); docs/PLUGINS.md.",
        ),
        _ if entry_fields(ui, sec, &e.id).is_empty() => say(
            ui,
            "Read-only here: edit it in the file (ctrl+e) or ask Claude (c).",
        ),
        _ => {
            let s = &mut ui.hub.settings;
            s.focus = Focus::Fields;
            s.field = 0;
        }
    }
}

/// A key while the editor (or the list filter) is in edit. `true`: the edit ended.
pub fn edit_key(ui: &mut UiState, c: &KeyChord, typed: Option<&str>) -> bool {
    if ui.hub.settings.editor.is_none() {
        return list::edit_key(&mut ui.hub.settings.list, c, typed);
    }
    let printable =
        typed.filter(|t| !c.ctrl && !c.alt && !t.is_empty() && !t.chars().any(char::is_control));
    let Some(ed) = ui.hub.settings.editor.as_mut() else {
        return true;
    };
    let out = match printable {
        Some(t) => {
            ed.line.insert_text(t);
            EditOutcome::Edited
        }
        None => ed.line.handle(c),
    };
    match out {
        EditOutcome::Commit => commit_editor(ui),
        EditOutcome::Cancel => {
            ui.hub.settings.editor = None;
            true
        }
        EditOutcome::Edited => {
            if let Some(e) = ui.hub.settings.editor.as_mut() {
                e.error = None;
            }
            false
        }
        EditOutcome::Moved
        | EditOutcome::Ignored
        | EditOutcome::Copied
        | EditOutcome::Paste
        | EditOutcome::External => false,
    }
}

pub fn title(ui: &UiState) -> String {
    let n = changes(ui);
    let head = match st(ui).focus {
        Focus::Sections => "Settings".to_string(),
        _ => section(ui).label().to_string(),
    };
    match n {
        0 => head,
        1 => format!("{head} · 1 change"),
        n => format!("{head} · {n} changes"),
    }
}

fn caret(l: &LineEdit) -> String {
    let (a, b) = l.split_at_cursor();
    format!("{a}▏{b}")
}

fn summary(ui: &UiState, sec: Sec, id: &str) -> String {
    if sec == Sec::Subscriptions {
        let state = match ui.subs.iter().find(|x| x.id == id) {
            Some(x) if x.paused => format!("paused · {}", x.detail),
            Some(x) => format!("running · {}", x.detail),
            None => "not running (save, then restart)".into(),
        };
        let kind = form::fields(sec)
            .into_iter()
            .find(|f| f.name == "kind")
            .and_then(|f| field_value(ui, sec, id, &f))
            .map(|v| form::show(&v))
            .unwrap_or_default();
        return format!("{kind:<7} {state}");
    }
    if sec == Sec::Plugins {
        return data(ui)
            .plugins
            .iter()
            .find(|p| p.name == id)
            .map(|p| {
                let on = if p.enabled { "on" } else { "off" };
                format!("{on:<4} {}", p.version)
            })
            .unwrap_or_default();
    }
    if sec == Sec::Workflows {
        return data(ui)
            .workflows
            .iter()
            .find(|w| w.name == id)
            .map(|w| {
                let mut v: Vec<&str> = [w.schedule.as_str(), w.last_run.as_str(), &w.trust]
                    .into_iter()
                    .filter(|x| !x.is_empty())
                    .collect();
                if !w.errors.is_empty() {
                    v.push("invalid");
                }
                v.join(" · ")
            })
            .unwrap_or_default();
    }
    let Some(f) = form::fields(sec).into_iter().find(|f| {
        matches!(
            (sec, f.name),
            (Sec::Environments, "cloud_env_id")
                | (Sec::Repos, "environment")
                | (Sec::Profiles, "label")
        )
    }) else {
        return String::new();
    };
    match (field_value(ui, sec, id, &f), sec) {
        (Some(v), _) => form::show(&v),
        (None, Sec::Environments) => "(Claude's default)".into(),
        (None, Sec::Repos) => "(inherit)".into(),
        (None, _) => String::new(),
    }
}

fn entry_line(ui: &UiState, sec: Sec, e: &Entry, sel: bool) -> String {
    let mark = match e.mark {
        Mark::Same => ' ',
        Mark::New => '+',
        Mark::Changed => '~',
        Mark::Removed => '−',
    };
    let cur = if sel { '▸' } else { ' ' };
    let star = if e.default { " ★" } else { "" };
    let mut s = format!("{cur}{mark} {}{star}", e.id);
    let sum = summary(ui, sec, &e.id);
    if !sum.is_empty() {
        s.push_str(&format!("   {sum}"));
    }
    if e.mark == Mark::Removed {
        s.push_str("   (deleted)");
    }
    if let Some(o) = &e.read_only {
        s.push_str(&format!("   (read-only: {o})"));
    }
    s
}

fn field_lines(ui: &UiState, sec: Sec, e: &Entry, out: &mut Vec<String>) {
    let s = st(ui);
    let fields = entry_fields(ui, sec, &e.id);
    for (i, f) in fields.iter().enumerate() {
        let sel = s.focus == Focus::Fields && i == s.field.min(fields.len().saturating_sub(1));
        let editing = s.editor.as_ref().filter(|ed| {
            matches!(&ed.target, Target::Field { id, field, .. } if *id == e.id && field.name == f.name)
        });
        let val = match editing {
            Some(ed) => caret(&ed.line),
            None => match field_value(ui, sec, &e.id, f) {
                Some(v) => form::show(&v),
                None if sec == Sec::Environments && f.name == "cloud_env_id" => {
                    "(empty: Claude's own default environment)".into()
                }
                None => format!("– ({})", f.doc.default.replace('`', "")),
            },
        };
        let cur = if sel { '▸' } else { ' ' };
        let ro = field_ro(ui, sec, e, f)
            .filter(|_| e.read_only.is_none())
            .map(|o| format!("   (set in {o})"))
            .unwrap_or_default();
        out.push(format!(
            "{cur}   {:<22} {val}{ro}",
            f.name.replace('_', " ")
        ));
        if let Some(err) = editing.and_then(|ed| ed.error.as_ref()) {
            out.push(format!("      ! {err}"));
        }
        if sec == Sec::Profiles && f.name == "cloud_scope" && (sel || editing.is_some()) {
            out.push(
                "      Organizations / repositories whose cloud sessions this profile shows. Empty: every repository. ! before one excludes it (an exclude wins)."
                    .into(),
            );
        }
        if sec == Sec::Profiles && f.name == "repos" && (sel || editing.is_some()) {
            out.push(
                "      owner/name or owner/*; ! before one excludes it (an exclude wins). Empty: every repository."
                    .into(),
            );
        }
        if let Some(p) = s
            .picker
            .as_ref()
            .filter(|p| p.id == e.id && p.field.name == f.name)
        {
            for (j, o) in p.options.iter().enumerate() {
                let c = if j == p.sel { '▸' } else { ' ' };
                let label = if o.is_empty() { "(inherit / unset)" } else { o };
                match &p.ticks {
                    Some(t) => {
                        let x = if t.contains(o) { 'x' } else { ' ' };
                        out.push(format!("      {c} [{x}] {label}"));
                    }
                    None => out.push(format!("      {c} {label}")),
                }
            }
        }
    }
}

/// Characters of a path that fit under a row label in the list.
const CONFIG_PATH_COLS: usize = 30;

/// A path for a narrow row: the demo's temporary folder as a label, the home folder as `~`,
/// and the middle cut out (`~/…/neil.toml`) when it is longer than `max` characters.
pub fn short_path(path: &str, home: Option<&str>, max: usize) -> String {
    let file = path.rsplit('/').next().unwrap_or(path);
    if path.contains("/neil-demo-") {
        return format!("demo (temporary) · {file}");
    }
    let p = match home.filter(|h| !h.is_empty() && *h != "/") {
        Some(h) => match path.strip_prefix(h) {
            Some(rest) if rest.starts_with('/') => format!("~{rest}"),
            _ => path.to_string(),
        },
        None => path.to_string(),
    };
    let n = p.chars().count();
    if n <= max {
        return p;
    }
    // Keep the start (`~/dir`) and the end (the file name and its folder).
    let keep = max.saturating_sub(1);
    let tail_len = (keep * 2 / 3).max(file.chars().count().min(keep));
    let head_len = keep.saturating_sub(tail_len);
    let head: String = p.chars().take(head_len).collect();
    let tail: String = p.chars().skip(n - tail_len).collect();
    format!("{head}…{tail}")
}

pub fn detail(ui: &UiState) -> Vec<String> {
    let s = st(ui);
    let d = data(ui);
    let mut v = vec![];
    if let Some(sm) = &ui.safe_mode {
        v.push(format!("Safe mode: {}", sm.first_line()));
        v.push("Fix it here, with 1-9 (quick fixes), b (restore the backup) or ctrl+e (the file). Sessions cannot start until it loads.".into());
    }
    for p in &d.problems {
        v.push(format!("! {p}"));
    }
    if s.diff {
        let old = d.text.clone().unwrap_or_default();
        match rendered(ui) {
            Ok(r) => {
                v.push(format!(
                    "Diff of {}:",
                    d.path.as_deref().unwrap_or("the user config")
                ));
                let lines = draft::diff(&old, &r.text);
                if lines.is_empty() {
                    v.push("  (no changes)".into());
                }
                v.extend(lines);
            }
            Err(e) => v.push(format!("! {e}")),
        }
        return v;
    }
    match &s.prompt {
        Some(Prompt::Leave) => v.push(format!(
            "{} unsaved change(s): ctrl+s save · x discard · esc keep editing",
            changes(ui)
        )),
        Some(Prompt::Delete { id, .. }) => {
            v.push(format!("Delete {id}? d deletes it, esc keeps it."));
        }
        Some(Prompt::Reassign {
            id,
            refs,
            options,
            sel,
            ..
        }) => {
            v.push(format!("{id} is used by: {}", refs.join(", ")));
            v.push("Reassign them to … and delete (enter), esc keeps it:".into());
            for (i, o) in options.iter().enumerate() {
                v.push(format!("  {} {o}", if i == *sel { '▸' } else { ' ' }));
            }
        }
        None => {}
    }
    let sec = section(ui);
    if s.focus == Focus::Sections {
        v.push(match sec {
            Sec::GetStarted => "Enter opens the setup checklist.".into(),
            Sec::Integrations => "Enter opens the integrations hub.".into(),
            Sec::ConfigFile => "Enter (or ctrl+e) opens your user config file.".into(),
            _ => format!("Enter opens {}.", sec.label()),
        });
        ignored(d, &mut v);
        return v;
    }
    if sec == Sec::Advanced {
        ignored(d, &mut v);
    }
    let es = entries(ui, sec);
    if sec == Sec::Keys {
        keys_lines(ui, &es, &mut v);
        return v;
    }
    if let Some(Editor {
        target: Target::NewId(_),
        line,
        error,
    }) = &s.editor
    {
        v.push(format!(
            "New {} id: {}",
            sec.label().to_lowercase(),
            caret(line)
        ));
        if let Some(e) = error {
            v.push(format!("  ! {e}"));
        }
    }
    if es.is_empty() {
        v.push(match sec {
            Sec::Environments => "  default (built in) · Claude's default cloud environment · replaced when you add an environment (a)".into(),
            Sec::Profiles => "  default (built in) · your own Claude login · a adds a profile".into(),
            Sec::Subscriptions => "  No subscriptions yet: a adds one (GitHub first; kind switches to a Claude connector).".into(),
            Sec::Workflows => "  No workflow files in your workflows folder (docs/WORKFLOWS.md).".into(),
            Sec::Plugins => "  No plugins installed: `neil plugin install` (docs/PLUGINS.md).".into(),
            _ => "  No repositories yet: a adds one (owner/name).".into(),
        });
        return v;
    }
    let sel = s.entry.min(es.len() - 1);
    for (i, e) in es.iter().enumerate() {
        let mut line = entry_line(ui, sec, e, i == sel && s.focus == Focus::Entries);
        if let Some(Editor {
            target: Target::Rename(_, id),
            line: l,
            error,
        }) = &s.editor
            && *id == e.id
        {
            line = format!("▸  rename {id} → {}", caret(l));
            if let Some(er) = error {
                line.push_str(&format!("   ! {er}"));
            }
        }
        v.push(line);
    }
    let e = &es[sel];
    if sec == Sec::Workflows {
        if let Some(w) = d.workflows.iter().find(|w| w.name == e.id) {
            v.push(format!("── {} ──", w.name));
            v.push(format!("    file       {}", w.path));
            for er in &w.errors {
                v.push(format!("    ! {er}"));
            }
            v.push("    enter: run log · ctrl+e: open the file".into());
        }
        return v;
    }
    if sec == Sec::Plugins {
        if let Some(p) = d.plugins.iter().find(|p| p.name == e.id) {
            v.push(format!("── {} ──", p.name));
            v.push(format!(
                "    {}  {}",
                if p.enabled { "on " } else { "off" },
                p.version
            ));
            if !p.granted.is_empty() {
                v.push(format!("    granted    {}", p.granted));
            }
            if !p.description.is_empty() {
                v.push(format!("    {}", p.description));
            }
            v.push("    managed with `neil plugin` (install, enable, remove)".into());
        }
        return v;
    }
    v.push(format!("── {} ──", e.id));
    match group(ui, sec, &e.id).filter(|g| g.doc.is_empty()) {
        Some(g) => {
            let t = rendered(ui).ok().and_then(|r| form::tree(&r.cfg));
            let val = t.as_ref().and_then(|t| form::walk(t, &g.path));
            v.extend(
                form::toml_lines(val, &g.path)
                    .into_iter()
                    .map(|l| format!("    {l}")),
            );
            v.push("    (read-only here: ctrl+e opens the file, c asks Claude)".into());
        }
        None => field_lines(ui, sec, e, &mut v),
    }
    if sec == Sec::Profiles
        && let Ok(r) = rendered(ui)
        && r.cfg.profiles.len() > 1
        && r.cfg.global.default_profile.is_empty()
    {
        v.push("! Several profiles and none is the default: the first by name is used. * makes the selected one the default.".into());
    }
    if sec == Sec::Profiles {
        cloud_lines(ui, &mut v);
    }
    v
}

/// The cloud sync check under the Profiles form.
fn cloud_lines(ui: &UiState, v: &mut Vec<String>) {
    let Some(c) = &st(ui).cloud else {
        v.push("t checks how Neil follows cloud sessions (read-only, a few seconds).".into());
        return;
    };
    v.push("── Cloud sync check ──".into());
    match c {
        Cloud::Running => v.push("  checking…".into()),
        Cloud::Done(lines) => {
            for l in lines {
                let mut it = l.detail.lines();
                v.push(format!(
                    "  {:<5}{:<17}{}",
                    l.level.word(),
                    l.id,
                    it.next().unwrap_or_default()
                ));
                v.extend(it.map(|x| format!("{:24}{x}", "")));
                if let Some(f) = l.fix.as_ref().filter(|_| l.level != io::Level::Ok) {
                    v.push(format!("{:24}fix: {f}", ""));
                }
            }
        }
    }
}

fn ignored(d: &Data, v: &mut Vec<String>) {
    if !d.ignored.is_empty() {
        v.push(format!(
            "Ignored keys of ./neil.toml (project files may change display settings only): {}",
            d.ignored.join(", ")
        ));
    }
}

/// The Keys table: action, chords (yours from `[[bind]]` first), scope, what it does.
fn keys_lines(ui: &UiState, es: &[Entry], v: &mut Vec<String>) {
    let s = st(ui);
    match &s.editor {
        Some(Editor {
            target: Target::KeyFilter,
            line,
            ..
        }) => v.push(format!("/ {}", caret(line))),
        _ if !s.keys_filter.is_empty() => v.push(format!("/ {}", s.keys_filter)),
        _ => {}
    }
    let binds = rendered(ui).map(|r| r.cfg.bind).unwrap_or_default();
    v.push(format!(
        "  {:<30} {:<18} {:<10} WHAT",
        "ACTION", "KEYS", "WHERE"
    ));
    let sel = s.entry.min(es.len().saturating_sub(1));
    for (i, e) in es.iter().enumerate() {
        let Some(x) = crate::registry::SPECS.iter().find(|x| x.name == e.id) else {
            continue;
        };
        let mut keys: Vec<String> = binds
            .iter()
            .filter(|b| b.action == x.name)
            .map(|b| format!("{} (yours)", b.key))
            .collect();
        keys.extend(x.default_chords.iter().map(|c| match *c {
            " " => "space".to_string(),
            c => c.to_string(),
        }));
        let scope = match x.scope {
            Scope::Global => "everywhere",
            Scope::View(w) => w.name(),
        };
        let cur = if i == sel && s.focus == Focus::Entries {
            '▸'
        } else {
            ' '
        };
        let label = x.label.split('{').next().unwrap_or(x.label).trim();
        v.push(format!(
            "{cur} {:<30} {:<18} {scope:<10} {label}",
            x.name,
            keys.join(", ")
        ));
    }
    if es.is_empty() {
        v.push("  (no action matches the filter)".into());
    }
}

pub fn inspector(ui: &UiState) -> Vec<(String, String)> {
    let s = st(ui);
    let d = data(ui);
    let sec = section(ui);
    let mut v = vec![];
    let p = |k: &str, x: String| (k.to_string(), x);
    if s.focus == Focus::Fields
        && let (Some(e), Some(f)) = (sel_entry(ui, sec), sel_field(ui, sec))
    {
        v.push(p(f.name, f.doc.summary.to_string()));
        v.push(p("default", f.doc.default.replace('`', "")));
        v.push(p("kind", f.doc.kind.word()));
        v.push(p(
            "set in",
            e.read_only
                .clone()
                .unwrap_or_else(|| d.path.clone().unwrap_or_else(|| "user config".into())),
        ));
        if sec == Sec::Environments && f.name == "cloud_env_id" {
            v.push(p(
                "where",
                "The id of a cloud environment on claude.ai (env_…). Empty: Claude's own default environment.".into(),
            ));
        }
    } else if s.focus != Focus::Sections
        && let Some(e) = sel_entry(ui, sec)
    {
        if let (Some(section), Ok(r)) = (sec.section(), rendered(ui)) {
            let refs = write::references(&r.text, section, &e.id).unwrap_or_default();
            v.push(p(
                "used by",
                if refs.is_empty() {
                    "nothing yet".into()
                } else {
                    refs.join(", ")
                },
            ));
        }
        v.push(p(
            "default",
            if e.default { "yes" } else { "no (* makes it)" }.into(),
        ));
        if let Some(o) = e.read_only {
            v.push(p("set in", o));
        }
    }
    if s.focus != Focus::Sections
        && sec == Sec::Environments
        && let (Some(e), Ok(r)) = (sel_entry(ui, sec), rendered(ui))
        && e.default
        && e.mark == Mark::New
    {
        let repos = r
            .cfg
            .repos
            .iter()
            .filter(|x| x.environment.is_none())
            .count();
        v.push(p(
            "after save",
            format!(
                "{repos} repos and all profiles without their own default will use {}",
                e.id
            ),
        ));
    }
    let probs = problems(ui);
    v.push(p(
        "validation",
        if probs.is_empty() {
            "✓ draft is valid".into()
        } else {
            probs.join("; ")
        },
    ));
    if let (Some(old), Ok(r)) = (base(ui), rendered(ui)) {
        let rs = restart_sections(&old, &r.cfg);
        v.push(p(
            "applies",
            if rs.is_empty() {
                "now".into()
            } else {
                format!("on restart ({})", rs.join(", "))
            },
        ));
    }
    v
}

/// The sections of a change that only a restart applies (`config::hot::classify`).
pub fn restart_sections(old: &Config, new: &Config) -> Vec<String> {
    match neil_core::config::hot::classify(old, new) {
        neil_core::config::hot::Reload::Restart(v) => v.into_iter().map(String::from).collect(),
        _ => vec![],
    }
}

pub fn error(ui: &UiState) -> Option<String> {
    let s = st(ui);
    let d = data(ui);
    if let Some(m) = &s.msg {
        return Some(m.clone());
    }
    if let Some(r) = &d.read_only {
        return Some(format!("Read-only: {r}"));
    }
    if !s.restart.is_empty() {
        return Some(format!("Restart to apply: {}.", s.restart.join(", ")));
    }
    None
}

pub fn empty(_ui: &UiState, _km: &Keymap) -> EmptyState {
    EmptyState {
        title: "Settings".into(),
        body: "Nothing to show.".into(),
        hints: vec![],
    }
}

fn hint(km: &Keymap, a: &Action, label: &str) -> Option<Hint> {
    km.key_for(a).map(|keys| Hint {
        keys,
        label: label.into(),
    })
}

pub fn footer(ui: &UiState, km: &Keymap) -> Vec<Hint> {
    let s = st(ui);
    let n = changes(ui);
    let mut h: Vec<Hint> = match s.focus {
        Focus::Sections => super::list_hints(km, "open"),
        Focus::Entries => {
            let sec = section(ui);
            let keys: Vec<(Action, &str)> = match sec {
                Sec::Keys => vec![(Action::Filter, "filter")],
                Sec::Workflows => vec![
                    (Action::AnswerEnter, "run log"),
                    (Action::Settings(Act::OpenFile), "open file"),
                ],
                Sec::Ledger => vec![
                    (Action::AnswerEnter, "fields"),
                    (Action::Settings(Act::Add), "add price"),
                    (Action::Settings(Act::Delete), "delete"),
                ],
                Sec::Subscriptions => vec![
                    (Action::AnswerEnter, "fields"),
                    (Action::Settings(Act::Add), "add"),
                    (Action::Settings(Act::Delete), "delete"),
                    (Action::Settings(Act::Rename), "rename"),
                    (Action::Settings(Act::Pause), "pause"),
                ],
                s if s.shape() == form::Shape::Flat => vec![(Action::AnswerEnter, "fields")],
                _ => vec![
                    (Action::AnswerEnter, "fields"),
                    (Action::Settings(Act::Add), "add"),
                    (Action::Settings(Act::Delete), "delete"),
                    (Action::Settings(Act::Rename), "rename"),
                    (Action::Settings(Act::MakeDefault), "default"),
                ],
            };
            keys.iter().filter_map(|(a, l)| hint(km, a, l)).collect()
        }
        Focus::Fields => [
            (Action::AnswerEnter, "edit"),
            (Action::Settings(Act::Toggle), "toggle"),
            (Action::Settings(Act::Reset), "reset"),
        ]
        .iter()
        .filter_map(|(a, l)| hint(km, a, l))
        .collect(),
    };
    if n > 0 {
        h.extend(hint(km, &Action::Settings(Act::Diff), "diff"));
        h.extend(hint(
            km,
            &Action::Settings(Act::Save),
            &format!("save ({n})"),
        ));
    }
    if s.focus != Focus::Sections && section(ui) == Sec::Notifications {
        h.extend(hint(km, &Action::Settings(Act::Test), "test"));
    }
    if s.focus != Focus::Sections && section(ui) == Sec::Profiles {
        h.extend(hint(km, &Action::Settings(Act::Test), "check cloud sync"));
    }
    h.extend(hint(km, &Action::Settings(Act::AskClaude), "ask Claude"));
    super::footer_with(km, h)
}

/// What needs a look (safe mode, a config problem, setup incomplete, an integration needs
/// you, a pending restart, a changed file, an unsaved draft), in words: the text of the
/// Line chip ([`attention`]).
pub fn badge(ui: &UiState) -> Option<String> {
    attention(ui).map(|(text, _)| text)
}

/// Where the Line chip of [`attention`] leads.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Leads {
    /// The setup checklist.
    Setup,
    /// The integrations hub.
    Integrations,
    /// The Settings lens.
    Settings,
}

/// What of setup, the integrations or the config needs the person, in words (the Line chip
/// of spec §5; the classic tab showed it as `!` or `●`). The most urgent one only.
pub fn attention(ui: &UiState) -> Option<(String, Leads)> {
    let n_of = |n: usize, one: &str, many: &str| format!("{n} {}", if n == 1 { one } else { many });
    let problems = data(ui).problems.len();
    if ui.safe_mode.is_some() {
        return Some(("config: safe mode".into(), Leads::Settings));
    }
    if problems > 0 {
        return Some((
            format!("config: {}", n_of(problems, "problem", "problems")),
            Leads::Settings,
        ));
    }
    if let Some(n) = (ui.setup.as_ref())
        .filter(|s| s.badge().is_some())
        .map(crate::model::SetupInfo::left)
    {
        return Some((format!("setup: {n} open"), Leads::Setup));
    }
    if let Some(n) = (ui.integrations.as_ref())
        .filter(|h| h.pill().is_some())
        .map(|h| h.need_you)
    {
        let text = if n == 1 {
            "integrations: 1 needs you".to_string()
        } else {
            format!("integrations: {n} need you")
        };
        return Some((text, Leads::Integrations));
    }
    let s = st(ui);
    if !s.restart.is_empty() {
        return Some(("settings: restart to apply".into(), Leads::Settings));
    }
    if s.stale {
        return Some(("settings: file changed".into(), Leads::Settings));
    }
    (draft::changes(&s.edits) > 0 && s.pending.is_none())
        .then(|| ("settings: unsaved".into(), Leads::Settings))
}

pub fn palette(_ui: &UiState) -> Vec<(String, Action)> {
    Sec::ALL
        .into_iter()
        .map(|s| {
            (
                format!("Go to Settings → {}", s.label()),
                Action::Settings(Act::Go(s)),
            )
        })
        .collect()
}

#[cfg(test)]
mod tests;
#[cfg(test)]
mod tests_more;

#[cfg(test)]
mod short_path_tests {
    use super::short_path;

    #[test]
    fn home_becomes_a_tilde() {
        assert_eq!(
            short_path("/home/ann/.config/neil/neil.toml", Some("/home/ann"), 40),
            "~/.config/neil/neil.toml"
        );
    }

    #[test]
    fn a_long_path_keeps_both_ends_within_the_width() {
        let s = short_path(
            "/home/ann/projects/clients/acme/deeply/nested/neil.toml",
            Some("/home/ann"),
            30,
        );
        assert_eq!(s.chars().count(), 30);
        assert!(
            s.starts_with("~/pro") && s.contains('…') && s.ends_with("neil.toml"),
            "{s}"
        );
    }

    #[test]
    fn the_demo_folder_is_a_label() {
        assert_eq!(
            short_path("/tmp/neil-demo-6e28acbae6366ab6df/neil.toml", None, 30),
            "demo (temporary) · neil.toml"
        );
    }

    #[test]
    fn a_path_outside_home_is_left_alone_when_it_fits() {
        assert_eq!(
            short_path("/etc/neil.toml", Some("/home/ann"), 30),
            "/etc/neil.toml"
        );
    }
}
