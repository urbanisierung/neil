//! The menu (stage-spec §9.6, §12.5, §14.2; PLAN task 9.2): one panel with the find field.
//! View-model and keys; the cell mapping is in `neil-tui` (task 9.3).
//!
//! The panel is [`Layer::Menu`]; its state is `StageVm::menu` ([`Menu`]), there exactly
//! while the layer is open ([`sync`]). The keys are those of `Scope::FindField`; no chord
//! is written here.
//!
//! - **Empty field: the map** ([`map`]), made from the registry (`keys::menu_map`). Every
//!   key on it has a modifier and does the same with the panel closed.
//! - **Typed text narrows one list** ([`Menu::hits`]) of the keys of the object in focus,
//!   the commands, pull requests and sessions. The list is a snapshot taken when the panel
//!   opens ([`snapshot`]), so `Enter` acts on what was drawn; it is matched with the
//!   classic palette's scorer (`palette::score`) only when the text changed
//!   ([`Menu::searches`] counts it), never per frame and never on the clock.
//! - **A plain character is text** (I12): `y`, `n`, digits, space and `,` in a field that
//!   has text. No text key acts here.
//! - **`Enter`** opens the chosen row (see the first reading): a session or a pull request
//!   goes onto the stage; a command does what its chord does with the panel closed; a key
//!   of the object in focus is pressed. An act with an outside effect or a destroy only
//!   opens its dialog, its confirm or its field ([`run`], [`press`]); `Enter` here never
//!   runs one (I7). The commit is `Ctrl+S` there (T1).
//! - **The closers**: `Esc`, `Ctrl+P`, `Ctrl+Shift+Space`, and `,` in an empty field.
//!
//! Readings (the choice that keeps the invariants):
//! - Reading (task 9.2): **`Enter` acts only on a chosen row, directly after the key that
//!   chose it.** §9.6 says "`Enter` opens the first match". That would let a typed word
//!   that ends in `Enter` open a session or a command (`,y⏎` opens "why"), and the keys
//!   typed after it would land on what opened. So the find field has the rule of the `.`
//!   list (§12.3): `Up` and `Down` choose a row, and `Enter`, `Alt+Enter` and
//!   `Shift+Enter` act only on a chosen row and only when the event before was that `Up`
//!   or `Down` ([`Menu::armed`]; every other event but the clock ends it). With no row
//!   chosen, or after a text key, `Enter` is used up and the panel stays. Typing clears
//!   the chosen row. This is a deviation from §9.6, on the safe side.
//! - **No row of a text stream does what only a chord may** (§14.1: a typed word "cannot
//!   pin, mute or snooze"): pin, mute, snooze, `Ctrl+Z`, the shell tabs and every key that
//!   gives the keyboard to a terminal (I11) have no row. They are found on the map and in
//!   the `.` list, with their chord.
//! - **A command that needs an object** (approve…, archive…, terminate…) has a row only
//!   while the object in focus has its key (the rows of the `.` list, §2.1 key rule).
//!   `Enter` presses that key: the confirm of the object in focus opens, or nothing.
//! - **A query of blanks only** matches nothing: the map stays. `,` closes only a field
//!   that is empty.
//! - **Focus returns where it was** (§9.6): a panel opened from terminal focus
//!   (`Ctrl+Shift+Space`, §12.2) takes the keyboard from the terminal (what is typed into
//!   the field must not reach a shell) and gives it back when a closer that is no text
//!   key closes it. `,` closes the panel but gives no keyboard to a terminal: no text key
//!   does (T4, I11). A row or a chord that acted leaves the keyboard with Neil.
//! - **`Enter` on a session starts no hold**: it is the person's act, like a click on a
//!   row (§11). `ls⏎` then `y⏎` opens a session and then answers it, by T3 (§14.1,
//!   "Result").
//! - **`Shift+Enter` open beside** is `panes::open_beside`: a pane beside the pane in focus,
//!   the focus stays; at a one-pane width the row opens on the stage.
//! - **`Alt+Enter` go type in it** opens the session, then does what `Alt+Enter` does on
//!   it (§12.1). On another kind of row it does nothing.
//! - **Theme** keeps the panel open: the window does it, nothing on the stage
//!   changes. Every other chord of the map closes the panel and acts as in Normal.
//! - **Pull requests** are those the queue holds (`StageData::queue`); the full list
//!   comes with the pull-request lens (phase 14).
//! - **A hub lens in focus** adds the acts of its view that have no key and no outside
//!   effect ([`super::hub_lens::by_name`]: `longer period`, `mark all read`, …). `Enter`
//!   runs the view's own act; the act that approves opens the stage confirm.
//! - **Notices, artifacts** open their lenses by name (§9.5, phase 15.2). **What can I do**
//!   opens help.
//!   **Profile…** is [`open_profile`], which task 9.5 fills.
use super::{
    Dialog, Layer, ObjectRef, Press, PrevEvent, StageAction, act, commit, dot,
    keys::{self, Risk, Scope, Verb, Way},
    open, open_dialog,
    queue::ItemKind,
};
use crate::{Action, Cmd, KeyChord, Mode, ReduceCtx, UiState, lineedit::LineEdit, palette};
use neil_core::SessionId;
use std::sync::Arc;

/// What `Enter` on a row does.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Target {
    /// Open on the stage.
    Session(SessionId),
    /// Open on the stage; the id of its queue item.
    Pr(String),
    /// What the command's chord does with the panel closed; for an act with an outside
    /// effect, its dialog.
    Command(&'static StageAction),
    /// A key of the object in focus, pressed: an outside act opens its confirm or field.
    Key(&'static StageAction),
    /// An act of the view of the hub lens in focus that has no key (§9.6, [`hub_lens`]).
    LensAct(Action),
    /// A Claude slash command (B53, [`super::slash_pick`]): this text goes into the reply
    /// or follow up… field of the session in focus. Nothing is sent.
    Slash(String),
    /// An anu identity (B53, [`super::anu`]): posts go out as it (a local switch).
    AnuUse(String),
    /// Open a declared Claude Code project's page in the browser (`[[project]]`, by name).
    ProjectOpen(String),
    /// Narrow the sessions to one declared project, or all (`None`).
    ProjectFilter(Option<String>),
    /// Open the field for a claude.ai session link and follow it that way.
    ThreadLink(neil_orchestrator::ThreadHow),
}

/// One row of the name list.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct MenuRow {
    pub label: String,
    /// The quiet second column: what kind of row this is.
    pub detail: String,
    /// The command's own key, when it has one (§9.6).
    pub chord: Option<KeyChord>,
    pub target: Target,
}

/// The state of the open panel (`StageVm::menu`). Written only on a key of the person.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Menu {
    /// The find field: one line.
    pub find: LineEdit,
    /// The chosen row, an index into `hits`. `None`: `Enter` does nothing.
    pub row: Option<usize>,
    /// The event before was `Up` or `Down` in the results: the only time `Enter` acts.
    pub armed: bool,
    /// Everything the list can show, as it was when the panel opened.
    pub entries: Arc<Vec<MenuRow>>,
    /// The rows that match the text, best first: indices into `entries`. Empty while the
    /// field has no word (the map is shown).
    pub hits: Vec<usize>,
    /// How often `hits` was computed: once for every change of the text.
    pub searches: u32,
    /// The session whose terminal had the keyboard when the panel opened.
    pub from_terminal: Option<SessionId>,
}

impl Menu {
    /// Whether the panel shows the map: the field has no word.
    pub fn shows_map(&self) -> bool {
        self.find.as_str().trim().is_empty()
    }

    /// The words under the find field when the text matches nothing (§17 row 31); `None`
    /// while the map shows or a row matches.
    pub fn empty_text(&self) -> Option<&'static str> {
        (!self.shows_map() && self.hits.is_empty()).then_some(NOTHING_FOUND)
    }

    /// The rows that match, in the order drawn.
    pub fn rows(&self) -> impl Iterator<Item = &MenuRow> {
        self.hits.iter().filter_map(|i| self.entries.get(*i))
    }

    /// The chosen row.
    pub fn target(&self) -> Option<&MenuRow> {
        self.rows().nth(self.row?)
    }

    /// The text changed: the list is matched again and no row is chosen.
    fn search(&mut self) {
        self.hits = search(&self.entries, self.find.as_str());
        self.row = None;
        self.searches += 1;
    }

    /// An edit of the field; the list follows only when the text is another one.
    fn edit(&mut self, f: impl FnOnce(&mut LineEdit)) {
        let before = self.find.text.clone();
        f(&mut self.find);
        if self.find.text != before {
            self.search();
        }
    }
}

/// One group of the map (§9.6): its name, then the chord as its cap says it and the words.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct MapGroup {
    pub name: &'static str,
    pub rows: Vec<(String, &'static str)>,
}

/// The map of the panel: GO, PANES, NEIL, from the registry. It does not depend on the
/// state; the GUI draws it while [`Menu::shows_map`].
pub fn map() -> Vec<MapGroup> {
    (keys::menu_map().into_iter())
        .map(|(name, rows)| MapGroup {
            name,
            rows: rows.iter().map(|(c, a)| (c.label(), a.label)).collect(),
        })
        .collect()
}

/// The open panel; `None` while it is closed.
pub fn menu(st: &UiState) -> Option<&Menu> {
    st.stage_vm.menu.as_ref()
}

/// The dialog a command opens (§9.7, §10 "a field or dialog").
fn dialog_of(a: &StageAction) -> Option<Dialog> {
    [
        (&act::NEW_SESSION, Dialog::NewSession),
        (&act::RESUME_SESSION, Dialog::ResumeSession),
        (&act::RUN_WORKFLOW, Dialog::RunWorkflow),
        (&act::EDIT_CONFIG, Dialog::EditConfig),
        (&act::ANU_POST, Dialog::AnuPost),
    ]
    .into_iter()
    .find_map(|(l, d)| (l == a).then_some(d))
}

/// Whether a command of the Normal scope has a row: it changes only what Neil shows, or
/// it opens a dialog. Not the panel's own keys, and not the keys that move in what is
/// under the panel.
fn command_listed(a: &StageAction) -> bool {
    let own = [
        &act::MENU,
        &act::BACK,
        &act::NEXT_ITEM,
        &act::PAGE_UP,
        &act::PAGE_DOWN,
        &act::COPY,
        &act::PASTE,
        &act::LOOK,
    ];
    (a.risk == Risk::Harmless || dialog_of(a).is_some()) && !own.contains(&a)
}

/// Whether a key of the object in focus has a row (module doc, the first two readings).
/// Its key opens a view, a page, a confirm or a field; none acts with an outside effect.
fn key_listed(a: &StageAction) -> bool {
    let chord_only = a.housekeeping
        || a.terminal_focus
        || a.first_key
        || a.verb == Verb::Shell
        || a.way == Some(Way::ShellChord)
        || *a == act::NEXT_ITEM;
    let opens = commit::confirm_of(a).is_some() || *a == act::NOTE;
    !chord_only && (a.risk == Risk::Harmless || a.is_outside() || opens)
}

/// The sessions of the last board read, the newest change first: from the rail's facts,
/// else (the tree rail) from the board.
fn sessions(st: &UiState) -> Vec<MenuRow> {
    let row = |id: &SessionId, title: &str, repo: &str| MenuRow {
        label: title.to_string(),
        detail: if repo.is_empty() {
            "session".into()
        } else {
            format!("session · {repo}")
        },
        chord: None,
        target: Target::Session(id.clone()),
    };
    if !st.rail.is_empty() {
        let mut all: Vec<_> = st.rail.iter().filter(|(_, f)| !f.archived).collect();
        neil_core::sort::by(&mut all, |a, b| {
            (b.1.last_change, a.0).cmp(&(a.1.last_change, b.0))
        });
        return (all.into_iter())
            .map(|(id, f)| row(id, &f.title, &f.repo))
            .collect();
    }
    fn go(n: &neil_board::TreeNode, out: &mut Vec<(SessionId, String, String)>) {
        out.push((
            n.id.clone(),
            n.title.clone(),
            n.repo.clone().unwrap_or_default(),
        ));
        n.children.iter().for_each(|c| go(c, out));
    }
    let mut out = vec![];
    for g in &st.all.groups {
        g.roots.iter().for_each(|r| go(r, &mut out));
    }
    out.iter().map(|(id, t, r)| row(id, t, r)).collect()
}

/// The rows of the declared Claude Code projects (`[[project]]`): open its page, and narrow
/// the sessions to it (or back to all). Nothing without a project.
fn project_rows(st: &UiState, ctx: &ReduceCtx) -> Vec<MenuRow> {
    let mut out = vec![];
    for p in neil_core::claude_projects::all(ctx.cfg) {
        out.push(MenuRow {
            label: format!("Open project in browser: {}", p.name),
            detail: "Claude Code project".into(),
            chord: None,
            target: Target::ProjectOpen(p.name.clone()),
        });
        if st.project_filter.as_deref() != Some(p.name.as_str()) {
            out.push(MenuRow {
                label: format!("Filter sessions: project {}", p.name),
                detail: "Claude Code project".into(),
                chord: None,
                target: Target::ProjectFilter(Some(p.name.clone())),
            });
        }
    }
    if st.project_filter.is_some() {
        out.push(MenuRow {
            label: "Filter sessions: all projects".into(),
            detail: "Claude Code project".into(),
            chord: None,
            target: Target::ProjectFilter(None),
        });
    }
    out
}

/// The two ways to follow a pasted claude.ai session link. `Enter` only opens the field
/// for the link (I7); the field's `Enter` is the person's commit.
fn thread_rows() -> Vec<MenuRow> {
    use neil_orchestrator::ThreadHow;
    [
        (
            "Follow claude.ai session link as a cloud row…",
            ThreadHow::Cloud,
        ),
        (
            "Teleport claude.ai session link to this machine…",
            ThreadHow::Teleport,
        ),
    ]
    .into_iter()
    .map(|(label, how)| MenuRow {
        label: label.into(),
        detail: "paste a link".into(),
        chord: None,
        target: Target::ThreadLink(how),
    })
    .collect()
}

/// `Enter` on "Open project in browser": the page as a command; the app opens it on a
/// blocking thread, never on the loop. A name that is gone, or a link that fails its check,
/// opens nothing and says so.
fn open_project(st: &mut UiState, name: &str, ctx: &ReduceCtx) -> Vec<Cmd> {
    let link = neil_core::claude_projects::by_name(ctx.cfg, name)
        .and_then(|p| crate::ClaudeLink::project(&p.url));
    match link {
        Some(link) => vec![Cmd::OpenClaude {
            link,
            profile: crate::profiles::active_label(st),
            by: st.profile.clone(),
        }],
        None => {
            st.toast = Some(crate::Toast::warn(format!(
                "Project {name:?} has no valid link in your config"
            )));
            vec![]
        }
    }
}

/// Everything the list can show now, in the order a tie keeps: the keys of the object in
/// focus, the commands with a chord, the commands found by name, pull requests, sessions.
/// Taken once, when the panel opens.
fn snapshot(st: &UiState, ctx: &ReduceCtx) -> Vec<MenuRow> {
    let mut out: Vec<MenuRow> = vec![];
    let command =
        |a: &'static StageAction, chord: Option<KeyChord>, detail: &str, key: bool| MenuRow {
            label: a.label.to_string(),
            detail: detail.to_string(),
            chord,
            target: if key {
                Target::Key(a)
            } else {
                Target::Command(a)
            },
        };
    for r in dot::rows(st, ctx) {
        if key_listed(r.action) && !out.iter().any(|o| o.label == r.action.label) {
            out.push(command(
                r.action,
                Some(r.chord),
                "on the item in focus",
                true,
            ));
        }
    }
    let mut seen: Vec<&'static str> = vec![];
    let bound = (Scope::Normal.bindings().iter())
        .filter_map(|b| Some((Some(b.chord.clone()), b.action?)))
        .filter(|(_, a)| command_listed(a));
    let named = keys::BY_NAME.iter().map(|a| (None, *a));
    for (chord, a) in bound.chain(named) {
        if !seen.contains(&a.name) {
            seen.push(a.name);
            out.push(command(a, chord, "command", false));
        }
    }
    out.extend(
        super::hub_lens::by_name(st)
            .into_iter()
            .map(|(label, a)| MenuRow {
                label: label.to_string(),
                detail: "in this lens".to_string(),
                chord: None,
                target: Target::LensAct(a),
            }),
    );
    out.extend(super::slash_pick::rows(st, ctx));
    out.extend(super::anu::rows(st));
    out.extend(project_rows(st, ctx));
    out.extend(thread_rows());
    let prs = st
        .stage
        .queue
        .items
        .iter()
        .filter(|i| i.kind == ItemKind::Pr);
    out.extend(prs.map(|i| MenuRow {
        label: i.title.clone(),
        detail: format!("pull request · {}", i.key.id),
        chord: None,
        target: Target::Pr(i.key.id.clone()),
    }));
    out.extend(sessions(st));
    out
}

/// §17 row 31: what the panel says when the text finds nothing.
pub const NOTHING_FOUND: &str = "Nothing found.";

/// The rows that match `query`, best first; a tie keeps the listing order. The label
/// decides; the detail can only add a weaker match (as `palette::search`). A query with
/// no word matches nothing.
fn search(entries: &[MenuRow], query: &str) -> Vec<usize> {
    if query.trim().is_empty() {
        return vec![];
    }
    let mut hits: Vec<(i32, usize)> = (entries.iter().enumerate())
        .filter_map(|(i, r)| {
            let s = palette::score(query, &r.label).or_else(|| {
                palette::score(query, &format!("{} {}", r.label, r.detail)).map(|s| s / 2)
            })?;
            Some((s, i))
        })
        .collect();
    neil_core::sort::by(&mut hits, |a, b| b.0.cmp(&a.0).then(a.1.cmp(&b.1)));
    hits.into_iter().map(|h| h.1).collect()
}

/// `StageVm::menu` follows the layer: the state is made when the panel opened (by a key
/// of any scope) and dropped when anything closed it. A panel that opens from terminal
/// focus takes the keyboard (module doc).
pub(super) fn sync(st: &mut UiState, ctx: &ReduceCtx) {
    if st.stage_vm.layer != Some(Layer::Menu) {
        if st.stage_vm.menu.is_some() {
            st.stage_vm.menu = None;
        }
        return;
    }
    if st.stage_vm.menu.is_some() {
        return;
    }
    let entries = Arc::new(snapshot(st, ctx));
    let from_terminal = match &st.mode {
        Mode::Terminal { id } => Some(id.clone()),
        _ => None,
    };
    super::leave_terminal(st);
    st.stage_vm.menu = Some(Menu {
        find: LineEdit::new(false),
        row: None,
        armed: false,
        entries,
        hits: vec![],
        searches: 0,
        from_terminal,
    });
}

/// A closer closed the panel. Focus returns where it was: with `to_terminal`, the terminal
/// that had the keyboard gets it back while the pane in focus still shows its session and
/// the terminal is still there (as the way back does, §8.1).
fn close(st: &mut UiState, to_terminal: bool, ctx: &ReduceCtx) {
    st.stage_vm.layer = None;
    let Some(id) = st.stage_vm.menu.take().and_then(|m| m.from_terminal) else {
        return;
    };
    let shown =
        matches!(st.stage_vm.pane().map(|p| &p.object), Some(ObjectRef::Session(s)) if *s == id);
    if to_terminal && shown && ((ctx.guard)(&id).is_some() || st.shells.has(&id)) {
        st.mode = Mode::Terminal { id };
        st.term_back = 0;
    }
}

/// `Up` (`-1`) and `Down` (`1`) in the results: the first move chooses the first row
/// (`Down`) or the last (`Up`); a move at an end stays there.
/// Rows a page key moves.
const PAGE: isize = 8;

fn move_row(m: &mut Menu, by: isize) {
    let n = m.hits.len();
    if n == 0 {
        return;
    }
    let at = match m.row {
        None if by < 0 => n - 1,
        None => 0,
        Some(i) => i.saturating_add_signed(by).min(n - 1),
    };
    if m.row != Some(at) {
        m.row = Some(at);
    }
    m.armed = true;
}

/// Every event but the clock is "the event before" the next one: it ends the moment in
/// which `Enter` acts. Returns whether that moment was on.
pub(super) fn take_armed(st: &mut UiState) -> bool {
    match st.stage_vm.menu.as_mut() {
        Some(m) if m.armed => {
            m.armed = false;
            true
        }
        _ => false,
    }
}

/// A key while the panel has the keyboard (`Scope::FindField`).
pub(super) fn key(
    st: &mut UiState,
    action: Option<&'static StageAction>,
    k: &Press,
    ctx: &ReduceCtx,
) -> Vec<Cmd> {
    let Some(m) = st.stage_vm.menu.as_mut() else {
        return vec![];
    };
    let Some(action) = action else {
        // Page keys move the chosen row by a page; the field keeps Home/End (its cursor).
        let c = k.chord;
        if !(c.ctrl || c.alt || c.shift || c.meta)
            && matches!(c.key.as_str(), "pageup" | "pagedown")
        {
            move_row(m, if c.key == "pageup" { -PAGE } else { PAGE });
            return vec![];
        }
        // `,` in an empty field is the key that opened the panel: it closes it (§9.6).
        // Every other key the scope does not bind is the field's: text, or an editing key
        // (F5: a repeat types too).
        let closes =
            !k.repeat && m.find.is_empty() && Layer::opened_by_chord(k.chord) == Some(Layer::Menu);
        if closes {
            close(st, k.class == PrevEvent::NonText, ctx);
        } else {
            m.edit(|buf| commit::edit(buf, k));
        }
        return vec![];
    };
    if k.repeat && !action.repeats() {
        return vec![];
    }
    let is = |a: &StageAction| action == a;
    if is(&act::BACK) || is(&act::MENU) {
        close(st, true, ctx);
    } else if is(&act::RESULT_UP) {
        move_row(m, -1);
    } else if is(&act::RESULT_DOWN) {
        move_row(m, 1);
    } else if is(&act::FIELD_UNDO) {
        m.edit(|buf| {
            buf.handle(k.chord);
        });
    } else if is(&act::FIND_OPEN_BESIDE) {
        // §12.5: the row in a pane beside (`panes::open_beside`); at a one-pane width it
        // is open on the stage.
        return enter(st, Enter::Beside, k, ctx);
    } else if is(&act::FIND_OPEN) {
        return enter(st, Enter::Open, k, ctx);
    } else if is(&act::GO_TYPE) {
        return enter(st, Enter::TypeIn, k, ctx);
    } else if matches!(action.verb, Verb::Theme) {
        // The window's; the panel stays.
    } else {
        // A chord of the map (§12.1 †, §14.2): the panel closes and the chord does what it
        // does with the panel closed.
        shut(st);
        let scope = super::scope(st, ctx);
        return super::act_on(st, scope, action, k, ctx);
    }
    vec![]
}

/// The panel closes because a row or a chord acted: the keyboard stays with Neil.
fn shut(st: &mut UiState) {
    st.stage_vm.layer = None;
    st.stage_vm.menu = None;
}

/// What an `Enter` of the find field does with its row.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Enter {
    /// `Enter`: on the stage.
    Open,
    /// `Shift+Enter`: in a pane beside; the focus stays.
    Beside,
    /// `Alt+Enter`: on the stage, and go type in it.
    TypeIn,
}

/// `Enter` (and `Alt+Enter`, `type_in`) in the find field: the chosen row, only directly
/// after the `Up` or `Down` that chose it (`k.dot_armed`; module doc, first reading).
/// Else the key is used up and the panel stays.
fn enter(st: &mut UiState, how: Enter, k: &Press, ctx: &ReduceCtx) -> Vec<Cmd> {
    let type_in = how == Enter::TypeIn;
    let open = |st: &mut UiState, o: ObjectRef| match how {
        Enter::Beside => super::panes::open_beside(st, o, ctx),
        _ => open(st, o),
    };
    let row = st.stage_vm.menu.as_ref().and_then(Menu::target).cloned();
    let (true, Some(row)) = (k.dot_armed, row) else {
        return vec![];
    };
    if type_in && !matches!(row.target, Target::Session(_)) {
        return vec![];
    }
    shut(st);
    match row.target {
        Target::Session(id) => {
            open(st, ObjectRef::Session(id));
            if type_in {
                // What `Alt+Enter` does on the session that is in the pane now.
                let scope = super::scope(st, ctx);
                if let Some(a) = scope.resolve(k.chord) {
                    return super::act_on(st, scope, a, k, ctx);
                }
            }
            vec![]
        }
        Target::Pr(id) => {
            open(st, ObjectRef::Pr(id));
            vec![]
        }
        Target::Command(a) => run(st, a, row.chord.as_ref(), k, ctx),
        Target::LensAct(a) => super::hub_lens::run_by_name(st, &a, ctx),
        Target::Slash(text) => {
            super::slash_pick::insert(st, &text, ctx);
            vec![]
        }
        Target::AnuUse(name) => vec![Cmd::Anu(crate::AnuAct::Use(name))],
        Target::ProjectOpen(name) => open_project(st, &name, ctx),
        Target::ThreadLink(how) => {
            super::text_field::open(st, super::text_field::TextUse::Thread(how), "", false);
            vec![]
        }
        Target::ProjectFilter(name) => {
            st.project_filter = name;
            vec![Cmd::Refresh]
        }
        Target::Key(a) => match &row.chord {
            Some(c) => press(st, a, c, k, ctx),
            None => vec![],
        },
    }
}

/// A key of the object in focus, pressed by its row: the action runs in the scope of the
/// object as the chord would, when the chord still is that key. An outside act opens its
/// confirm or its field and nothing more (I7, I8).
fn press(
    st: &mut UiState,
    a: &'static StageAction,
    chord: &KeyChord,
    k: &Press,
    ctx: &ReduceCtx,
) -> Vec<Cmd> {
    let scope = super::scope(st, ctx);
    if scope.resolve(chord) != Some(a) {
        return vec![];
    }
    let press = Press {
        chord,
        typed: None,
        class: k.class,
        repeat: false,
        sel: None,
        now_ms: k.now_ms,
        dot_armed: false,
    };
    super::act_on(st, scope, a, &press, ctx)
}

/// A command, by its row. An act with an outside effect only opens its dialog; one that
/// has none does nothing here (I7).
fn run(
    st: &mut UiState,
    a: &'static StageAction,
    chord: Option<&KeyChord>,
    k: &Press,
    ctx: &ReduceCtx,
) -> Vec<Cmd> {
    let is = |x: &StageAction| a == x;
    if is(&act::SEND_F1) {
        return super::send_f1(st);
    }
    if let Some(why) = cannot_why(st, a) {
        // Offered by name whatever the pane shows: when it cannot act, it says why.
        st.toast = Some(crate::Toast::warn(why));
        return vec![];
    }
    if super::coming(st, a) {
        // Phase 0 seam: the notice only.
    } else if is(&act::ANU_POST) && st.anu.is_empty() {
        st.toast = Some(crate::Toast::warn(super::anu::OFF));
    } else if let Some(d) = dialog_of(a) {
        open_dialog(st, d);
    } else if a.is_outside() && super::commit::confirm_of(a).is_some() {
        // An outside act by name with no chord (`work on it here…`): its confirm only, on
        // the session in the pane or the selected row of the lens; its guards say why not.
        match super::commit::object_session(st) {
            Some(id) => {
                super::commit::ask(st, a, &id, ctx);
            }
            None => st.toast = Some(crate::Toast::warn(super::commit::NO_SESSION)),
        }
    } else if a.is_outside() {
        // Never by `Enter` in the find field.
    } else if is(&act::PROFILE) {
        open_profile(st);
    } else if is(&act::WHAT_CAN_I_DO) {
        // The capabilities overlay (modal, its own keys; r4 decision 2): what Neil can do,
        // not the key table (`?` has that).
        return vec![Cmd::OpenCapabilities];
    } else if is(&act::NOTIFY_MUTE) {
        // The classic `notify_mute`: until restart; the Line shows the chip while on.
        let m = !st.notify_muted;
        neil_core::notify_rt::set_muted(m);
        st.notify_muted = m;
        st.toast = Some(crate::Toast::ok(if m {
            "Desktop notifications muted until restart ([notify] in the config sets it for good)"
        } else {
            "Desktop notifications on"
        }));
    } else if super::text_field::session_act(st, a, ctx) {
        // B53: assign a topic…, add a learning… of the session in focus: the text field.
    } else if let Some(out) = session_cmd(st, a, ctx) {
        // B42 (r4): a screen or act of the session in focus (memory, Slack thread, files).
        return out;
    } else if is(&act::PERF) {
        let on = !crate::perf::enabled();
        crate::perf::set_enabled(on);
        st.perf = None;
        st.toast = Some(crate::Toast::ok(if on {
            "Performance overlay on"
        } else {
            "Performance overlay off"
        }));
    } else if let Some(cmd) = screen_cmd(st, a) {
        // B42: a screen of the app (setup, integrations, charts…): the app opens it.
        return vec![cmd];
    } else if is(&act::ANSWER_HERE_ONLY) {
        // The `here` filter of the queue (§3): the app reads the board and ranks again.
        st.stage.here_only = !st.stage.here_only;
        return vec![Cmd::Refresh];
    } else {
        let scope = super::scope(st, ctx);
        let press = Press {
            chord: chord.unwrap_or(k.chord),
            typed: None,
            class: k.class,
            repeat: false,
            sel: None,
            now_ms: k.now_ms,
            dot_armed: false,
        };
        return super::act_on(st, scope, a, &press, ctx);
    }
    vec![]
}

/// Why a command that is listed by name cannot act on the stage as it is now; `None` when
/// it can (or when its own path says why). Pane, facts column, filters and the lens in
/// focus: each does nothing in these states, and a row must not end in nothing.
fn cannot_why(st: &UiState, a: &StageAction) -> Option<&'static str> {
    let vm = &st.stage_vm;
    let p = vm.pane()?;
    let is = |x: &StageAction| a == x;
    if (is(&act::CLOSE_PANE) || is(&act::NEXT_PANE) || is(&act::PREV_PANE)) && vm.panes.len() < 2 {
        Some("There is only one pane")
    } else if is(&act::SPLIT_RIGHT) {
        let queue = ObjectRef::Lens(super::LensId::Queue);
        let full = match vm.panes.iter().position(|p| p.object == queue) {
            Some(i) => i == vm.focus,
            None => vm.panes.len() >= super::panes::max(st),
        };
        full.then_some("No room for another pane here")
    } else if is(&act::FACTS_COLUMN) && matches!(p.object, ObjectRef::Lens(_)) {
        Some("The facts column is of a session: open one first")
    } else if is(&act::FILTERS_OFF) {
        let on = st.stage.profile.is_some()
            || st.stage.here_only
            || vm.lenses.iter().any(|(_, s)| !s.filter.is_empty());
        (!on).then_some("No filter is on")
    } else if super::LensId::of_action(a).is_some_and(|l| super::lens::lens_in_focus(st) == Some(l))
    {
        Some("You are already here")
    } else {
        None
    }
}

/// The session of the pane in focus, if it is one.
fn focused_session(st: &UiState) -> Option<neil_core::SessionId> {
    match &st.stage_vm.pane()?.object {
        ObjectRef::Session(id) => Some(id.clone()),
        _ => None,
    }
}

/// A by-name act on the session in focus (B42, r4). With no session in focus it says so.
fn session_cmd(st: &mut UiState, a: &StageAction, ctx: &ReduceCtx) -> Option<Vec<Cmd>> {
    let name = a.name;
    if !matches!(
        name,
        "memory"
            | "slack_thread"
            | "attach_files"
            | "attach_clipboard"
            | "add_checkout"
            | "cancel_clone"
    ) {
        return None;
    }
    // The clone keys act on the session of the object (a lens row too); the others on the
    // session in focus.
    let id = if matches!(name, "add_checkout" | "cancel_clone") {
        super::commit::object_session(st)
    } else {
        focused_session(st)
    };
    Some(match (name, id) {
        // A Slack thread can start from nothing: the form is empty then.
        ("slack_thread", id) => {
            let v = id.as_ref().and_then(|id| (ctx.view)(id));
            vec![Cmd::OpenSlackThread(crate::actions::slack_prefill(
                v.as_ref(),
            ))]
        }
        ("memory", Some(id)) => vec![Cmd::OpenMemory(id)],
        ("attach_files", Some(id)) => vec![Cmd::Attach(id, false)],
        ("attach_clipboard", Some(id)) => vec![Cmd::Attach(id, true)],
        ("add_checkout", Some(id)) => {
            match (ctx.view)(&id).and_then(|v| v.facts.repo.filter(|r| !r.is_empty())) {
                Some(repo) => vec![Cmd::OpenSetupRepo(repo)],
                None => {
                    st.toast = Some(crate::Toast::warn(
                        "Neil knows no repository of this session",
                    ));
                    vec![]
                }
            }
        }
        ("cancel_clone", Some(id)) => vec![Cmd::CancelClone(id)],
        _ => {
            st.toast = Some(crate::Toast::warn(
                "Open a session first: this acts on the session in focus",
            ));
            vec![]
        }
    })
}

/// The command of a by-name screen (B42): the same command the classic key gave.
fn screen_cmd(st: &UiState, a: &StageAction) -> Option<Cmd> {
    Some(match a.name {
        "organize" => Cmd::OpenOrganize,
        "feedback" => Cmd::OpenFeedback,
        "agent_guide" => Cmd::CopyText(crate::configure::AGENT_GUIDE.to_string()),
        "claude_home" => Cmd::OpenClaude {
            link: crate::model::ClaudeLink::home(),
            profile: crate::profiles::active_label(st),
            by: st.profile.clone(),
        },
        "setup" => Cmd::OpenSetup(None),
        "integrations" => Cmd::OpenIntegrations(None),
        "charts" => Cmd::OpenCharts,
        "home" => Cmd::OpenHome("projects"),
        "new_project" => Cmd::OpenHome("plan"),
        "accounts" => Cmd::OpenHome("accounts"),
        "prompts" => Cmd::OpenHome("prompts"),
        "lanes" => Cmd::OpenHome("lanes"),
        "lanes_new_project" => Cmd::OpenHome("lanes_new_project"),
        "lanes_new_sub" => Cmd::OpenHome("lanes_new_sub"),
        "lanes_add" => Cmd::OpenHome("lanes_add"),
        "lanes_find" => Cmd::OpenHome("lanes_find"),
        "lanes_terminal" => Cmd::OpenHome("lanes_terminal"),
        "lanes_open" => Cmd::OpenHome("lanes_open"),
        "lanes_local" => Cmd::OpenHome("lanes_local"),
        "lanes_subs" => Cmd::OpenHome("lanes_subs"),
        "lanes_quick" => Cmd::OpenHome("lanes_quick"),
        "lanes_profiles" => Cmd::OpenHome("lanes_profiles"),
        "lanes_classic" => Cmd::OpenHome("lanes_classic"),
        "grants_revoke_all" => Cmd::OpenHome("grants_revoke_all"),
        "cloud_guide" => Cmd::OpenCloudGuide,
        "config_file" => Cmd::OpenConfigFile(None),
        "check_config" => Cmd::CheckConfig,
        "show_paths" => Cmd::ShowPaths,
        _ => return None,
    })
}

/// Profile… (`Shift+P`, §9.7): a list; `Up` `Down` · `Enter` choose · `Esc` ([`super::profile`]).
pub(super) fn open_profile(st: &mut UiState) {
    super::profile::open(st);
}
