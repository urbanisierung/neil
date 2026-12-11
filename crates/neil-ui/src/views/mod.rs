//! The hub views (plan 3 §3.1). Sessions is the existing screen (the rest of this crate);
//! the other five live here, one directory each, so that the streams that fill them touch
//! no shared file (D15):
//!
//! - `views/<name>/mod.rs`: `Act` (carried by `Action::<Name>`), `SPECS` (aggregated by the
//!   registry), `State` (kept for the life of the process), `Data` (loaded by the app's
//!   `hub/<name>.rs`), `reduce`, and the renderer-free `rows` / `detail` / `inspector` /
//!   `footer` / `empty` / `badge` / `palette` functions.
//! - `gui/views/<name>.rs`: the Dioxus body, drawn from [`screen`].
//!
//! The shared navigation keys (`j/k`, `h/l`, `enter`, `o`, `/`, `v`, `r`, `[` `]`, `esc`)
//! are global actions; Sessions keeps its meaning of them, every other view hands them to its
//! [`list`] first.
pub mod diary;
pub mod feed;
pub mod ledger;
pub mod list;
pub mod named;
pub mod prs;
pub mod settings;
pub mod workflows;

use crate::actions::{Cmd, ReduceCtx};
use crate::keymap::{Action, KeyChord, Keymap};
use crate::lineedit::LineEdit;
use crate::model::{Mode, UiState};
use crate::registry::{Scope, ViewId, scope_of};
use crate::view::{EmptyState, HelpSection, Hint};

/// State of every view but Sessions, kept for the life of the process.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Hub {
    pub prs: prs::State,
    pub feed: feed::State,
    pub ledger: ledger::State,
    pub diary: diary::State,
    pub settings: settings::State,
    /// The Workflows lens (stage-spec §9.5); it has no classic view.
    pub workflows: workflows::State,
    /// The Artifacts and Notices lenses (stage-spec §9.5); no classic view.
    pub named: named::State,
    /// Data as last loaded by the app (`hub::<name>::load`).
    pub data: Data,
}

/// The data of every view, as last loaded.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Data {
    pub prs: prs::Data,
    pub feed: feed::Data,
    pub ledger: ledger::Data,
    pub diary: diary::Data,
    pub settings: settings::Data,
    pub workflows: workflows::Data,
}

/// One view's freshly loaded data (what the app's loader returns).
#[derive(Clone, Debug, PartialEq)]
pub enum ViewData {
    Prs(prs::Data),
    Feed(feed::Data),
    Ledger(ledger::Data),
    Diary(diary::Data),
    Settings(settings::Data),
}

impl ViewData {
    pub fn view(&self) -> ViewId {
        match self {
            ViewData::Prs(_) => ViewId::Prs,
            ViewData::Feed(_) => ViewId::Feed,
            ViewData::Ledger(_) => ViewId::Ledger,
            ViewData::Diary(_) => ViewId::Diary,
            ViewData::Settings(_) => ViewId::Settings,
        }
    }
}

impl Hub {
    /// Take freshly loaded Workflows lens data (`HubHooks::workflows`). The selection stays.
    pub fn set_workflows(&mut self, d: workflows::Data) {
        self.data.workflows = d;
        self.workflows.want_load = false;
    }

    /// Take freshly loaded data. The view's state (selection, filter, folds) stays.
    pub fn set(&mut self, d: ViewData) {
        match d {
            ViewData::Prs(d) => self.data.prs = d,
            ViewData::Feed(d) => self.data.feed = d,
            ViewData::Ledger(d) => self.data.ledger = d,
            ViewData::Diary(d) => self.data.diary = d,
            ViewData::Settings(d) => self.data.settings = d,
        }
    }
}

/// The view that owns a view-local action.
pub fn owner(a: &Action) -> Option<ViewId> {
    Some(match a {
        Action::Prs(_) => ViewId::Prs,
        Action::Feed(_) => ViewId::Feed,
        Action::Ledger(_) => ViewId::Ledger,
        Action::Diary(_) => ViewId::Diary,
        Action::Settings(_) => ViewId::Settings,
        _ => return None,
    })
}

/// The view to open at start: Settings on first run and in safe mode, else the one shown
/// last (`ui.last_view`), else Sessions.
pub fn start_view(saved: Option<&str>, first_run: bool, safe_mode: bool) -> ViewId {
    if first_run || safe_mode {
        return ViewId::Settings;
    }
    saved.and_then(ViewId::parse).unwrap_or_default()
}

/// The key `ui.last_view` is kept under in `ui_kv`.
pub const LAST_VIEW_KEY: &str = "ui.last_view";

/// The overlays that stay open over a view switch (they "close back to" the view below).
fn overlay_mode(m: &Mode) -> bool {
    matches!(
        m,
        Mode::Wizard
            | Mode::Palette
            | Mode::Notices
            | Mode::AnuCompose { .. }
            | Mode::AnuPreview { .. }
    )
}

/// Nothing covers the view and nothing is in edit: `tab`, `shift+tab` and `` ` `` may switch.
fn free(ui: &UiState) -> bool {
    matches!(ui.mode, Mode::Normal)
        && !ui.help
        && ui.capabilities.is_none()
        && ui.memory.is_none()
        && !ui.wf_log_open
}

/// Show `to`. Terminal focus, the Sessions text fields and the inbox end; an overlay stays
/// open over the new view; a field in edit in the old view keeps what was typed.
pub fn switch(ui: &mut UiState, to: ViewId) {
    if matches!(ui.mode, Mode::ViewEdit) {
        list_mut(ui, ui.view).editing = false;
    }
    if !overlay_mode(&ui.mode) {
        ui.mode = Mode::Normal;
    }
    if to != ui.view {
        ui.prev_view = ui.view;
        ui.view = to;
    }
}

/// The list state of a view (Sessions has none of its own: it answers with Settings', which
/// is never used for Sessions).
pub fn list_mut(ui: &mut UiState, v: ViewId) -> &mut list::ListState {
    match v {
        ViewId::Prs => &mut ui.hub.prs.list,
        ViewId::Feed => &mut ui.hub.feed.list,
        ViewId::Ledger => &mut ui.hub.ledger.list,
        ViewId::Diary => &mut ui.hub.diary.list,
        ViewId::Settings | ViewId::Sessions => &mut ui.hub.settings.list,
    }
}

pub fn list_of(ui: &UiState, v: ViewId) -> &list::ListState {
    match v {
        ViewId::Prs => &ui.hub.prs.list,
        ViewId::Feed => &ui.hub.feed.list,
        ViewId::Ledger => &ui.hub.ledger.list,
        ViewId::Diary => &ui.hub.diary.list,
        ViewId::Settings | ViewId::Sessions => &ui.hub.settings.list,
    }
}

/// The views' share of an action, before the Sessions reducer. `None`: Sessions (or the
/// overlays) handle it as before. `palette`: the action was picked in the palette, where a
/// session command is explicit and runs from any view.
pub fn reduce(ui: &mut UiState, a: &Action, ctx: &ReduceCtx, palette: bool) -> Option<Vec<Cmd>> {
    match a {
        Action::GoView(v) => {
            switch(ui, *v);
            return Some(vec![]);
        }
        // A palette search hit: the view, its list narrowed to the hit (no side effect).
        Action::OpenHit(v, key) if *v != ViewId::Sessions => {
            switch(ui, *v);
            let l = list_mut(ui, *v);
            l.filter = crate::lineedit::LineEdit::with_text(key, false);
            l.editing = false;
            l.sel = 0;
            return Some(vec![]);
        }
        Action::ViewNext | Action::ViewPrev | Action::ViewBack => {
            if free(ui) || palette {
                let to = match a {
                    Action::ViewNext => ui.view.next(),
                    Action::ViewPrev => ui.view.prev(),
                    _ => ui.prev_view,
                };
                switch(ui, to);
            }
            return Some(vec![]);
        }
        // `g` jumps to Sessions first, then to the next session that needs you.
        Action::NextNeedsMe if ui.view != ViewId::Sessions && matches!(ui.mode, Mode::Normal) => {
            switch(ui, ViewId::Sessions);
            return None;
        }
        _ => {}
    }
    // A view's own action goes to that view, wherever it came from (the palette lists
    // "Go to Settings → …" in every view).
    if let Some(v) = owner(a) {
        return Some(reduce_view(v, ui, a, ctx).unwrap_or_default());
    }
    if ui.view == ViewId::Sessions {
        return match a {
            Action::ListMode => Some(vec![]),
            Action::Refresh => Some(vec![Cmd::Refresh]),
            _ => None,
        };
    }
    match ui.mode {
        // The field in edit takes its keys through `edit_key`; anything else that arrives
        // (a click) ends nothing and does nothing, but its commit / cancel.
        Mode::ViewEdit => {
            let l = list_mut(ui, ui.view);
            match a {
                Action::Submit => {
                    l.editing = false;
                    ui.mode = Mode::Normal;
                }
                Action::Cancel => {
                    *l = list::ListState {
                        filter: LineEdit::default(),
                        editing: false,
                        ..l.clone()
                    };
                    ui.mode = Mode::Normal;
                }
                _ => {}
            }
            return Some(vec![]);
        }
        Mode::Normal if !ui.help => {}
        // Overlays (palette, wizard, help, ...) work as they always did.
        _ => return None,
    }
    if let Some(cmds) = reduce_view(ui.view, ui, a, ctx) {
        return Some(cmds);
    }
    // A session key does nothing outside Sessions (unless picked in the palette).
    if scope_of(a) == Scope::View(ViewId::Sessions) && !palette {
        return Some(vec![]);
    }
    None
}

/// An action of view `v` by the view's own reducer, wherever the view is shown: a stage
/// lens hands its keys here (stage-spec §9.5), so a lens has no second reducer and no
/// second gate. `None`: not an action of the view.
pub fn reduce_in(v: ViewId, ui: &mut UiState, a: &Action, ctx: &ReduceCtx) -> Option<Vec<Cmd>> {
    reduce_view(v, ui, a, ctx)
}

/// The rows of view `v`, before the filter and the folds (what [`screen`] lists).
pub fn rows_of(ui: &UiState, v: ViewId) -> Vec<list::Row> {
    match v {
        ViewId::Prs => prs::rows(ui),
        ViewId::Feed => feed::rows(ui),
        ViewId::Ledger => ledger::rows(ui),
        ViewId::Diary => diary::rows(ui),
        ViewId::Settings | ViewId::Sessions => settings::rows(ui),
    }
}

fn reduce_view(v: ViewId, ui: &mut UiState, a: &Action, ctx: &ReduceCtx) -> Option<Vec<Cmd>> {
    match v {
        ViewId::Sessions => None,
        ViewId::Prs => prs::reduce(ui, a, ctx),
        ViewId::Feed => feed::reduce(ui, a, ctx),
        ViewId::Ledger => ledger::reduce(ui, a, ctx),
        ViewId::Diary => diary::reduce(ui, a, ctx),
        ViewId::Settings => settings::reduce(ui, a, ctx),
    }
}

/// The shared list keys of view `v` over `rows`. `enter` on a row of a session selects it
/// and goes to Sessions; `esc` with nothing to peel does nothing; `r` asks the app to
/// reload. Views call this for what they do not handle themselves.
pub fn list_reduce(
    ui: &mut UiState,
    v: ViewId,
    rows: &[list::Row],
    a: &Action,
    modes: usize,
) -> Option<Vec<Cmd>> {
    if matches!(a, Action::Refresh) {
        return Some(vec![Cmd::ReloadView(v)]);
    }
    match list::reduce(list_mut(ui, v), rows, a, modes)? {
        list::Outcome::StartEdit => {
            ui.mode = Mode::ViewEdit;
            Some(vec![])
        }
        list::Outcome::Open(r) => {
            if let Some(id) = r.session {
                crate::actions::select_session(ui, id);
                switch(ui, ViewId::Sessions);
            }
            Some(vec![])
        }
        list::Outcome::Done | list::Outcome::Bottom | list::Outcome::OpenBrowser(_) => Some(vec![]),
    }
}

/// A key while a view's field is in edit (`Mode::ViewEdit`): the field takes it; `enter`
/// commits and `esc` cancels, both back to Normal.
pub fn edit_key(ui: &mut UiState, c: &KeyChord, typed: Option<&str>) {
    if !matches!(ui.mode, Mode::ViewEdit) {
        return;
    }
    let v = ui.view;
    let done = match v {
        ViewId::Prs => prs::edit_key(ui, c, typed),
        ViewId::Feed => feed::edit_key(ui, c, typed),
        ViewId::Ledger => ledger::edit_key(ui, c, typed),
        ViewId::Diary => diary::edit_key(ui, c, typed),
        ViewId::Settings => settings::edit_key(ui, c, typed),
        ViewId::Sessions => true,
    };
    if done {
        ui.mode = Mode::Normal;
    }
}

/// Text the field in edit just copied or cut (for the system clipboard).
pub fn edit_yank(ui: &mut UiState) -> Option<String> {
    if matches!(ui.mode, Mode::ViewEdit) {
        return list_mut(ui, ui.view).filter.yank.take();
    }
    None
}

/// Pasted text into the field in edit (single-line fields keep the first line).
pub fn edit_paste(ui: &mut UiState, text: &str) {
    if matches!(ui.mode, Mode::ViewEdit) {
        let l = list_mut(ui, ui.view);
        l.filter.paste(text);
        l.sel = 0;
    }
}

/// How a line of a detail pane is drawn.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum LineStyle {
    #[default]
    Plain,
    /// Heading: bold, primary colour.
    Title,
    /// Secondary facts: muted.
    Meta,
    /// A summary: italic with an accent bar.
    Quote,
    /// A note: muted, small.
    Note,
    /// `label` then value, in two columns.
    Field,
}

/// One line of a detail pane: its text, style, indent level and (for `Field`) label.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct DetailLine {
    pub style: LineStyle,
    pub indent: u8,
    pub label: String,
    pub text: String,
}

impl DetailLine {
    pub fn new(style: LineStyle, text: impl Into<String>) -> Self {
        Self {
            style,
            text: text.into(),
            ..Self::default()
        }
    }
    pub fn field(label: &str, text: impl Into<String>) -> Self {
        Self {
            style: LineStyle::Field,
            label: label.into(),
            text: text.into(),
            ..Self::default()
        }
    }
    pub fn indent(mut self, n: u8) -> Self {
        self.indent = n;
        self
    }
    /// The plain text of the line (label and value joined by two spaces).
    pub fn plain(&self) -> String {
        if self.label.is_empty() {
            self.text.clone()
        } else {
            format!("{}  {}", self.label, self.text)
        }
    }
}

/// Everything the GUI draws for a view other than Sessions.
#[derive(Clone, Debug, PartialEq)]
pub struct Screen {
    /// The hub view; `None` for a lens that has no classic view (Workflows).
    pub view: Option<ViewId>,
    /// The class name and the label of the body (`view-<name>`, the section label).
    pub name: &'static str,
    pub label: &'static str,
    pub rows: Vec<list::RowView>,
    /// The filter: in edit, or applied (non-empty).
    pub filter: Option<LineEdit>,
    pub editing: bool,
    /// Detail pane: a title and lines.
    pub title: String,
    pub detail: Vec<String>,
    /// The same lines with their style (what the GUI draws).
    pub lines: Vec<DetailLine>,
    /// Inspector: label / value pairs, from `insp_top`.
    pub inspector: Vec<(String, String)>,
    /// No rows: one sentence and one key (§3 "Shared states").
    pub empty: Option<EmptyState>,
    /// One line at the top of the list in the warning colour (cause and helping key).
    pub error: Option<String>,
    pub footer: Vec<Hint>,
    /// The input bar of a mode that is open over the view (topic, learning, note…).
    pub prompt: Option<crate::view::PromptView>,
    /// Charts drawn above the detail (empty: none).
    pub charts: Vec<crate::chart::Chart>,
}

fn plain_lines(v: Vec<String>) -> Vec<DetailLine> {
    v.into_iter()
        .map(|t| DetailLine::new(LineStyle::Plain, t))
        .collect()
}

/// B37: list rows end with `…` where the list column (`left_px` wide) clips them; the
/// renderer paints no ellipsis. Titles at 13 px (bold when selected), details at 11 px.
pub fn fit_rows(s: &mut Screen, left_px: u32) {
    // Padding, the selection border, the guide or the fold triangle, the gap.
    let room = (left_px as f32 - 52.0).max(40.0);
    for r in &mut s.rows {
        r.row.text = crate::view::ellipsize(&r.row.text, room, 13.0, r.selected);
        r.row.detail = crate::view::ellipsize(&r.row.detail, room, 11.0, false);
    }
}

/// The parts of a screen a view supplies: rows, title, lines, inspector, empty state, error, footer.
pub type Parts = (
    Vec<list::Row>,
    String,
    Vec<DetailLine>,
    Vec<(String, String)>,
    EmptyState,
    Option<String>,
    Vec<Hint>,
);

/// The screen of view `v`.
pub fn screen(ui: &UiState, v: ViewId, km: &Keymap) -> Screen {
    let parts: Parts = match v {
        ViewId::Prs => (
            prs::rows(ui),
            prs::title(ui),
            prs::lines(ui),
            prs::inspector(ui),
            prs::empty(ui, km),
            prs::error(ui),
            prs::footer(ui, km),
        ),
        ViewId::Feed => (
            feed::rows(ui),
            feed::title(ui),
            feed::lines(ui),
            feed::inspector(ui),
            feed::empty(ui, km),
            feed::error(ui),
            feed::footer(ui, km),
        ),
        ViewId::Ledger => (
            ledger::rows(ui),
            ledger::title(ui),
            plain_lines(ledger::detail(ui)),
            ledger::inspector(ui),
            ledger::empty(ui, km),
            ledger::error(ui),
            ledger::footer(ui, km),
        ),
        ViewId::Diary => (
            diary::rows(ui),
            diary::title(ui),
            diary::lines(ui),
            diary::inspector(ui),
            diary::empty(ui, km),
            diary::error(ui),
            diary::footer(ui, km),
        ),
        ViewId::Settings | ViewId::Sessions => (
            settings::rows(ui),
            settings::title(ui),
            plain_lines(settings::detail(ui)),
            settings::inspector(ui),
            settings::empty(ui, km),
            settings::error(ui),
            settings::footer(ui, km),
        ),
    };
    screen_from(ui, v, parts)
}

/// The screen of view `v` from the parts its own module made (a lens that links one view only).
pub fn screen_from(ui: &UiState, v: ViewId, parts: Parts) -> Screen {
    let (rows, title, lines, inspector, empty, error, footer) = parts;
    let l = list_of(ui, v);
    let shown = list::view(&rows, l);
    let empty = if !shown.is_empty() {
        None
    } else if !l.filter.text.trim().is_empty() {
        Some(EmptyState {
            title: "No match".into(),
            body: format!("Nothing matches “{}”.", l.filter.text.trim()),
            hints: vec![Hint {
                keys: "Esc".into(),
                label: "clear filter".into(),
            }],
        })
    } else {
        Some(empty)
    };
    let detail = lines.iter().map(DetailLine::plain).collect();
    // B37: a fact the detail already has as a field is not said twice.
    let inspector = (inspector.into_iter().skip(l.insp_top))
        .filter(|(k, _)| {
            !lines
                .iter()
                .any(|d| d.style == LineStyle::Field && d.label.eq_ignore_ascii_case(k))
        })
        .collect();
    Screen {
        view: Some(v),
        name: v.name(),
        label: v.label(),
        rows: shown,
        filter: (l.editing || !l.filter.text.is_empty()).then(|| l.filter.clone()),
        editing: l.editing,
        title,
        detail,
        lines,
        inspector,
        empty,
        error,
        footer,
        prompt: None,
        charts: match v {
            ViewId::Prs => ui.hub.data.prs.charts.clone(),
            ViewId::Feed => ui.hub.data.feed.charts.clone(),
            ViewId::Ledger => ui.hub.data.ledger.charts.clone(),
            _ => vec![],
        },
    }
}

/// The badge of a tab (`None`: no badge).
pub fn badge(ui: &UiState, v: ViewId) -> Option<String> {
    match v {
        ViewId::Sessions => {
            // The NEEDS YOU count of the rail (round 3 §3.1), so tab and section head agree;
            // the attention queue before the rail facts exist.
            let n = if ui.rail.is_empty() {
                ui.all.needs_me.len()
            } else {
                ui.rail
                    .values()
                    .filter(|f| f.bucket == crate::rail::Bucket::Needs && !f.archived)
                    .count()
            };
            (n > 0).then(|| n.to_string())
        }
        ViewId::Prs => prs::badge(ui),
        ViewId::Feed => feed::badge(ui),
        ViewId::Ledger => ledger::badge(ui),
        ViewId::Diary => diary::badge(ui),
        ViewId::Settings => settings::badge(ui),
    }
}

/// The palette's "Go to …" entries, then each view's own palette entries.
pub fn palette(ui: &UiState) -> Vec<(String, Action)> {
    let mut v: Vec<(String, Action)> = ViewId::ALL
        .iter()
        .map(|v| (format!("Go to {}", v.label()), Action::GoView(*v)))
        .collect();
    v.extend(prs::palette(ui));
    v.extend(feed::palette(ui));
    v.extend(ledger::palette(ui));
    v.extend(diary::palette(ui));
    v.extend(settings::palette(ui));
    v
}

fn key(km: &Keymap, a: &Action) -> Option<String> {
    km.key_for(a)
}

/// The shared list keys as hints (`j/k move`, `enter open`, ...), for a view's footer and
/// help. `open` names what `enter` does in the view.
pub fn list_hints(km: &Keymap, open: &str) -> Vec<Hint> {
    let h = |keys: Option<String>, label: &str| {
        keys.map(|keys| Hint {
            keys,
            label: label.into(),
        })
    };
    let jk = match (key(km, &Action::SelectDown), key(km, &Action::SelectUp)) {
        (Some(d), Some(u)) => Some(format!("{d}/{u}")),
        (d, u) => d.or(u),
    };
    [
        h(jk, "move"),
        h(key(km, &Action::AnswerEnter), open),
        h(key(km, &Action::Filter), "filter"),
        h(key(km, &Action::Refresh), "refresh"),
    ]
    .into_iter()
    .flatten()
    .collect()
}

/// A view's footer: its own hints, then commands and help.
pub fn footer_with(km: &Keymap, mut hints: Vec<Hint>) -> Vec<Hint> {
    for (a, label) in [(Action::Palette, "commands"), (Action::ToggleHelp, "help")] {
        if let Some(keys) = key(km, &a) {
            hints.push(Hint {
                keys,
                label: label.into(),
            });
        }
    }
    hints
}

/// The help of the current view first (its own keys, then the list keys), then the rest.
pub fn help_section(km: &Keymap, cfg: &neil_core::config::Config, v: ViewId) -> HelpSection {
    let own = crate::registry::help_sections(km, cfg, false)
        .into_iter()
        .find(|s| s.title == v.label())
        .map(|s| s.hints)
        .unwrap_or_default();
    let mut hints = own;
    hints.extend(list_hints(km, "open"));
    for (a, label) in [
        (Action::FoldTree, "fold a group"),
        (Action::UnfoldTree, "unfold a group"),
        (Action::ListMode, "list mode"),
        (Action::OpenPr, "open in the browser"),
        (Action::Cancel, "peel: filter, then nothing"),
    ] {
        if let Some(keys) = key(km, &a) {
            hints.push(Hint {
                keys,
                label: label.into(),
            });
        }
    }
    HelpSection {
        title: v.label().into(),
        hints,
    }
}

/// The badge of the footer: the view's name.
pub fn mode_label(v: ViewId) -> &'static str {
    match v {
        ViewId::Sessions => "SESSIONS",
        ViewId::Prs => "PRS",
        ViewId::Feed => "FEED",
        ViewId::Ledger => "LEDGER",
        ViewId::Diary => "DIARY",
        ViewId::Settings => "SETTINGS",
    }
}
