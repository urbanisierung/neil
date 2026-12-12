//! External items (`a e`, mark `⊞`, docs/design/tui/12-activities-r2.md S6): rows a plugin
//! with capability `activities` lists (a ticket, an incident). The plugin's own `[poll]`
//! reports their state; the app stores it in `activity_state` and the lane draws it from the
//! snapshot, so this kind reads nothing itself (not polled by Neil).
//!
//! Add: `a e` opens a small flow: the plugin item kinds (skipped when there is one), then a
//! search field; `Enter` asks the plugin (`Store::list_items`, a job: the loop never waits)
//! and the answer comes back as a message. While it runs the list shows `…`; a plugin that
//! does not answer in time says so. With no plugin, one line names `docs/PLUGINS.md`.
//!
//! A row's key is `<plugin>.<name>#<id>`; its work spec (`activity_spec`) is the plugin,
//! the kind, the id and the URL. `o` opens the URL (https, on a host of the plugin's
//! manifest), `s` starts a session with a brief shown and editable first.

use super::super::open::Target;
use super::super::{Msg as Lanes, Op};
use super::{AddRow, Flow, KindView};
use crate::rt::Fx;
use crate::ui::vlist::{ListState, VList};
use crate::ui::{Node, Role, col, modal, text};
use crate::views::home::store::{ItemKindLine, ListedItem};
use crate::views::lens::artifacts::paint;
use crate::views::status::{self, Badge};
use crate::{App, Msg as Root};
use neil_core::kind::ItemState;
use neil_core::plan::Step;
use neil_core::project::ProjectId;
use neil_storage::ActivityRow;
use neil_ui::stage::keys::lanes as hints;
use ratatui::crossterm::event::{KeyCode, KeyEvent, KeyModifiers};
use std::rc::Rc;
use std::sync::atomic::{AtomicU64, Ordering};

pub const ID: &str = "lanes.ext";

/// What the flow says with no plugin that lists items.
pub const NO_PLUGIN: &str =
    "No plugin lists items yet: install one with capability `activities` (docs/PLUGINS.md)";
/// What the list says when the plugin's answer did not come in time.
pub const NO_ANSWER: &str = "plugin did not answer";

/// Longest brief text taken from an item (characters).
const BRIEF_MAX: usize = 600;

/// Counts searches across flows (an answer carries its number), so an answer to a search
/// of a flow that was closed never lands in a new one.
static ASKS: AtomicU64 = AtomicU64::new(1);

pub struct Ext;

pub static VIEW: Ext = Ext;

/// `<plugin>.<name>#<id>` -> (plugin, kind, id).
pub fn parts(key: &str) -> Option<(&str, &str, &str)> {
    let (kind, id) = key.split_once('#')?;
    let (plugin, _) = kind.split_once('.')?;
    (!plugin.is_empty() && !id.is_empty()).then_some((plugin, kind, id))
}

/// The row key of item `id` of `kind` (the same as the app's item events use).
pub fn key_of(kind: &str, id: &str) -> String {
    format!("{kind}#{id}")
}

/// The step that adds `item` of kind `k` to `project`.
pub fn step_of(k: &ItemKindLine, item: &ListedItem) -> Step {
    let mut spec = serde_json::json!({ "plugin": k.plugin, "kind": k.kind, "id": item.id });
    if let Some(u) = &item.state.url {
        spec["url"] = u.clone().into();
    }
    Step::AddItem {
        item: neil_core::project::ActivityKind::Ext.as_str().into(),
        key: key_of(&k.kind, &item.id),
        title: item.title.clone(),
        repo: None,
        spec: Some(spec),
    }
}

/// The brief a session from row `x` starts with: the item's key, title, state, text and
/// link, each one line and capped (text from a plugin is never sent without this step: the
/// brief form shows it and it can be edited first).
pub fn brief(app: &App, x: &ActivityRow) -> String {
    let one = |s: &str, n: usize| -> String {
        s.chars()
            .map(|c| if c.is_control() { ' ' } else { c })
            .take(n)
            .collect()
    };
    let mut lines = vec![format!("Work on {}: {}", x.key, one(&x.title, 140))];
    if let Some(st) = super::state(app, x) {
        let mut l = format!("State: {}", st.state.word());
        if !st.text.is_empty() {
            l.push_str(&format!(" · {}", one(&st.text, 200)));
        }
        lines.push(l);
        if let Some(u) = &st.url {
            lines.push(format!("Link: {}", one(u, 300)));
        }
    }
    let b = lines.join("\n");
    match b.char_indices().nth(BRIEF_MAX) {
        Some((i, _)) => b[..i].to_string(),
        None => b,
    }
}

impl KindView for Ext {
    fn role(&self) -> Role {
        Role::Info
    }

    /// The stored state; `…` until the plugin's first poll reported it.
    fn badge(&self, app: &App, x: &ActivityRow) -> Badge {
        match super::state(app, x) {
            Some(s) => status::item(s, s.needs),
            None => status::item(&ItemState::default(), false),
        }
    }

    fn details(&self, app: &App, x: &ActivityRow, out: &mut Vec<Node<Root>>) {
        let fact = |l: &str, v: &str| -> Node<Root> {
            text(format!("{l:<11}{v}"))
                .class("text-muted truncate shrink-0")
                .into()
        };
        if let Some((plugin, kind, _)) = parts(&x.key) {
            out.push(fact("Plugin", plugin));
            out.push(fact("Item kind", kind));
        }
        if let Some(st) = super::state(app, x) {
            if let Some(u) = &st.url {
                out.push(fact("Link", u));
            }
            for (k, v) in &st.facts {
                out.push(fact(k, v));
            }
        }
        out.push(fact("Keys", "o open link · s session from it"));
    }

    fn target(&self, app: &App, x: &ActivityRow) -> Result<Target, &'static str> {
        let url = super::state(app, x).and_then(|s| s.url.clone());
        Ok(
            match url.as_deref().and_then(neil_ui::model::ItemLink::new) {
                Some(l) => Target::Link(neil_ui::BrowserLink::Item(l)),
                None => Target::Nothing("This item has no link yet: Enter shows it in Details"),
            },
        )
    }

    fn keys(&self) -> &'static [(&'static str, &'static str)] {
        hints::EXT_ROW
    }

    fn key(&self, _app: &App, x: &ActivityRow, k: &KeyEvent) -> Option<Root> {
        (k.code == KeyCode::Char('s') && !k.modifiers.intersects(KeyModifiers::CONTROL))
            .then(|| wrap(Msg::Session(x.id)))
    }

    fn adds(&self) -> &'static [AddRow] {
        &[AddRow {
            letter: 'e',
            label: "Add a plugin item",
            mark: ("+", Role::Accent),
            flow: Flow::Open(open),
        }]
    }
}

/// The search's answer.
#[derive(Clone, Debug, Default, PartialEq)]
pub enum Found {
    /// Nothing asked yet.
    #[default]
    Idle,
    /// Asked; the answer has not come (the list shows `…`).
    Wait,
    Got(Vec<ListedItem>),
    Err(String),
}

/// The add flow (`a e`).
#[derive(Debug, Default)]
pub struct Pick {
    pub project: ProjectId,
    /// The item kinds of the running plugins (`None`: being read).
    pub kinds: Option<Vec<ItemKindLine>>,
    /// The kind picked (an index into `kinds`); `None` while picking.
    pub kind: Option<usize>,
    pub sel: usize,
    pub query: String,
    /// The query the shown answer is for.
    pub asked: String,
    pub found: Found,
    /// The number of the search whose answer is awaited ([`ASKS`]).
    pub asks: u64,
    pub list: Rc<ListState>,
}

impl Pick {
    fn kind_line(&self) -> Option<&ItemKindLine> {
        self.kinds.as_ref()?.get(self.kind?)
    }
    fn items(&self) -> &[ListedItem] {
        match &self.found {
            Found::Got(v) => v.as_slice(),
            _ => &[],
        }
    }
    fn rows(&self) -> usize {
        match self.kind {
            Some(_) => self.items().len(),
            None => self.kinds.as_ref().map_or(0, Vec::len),
        }
    }
}

#[derive(Clone, Debug)]
pub enum Msg {
    Kinds(Vec<ItemKindLine>),
    Found(u64, Result<Vec<ListedItem>, String>),
    Sel(usize),
    Type(Option<char>),
    Paste(String),
    Enter,
    Back,
    /// `s` on a row: a session from it, brief first.
    Session(neil_core::project::ActivityId),
}

pub fn wrap(m: Msg) -> Root {
    Root::Lanes(Lanes::Ext(m))
}

/// `a e`: opens the flow and reads the item kinds off the loop.
pub fn open(app: &mut App, project: ProjectId, fx: &mut Fx) {
    app.lanes.picker = None;
    app.lanes.ext = Some(Pick {
        project,
        ..Pick::default()
    });
    let Some(s) = app.home.store.clone() else {
        update(app, Msg::Kinds(vec![]), fx);
        return;
    };
    for m in app.spawn(move |send| send(wrap(Msg::Kinds(s.item_kinds())))) {
        crate::views::update(app, m, fx);
    }
}

/// Asks the plugin for the items matching the query (a job; the loop never waits).
fn search(app: &mut App, fx: &mut Fx) {
    let Some(p) = app.lanes.ext.as_mut() else {
        return;
    };
    let Some(k) = p.kind_line().cloned() else {
        return;
    };
    p.asks = ASKS.fetch_add(1, Ordering::Relaxed) + 1;
    p.asked = p.query.trim().to_string();
    p.found = Found::Wait;
    p.sel = 0;
    let (g, q) = (p.asks, p.asked.clone());
    let Some(s) = app.home.store.clone() else {
        update(app, Msg::Found(g, Err(NO_ANSWER.into())), fx);
        return;
    };
    for m in app.spawn(move |send| {
        send(wrap(Msg::Found(g, s.list_items(&k.plugin, &k.kind, &q))));
    }) {
        crate::views::update(app, m, fx);
    }
}

/// `s`: the brief form with the item's brief (shown and editable before anything starts);
/// the session files under the row.
fn session(app: &mut App, a: neil_core::project::ActivityId) {
    let Some(x) = app.home.snap.acts.iter().find(|x| x.id == a).cloned() else {
        return;
    };
    let Some(p) = x.project_id else {
        app.lanes.status = "File the item into a project first (m)".into();
        return;
    };
    let b = brief(app, &x);
    // The shared brief form (`kinds/brief.rs`): the session files under this row.
    app.lanes.brief = Some(super::brief::State::new(super::brief::Req {
        parent: x.id,
        project: p,
        title: x.title.clone(),
        key: x.key.clone(),
        load: None,
    }));
    if let Some(st) = app.lanes.brief.as_mut() {
        st.field = Some(crate::ui::textarea::TextArea::with_text(&b));
    }
}

pub fn update(app: &mut App, m: Msg, fx: &mut Fx) {
    if let Msg::Session(a) = m {
        session(app, a);
        return;
    }
    let Some(p) = app.lanes.ext.as_mut() else {
        return;
    };
    match m {
        Msg::Session(_) => {}
        Msg::Kinds(v) => {
            p.kind = (v.len() == 1).then_some(0);
            p.kinds = Some(v);
            // One kind: straight to its items.
            if p.kind.is_some() {
                search(app, fx);
            }
        }
        Msg::Found(g, r) => {
            if g == p.asks {
                p.found = match r {
                    Ok(v) => Found::Got(v),
                    Err(e) => Found::Err(e),
                };
                p.sel = 0;
                p.list.follow();
            }
        }
        Msg::Sel(i) => {
            p.sel = i.min(p.rows().saturating_sub(1));
            p.list.follow();
        }
        Msg::Type(c) => {
            if p.kind.is_some() {
                match c {
                    Some(c) if p.query.chars().count() < 200 => p.query.push(c),
                    Some(_) => {}
                    None => {
                        p.query.pop();
                    }
                }
            }
        }
        Msg::Paste(t) => {
            if p.kind.is_some() {
                let room = 200usize.saturating_sub(p.query.chars().count());
                p.query
                    .extend(t.chars().filter(|c| !c.is_control()).take(room));
            }
        }
        Msg::Back => {
            if p.kind.is_some() && !p.query.is_empty() {
                p.query.clear();
            } else if p.kind.is_some() && p.kinds.as_ref().is_some_and(|k| k.len() > 1) {
                p.kind = None;
                p.found = Found::Idle;
                p.sel = 0;
            } else {
                app.lanes.ext = None;
            }
        }
        Msg::Enter => match p.kind {
            None => {
                if p.kinds.as_ref().is_some_and(|k| p.sel < k.len()) {
                    p.kind = Some(p.sel);
                    search(app, fx);
                }
            }
            // A changed query, or one that failed, searches again; else the selected item
            // is added.
            Some(_)
                if p.query.trim() != p.asked || matches!(p.found, Found::Idle | Found::Err(_)) =>
            {
                search(app, fx)
            }
            Some(_) => {
                let (Some(k), Some(it)) = (p.kind_line(), p.items().get(p.sel)) else {
                    return;
                };
                let op = Op::Add(p.project, step_of(k, it));
                app.lanes.ext = None;
                super::super::update(app, Lanes::Run(op), fx);
            }
        },
    }
}

/// Keys while the flow is open: printable keys type the query.
pub fn key(app: &App, k: &KeyEvent) -> Option<Root> {
    let p = app.lanes.ext.as_ref()?;
    if k.modifiers
        .intersects(KeyModifiers::CONTROL | KeyModifiers::ALT)
    {
        return None;
    }
    match k.code {
        KeyCode::Enter => Some(wrap(Msg::Enter)),
        KeyCode::Esc => Some(wrap(Msg::Back)),
        KeyCode::Backspace => Some(wrap(Msg::Type(None))),
        KeyCode::Char(c) if p.kind.is_some() => Some(wrap(Msg::Type(Some(c)))),
        _ => crate::ui::vlist::nav(k, p.sel, p.rows(), p.list.rows()).map(|i| wrap(Msg::Sel(i))),
    }
}

/// Whether the flow's search field has the keyboard.
pub fn typing(app: &App) -> bool {
    app.lanes.ext.as_ref().is_some_and(|p| p.kind.is_some())
}

fn list(
    p: &Pick,
    n: usize,
    row: Rc<dyn Fn(usize) -> (&'static str, String, String)>,
) -> Node<Root> {
    Node::leaf(
        "grow",
        VList::new(
            ID,
            n,
            p.sel,
            p.list.clone(),
            Rc::new(move |i, a, b, cx, sel| {
                let (g, t, d) = row(i);
                paint(a, b, cx, sel, (g, Role::Info), &t, &d)
            }),
            Rc::new(|i| wrap(Msg::Sel(i))),
        )
        .arrows_only(),
    )
    .id(ID)
}

pub fn view(app: &App) -> Option<Node<Root>> {
    let p = app.lanes.ext.as_ref()?;
    let muted = |s: String| -> Node<Root> { text(s).class("text-muted truncate shrink-0").into() };
    let wd = app.cols.saturating_sub(6).clamp(30, 64);
    let fit = |k: &[&[(&str, &str)]]| hints::fit(k, usize::from(wd.saturating_sub(4)));
    let mut body: Vec<Node<Root>> = vec![];
    let mut title = "Add a plugin item".to_string();
    match (&p.kinds, p.kind_line()) {
        (None, _) => body.push(muted("…".into())),
        (Some(v), _) if v.is_empty() => {
            body.push(text(NO_PLUGIN).class("text-muted shrink-0").into());
            body.push(muted(fit(&[hints::EXT_EMPTY])));
        }
        (Some(v), None) => {
            body.push(muted("Which kind of item?".into()));
            let rows: Rc<Vec<(String, String)>> = Rc::new(
                v.iter()
                    .map(|k| (k.label.clone(), k.plugin.clone()))
                    .collect(),
            );
            let r2 = rows.clone();
            body.push(list(
                p,
                rows.len(),
                Rc::new(move |i| ("⊞", r2[i].0.clone(), r2[i].1.clone())),
            ));
            body.push(muted(fit(&[hints::EXT_KINDS])));
        }
        (Some(_), Some(k)) => {
            title = format!("Add a {} ({})", k.label, k.plugin);
            body.push(
                text(format!("Search: {}▏", p.query))
                    .class("truncate shrink-0")
                    .into(),
            );
            match &p.found {
                Found::Idle => body.push(muted("Enter searches".into())),
                Found::Wait => body.push(muted("…".into())),
                Found::Err(e) => body.push(
                    text(e.clone())
                        .class("text-danger truncate shrink-0")
                        .into(),
                ),
                Found::Got(v) if v.is_empty() => body.push(muted("Nothing found".into())),
                Found::Got(v) => {
                    let rows = Rc::new(v.clone());
                    let n = rows.len();
                    body.push(list(
                        p,
                        n,
                        Rc::new(move |i| {
                            let it = &rows[i];
                            (it.state.state.glyph(), it.title.clone(), it.id.clone())
                        }),
                    ));
                }
            }
            body.push(muted(fit(&[hints::EXT_SEARCH])));
        }
    }
    let h = app.rows.saturating_sub(6).clamp(8, 20);
    Some(modal(
        &title,
        col(&format!("w-{wd} h-{h}"), body),
        wrap(Msg::Back),
    ))
}
