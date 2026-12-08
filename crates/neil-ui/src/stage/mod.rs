//! Stage layout (`global.layout = "stage"`, docs/design/redesign/round3.md): feature-free
//! view-models. The GUI mapping lives in `gui/stage.rs`; no logic there.
//!
//! This file is the stage reducer (PLAN phase 5, stage-spec §2 and §10): the state
//! [`StageVm`] (`UiState::stage_vm`), the input [`Input`] and the entry [`event`].
//!
//! Task 5.2 (this state): what is on the stage and the way back. [`event`] dispatches by
//! input and resolves every key through the registry ([`keys::Scope`]; no chord is written
//! here). The stage actions are [`next`] (`Down`), [`back`] (`Esc` with nothing else to
//! undo), [`open`] (a click on a row, a lens chord) and [`start`] (§2.3 steps 3 and 4).
//!
//! Seams for the next tasks, all without effect today:
//! - 5.3 answer path: [`key_on_pane`] (a bound key of the object: answer keys, `Enter`,
//!   confirms), [`stray_key`] (an unbound key: T5 lock, T2), [`note_event`] (`prev` and
//!   R1 for clicks and repeats), the layers that take the keyboard in [`scope`].
//! - 5.4 holds: [`app_changed`] (after an app-driven change of the stage), the
//!   `FocusGain`, `Delivered` and `Tick` arms of [`event`].
//! - 5.5 queue order: `Down` does not mark the item skipped yet; the `Shift`+arrow keys
//!   reach [`key_on_pane`].
pub mod age;
pub mod fit;
pub mod keys;
pub mod line;
pub mod queue;
pub mod reach;

use crate::{Cmd, KeyChord, Mode, ReduceCtx, UiState, shells::TermTab};
use keys::{LensKind, ObjectKind, Scope, StageAction, act};
use neil_core::SessionId;
use queue::{ItemKey, ItemKind};
use std::collections::BTreeSet;

/// A hold lasts this long (§11): after an app-driven change of the stage and after a focus
/// gain (F3).
pub const HOLD_MS: i64 = 800;
/// `StageVm::back` keeps at most this many snapshots (§2).
pub const BACK_MAX: usize = 8;

/// Stage kind (§1).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum StageKind {
    /// The queue's head in one pane.
    #[default]
    Triage,
    /// One to three panes.
    Focus,
    /// One lens.
    Lens,
}

/// A full list (§1).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum LensId {
    Queue,
    Sessions,
    PullRequests,
    Workflows,
    Feed,
    Ledger,
    Diary,
    Settings,
}

/// What a pane shows (§2).
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum ObjectRef {
    Session(SessionId),
    Pr(String),
    Run(String),
    ConfigChange(String),
    NeilItem(String),
    Lens(LensId),
}

impl ObjectRef {
    /// The object of a queue item. `None`: a session item whose id does not parse.
    pub fn of_item(key: &ItemKey) -> Option<ObjectRef> {
        Some(match key.kind {
            ItemKind::Ask | ItemKind::Stuck => ObjectRef::Session(key.id.parse().ok()?),
            ItemKind::Pr => ObjectRef::Pr(key.id.clone()),
            ItemKind::Run => ObjectRef::Run(key.id.clone()),
            ItemKind::Config => ObjectRef::ConfigChange(key.id.clone()),
            ItemKind::Neil => ObjectRef::NeilItem(key.id.clone()),
        })
    }

    /// Whether the queue item is this object.
    pub fn is_item(&self, key: &ItemKey) -> bool {
        let id = match (self, key.kind) {
            (ObjectRef::Session(id), ItemKind::Ask | ItemKind::Stuck) => id.as_str(),
            (ObjectRef::Pr(id), ItemKind::Pr)
            | (ObjectRef::Run(id), ItemKind::Run)
            | (ObjectRef::ConfigChange(id), ItemKind::Config)
            | (ObjectRef::NeilItem(id), ItemKind::Neil) => id,
            _ => return false,
        };
        id == key.id
    }
}

impl LensId {
    /// The lens as far as its keys differ (§12.4).
    pub fn kind(self) -> LensKind {
        match self {
            LensId::Queue => LensKind::Queue,
            LensId::Sessions => LensKind::Sessions,
            LensId::PullRequests => LensKind::PullRequests,
            _ => LensKind::Other,
        }
    }

    /// The lens a registry action goes to (§12.1).
    fn of_action(a: &StageAction) -> Option<LensId> {
        [
            (&act::LENS_QUEUE, LensId::Queue),
            (&act::LENS_SESSIONS, LensId::Sessions),
            (&act::LENS_PRS, LensId::PullRequests),
            (&act::LENS_WORKFLOWS, LensId::Workflows),
            (&act::LENS_FEED, LensId::Feed),
            (&act::LENS_LEDGER, LensId::Ledger),
            (&act::LENS_DIARY, LensId::Diary),
            (&act::SETTINGS, LensId::Settings),
        ]
        .into_iter()
        .find_map(|(l, id)| (l == a).then_some(id))
    }
}

/// The drawn selection of a decision card: what `Enter` will send.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum AnswerKey {
    Yes,
    No,
    /// `1`–`9` on a numbered ask; never a digit beyond the ask's options.
    Option(u8),
}

/// The event before, as T3 reads it. A focus gain is no event (F1) unless Neil's own act
/// took the focus away (F2). Reading: `Enter` is a non-text key (§1; §19.1, S2: "`y` after
/// `Enter` is a first key").
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum PrevEvent {
    /// The start, a non-text key, a click (F4).
    #[default]
    NonText,
    /// `[` `]` `,` `.` `/` `?`.
    Safe,
    /// Any other text key; also a text key dropped in a hold.
    Text,
}

/// An open confirm (T2): it accepts `Ctrl+Enter` only and closes on every other key. The
/// commit itself is phase 6.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Confirm {
    /// `a` archive…
    Archive,
}

/// The input state of one pane (§2). Phase 6 adds `field`.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct PaneInput {
    /// Lives for one key (R1).
    pub selection: Option<AnswerKey>,
    pub prev: PrevEvent,
    /// The pane is locked (T5): the keys typed since the stray key, that key first.
    pub locked: Option<Vec<KeyChord>>,
    pub confirm: Option<Confirm>,
}

/// A rectangle on the stage that shows one object (§2).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Pane {
    pub object: ObjectRef,
    /// The facts column (`Alt+B`): on in Triage, off in Focus unless turned on (§8).
    pub facts: bool,
    pub facts_page: usize,
    pub evidence_page: usize,
    /// The shell tab of a hosted session.
    pub tab: TermTab,
    /// Opened from terminal focus by `Ctrl+Shift+L` (§8.3).
    pub visit: bool,
    pub input: PaneInput,
}

impl Pane {
    /// A new pane on a stage of this kind: first pages, the agent tab, a new input state
    /// (nothing selected, not locked).
    pub fn new(object: ObjectRef, kind: StageKind) -> Self {
        Pane {
            object,
            facts: kind == StageKind::Triage,
            facts_page: 0,
            evidence_page: 0,
            tab: TermTab::Agent,
            visit: false,
            input: PaneInput::default(),
        }
    }
}

/// One step of the way back (§6.5). Reading: a snapshot keeps what a pane shows, never its
/// input state. A selection lives for one key (R1), so the way back must not draw one
/// again; a pane that comes back starts like a new one.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct StageSnapshot {
    pub kind: StageKind,
    pub panes: Vec<Pane>,
    pub focus: usize,
    /// A terminal had the keyboard.
    pub term_focus: bool,
}

/// `ui.advance` (§2.2, §11): what the stage does when an answer is delivered.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Advance {
    /// The stage advances on delivery.
    #[default]
    Auto,
    /// Nothing moves until `Down`.
    Key,
    /// The stage never advances by itself.
    Off,
}

/// The stage (§2 `Stage`). Written only on a change. `put_off` is
/// `UiState::stage.put_off` ([`queue::StageData`]), not kept twice.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct StageVm {
    pub kind: StageKind,
    /// None before the first item is on the stage, else one to three.
    pub panes: Vec<Pane>,
    /// The pane in focus, an index into `panes`.
    pub focus: usize,
    /// At most [`BACK_MAX`], in memory only.
    pub back: Vec<StageSnapshot>,
    /// Text keys and `Enter` are dropped until this time of the reducer's clock (`now_ms`).
    pub hold_until: Option<i64>,
    /// Items an answer was sent to (T3): their answer keys and `Enter` are off until the
    /// item leaves, in every [`Advance`] mode, before and after delivery.
    pub sent: BTreeSet<ItemKey>,
    /// `ui.advance`. Task 5.4 stores it in the prefs.
    pub advance: Advance,
}

impl StageVm {
    /// The pane in focus.
    pub fn pane(&self) -> Option<&Pane> {
        self.panes.get(self.focus)
    }

    fn pane_mut(&mut self) -> Option<&mut Pane> {
        self.panes.get_mut(self.focus)
    }

    /// The stage as a step of the way back.
    pub fn snapshot(&self, term_focus: bool) -> StageSnapshot {
        let panes = self.panes.iter().map(|p| Pane {
            input: PaneInput::default(),
            ..p.clone()
        });
        StageSnapshot {
            kind: self.kind,
            panes: panes.collect(),
            focus: self.focus,
            term_focus,
        }
    }

    /// Puts a step on the way back; the oldest goes beyond [`BACK_MAX`].
    pub fn push_back(&mut self, snap: StageSnapshot) {
        self.back.push(snap);
        if self.back.len() > BACK_MAX {
            let over = self.back.len() - BACK_MAX;
            self.back.drain(..over);
        }
    }
}

/// A pointer click inside Neil: a non-text event for T3 (F4), never held (F3).
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Click {
    /// A row that names a session: the session goes into the pane in focus. It is the
    /// person's act, so no hold follows.
    Row(SessionId),
    /// The terminal of the pane in focus (§8.1).
    Terminal,
}

/// One event for the stage reducer.
#[derive(Clone, Copy, Debug)]
pub enum Input<'a> {
    /// A key-down. `typed` is the text the window system made of it; `repeat` marks the
    /// auto-repeat of a held key (F5).
    Key {
        chord: &'a KeyChord,
        typed: Option<&'a str>,
        repeat: bool,
    },
    /// The window got the focus (F1 to F3).
    FocusGain,
    FocusLoss,
    Click(&'a Click),
    /// The backend delivered the answer to this session (§11).
    Delivered(&'a SessionId),
    /// The clock moved. Holds end by `now_ms`; the reducer has no timer and never sleeps.
    Tick,
}

/// The stage reducer: one event in, backend commands out. `now_ms` is the only clock.
///
/// Nothing here blocks, sleeps or reads a wall clock. The queue is `UiState::stage.queue`
/// as the board read wrote it ([`queue::refresh`]); the reducer never rebuilds it.
pub fn event(st: &mut UiState, ev: Input, ctx: &ReduceCtx, now_ms: i64) -> Vec<Cmd> {
    // A click on a row fills an empty stage itself: it is the person's act, with no hold
    // and nothing to go back to.
    if !matches!(ev, Input::Click(Click::Row(_))) && start(st) {
        app_changed(st, now_ms);
    }
    match ev {
        Input::Key {
            chord,
            typed,
            repeat,
        } => key(st, chord, typed, repeat, ctx, now_ms),
        Input::Click(Click::Row(id)) => {
            if !open(st, ObjectRef::Session(id.clone())) {
                note_event(st, PrevEvent::NonText);
            }
            vec![]
        }
        // Task 7.4 gives the keyboard to the terminal (T4); for T3 it is a click (F4).
        Input::Click(Click::Terminal) => {
            note_event(st, PrevEvent::NonText);
            vec![]
        }
        // Tasks 5.3 (F1, F2) and 5.4 (F3, the advance on delivery, the end of a hold).
        Input::FocusGain | Input::FocusLoss | Input::Delivered(_) | Input::Tick => vec![],
    }
}

/// §2.3 steps 3 and 4: with nothing on the stage, Triage on the queue's head; with an
/// empty queue the stage stays empty (the all-clear stage, phase 6). Returns whether it
/// put an item on the stage. The app calls it after a board read; [`event`] calls it too.
/// Steps 1 and 2 (`ui.last_stage`) are phase 6.
pub fn start(st: &mut UiState) -> bool {
    if !st.stage_vm.panes.is_empty() {
        return false;
    }
    let head = (st.stage.queue.items.iter()).find_map(|i| ObjectRef::of_item(&i.key));
    let Some(head) = head else { return false };
    let vm = &mut st.stage_vm;
    vm.kind = StageKind::Triage;
    vm.panes = vec![Pane::new(head, StageKind::Triage)];
    vm.focus = 0;
    true
}

/// `StageNext` (`Down`, §8): the next queue item into the pane in focus; the stage before
/// goes onto `back` (§6.5 rule 1). The next item is the one after the item in the pane,
/// the head after the last one, and the head when the pane shows no queue item; an item
/// that another pane shows is passed over. Returns whether the stage changed.
pub fn next(st: &mut UiState) -> bool {
    let q = st.stage.queue.clone();
    let vm = &st.stage_vm;
    let at = (vm.pane()).and_then(|p| q.items.iter().position(|i| p.object.is_item(&i.key)));
    let (after, before) = match at {
        Some(i) => (&q.items[i + 1..], &q.items[..i]),
        None => (&q.items[..], &q.items[..0]),
    };
    let next = (after.iter().chain(before))
        .filter_map(|i| ObjectRef::of_item(&i.key))
        .find(|o| !vm.panes.iter().any(|p| &p.object == o));
    match next {
        Some(o) => {
            show(st, o);
            true
        }
        None => false,
    }
}

/// `StageOpen` (§8): an object that a pane shows gets the focus; any other goes into the
/// pane in focus, and the stage before goes onto `back`. A lens takes the whole stage
/// (kind Lens, one pane). Returns whether the stage changed.
///
/// Reading: an object opened from a lens makes the stage a Focus stage; opened from
/// Triage or Focus the kind stays (a click on a row in Triage keeps Triage).
pub fn open(st: &mut UiState, object: ObjectRef) -> bool {
    let vm = &mut st.stage_vm;
    if let Some(i) = vm.panes.iter().position(|p| p.object == object) {
        let moved = i != vm.focus;
        if moved {
            leave_terminal(st);
            st.stage_vm.focus = i;
        }
        return moved;
    }
    show(st, object);
    true
}

/// `StageBack` (`Esc` with nothing else to undo, §6.5, §12.1): the newest step of `back`
/// is the stage again. A terminal gets the keyboard back only when the step had it and
/// the terminal is still there (§8.1, I11). Returns whether the stage changed.
pub fn back(st: &mut UiState, ctx: &ReduceCtx) -> bool {
    let Some(snap) = st.stage_vm.back.pop() else {
        return false;
    };
    leave_terminal(st);
    let vm = &mut st.stage_vm;
    vm.kind = snap.kind;
    vm.panes = snap.panes;
    vm.focus = snap.focus;
    if snap.term_focus
        && let Some(ObjectRef::Session(id)) = vm.pane().map(|p| p.object.clone())
        && ((ctx.guard)(&id).is_some() || st.shells.has(&id))
    {
        st.mode = Mode::Terminal { id };
        st.term_back = 0;
    }
    true
}

/// What has the keyboard, as a registry scope.
///
/// Task 5.3 adds the layers that take it (help, the menu, find, the `.` list, a field)
/// and refines the ask kinds; a sent item (`StageVm::sent`) loses its answer keys there.
pub fn scope(st: &UiState, ctx: &ReduceCtx) -> Scope {
    if matches!(st.mode, Mode::Terminal { .. }) {
        return Scope::Terminal;
    }
    let Some(p) = st.stage_vm.pane() else {
        return Scope::Normal;
    };
    if p.input.confirm.is_some() {
        return Scope::Confirm;
    }
    if p.input.locked.is_some() {
        return Scope::Locked;
    }
    match &p.object {
        ObjectRef::Lens(l) => Scope::Lens {
            kind: l.kind(),
            marks: false,
        },
        o if p.visit => Scope::Visit(object_kind(st, o, ctx)),
        o => Scope::Object(object_kind(st, o, ctx)),
    }
}

/// The kind and state of an object, from `reach` and the live screen (§2.1, §12.3). What
/// cannot be read fails to the kind with fewer keys.
fn object_kind(st: &UiState, o: &ObjectRef, ctx: &ReduceCtx) -> ObjectKind {
    let id = match o {
        ObjectRef::Session(id) => id,
        ObjectRef::Pr(_) => return ObjectKind::PullRequest,
        ObjectRef::Run(_) => return ObjectKind::WorkflowRun,
        ObjectRef::ConfigChange(_) => return ObjectKind::ConfigChange,
        ObjectRef::NeilItem(_) => return ObjectKind::NeilItem,
        // A lens is a scope of its own ([`scope`]).
        ObjectRef::Lens(_) => return ObjectKind::Handled,
    };
    let Some(v) = (ctx.view)(id) else {
        return ObjectKind::Handled;
    };
    let r = reach::reach(&v, st.attach_unavailable.contains(&v.profile));
    if r.watched() {
        let asks = (st.stage.queue.items.iter())
            .any(|i| i.kind == ItemKind::Ask && i.key.id == id.as_str());
        return if st.cloud_loop.found.contains_key(id) {
            ObjectKind::RunLocally
        } else if asks && r.answer == reach::Answer::Away {
            ObjectKind::WatchedAsk
        } else {
            ObjectKind::WatchedSession
        };
    }
    let decision = ((ctx.has_decision)(id))
        .then(|| (ctx.screen)(id))
        .flatten()
        .and_then(|s| crate::decision::extract(&s))
        .filter(|d| d.pending);
    match decision {
        Some(d) if d.anchored => ObjectKind::HostedAskNumbered,
        Some(d) if d.options.is_empty() => ObjectKind::HostedAskYesNo,
        _ => ObjectKind::HostedSession,
    }
}

/// One key-down: the registry says what the chord is in the scope that has the keyboard.
fn key(
    st: &mut UiState,
    chord: &KeyChord,
    typed: Option<&str>,
    repeat: bool,
    ctx: &ReduceCtx,
    now_ms: i64,
) -> Vec<Cmd> {
    let scope = scope(st, ctx);
    let Some(action) = scope.resolve(chord) else {
        return stray_key(st, scope, chord, typed, repeat, now_ms);
    };
    // F5: a repeat acts only where the registry says so. Task 5.3 gives it its class for
    // T3 and lets it clear a selection.
    if repeat && !action.repeats() {
        return vec![];
    }
    if *action == act::NEXT_ITEM {
        next(st);
    } else if *action == act::BACK {
        esc(st, ctx);
    } else if let Some(lens) = LensId::of_action(action) {
        open(st, ObjectRef::Lens(lens));
    } else {
        return key_on_pane(st, scope, action, chord, ctx, now_ms);
    }
    vec![]
}

/// `Esc`: back one layer (§12.1). The layers of a pane first (a confirm, the lock, a
/// selection), then the way back. Task 5.3 owns the pane layers and `prev`.
fn esc(st: &mut UiState, ctx: &ReduceCtx) {
    if let Some(p) = st.stage_vm.pane_mut() {
        let i = &mut p.input;
        if i.confirm.take().is_some() || i.locked.take().is_some() || i.selection.take().is_some() {
            return;
        }
    }
    back(st, ctx);
}

/// Seam of task 5.3 (and 5.5, 6.x): a key the scope binds to the object, the lens or the
/// confirm in focus: answer keys and `Enter` (T3, R1), `a` and the `Shift` confirms, the
/// queue-order keys, pane and facts keys. Nothing yet.
fn key_on_pane(
    _st: &mut UiState,
    _scope: Scope,
    _action: &'static StageAction,
    _chord: &KeyChord,
    _ctx: &ReduceCtx,
    _now_ms: i64,
) -> Vec<Cmd> {
    vec![]
}

/// Seam of task 5.3: a key the scope does not bind ([`keys::Stray`]): a text key locks
/// the pane (T5), any key closes a confirm (T2); in a hold it is dropped (5.4). Nothing
/// yet.
fn stray_key(
    _st: &mut UiState,
    _scope: Scope,
    _chord: &KeyChord,
    _typed: Option<&str>,
    _repeat: bool,
    _now_ms: i64,
) -> Vec<Cmd> {
    vec![]
}

/// Seam of task 5.3: an event that changed nothing on the stage still counts for T3
/// (`prev`) and clears a selection (R1): a click on the row of the item on the stage, a
/// click in the terminal. Nothing yet.
fn note_event(_st: &mut UiState, _class: PrevEvent) {}

/// Seam of task 5.4: the app changed the stage (not an act of the person): the hold of
/// §11 starts here. Nothing yet.
fn app_changed(_st: &mut UiState, _now_ms: i64) {}

/// Puts `object` into the pane in focus (the first pane of an empty stage) as an act of
/// the person: no hold. The stage before goes onto `back`; an empty stage is a step only
/// under a lens.
fn show(st: &mut UiState, object: ObjectRef) {
    let term_focus = leave_terminal(st);
    let vm = &mut st.stage_vm;
    let lens = matches!(object, ObjectRef::Lens(_));
    // A lens covers the stage, so `Esc` must close it over an empty stage too.
    if lens || !vm.panes.is_empty() {
        let snap = vm.snapshot(term_focus);
        vm.push_back(snap);
    }
    if lens {
        vm.kind = StageKind::Lens;
        vm.panes.clear();
    } else if vm.kind == StageKind::Lens {
        vm.kind = StageKind::Focus;
    }
    let pane = Pane::new(object, vm.kind);
    vm.focus = vm.focus.min(vm.panes.len().saturating_sub(1));
    match vm.pane_mut() {
        Some(p) => *p = pane,
        None => vm.panes.push(pane),
    }
}

/// The keyboard comes back to Neil when the pane a terminal is in changes or loses the
/// focus. Returns whether a terminal had it.
fn leave_terminal(st: &mut UiState) -> bool {
    let had = matches!(st.mode, Mode::Terminal { .. });
    if had {
        st.mode = Mode::Normal;
    }
    had
}
