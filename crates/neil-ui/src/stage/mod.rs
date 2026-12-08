//! Stage layout (`global.layout = "stage"`, docs/design/redesign/round3.md): feature-free
//! view-models. The GUI mapping lives in `gui/stage.rs`; no logic there.
//!
//! This file is the stage reducer's interface (PLAN phase 5, stage-spec §2 and §10): the
//! state [`StageVm`] (`UiState::stage_vm`), the input [`Input`] and the entry [`event`].
//! Task 5.1 put the types and an entry that does nothing here, with the tests that are red
//! until tasks 5.2 to 5.5 fill it (`tests/stage_safety.rs`).
pub mod age;
pub mod fit;
pub mod keys;
pub mod line;
pub mod queue;
pub mod reach;

use crate::{Cmd, KeyChord, ReduceCtx, UiState};
use neil_core::SessionId;
use queue::ItemKey;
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

/// A rectangle on the stage that shows one object. Task 5.2 adds the facts and tab fields.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Pane {
    pub object: ObjectRef,
    pub input: PaneInput,
}

/// One step of the way back (§6.5).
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
/// Task 5.1: the entry exists and does nothing; tasks 5.2 to 5.5 implement §10 and §11.
pub fn event(_st: &mut UiState, _ev: Input, _ctx: &ReduceCtx, _now_ms: i64) -> Vec<Cmd> {
    vec![]
}
