//! Stage layout (`global.layout = "stage"`, docs/design/redesign/round3.md): feature-free
//! view-models. The cell mapping lives in `neil-tui`; no logic there.
//!
//! This file is the stage reducer (PLAN phase 5, stage-spec §2 and §10): the state
//! [`StageVm`] (`UiState::stage_vm`), the input [`Input`] and the entry [`event`].
//!
//! [`event`] dispatches by input and resolves every key through the registry
//! ([`keys::Scope`]; no chord is written here). What is on the stage and the way back
//! (task 5.2): [`next`] (`Down`), [`back`] (`Esc` with nothing else to undo), [`open`] (a
//! click on a row, a lens chord) and [`start`] (§2.3 steps 3 and 4). The answer path
//! (task 5.3) is [`answer`]: R1, T2, T3, T5, F1, F2, F4, the advance on delivery, and the
//! layers that take the keyboard ([`Layer`]).
//!
//! One key-down, in this order ([`key`]): the selection ends (R1); a layer, a confirm or
//! the lock takes the key if one is open; else the registry's action of the scope runs,
//! or the key is a stray key. Last, the key becomes the "event before" (`prev`, T3).
//!
//! Holds (task 5.4; §11, F3, I6): for [`HOLD_MS`] after the app changed the stage
//! ([`app_changed`]: the advance on delivery) and after every focus gain, a text key and
//! `Enter` are dropped ([`held`], [`drop_key`]): not queued, a text event for T3 unless
//! `Enter`. `Esc`, chords and the pointer are live. A hold ends by `now_ms` of the next
//! event; there is no timer. Readings: the start (§2.3) is no app-driven change and
//! starts no hold; only a hold after a focus gain is restarted by a dropped key; a
//! dropped key ends a selection (R1).
//!
//! Queue order (5.5): `Down` marks the item skipped ([`skip`]) and takes the next; snooze
//! and mute emit their overlay edit and take the next ([`answer::queue_order`]); pin keeps
//! the item. Each pushes the item that left onto `back` (§6.5 rule 1).
//!
//! The notice (6.3; §6.5 rule 2, §11) stays until the next act of the person: a key-down
//! or a click. Reading: a key that a hold drops and a repeat event that does not act (F5)
//! are no act, and time, a focus change and a delivery never end it.
//!
//! Phase 6 (task 6.1 wrote the interface and its tests; the behaviour comes with the task
//! named): the confirms of the stage and their commit ([`Confirm`], [`confirm_text`]; 6.2,
//! `Alt+X` 6.8), the fields and dialogs ([`Field`], [`Dialog`], [`open_dialog`]; 6.2, 6.7;
//! all three in [`commit`], where everything that `Ctrl+Enter` commits leaves),
//! the notice, `Ctrl+Z`, Handled, the handled state and `ui.last_stage` ([`Notice`],
//! [`HousekeepingAct`], [`HandledAct`], [`recover`]; 6.3; the start-up order in [`start`]),
//! the hand-off, the opened state, the cloud check and its limiter ([`handoff`],
//! [`CLOUD_CHECK_MS`], `Cmd::CloudCheck`; 6.4), the stage
//! without an item ([`clear`]; 6.5), `Ctrl+Enter` in a terminal (`StageVm::commit_held`,
//! `termkeys::stage_route`; 6.6), the `.` list and the why view ([`dot`]: [`dot_rows`],
//! `StageVm::dot_row`, [`why`]; 6.7) and the fields of `f` and `b` ([`commit`]; 6.7).
//!
//! The menu (task 9.2; §9.6) is [`menu`]: the panel with the find field, its map and its
//! name list (`StageVm::menu`).
//!
//! The panes of a Focus stage (task 12.2; §4.1, §8) are [`panes`]: `Alt+V`, `Alt+C` (on the
//! `Ctrl+Z` stack), `Tab`, `Shift+O` and the pane count of a width class.
//!
//! Visits (task 12.5; §8.3) are [`visit`]: `Ctrl+Shift+L` opens the strip's item as a
//! visit, the short pane is `StageVm::inset`, and while it is open it is the pane that has
//! the keys (`StageVm::pane`), so every key takes the path of any other pane.
//!
//! Reading (task 9.2): PLAN names the panel `Mode::Menu`. The stage keeps every key in
//! this reducer and knows a panel as a [`Layer`], so the menu is `Layer::Menu` with its
//! state in `StageVm::menu`, and `model::Mode` gets no variant: a second place that says
//! "the menu is open" could disagree with the layer, and classic's `Mode::Palette` (its
//! keys in `actions.rs`) stays as it is. In terminal focus the window already hands
//! `Ctrl+Shift+Space` to this reducer (`termkeys::stage_route`, from the registry); the
//! panel then takes the keyboard from the terminal and gives it back when it closes
//! ([`menu`], module doc). The name list is matched with `palette::score`, unchanged.
pub mod activity;
pub mod age;
/// The Allow rules lens and the spawn notice of the rules that apply (improve PLAN 12.4).
pub mod allow_lens;
pub mod answer;
pub mod anu;
pub mod clear;
pub mod cloud_pane;
pub mod commit;
pub mod dot;
pub mod fit;
pub mod handoff;
pub mod howto;
pub mod hub_lens;
pub mod item_overlay;
pub mod keys;
pub mod layers;
pub mod lens;
pub mod line;
pub mod links;
pub mod menu;
pub mod named_lens;
pub mod old_keys;
/// Workflow runs, config changes by Claude and Neil items as queue items (PLAN 14.4).
pub mod other_items;
/// The panes of a workflow run, a config change and a Neil item (PLAN 14.8; §6.1).
pub mod other_pane;
/// The own groups of the Sessions lens (B49; §9.3, §12.4): the group picker, the title
/// field and the order keys.
pub mod own_groups;
/// The pane view-model (PLAN phase 7; §4.3, §4.4, §6): head, blocks, cards, the action
/// row and what the stage body shows ([`pane::screen`]).
pub mod pane;
/// The panes of a Focus stage (PLAN task 12.2; §4.1, §8): split, close, focus, the pane
/// beside, the pane count of a width class.
pub mod panes;
pub mod peek;
pub mod pr_items;
pub mod pr_pane;
pub mod profile;
pub mod queue;
pub mod reach;
pub mod recover;
pub mod repeat;
pub mod review_pane;
pub mod safe_pane;
/// The cancel window `ui.send_delay_s` (PLAN task 15.3; §11).
pub mod send_delay;
pub mod sessions_head;
/// The strip of a session pane in Focus (PLAN phase 12; §8.2): what it names, the hold on
/// its chords after a rename.
pub mod slash_pick;
/// The terminal snapshots of the panes out of the focus (PLAN task 13.2; §8).
pub mod snapshots;
pub mod strip;
pub mod term_find;
pub mod text_field;
pub mod title_key;
pub mod verdict;
/// Visits (PLAN tasks 12.4, 12.5; §8.3): `Ctrl+Shift+L` opens one, `Esc` goes back to the
/// terminal; the short pane (`StageVm::inset`) and where it is placed.
pub mod visit;
/// The watch pane: Focus on a watched session (PLAN task 8.6; §7.3): strip, state block, the
/// side column with State today and the ways to the page where it can be driven.
pub mod watch_pane;
/// What a watched session said, from what Neil has stored (PLAN task 8.2; §7): last
/// message, away-card question, recap with its time, failure reason. Stage only (I10).
pub mod watched;
pub mod wf_lens;
pub mod wide;

use crate::termkeys::{StageRoute, stage_route};
use crate::{Cmd, KeyChord, Mode, ReduceCtx, UiState, lineedit::LineEdit, shells::TermTab};
pub use answer::{Card, CardNote, Dialog, Layer, Sent};
pub use commit::{confirm_text, open_dialog};
pub use dot::{Why, closing as dot_closing, note as dot_note, why};
use keys::{FieldKind, LensKind, ObjectKind, Scope, StageAction, Stray, act};
pub use menu::{MapGroup, Menu, MenuRow};
use neil_core::SessionId;
use queue::{ItemKey, ItemKind};
pub use recover::{LastStage, last_stage};
use std::collections::BTreeMap;

/// A hold lasts this long (§11): after an app-driven change of the stage and after a focus
/// gain (F3).
pub const HOLD_MS: i64 = 800;
/// `StageVm::back` keeps at most this many snapshots (§2).
pub const BACK_MAX: usize = 8;
/// `StageVm::undo` keeps at most this many housekeeping acts (§6.5 rule 4).
pub const UNDO_MAX: usize = 8;
/// `StageVm::handled` (`ui.handled`) keeps at most this many acts (§2.2).
pub const HANDLED_MAX: usize = 20;
/// Two cloud checks on demand (`r`, a window focus gain) are at least this far apart
/// (§11, I20): one limiter for both.
pub const CLOUD_CHECK_MS: i64 = 30_000;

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
    /// By name only, no chord (§9.5, task 15.2).
    Artifacts,
    /// By name only, no chord (§9.5, task 15.2).
    Notices,
    /// By name only, no chord (§9.5; improve PLAN 12.4).
    AllowRules,
    /// By name only, no chord (docs/REVIEW_LOOP.md; plan §2.5): drawn by the terminal UI.
    ReviewQueue,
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
            LensId::AllowRules => LensKind::AllowRules,
            _ => LensKind::Other,
        }
    }

    /// The hub view whose body the lens shows (§9.5); `None`: the lens has rows of its own.
    pub fn view(self) -> Option<crate::registry::ViewId> {
        use crate::registry::ViewId;
        match self {
            LensId::PullRequests => Some(ViewId::Prs),
            LensId::Feed => Some(ViewId::Feed),
            LensId::Ledger => Some(ViewId::Ledger),
            LensId::Diary => Some(ViewId::Diary),
            LensId::Settings => Some(ViewId::Settings),
            LensId::Queue
            | LensId::Sessions
            | LensId::Workflows
            | LensId::Artifacts
            | LensId::Notices
            | LensId::AllowRules
            | LensId::ReviewQueue => None,
        }
    }

    /// The lens a registry action goes to (§12.1).
    fn of_action(a: &StageAction) -> Option<LensId> {
        [
            (&act::LENS_QUEUE, LensId::Queue),
            (&act::LENS_SESSIONS, LensId::Sessions),
            (&act::LENS_PRS, LensId::PullRequests),
            (&act::LENS_WORKFLOWS, LensId::Workflows),
            (&act::SCHEDULED, LensId::Workflows),
            (&act::LENS_FEED, LensId::Feed),
            (&act::LENS_LEDGER, LensId::Ledger),
            (&act::LENS_DIARY, LensId::Diary),
            (&act::SETTINGS, LensId::Settings),
            (&act::ARTIFACTS, LensId::Artifacts),
            (&act::NOTICES, LensId::Notices),
            (&act::ALLOW_RULES, LensId::AllowRules),
            (&act::REVIEW_QUEUE, LensId::ReviewQueue),
        ]
        .into_iter()
        .find_map(|(l, id)| (l == a).then_some(id))
    }
}

/// The drawn selection of a decision card: what `Enter` will send.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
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

/// What a [`Confirm::WriteSettings`] writes.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SettingsWrite {
    /// The draft, into the user config file.
    Save,
    /// The file as it was before the last save.
    Undo,
}

/// The act a [`Confirm::CloneFirst`] goes on with once the clone is done.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum CloneFlow {
    Teleport,
    FromPr,
    Alongside,
}

impl CloneFlow {
    /// The confirm of the act itself.
    pub fn confirm(self) -> Confirm {
        match self {
            Self::Teleport => Confirm::Teleport,
            Self::FromPr => Confirm::FromPr,
            Self::Alongside => Confirm::Alongside,
        }
    }
}

/// An open confirm (T2): it accepts `Ctrl+Enter` only and closes on every other key. It
/// is about the object of its pane; [`confirm_text`] names it. What `Ctrl+Enter` does
/// (task 6.2; `EndShell` 6.8):
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Confirm {
    /// `a` archive…: `Cmd::Archive`. Inside Neil; `Ctrl+Z` takes it back.
    Archive,
    /// `Shift+X` on a hosted session, terminate…: `Cmd::Terminate`.
    Terminate,
    /// `Shift+X` on a run-locally request, skip…: the request is skipped
    /// (`cloud_loop.skipped`), the session keeps waiting.
    Skip,
    /// `Shift+S` on a run-locally request: `LocalCmd::Open` with the command pasted, never
    /// run (I15); the keyboard stays with Neil (T4).
    ShellWithCommand,
    /// `Shift+D` on a watched session, only while `reach.attach` is `offered`:
    /// `Cmd::FollowCloud(_, Attach)`.
    Attach,
    /// `work on it here…` (by name) on a cloud session that has ended here and has a checkout:
    /// `Cmd::FollowCloud(_, Teleport)` (enterprise PLAN C2).
    Teleport,
    /// `new local session alongside…` (by name) on a cloud session with a known branch and
    /// checkout, running or not: `Cmd::Alongside`. The cloud session is never touched.
    Alongside,
    /// `work on this PR here…` (by name), as `Teleport` with its first PR:
    /// `Cmd::FollowCloud(_, FromPr(n))`.
    FromPr,
    /// The key of one of the three above, when the session's repository has no checkout on
    /// this machine and a clone is possible: names `git clone <url> <target>`; `Ctrl+Enter`
    /// clones (off the UI thread, cancellable), then goes on with the act. Never for a
    /// repository the config hides.
    CloneFirst(CloneFlow),
    /// `Alt+X` on shell tab `n` while a job runs in it (§10): `LocalCmd::Close`.
    EndShell(u8),
    /// `a` in a lens (§9.3, §9.4): archive these rows, the row or the marked rows
    /// (`Cmd::Archive`, `Batch::Archive`). Inside Neil; one `Ctrl+Z` entry.
    ArchiveRows(Vec<SessionId>),
    /// `Shift+A` or `Ctrl+Shift+A` in the PR lens (§9.5): the pull requests the gate of
    /// the PRs view (`views::prs`) gave when the key was pressed, each pinned to the head
    /// shown then, and the marked ones it skipped. `Cmd::ApprovePrs`; leaves Neil.
    ApprovePrs(Vec<crate::views::prs::PrTarget>, Vec<String>),
    /// `Shift+M` in the PR lens: `Cmd::AutoMergePr`, pinned to the head shown.
    AutoMergePr(crate::views::prs::PrTarget),
    /// `Shift+X` in the Settings lens: the draft is thrown away. Inside Neil.
    DiscardSettings,
    /// "settings: save the draft…" or "settings: undo the last save…" by name in the
    /// Settings lens (B53): the user config file is written by the Settings view's writer
    /// (off the UI thread, `views::settings::io`), at `Ctrl+Enter` only.
    WriteSettings(SettingsWrite),
    /// `Shift+R` on a workflow run, rerun…: `Cmd::RunWorkflow` of its workflow (the name is
    /// the workflow's own, as the run item shows it). Leaves Neil ([`other_pane`]).
    RerunRun(String),
    /// `Shift+X` on a config change, discard…: the config file goes back to how it was
    /// before Claude's session (`Cmd::Config`, the discard classic's bar calls Undo).
    DiscardConfig,
    /// `Shift+A` (`accept`) or `Shift+X` in the Allow rules lens: the rule goes into the
    /// user config or out of it (`Cmd::Allow`; [`allow_lens`]). Leaves Neil.
    AllowRule {
        rule: neil_core::config::AllowRule,
        accept: bool,
    },
}

/// What an open field of a pane is for (§12.5). All but the note leave Neil, by
/// `Ctrl+Enter` only (T1); plain `Enter` there is a new line.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum FieldUse {
    /// `i` on a hosted ask or a handled hosted item: `Cmd::SendLine` through the guard
    /// issued at the `Ctrl+Enter` press.
    Reply,
    /// `f` on a hosted session, follow up…: text into the session, by the route of the
    /// reply.
    FollowUp,
    /// `i` on a run-locally request: the result of the command.
    Result,
    /// `f` on a pull request, a run or a failed watched session: start a session on it…
    /// (`Cmd::Spawn`; a new session, not a send route).
    StartSession,
    /// `b` browser check…: the URL (`Cmd::Narro`).
    BrowserCheck,
    /// `e`: the personal note. Inside Neil; saved by `Enter`, one `Ctrl+Z` entry.
    Note,
}

impl FieldUse {
    /// The registry field that reads the keys of the field.
    pub fn kind(self) -> FieldKind {
        match self {
            FieldUse::Note => FieldKind::Note,
            _ => FieldKind::Reply,
        }
    }
}

/// An open text field of a pane (§2 `PaneInput.field`). While it is open the scope is
/// `Scope::Field(what.kind())`: no key answers and no stray key locks.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Field {
    pub what: FieldUse,
    /// The draft. Multi-line for every use but the note.
    pub buf: LineEdit,
}

/// The input state of one pane (§2).
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct PaneInput {
    /// Lives for one key (R1).
    pub selection: Option<AnswerKey>,
    pub prev: PrevEvent,
    /// The pane is locked (T5): the keys typed since the stray key, that key first.
    pub locked: Option<Vec<KeyChord>>,
    pub confirm: Option<Confirm>,
    /// The session a session confirm was opened for. In a lens the selected row can change
    /// or vanish before `Ctrl+Enter`; the confirm acts on this one.
    pub confirm_for: Option<SessionId>,
    /// What the card says in the place of its status line after an `Enter` that sent
    /// nothing (§17 rows 11 and 13).
    pub note: Option<CardNote>,
    /// An open text field (tasks 6.2, 6.7). It takes every text key and `Enter`.
    pub field: Option<Field>,
    /// The drafts of fields that `Esc` closed (§12.5), one for a use at most. Like all of
    /// the input state they go when the pane shows another object: "the draft is kept
    /// until the item leaves".
    pub drafts: Vec<Field>,
    /// The why view is shown (`w`, [`why`]): `w` and `Esc` hide it.
    pub why: bool,
    /// A visit that was opened on an item the strip had renamed to by itself (§8.2, R6):
    /// the pane starts with the note "Not the item the strip named before".
    pub renamed: bool,
    /// A visit whose item was put away there by a housekeeping act (snooze, mute,
    /// archive; §8.3): the pane stays and the answer keys of its card are off, so a late
    /// `Enter` or `y` reaches nothing. `Ctrl+Z` on that act ends it ([`visit::took_back`]).
    pub put_away: bool,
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
    /// The session's terminal is shown in the pane (`t`, §8.1): on in Focus, off in
    /// Triage until `t` or until the terminal gets the keyboard. It gives no keyboard.
    pub term: bool,
    /// Opened from terminal focus by `Ctrl+Shift+L` (§8.3).
    pub visit: bool,
    /// The handled state (§6.5 rule 3): the act that `Esc` came back to. Answer keys are
    /// off; the keys are `i`, `t` and `Down` ([`recover::mark_handled`]).
    pub handled: Option<HandledAct>,
    pub input: PaneInput,
    /// The view of a pull request pane: the evidence page, the diff view ([`pr_pane`]).
    pub pr: pr_pane::PrView,
    /// The view of a run, config change or Neil item pane ([`other_pane`]).
    pub other: other_pane::OtherView,
    /// The wheel scrolled the snapshot of this pane out of the focus into its scrollback
    /// (§4.3, §8; [`panes::wheel_snap`]). Kept with the session it was scrolled for, so a
    /// pane that shows another object reads it as 0; the focus clears it.
    pub snap_back: Option<SnapBack>,
    /// Wheel rows not yet a page of a pane that pages ([`panes::wheel_pane`]).
    pub wheel_rows: i32,
}

/// How far the snapshot of a pane out of the focus is scrolled back, and for which session.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SnapBack {
    pub id: SessionId,
    /// Lines into the scrollback, at least 1.
    pub back: usize,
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
            term: kind == StageKind::Focus,
            visit: false,
            handled: None,
            input: PaneInput::default(),
            pr: pr_pane::PrView::default(),
            other: other_pane::OtherView::default(),
            snap_back: None,
            wheel_rows: 0,
        }
    }

    /// Lines the snapshot of this pane is scrolled back for its session now (0: the
    /// bottom). A pane that shows another object than the one it was scrolled for is at 0.
    pub fn snap_back(&self) -> usize {
        match (&self.object, &self.snap_back) {
            (ObjectRef::Session(id), Some(s)) if &s.id == id => s.back,
            _ => 0,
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

/// What an act did to an item, for `Ctrl+Z` and Handled (§6.5). No variant holds text:
/// an answer is its key, never its label (`handled_holds_no_text`).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum ActKind {
    Answered(AnswerKey),
    Replied,
    /// The hand-off: the page was opened and the item set aside (§7.4).
    Opened,
    Snoozed,
    Pinned,
    Muted,
    Archived,
    Noted,
    /// A session was started on the item (`f` start a session on it…, §6.5), or a
    /// workflow run was started again.
    Started,
    /// `Alt+C` closed a pane (§8): on the `Ctrl+Z` stack only, never in Handled.
    ClosedPane,
    /// `k` on a config change: kept as it is. `Ctrl+Z` asks for the decision again.
    Kept,
    /// `Shift+X` on a config change, accepted: the file is back as it was.
    Discarded,
}

/// One entry of Handled (`ui.handled`, §2.2): item key, act, time. Never question, answer
/// or message text, and no title.
///
/// Reading: `key` is the key of the queue item; for a session that is no queue item (a
/// moving session that was pinned or archived) it is [`answer::ask_key`], as in
/// `StageVm::sent`. The same holds for [`HousekeepingAct::key`].
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub struct HandledAct {
    pub key: ItemKey,
    pub act: ActKind,
    /// Unix seconds (`ReduceCtx::now`).
    pub at: i64,
}

/// A housekeeping act `Ctrl+Z` can take back (§6.5 rule 4): snooze, pin, mute, archive,
/// the hand-off, a note. An answer is none. Taking it back emits the opposite command
/// (overlay edit off, `Cmd::Unarchive`), removes an opened item from
/// `StageData::opened`, and puts `stage` back ([`recover::undo`]).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct HousekeepingAct {
    pub key: ItemKey,
    /// The other items of one bulk act on marked rows (phase 10): one entry, one step.
    pub more: Vec<ItemKey>,
    pub act: ActKind,
    /// The stage before the act.
    pub stage: StageSnapshot,
    /// `Noted`: the note before the act, which `Ctrl+Z` writes again. In memory only;
    /// Handled never holds it.
    pub note: Option<String>,
    /// `Snoozed` on an item that was snoozed already: until when (unix s). `Ctrl+Z` puts
    /// that snooze back, not none.
    pub snoozed_until: Option<i64>,
}

/// The notice (§6.5 rule 2, §11): one line that stays until the next act, never for a
/// time. It never holds question, option or command text (I10).
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Notice {
    /// `r` inside the limiter (§11): nothing was checked. `ago_s`: seconds since the last
    /// check when the key came; `next_at`: unix seconds of the first moment `r` checks
    /// again. Both are written once, at the press.
    Checked { ago_s: i64, next_at: i64 },
    /// `Ctrl+Z` took an act back; the item's title.
    TookBack { act: ActKind, title: String },
    /// An answer was sent to `title` (§6.5 rule 2); `Esc` goes back to it.
    Sent {
        key: AnswerKey,
        title: String,
        delivered: bool,
    },
    /// The hand-off (§7.4): never "sent" or "delivered".
    Opened { title: String },
    /// The attach was refused (§17 row 22): `Not attached — {reason}. Nothing changed.`
    /// The key is absent for that login from then on (`UiState::attach_unavailable`).
    NotAttached { reason: String },
    /// An old chord that is free in Stage did its new act (§9.7, task 9.4): the old chord
    /// as written, and the new key in words.
    OldKey { old: String, new: &'static str },
    /// The Settings lens was left with an unsaved draft (§9.5): `chord` is the registry's
    /// key that goes back to it.
    DraftKept { chord: String },
    /// A local session was started where allow rules apply (improve 12.4): the claude
    /// rules, never a question.
    AllowedHere { rules: Vec<String> },
    /// An allow rule was written to the user config (`accept`) or taken out of it.
    AllowSet { rule: String, accept: bool },
    /// The write of an allow rule was refused (§17 row 35): nothing changed.
    AllowRefused {
        rule: String,
        accept: bool,
        reason: String,
    },
}

impl Notice {
    /// The words of the notice. `time` writes unix seconds as the window's clock time
    /// (`14:02:41`); the reducer has no time zone.
    pub fn text(&self, time: &dyn Fn(i64) -> String) -> String {
        let key = |k: &AnswerKey| match k {
            AnswerKey::Yes => "y".to_string(),
            AnswerKey::No => "n".to_string(),
            AnswerKey::Option(n) => format!("option {n}"),
        };
        match self {
            Notice::Checked { ago_s, next_at } => {
                format!("checked {ago_s}s ago · next check at {}", time(*next_at))
            }
            Notice::TookBack { act, title } => {
                let what = match act {
                    ActKind::Answered(_)
                    | ActKind::Replied
                    | ActKind::Opened
                    | ActKind::Started => "put back",
                    ActKind::Snoozed => "snooze off",
                    ActKind::Pinned => "pin off",
                    ActKind::Muted => "mute off",
                    ActKind::Archived => "archive off",
                    ActKind::Noted => "note back",
                    ActKind::ClosedPane => "pane back",
                    ActKind::Kept => "keep off",
                    ActKind::Discarded => "discard off",
                };
                format!("{what}  {title}")
            }
            Notice::Sent {
                key: k,
                title,
                delivered,
            } => {
                let state = if *delivered {
                    "delivered"
                } else {
                    "not delivered yet"
                };
                format!("sent  {} to {title} · {state}", key(k))
            }
            Notice::Opened { title } => {
                format!("opened  {title} on claude.ai · set aside 10 min   Ctrl+Z put back")
            }
            Notice::NotAttached { reason } => {
                format!(
                    "Not attached — {}. Nothing changed.",
                    reason.trim_end_matches('.')
                )
            }
            Notice::OldKey { old, new } => format!("`{old}` is now {new}."),
            Notice::DraftKept { chord } => format!("Draft kept. `{chord}` goes back to it."),
            Notice::AllowedHere { rules } => {
                format!("Allowed without asking here: {}", allow_lens::list(rules))
            }
            Notice::AllowSet { rule, accept } => {
                let (word, then) = allow_lens::set_words(*accept);
                format!("{word}  {} · {then}", crate::view::clip(rule, 40))
            }
            Notice::AllowRefused {
                rule,
                accept,
                reason,
            } => format!(
                "Not {} {} — {}. Nothing changed.",
                if *accept { "allowed" } else { "revoked" },
                crate::view::clip(rule, 30),
                crate::view::clip(reason.trim_end_matches('.'), 45)
            ),
        }
    }
}

/// A notice in the parts the window draws (§4.2; mockup round8 45): one accent word, the
/// words, and a key with its words when the notice names the way back. No logic is left to
/// the GUI.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct NoticeVm {
    /// The accent word (`opened`); empty when the notice has none.
    pub lead: String,
    /// The item the notice is about: it is the part that gives way (cut at the end) when the
    /// box is short. Empty when the notice names none.
    pub subject: String,
    /// The words after it; never cut.
    pub text: String,
    /// `(Ctrl+Z, put back)`: the cap and its words. A click on it presses the key.
    pub cap: Option<(&'static str, &'static str)>,
}

impl Notice {
    /// The notice in parts ([`NoticeVm`]); [`Notice::text`] is the same words on one line.
    pub fn parts(&self, time: &dyn Fn(i64) -> String) -> NoticeVm {
        let key = |k: &AnswerKey| match k {
            AnswerKey::Yes => "y".to_string(),
            AnswerKey::No => "n".to_string(),
            AnswerKey::Option(n) => format!("option {n}"),
        };
        let part = |lead: &str, text: String| NoticeVm {
            lead: lead.into(),
            subject: String::new(),
            text,
            cap: None,
        };
        match self {
            Notice::Checked { ago_s, next_at } => part(
                "checked",
                format!("{ago_s}s ago · next check at {}", time(*next_at)),
            ),
            Notice::TookBack { act, title } => {
                let what = match act {
                    ActKind::Answered(_)
                    | ActKind::Replied
                    | ActKind::Opened
                    | ActKind::Started => "put back",
                    ActKind::Snoozed => "snooze off",
                    ActKind::Pinned => "pin off",
                    ActKind::Muted => "mute off",
                    ActKind::Archived => "archive off",
                    ActKind::Noted => "note back",
                    ActKind::ClosedPane => "pane back",
                    ActKind::Kept => "keep off",
                    ActKind::Discarded => "discard off",
                };
                NoticeVm {
                    subject: title.clone(),
                    ..part(what, String::new())
                }
            }
            Notice::Sent {
                key: k,
                title,
                delivered,
            } => {
                let state = if *delivered {
                    "delivered"
                } else {
                    "not delivered yet"
                };
                part("sent", format!("{} to {title} · {state}", key(k)))
            }
            Notice::Opened { title } => NoticeVm {
                subject: title.clone(),
                cap: Some(("Ctrl+Z", "put back")),
                ..part("opened", "on claude.ai · set aside 10 min".into())
            },
            Notice::AllowSet { rule, accept } => {
                let (word, then) = allow_lens::set_words(*accept);
                NoticeVm {
                    subject: crate::view::clip(rule, 40),
                    ..part(word, format!("· {then}"))
                }
            }
            Notice::NotAttached { .. }
            | Notice::OldKey { .. }
            | Notice::DraftKept { .. }
            | Notice::AllowedHere { .. }
            | Notice::AllowRefused { .. } => part("", self.text(time)),
        }
    }
}

/// Why claude refused an attach, in the words of the notice (§17 row 22; the orchestrator
/// marks the login with the same sentence).
pub const ATTACH_REFUSED: &str = "attaching to an existing cloud session is not enabled for this account; open it on claude.ai or teleport it";

/// One row of the `.` list (§12.3): a key of the object in focus with its words. The list
/// holds no answer key and no `Enter` send.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct DotRow {
    pub chord: KeyChord,
    pub action: &'static StageAction,
}

/// The stage (§2 `Stage`). Written only on a change. `put_off` is
/// `UiState::stage.put_off` ([`queue::StageData`]), not kept twice.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct StageVm {
    /// Watched asks that were seen asking on a pane (§17 row 12). Not a part of a pane: a
    /// way back does not change what was seen.
    pub away: BTreeMap<SessionId, handoff::Away>,
    pub kind: StageKind,
    /// None before the first item is on the stage, else one to three.
    pub panes: Vec<Pane>,
    /// The pane in focus, an index into `panes`.
    pub focus: usize,
    /// At most [`BACK_MAX`], in memory only.
    pub back: Vec<StageSnapshot>,
    /// Text keys and `Enter` are dropped until this time of the reducer's clock (`now_ms`).
    /// None when no hold runs: the first event at or after the time clears it.
    pub hold_until: Option<i64>,
    /// The hold follows a focus gain (F3): a key it drops restarts it. The hold after an
    /// app-driven change (§11) is not restarted.
    pub hold_restarts: bool,
    /// Items an answer was sent to, and away cards whose page was opened (T3): their
    /// answer keys and `Enter` are off until the item leaves, in every [`Advance`] mode,
    /// before and after delivery. See [`answer::forget_left`] for "leaves".
    pub sent: BTreeMap<ItemKey, Sent>,
    /// `ui.advance`, stored in the prefs ([`crate::prefs::Prefs::stage_advance`]).
    pub advance: Advance,
    /// `ui.send_delay_s` (§11), stored in the prefs
    /// ([`crate::prefs::Prefs::stage_send_delay_s`]): the cancel window in seconds, at
    /// most [`send_delay::MAX_DELAY_S`]. `0`: off, `Enter` sends at once.
    pub send_delay_s: u8,
    /// The answer that waits in the cancel window ([`send_delay`]); one at most.
    pub pending_send: Option<send_delay::Pending>,
    /// A layer that has the keyboard: while it is open nothing answers (I1).
    pub layer: Option<Layer>,
    /// Neil's own act opened a page (F2): the next focus gain counts as a non-text event.
    /// Any key or click before it ends the wait.
    pub handed_off: bool,
    /// The profile of the login an attach was started for and claude has not answered
    /// (`Cmd::FollowCloud(_, Attach)`). When the login is marked unavailable the notice of
    /// §17 row 22 is set, once ([`commit::attach_settle`]).
    pub attach_tried: Option<String>,
    /// Housekeeping acts `Ctrl+Z` takes back, the newest last; at most [`UNDO_MAX`]. An
    /// answer in between does not empty it (§6.5 rule 4).
    pub undo: Vec<HousekeepingAct>,
    /// `ui.handled`: the newest first, at most [`HANDLED_MAX`].
    pub handled: Vec<HandledAct>,
    /// Stays until the next act of the person.
    pub notice: Option<Notice>,
    /// The reducer's clock (`now_ms`) when it last asked for a cloud check
    /// (`Cmd::CloudCheck`): the one limiter of `r` and the window focus (I20).
    pub cloud_checked: Option<i64>,
    /// `Ctrl+Enter` came in terminal focus and was held back (§12.2, I21): the strip says
    /// why until the next key. Set only in terminal focus; the next key-down of any
    /// kind, and leaving the terminal, clear it.
    pub commit_held: bool,
    /// The chosen row of the open `.` list, an index into [`dot_rows`]. `None`: no row is
    /// chosen (the list opens like that), `Enter` does nothing.
    pub dot_row: Option<usize>,
    /// The event before was `Up`, `Down` or a click on a row of the open `.` list: the
    /// only time `Enter` there acts (§12.3). Every other event but the clock ends it.
    pub dot_armed: bool,
    /// The drafts of the dialogs (§9.7: `Esc` closes a dialog, "the draft is kept"). In
    /// memory only; a dialog that committed has none.
    pub drafts: Vec<(Dialog, LineEdit)>,
    /// The state of every lens that was used, kept for the run (§2.2; [`lens`]).
    pub lenses: Vec<(LensId, lens::LensState)>,
    /// `ui.last_stage` as the prefs loaded it (§2.2): what [`start`] restores, once.
    pub last_stage: Option<LastStage>,
    /// I14 (§8): the session an act of the person last gave its grid to, and a count of
    /// those acts ([`ask_grid`]: terminal focus, the facts column). The window sizes that
    /// session's one grid when the count changes, 150 ms later (§11), and at no other
    /// time but a window resize. No app event writes it.
    pub grid_ask: Option<(SessionId, u32)>,
    /// The open menu panel (§9.6): the find field, the name list and the chosen row.
    /// `Some` exactly while `layer` is [`Layer::Menu`] ([`menu::sync`]).
    pub menu: Option<Menu>,
    /// `ui.stage_hints` (§9.7, task 9.4): how many times the notice of each old chord was
    /// shown. In memory only (see [`old_keys`]).
    pub old_hints: BTreeMap<&'static str, u8>,
    /// What the strip names and the hold on its chords (§8.2; [`strip`]).
    pub strip: strip::StripState,
    /// The short pane of a visit (§2, §8.3; [`visit`]): a pane over the top rows of the
    /// terminal pane. While it is open it is the pane that has the keys ([`Self::pane`]).
    pub inset: Option<Pane>,
    /// The terminal of a session as the window read its engine when `Ctrl+Shift+L` came:
    /// the cursor row and whether the alternate screen is shown (DEC mode 1049). Only
    /// [`visit::place`] reads it; the reducer reads no terminal.
    pub term_place: Option<(SessionId, neil_vt::CursorPlace)>,
    /// What the window read of the pull requests of the stage, and the files opened
    /// ([`pr_pane`]).
    pub pr: pr_pane::PrState,
    /// What `k` on a config change left for `Ctrl+Z` ([`other_pane`]).
    pub other: other_pane::OtherState,
    /// `ui.stage_intro` (§9.7): the first-run card is on the stage. Set from the prefs
    /// ([`crate::prefs::StagePrefs`]); `Esc` on the card clears it ([`clear::dismiss_intro`]).
    pub intro: bool,
    /// The Allow rules lens: suggestions, the rules, the write in flight ([`allow_lens`]).
    pub allow: allow_lens::AllowState,
    /// The open group picker or title field of an own group ([`own_groups`]). `Some`
    /// exactly while `layer` is [`Layer::GroupPick`] or [`Layer::GroupName`].
    pub group: Option<own_groups::Draft>,
    /// The session of the pane in focus whose terminal `UiState::term_back` and the
    /// search are about ([`term_find::settle`]): another session starts live.
    pub term_of: Option<SessionId>,
    /// The open text field of [`Layer::Text`] ([`text_field`]). `Some` exactly while the
    /// layer is open.
    pub text: Option<text_field::TextDraft>,
    /// The preview of the anu composer ([`anu`]); there only while its dialog is open.
    pub anu_preview: Option<anu::Preview>,
}

impl StageVm {
    /// The pane that has the keys: the short pane of a visit while one is open, else the
    /// pane in focus.
    pub fn pane(&self) -> Option<&Pane> {
        (self.inset.as_ref()).or_else(|| self.panes.get(self.focus))
    }

    fn pane_mut(&mut self) -> Option<&mut Pane> {
        match &mut self.inset {
            Some(p) => Some(p),
            None => self.panes.get_mut(self.focus),
        }
    }

    /// The pane in focus of the stage itself, also under the short pane of a visit: the
    /// pane whose terminal the window reads.
    pub fn stage_pane(&self) -> Option<&Pane> {
        self.panes.get(self.focus)
    }

    /// The pane of the open visit (§8.3): the short pane, else a full pane.
    pub fn visit(&self) -> Option<&Pane> {
        (self.inset.as_ref()).or_else(|| self.panes.iter().find(|p| p.visit))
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
    /// A row of the open `.` list (§12.3): the row is chosen, the list stays open, and
    /// `Enter` directly after it presses the row's key.
    DotRow(usize),
    /// A row of the lens in focus (§12.4): select, check box, `Shift` range, double click.
    Lens(lens::RowId, lens::Pointer),
    /// A state count of the head of the lens in focus (§9.3 "Head"): its word goes into
    /// the filter, a second click takes it out ([`lens::toggle_word`]).
    FilterWord(&'static str),
    /// Anywhere in pane `i` (§8): the pane gets the focus when it has not ([`panes::click`]).
    /// A click in a pane out of the focus is only this, whatever it hit.
    Pane(usize),
}

/// The session the stage has in focus: the session of the pane in focus, else the selected
/// row of the Sessions lens while that lens has the focus.
pub fn session_in_focus(st: &UiState) -> Option<SessionId> {
    match st.stage_vm.pane().map(|p| &p.object) {
        Some(ObjectRef::Session(id)) => Some(id.clone()),
        _ => match lens::selected(st, LensId::Sessions) {
            Some(lens::RowId::Object(ObjectRef::Session(id)))
                if lens::lens_in_focus(st) == Some(LensId::Sessions) =>
            {
                Some(id)
            }
            _ => None,
        },
    }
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
    /// A deep link names this session (`neil open`, a `neil://` URL, a click on an OS
    /// notification; PLAN 11.4): it goes onto the stage as by `StageOpen`, but the app
    /// moved it ([`link`]).
    Link(&'a SessionId),
    /// A click on a chip of the action row, or on an option of the card (§4.3, §12.4):
    /// the action of that key in the scope that has the keyboard ([`chip`]).
    Chip(&'a KeyChord),
    /// What the app answers to a `Cmd::Allow`, or a local session it started
    /// ([`allow_lens::AllowIn`]).
    Allow(&'a allow_lens::AllowIn),
}

/// A click on the chip of `chord` (task 7.8): it runs the action the key has right now,
/// as [`event`] with [`Input::Chip`]. A click is a non-text event (F4) and is never held
/// (F3), so a click on an option selects and a click on `Enter send` sends (S14 = 2). A
/// chord with no action in the scope does nothing: a click types no text and locks
/// nothing. The commit rules hold: a chip that only opens a confirm or a field does only
/// that, and what leaves still leaves by the chip of `Ctrl+Enter` (T1).
pub fn chip(st: &mut UiState, chord: &KeyChord, ctx: &ReduceCtx, now_ms: i64) -> Vec<Cmd> {
    event(st, Input::Chip(chord), ctx, now_ms)
}

/// What the app does with its one hold timer ([`HoldTimer::set`]).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Arm {
    /// The timer that sleeps (or none) is the right one.
    Keep,
    /// No hold runs: the sleeping timer is cancelled, none starts.
    Stop,
    /// One sleep until this time of the reducer's clock, in place of the one before;
    /// then one [`Input::Tick`].
    Sleep(i64),
}

/// The app's side of a hold end (§11): the reducer has no timer, so the app sleeps once
/// until `StageVm::hold_until` and sends one [`Input::Tick`]. Called after every event
/// with the hold as it is then; it asks for a new sleep only when the time changed. No
/// polling, nothing per frame.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct HoldTimer {
    armed: Option<i64>,
}

impl HoldTimer {
    pub fn set(&mut self, hold_until: Option<i64>) -> Arm {
        if self.armed == hold_until {
            return Arm::Keep;
        }
        self.armed = hold_until;
        hold_until.map_or(Arm::Stop, Arm::Sleep)
    }
}

/// The stage reducer: one event in, backend commands out. `now_ms` is the only clock.
///
/// Nothing here blocks, sleeps or reads a wall clock. The queue is `UiState::stage.queue`
/// as the board read wrote it ([`queue::refresh`]); the reducer never rebuilds it.
pub fn event(st: &mut UiState, ev: Input, ctx: &ReduceCtx, now_ms: i64) -> Vec<Cmd> {
    // A modifier alone is no key (`keymap::is_modifier_key`): it never closes a confirm
    // or counts as the key before the next one.
    if let Input::Key { chord, .. } = &ev
        && crate::keymap::is_modifier_key(&chord.key)
    {
        return vec![];
    }
    let in_settings = hub_lens::in_settings(st);
    let mut out = event_inner(st, ev, ctx, now_ms);
    // §8: another session in the pane in focus starts at its live tail, with no search.
    term_find::settle(st);
    // §8: the pane in focus shows the live terminal; a snapshot scrolled back is over.
    panes::settle_snap(st);
    // §9.5: the Settings lens was left with a draft: the notice names the way back.
    hub_lens::note_draft_kept(st, in_settings);
    // The word `here` of the Queue lens filter set or cleared the stage filter (§3): the app
    // reads the board and ranks again, as for the menu path.
    if std::mem::take(&mut st.stage.here_dirty) && !out.iter().any(|c| matches!(c, Cmd::Refresh)) {
        out.push(Cmd::Refresh);
    }
    // The Allow rules lens was opened or `r` came: one read, never per frame.
    out.extend(allow_lens::take_fetch(st, ctx));
    out
}

fn event_inner(st: &mut UiState, ev: Input, ctx: &ReduceCtx, now_ms: i64) -> Vec<Cmd> {
    // A click on a row fills an empty stage itself: it is the person's act, with no hold
    // and nothing to go back to.
    //
    // Reading (task 5.4): the start is no "app-driven change of the stage" (§11). §2.3 is
    // the start-up, there was no item the person was reading, and S1 (`y` `Enter` = 2)
    // answers the first item without a wait. So no hold starts here. Phase 6 (the
    // all-clear stage) has to start one when an item arrives on a stage that was empty
    // in front of the person.
    //
    // Reading (task 6.5): an item that arrives while the all-clear stage is in front of
    // the person (a board refresh puts an item into the empty queue) is an app-driven
    // change: the stage takes it and the hold of §11 starts (I6). The all-clear counts as
    // seen only after a board read (`rail_now`), so the first start still has no hold.
    if !matches!(ev, Input::Click(Click::Row(_)) | Input::Link(_)) {
        let vm = &st.stage_vm;
        let empty = vm.panes.is_empty() && st.stage.queue.items.is_empty() && st.rail_now > 0;
        if empty {
            st.stage.clear_seen = true;
        }
        let was_seen = st.stage.clear_seen;
        if start(st) && was_seen {
            st.stage.clear_seen = false;
            app_changed(st, now_ms);
        }
    }
    // A layer that something outside a key opened or closed (the pointer, the app).
    menu::sync(st, ctx);
    // A hold ends by the clock of the event, whatever the event is (`Tick` too).
    if st.stage_vm.hold_until.is_some_and(|t| now_ms >= t) {
        st.stage_vm.hold_until = None;
        st.stage_vm.hold_restarts = false;
    }
    // The opened state follows the clock and the last board read (§7.4). An item that
    // came back needs the queue built again: the app reads the board.
    let mut out = vec![];
    if handoff::settle(st, ctx.view, ctx.now) {
        out.push(Cmd::Refresh);
    }
    handoff::track_away(st);
    commit::attach_settle(st);
    answer::forget_left(st, ctx);
    // §11: a cancel window whose item the app lost is over before the event is read.
    send_delay::settle(st, ctx);
    recover::still_handled(st, ctx);
    strip::sync(st, now_ms);
    // §12.3: `Enter` in the `.` list acts only directly after `Up`, `Down` or a click on a
    // row. Every event but the clock is "the event before" the next one.
    let dot_armed = !matches!(ev, Input::Tick) && std::mem::take(&mut st.stage_vm.dot_armed);
    if let Input::Chip(_) = ev {
        // The pointer is the person: a hand-off is over (F2), the notice goes (§11). The
        // layer stays: the chip may be one of its own.
        end_hand_off(st);
        end_notice(st);
    }
    // The find field of the menu has the same rule ([`menu`]); one layer is open at a time.
    let dot_armed = dot_armed || (!matches!(ev, Input::Tick) && menu::take_armed(st));
    if let Input::Click(c) = ev {
        // The pointer is the person: a layer closes, a hand-off is over (F2), and the
        // notice goes (§11: until the next act). A click on a row of the `.` list chooses
        // the row and keeps the list.
        let on_row = matches!(c, Click::DotRow(i) if dot::click(st, *i, ctx));
        if !on_row && st.stage_vm.layer.is_some() {
            st.stage_vm.layer = None;
        }
        end_hand_off(st);
        end_notice(st);
    }
    out.extend(match ev {
        // The first-run card (§9.7) takes `Esc` before anything else does.
        Input::Key { chord, .. } if clear::intro_closes(st, chord) => {
            clear::dismiss_intro(st);
            vec![]
        }
        Input::Key {
            chord,
            typed,
            repeat,
        } => key(st, chord, typed, repeat, dot_armed, ctx, now_ms),
        Input::Click(Click::Row(id)) => {
            open(st, ObjectRef::Session(id.clone()));
            // F4, and R1: on the pane that has the focus now.
            note_event(st, PrevEvent::NonText);
            vec![]
        }
        // A click in the terminal gives it the keyboard (§8.1, T4); for T3 it is a click
        // (F4).
        Input::Click(Click::Terminal) => {
            // Behind the short pane of a visit the click is `Esc` (§8.3).
            if !visit::click_terminal(st, ctx) {
                give_terminal(st, ctx);
            }
            note_event(st, PrevEvent::NonText);
            vec![]
        }
        Input::Click(Click::Lens(row, p)) => {
            lens::click(st, row, *p, ctx);
            note_event(st, PrevEvent::NonText);
            vec![]
        }
        Input::Click(Click::FilterWord(w)) => {
            if let Some(l) = lens::lens_in_focus(st) {
                lens::toggle_filter(st, l, w);
            }
            note_event(st, PrevEvent::NonText);
            vec![]
        }
        Input::Click(Click::Pane(i)) => {
            panes::click(st, *i, ctx);
            note_event(st, PrevEvent::NonText);
            vec![]
        }
        // The row was chosen above.
        Input::Click(Click::DotRow(_)) => {
            note_event(st, PrevEvent::NonText);
            vec![]
        }
        // F1: a focus gain is no event for T3, `prev` stays. F2: after Neil's own
        // hand-off it counts as a non-text event. F3: every focus gain starts the hold,
        // and a key dropped in it restarts it.
        Input::FocusGain => {
            if st.stage_vm.handed_off {
                st.stage_vm.handed_off = false;
                if let Some(p) = st.stage_vm.pane_mut() {
                    p.input.prev = PrevEvent::NonText;
                }
            }
            st.stage_vm.hold_until = Some(now_ms + HOLD_MS);
            st.stage_vm.hold_restarts = true;
            // §7.4: one cloud check, in the cloud source's task, by the limiter of `r`.
            handoff::check(st, false, now_ms)
        }
        Input::Delivered(id) => {
            if answer::delivered(st, id, ctx) {
                app_changed(st, now_ms);
            }
            vec![]
        }
        Input::Chip(chord) => click_chip(st, chord, ctx, now_ms),
        Input::Link(id) => {
            link(st, id, now_ms);
            vec![]
        }
        // A focus loss changes nothing (F1).
        Input::FocusLoss => vec![],
        // The app's answer: no act of the person, so the notice of before stays unless
        // the answer sets its own.
        Input::Allow(a) => {
            allow_lens::input(st, a, ctx);
            vec![]
        }
        // The clock ended a hold above. §11: an answer whose cancel window is over leaves.
        Input::Tick => send_delay::tick(st, ctx, now_ms),
    });
    // §11: what the event opened or moved may have ended the cancel window.
    send_delay::settle(st, ctx);
    // The `.` list opens with no row chosen: a list that closed keeps none.
    let vm = &mut st.stage_vm;
    if !matches!(
        vm.layer,
        Some(Layer::DotList | Layer::Profile | Layer::GroupPick)
    ) && (vm.dot_row.is_some() || vm.dot_armed)
    {
        vm.dot_row = None;
        vm.dot_armed = false;
    }
    // The draft of an own group is there exactly while its picker or field is open.
    if !matches!(vm.layer, Some(Layer::GroupPick | Layer::GroupName)) && vm.group.is_some() {
        vm.group = None;
    }
    // The same for the text field and the anu preview (B53).
    if vm.layer != Some(Layer::Text) && vm.text.is_some() {
        vm.text = None;
    }
    if vm.layer != Some(Layer::Dialog(Dialog::AnuPost)) && vm.anu_preview.is_some() {
        vm.anu_preview = None;
    }
    // The menu's state is there exactly while its panel is open.
    menu::sync(st, ctx);
    out
}

/// The start-up order (§2.3), with nothing on the stage:
/// 1. Neil items exist: Triage on the first.
/// 2. Else `ui.last_stage` can be restored (its item still waits, or a lens): the item on
///    a stage of its kind, the lens over it.
/// 3. Else the queue is not empty: Triage on its head.
/// 4. Else the stage stays empty (the all-clear stage, task 6.5).
///
/// Returns whether it put something on the stage. The app calls it after a board read;
/// [`event`] calls it too.
///
/// Readings: `ui.last_stage` is used once, by the first start that sees a queue with
/// items in it (a lens needs no queue and is restored at once): before the first board
/// read the queue is empty and says nothing about what waits. A Lens stage with no lens
/// stored is no stage; its item comes back in Triage. Like every start it starts no hold
/// (see [`event`]).
pub fn start(st: &mut UiState) -> bool {
    if !st.stage_vm.panes.is_empty() {
        return false;
    }
    let q = st.stage.queue.clone();
    let waits = !q.items.is_empty();
    let last = (st.stage_vm.last_stage)
        .take_if(|l| waits || l.lens.is_some())
        // Step 1 comes first, and uses the stored stage up.
        .filter(|_| !q.items.iter().any(|i| i.kind == ItemKind::Neil));
    let still_waits =
        |k: &ItemKey| ObjectRef::of_item(k).filter(|o| q.items.iter().any(|i| o.is_item(&i.key)));
    let (kind, item, lens) = match last {
        Some(l) => match (l.item.as_ref().and_then(still_waits), l.lens) {
            (None, None) => (StageKind::Triage, None, None),
            (item, lens) => (l.kind, item, lens),
        },
        None => (StageKind::Triage, None, None),
    };
    // Steps 1 and 3: Neil items rank first (§3), so the head is the first of them.
    let head = || (q.items.iter()).find_map(|i| ObjectRef::of_item(&i.key));
    let object = item.or_else(|| lens.is_none().then(head).flatten());
    if let Some(o) = object {
        let kind = match kind {
            StageKind::Focus => StageKind::Focus,
            StageKind::Triage | StageKind::Lens => StageKind::Triage,
        };
        let vm = &mut st.stage_vm;
        vm.kind = kind;
        vm.panes = vec![Pane::new(o, kind)];
        vm.focus = 0;
    }
    if let Some(l) = lens {
        show(st, ObjectRef::Lens(l));
    }
    !st.stage_vm.panes.is_empty()
}

/// `Down` marks the queue item in the pane in focus as skipped (§3): it goes to the end of
/// the queue at the next ranking, still waits and still counts. Marked even when nothing
/// else waits (the "skipped once" note of §3). A pane with no queue item marks nothing.
fn skip(st: &mut UiState) {
    let Some(p) = st.stage_vm.pane() else { return };
    // An opened item is set aside, not skipped: it comes back at its rank (§7.4).
    let aside = matches!(&p.object, ObjectRef::Session(id) if st.stage.opened.contains_key(id));
    let key = (st.stage.queue.items.iter())
        .find(|i| !aside && p.object.is_item(&i.key))
        .map(|i| i.key.clone());
    if let Some(key) = key.filter(|k| !st.stage.skipped.contains(k)) {
        st.stage.skipped.push(key);
    }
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
            st.stage_vm.inset = None;
        }
        return moved;
    }
    show(st, object);
    true
}

/// A deep link to session `id` ([`Input::Link`]): the session goes into the pane in focus
/// (its queue item when it is one, else the session), and the stage before onto `back`.
///
/// Readings (PLAN 11.4): the person did not act inside Neil, so it is an app-driven change
/// of the stage: the hold of §11 starts (I6). A click on a notification is outside Neil
/// and no act of Neil's caused the focus gain after it, so it arms no answer key (I18):
/// the pane counts it as a text event, and a non-text key must come first. Only called
/// when [`link_ready`]: no layer, field, confirm or waiting send is under it.
fn link(st: &mut UiState, id: &SessionId, now_ms: i64) {
    if open(st, ObjectRef::Session(id.clone())) {
        app_changed(st, now_ms);
    }
    note_event(st, PrevEvent::Text);
}

/// Whether the stage can take a deep link now ([`Input::Link`]): nothing has the keys but
/// the stage itself (no layer, no visit, no open field or confirm, no locked pane), and no
/// answer waits in its cancel window. The caller keeps the link and asks again.
pub fn link_ready(st: &UiState) -> bool {
    let vm = &st.stage_vm;
    let busy = |p: &Pane| {
        let i = &p.input;
        i.field.is_some() || i.confirm.is_some() || i.locked.is_some()
    };
    vm.layer.is_none()
        && vm.inset.is_none()
        && vm.pending_send.is_none()
        && !vm.pane().is_some_and(busy)
}

/// `StageBack` (`Esc` with nothing else to undo, §6.5, §12.1): the newest step of `back`
/// is the stage again. A terminal gets the keyboard back only when the step had it and
/// the terminal is still there (§8.1, I11). Returns whether the stage changed.
pub fn back(st: &mut UiState, ctx: &ReduceCtx) -> bool {
    let Some(snap) = st.stage_vm.back.pop() else {
        return false;
    };
    restore(st, snap, ctx);
    true
}

/// The stage of a snapshot again ([`back`], [`recover::undo`]).
fn restore(st: &mut UiState, mut snap: StageSnapshot, ctx: &ReduceCtx) {
    leave_terminal(st);
    // The short pane of a visit is a layer of the stage it was opened on.
    st.stage_vm.inset = None;
    // §4.1: never more panes than the width has now; a terminal whose pane closed has
    // no keyboard to get back.
    if panes::trim_snapshot(st, &mut snap) {
        snap.term_focus = false;
    }
    let vm = &mut st.stage_vm;
    vm.kind = snap.kind;
    vm.panes = snap.panes;
    vm.focus = snap.focus;
    if snap.term_focus
        && let Some(ObjectRef::Session(id)) = vm.pane().map(|p| p.object.clone())
        && takes_keys(st, &id, ctx)
    {
        ask_grid(st, &id);
        st.mode = Mode::Terminal { id };
        st.term_back = 0;
    }
}

/// The terminal the pane of `id` shows takes keys (§8.1): the agent's runs here, or the
/// shell of the tab has not ended. The history tab is a list; a terminal that ended
/// "takes no keys".
pub fn takes_keys(st: &UiState, id: &SessionId, ctx: &ReduceCtx) -> bool {
    let live = |t: Option<&crate::shells::ShellTab>| t.is_some_and(|t| !t.ended);
    match st.shells.selected(id) {
        TermTab::History => false,
        TermTab::Shell(n) => live(st.shells.get(id, n)),
        // A session with no agent terminal here shows its first shell.
        TermTab::Agent => (ctx.guard)(id).is_some() || live(st.shells.tabs(id).first()),
    }
}

/// §8.1, T4: the keyboard goes to the terminal of the hosted session in the pane in
/// focus, and the pane shows it. Called for `Alt+Enter` and a click in the terminal only
/// (I11); a watched session has no terminal here, and a pane with an open field, confirm
/// or lock keeps its keys. Returns whether the terminal got the keyboard.
pub(crate) fn give_terminal(st: &mut UiState, ctx: &ReduceCtx) -> bool {
    // The short pane of a visit has no terminal of its own: it is the full pane first.
    let hosts = |st: &UiState| {
        (st.stage_vm.inset.as_ref()).is_some_and(|p| match &p.object {
            ObjectRef::Session(id) => {
                let i = &p.input;
                i.locked.is_none()
                    && i.confirm.is_none()
                    && i.field.is_none()
                    && (ctx.view)(id).is_some_and(|v| reach::reach(&v, false).hosted())
                    && takes_keys(st, id, ctx)
            }
            _ => false,
        })
    };
    if hosts(st) {
        visit::fill(st);
    }
    let Some(p) = st.stage_vm.pane() else {
        return false;
    };
    let ObjectRef::Session(id) = &p.object else {
        return false;
    };
    let i = &p.input;
    if i.locked.is_some() || i.confirm.is_some() || i.field.is_some() {
        return false;
    }
    let id = id.clone();
    let hosted = (ctx.view)(&id).is_some_and(|v| reach::reach(&v, false).hosted());
    if !hosted || !takes_keys(st, &id, ctx) {
        return false;
    }
    if let Some(p) = st.stage_vm.pane_mut() {
        p.term = true;
    }
    ask_grid(st, &id);
    st.mode = Mode::Terminal { id };
    st.term_back = 0;
    true
}

/// I14 (§8): an act of the person gives the session its grid: terminal focus and the
/// facts column (a split comes with the panes, a window resize is the window's). Never
/// called for an app event.
pub(crate) fn ask_grid(st: &mut UiState, id: &SessionId) {
    let n = st.stage_vm.grid_ask.as_ref().map_or(0, |a| a.1);
    st.stage_vm.grid_ask = Some((id.clone(), n.wrapping_add(1)));
}

/// The next time of the reducer's clock (ms) at which the clock alone changes the stage:
/// the end of a hold (§11, the strip's too), an opened item that comes back (§7.4) or the
/// end of the cancel window (§11, [`send_delay`]). The app sleeps once
/// until then and sends one [`Input::Tick`] ([`HoldTimer`]); nothing polls.
pub fn next_clock(st: &UiState) -> Option<i64> {
    let back = handoff::next_return(st).map(|t| t.saturating_mul(1000));
    let strip = st.stage_vm.strip.held_until;
    let send = st.stage_vm.pending_send.as_ref().map(|p| p.due_ms);
    [st.stage_vm.hold_until, strip, back, send]
        .into_iter()
        .flatten()
        .min()
}

/// The rows of the `.` list of the object in focus (§12.3), in the order drawn: every key
/// that acts on the object in its state with its words, no answer key and no `Enter`
/// send. `Enter` on a chosen row presses that row's key: an outside act opens its confirm
/// or its field. The list ends with [`dot_note`]. Task 6.7 ([`dot`]).
pub fn dot_rows(st: &UiState, ctx: &ReduceCtx) -> Vec<DotRow> {
    dot::rows(st, ctx)
}

/// What has the keyboard, as a registry scope: a terminal, else an open layer, else the
/// open field, the confirm, the lock or the object of the pane in focus. A sent item (`StageVm::sent`)
/// has lost its answer keys and its away-card `Enter` ([`object_kind`]).
pub fn scope(st: &UiState, ctx: &ReduceCtx) -> Scope {
    if matches!(st.mode, Mode::Terminal { .. }) {
        return Scope::Terminal;
    }
    if let Some(l) = &st.stage_vm.layer {
        return l.scope();
    }
    scope_under_layer(st, ctx)
}

/// [`scope`] as if no layer were open: what the keys do once it closes (help, B38).
pub fn scope_under_layer(st: &UiState, ctx: &ReduceCtx) -> Scope {
    let Some(p) = st.stage_vm.pane() else {
        return Scope::Normal;
    };
    // An open field has every text key and `Enter` (§12.5): nothing answers, nothing locks.
    if let Some(f) = &p.input.field {
        return Scope::Field(f.what.kind());
    }
    if p.input.confirm.is_some() {
        return Scope::Confirm;
    }
    if p.input.locked.is_some() {
        return Scope::Locked;
    }
    pane_scope(st, p, ctx)
}

/// The scope of the object a pane shows, with no layer, field, confirm or lock over it.
fn pane_scope(st: &UiState, p: &Pane, ctx: &ReduceCtx) -> Scope {
    match &p.object {
        ObjectRef::Lens(l) => Scope::Lens {
            kind: l.kind(),
            marks: lens::state(st, *l).is_some_and(|s| !s.marks.is_empty()),
        },
        // §6.5 rule 3: a handled item has `i` and `t` when Neil hosts it, else no key of
        // its own; no answer key and no queue-order key either way.
        o if p.handled.is_some() => Scope::Object(match live_kind(st, o, ctx) {
            ObjectKind::Handled => ObjectKind::Handled,
            k if k.is_watched() || k == ObjectKind::RunLocally => ObjectKind::Handled,
            _ => ObjectKind::HandledHosted,
        }),
        o if p.visit => {
            // §8.3: after a housekeeping act the pane stays, with no answer key.
            let kind = object_kind(st, o, ctx);
            Scope::Visit(match kind {
                ObjectKind::HostedAskYesNo | ObjectKind::HostedAskNumbered if p.input.put_away => {
                    ObjectKind::HostedSession
                }
                ObjectKind::WatchedAsk if p.input.put_away => ObjectKind::WatchedSession,
                _ => kind,
            })
        }
        o => Scope::Object(object_kind(st, o, ctx)),
    }
}

/// The kind and state of an object, from `reach` and the live screen (§2.1, §12.3). What
/// cannot be read fails to the kind with fewer keys. An ask an answer was sent to, and an
/// away card whose page was opened, is a session without answer keys until it leaves (T3).
fn object_kind(st: &UiState, o: &ObjectRef, ctx: &ReduceCtx) -> ObjectKind {
    // §11, T3: inside the cancel window the answer keys are off.
    if let ObjectRef::Session(id) = o
        && let Some(kind) = send_delay::kind_of(st, id, ctx)
    {
        return kind;
    }
    let kind = live_kind(st, o, ctx);
    let sent = |id: &SessionId| st.stage_vm.sent.contains_key(&answer::ask_key(id));
    match (kind, o) {
        (ObjectKind::HostedAskYesNo | ObjectKind::HostedAskNumbered, ObjectRef::Session(id))
            if sent(id) =>
        {
            ObjectKind::HostedSession
        }
        (ObjectKind::WatchedAsk, ObjectRef::Session(id)) if sent(id) => ObjectKind::WatchedSession,
        _ => kind,
    }
}

/// [`object_kind`] before `StageVm::sent`: what the object is right now.
fn live_kind(st: &UiState, o: &ObjectRef, ctx: &ReduceCtx) -> ObjectKind {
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
        return if commit::request(st, id).is_some() {
            ObjectKind::RunLocally
        } else if asks && r.answer == reach::Answer::Away {
            ObjectKind::WatchedAsk
        } else if commit::failed(&v) && commit::start_on(st, o, ctx).is_some() {
            // §7.6: `f` start a session on its PR…, only when one can start.
            ObjectKind::WatchedFailed
        } else {
            ObjectKind::WatchedSession
        };
    }
    match answer::decision(id, ctx) {
        Some(d) if d.anchored => ObjectKind::HostedAskNumbered,
        Some(d) if d.options.is_empty() => ObjectKind::HostedAskYesNo,
        _ => ObjectKind::HostedSession,
    }
}

/// One key-down, as the parts of [`event`] read it.
pub(crate) struct Press<'a> {
    pub chord: &'a KeyChord,
    /// The text the window system made of the key.
    pub typed: Option<&'a str>,
    /// The class of the key for T3 ([`answer::class`]).
    pub class: PrevEvent,
    /// The auto-repeat of a held key (F5).
    pub repeat: bool,
    /// The selection that was drawn when the key came; the key ended it (R1).
    pub sel: Option<AnswerKey>,
    /// The reducer's clock at the key.
    pub now_ms: i64,
    /// The event before was `Up`, `Down` or a click on a row of the `.` list (§12.3), or
    /// `Up` or `Down` in the results of the menu's find field.
    pub dot_armed: bool,
}

/// One key-down: the registry says what the chord is in the scope that has the keyboard.
fn key(
    st: &mut UiState,
    chord: &KeyChord,
    typed: Option<&str>,
    repeat: bool,
    dot_armed: bool,
    ctx: &ReduceCtx,
    now_ms: i64,
) -> Vec<Cmd> {
    // A key before the focus came back: the page did not take the focus (F2).
    end_hand_off(st);
    if !repeat {
        strip::key_down(st);
    }
    let scope = scope(st, ctx);
    // §12.2, I21: `Ctrl+Enter` in terminal focus is held back, in every tab. The window
    // did not write it (`termkeys::stage_route`); here the strip notice flag is set and
    // nothing else happens, a repeat event included. Any other key ends the notice, and
    // with the keys at Neil there is none.
    let in_terminal = scope == Scope::Terminal;
    let held_back = in_terminal && stage_route(chord) == StageRoute::HeldBack;
    if st.stage_vm.commit_held != held_back {
        st.stage_vm.commit_held = held_back;
    }
    if held_back {
        return vec![];
    }
    let class = answer::class(scope, chord, typed);
    if !in_terminal && st.stage_vm.hold_until.is_some() && held(chord, class) {
        drop_key(st, class, now_ms);
        return vec![];
    }
    // §11: the notice stays until the next act. A repeat event is no new key-down; it
    // is an act only where the registry lets it act (F5: a held `Down`).
    if !repeat || scope.resolve(chord).is_some_and(StageAction::repeats) {
        end_notice(st);
    }
    let k = Press {
        chord,
        typed,
        class,
        repeat,
        // R1: a selection lives for one key, whatever the key is (a repeat event too).
        // `Enter` gets it here and sends it.
        sel: (st.stage_vm.pane_mut()).and_then(|p| p.input.selection.take()),
        now_ms,
        dot_armed,
    };
    let out = run_key(st, scope, &k, ctx);
    // The key is the event before the next one (T3), on the pane that has the focus now.
    if let Some(p) = st.stage_vm.pane_mut() {
        p.input.prev = k.class;
    }
    out
}

/// A click on a chip ([`chip`]): the action of the chord, as a non-text event. It is
/// never held (F3), is no repeat, types nothing, and is not held to "first key" (T3 is
/// about typed streams: the click is itself the non-text event before the action).
fn click_chip(st: &mut UiState, chord: &KeyChord, ctx: &ReduceCtx, now_ms: i64) -> Vec<Cmd> {
    let scope = scope(st, ctx);
    if st.stage_vm.commit_held {
        st.stage_vm.commit_held = false;
    }
    strip::key_down(st);
    if scope.resolve(chord).is_none() {
        if let Some(out) = clear::press(st, chord, ctx, now_ms) {
            return out;
        }
        note_event(st, PrevEvent::NonText);
        return vec![];
    }
    let sel = st.stage_vm.pane_mut().and_then(|p| {
        p.input.prev = PrevEvent::NonText;
        p.input.selection.take()
    });
    let k = Press {
        chord,
        typed: None,
        class: PrevEvent::NonText,
        repeat: false,
        sel,
        now_ms,
        dot_armed: false,
    };
    let out = run_key(st, scope, &k, ctx);
    if let Some(p) = st.stage_vm.pane_mut() {
        p.input.prev = PrevEvent::NonText;
    }
    out
}

fn run_key(st: &mut UiState, scope: Scope, k: &Press, ctx: &ReduceCtx) -> Vec<Cmd> {
    let action = scope.resolve(k.chord);
    // `Ctrl+Shift+P` (§12.1, §): every filter off, in a layer and a field too. A view change.
    if action.is_some_and(|a| *a == act::FILTERS_OFF) {
        return if k.repeat {
            vec![]
        } else {
            profile::filters_off(st)
        };
    }
    // A dialog and an open field have their keys first (task 6.2): the draft, and
    // `Ctrl+Enter`, the only key that commits (T1).
    if let Some(Layer::Dialog(d)) = st.stage_vm.layer
        && let Some(out) = commit::dialog_key(st, d, action, k, ctx)
    {
        return out;
    }
    if st.stage_vm.layer.is_some() {
        return layer_key(st, scope, action, k, ctx);
    }
    if let Some(out) = commit::field_key(st, action, k, ctx) {
        return out;
    }
    let Some(action) = action else {
        if scope == Scope::Confirm
            && !k.repeat
            && k.chord == &KeyChord::plain("r")
            && let Some(out) = commit::clone_set_path(st, ctx)
        {
            return out;
        }
        if let Some(out) = clear::press(st, k.chord, ctx, k.now_ms) {
            return out;
        }
        if let Some(out) = old_key(st, scope, k, ctx) {
            return out;
        }
        answer::stray(st, scope, k);
        return vec![];
    };
    // F5: a repeat acts only where the registry says so.
    if k.repeat && !action.repeats() {
        return vec![];
    }
    act_on(st, scope, action, k, ctx)
}

/// An old chord of the classic layout that the scope leaves free does its new act (§9.7,
/// task 9.4, [`old_keys`]). The notice names the new key the first [`old_keys::HINTS`]
/// times for each chord. `None`: the key is no old chord here.
fn old_key(st: &mut UiState, scope: Scope, k: &Press, ctx: &ReduceCtx) -> Option<Vec<Cmd>> {
    if !old_keys::free_in(scope, k.chord) {
        return None;
    }
    let old = old_keys::of(k.chord)?;
    // A held old chord does its act once; the repeat of a key is not a new one (F5).
    if k.repeat {
        return Some(vec![]);
    }
    let shown = st.stage_vm.old_hints.entry(old.chord).or_insert(0);
    if *shown < old_keys::HINTS {
        *shown += 1;
        st.stage_vm.notice = Some(Notice::OldKey {
            old: keys::key_words(k.chord),
            new: old.now,
        });
    }
    Some(act_on(st, scope, old.action, k, ctx))
}

/// The action of a key of the scope that has the keyboard, with no layer and no field
/// open: a key-down ([`run_key`]), or the key of a row of the `.` list ([`dot::enter`]).
/// Phase 0 seams (docs/design/enterprise/PLAN.md): the enterprise actions whose owning
/// track has not landed say so and do nothing. Each track removes its name here.
pub(super) fn coming(st: &mut UiState, a: &StageAction) -> bool {
    // Every enterprise track has landed: nothing is pending.
    let pending: [&StageAction; 0] = [];
    if !pending.contains(&a) {
        return false;
    }
    st.toast = Some(crate::Toast::warn(format!(
        "{}: coming in this branch",
        a.label
    )));
    true
}

/// `send F1 to the terminal` (A2): F1 is Neil's in a terminal (it opens the sheet), so a
/// program that wants F1 (htop, mc) gets it by name. The bytes are what the terminal sends
/// for F1 ([`crate::termkeys::F1`]), to the terminal the pane shows; with none it says so.
pub(super) fn send_f1(st: &mut UiState) -> Vec<Cmd> {
    let id = match (&st.mode, st.stage_vm.pane()) {
        (Mode::Terminal { id }, _) => Some(id.clone()),
        (_, Some(p)) if p.term => match &p.object {
            ObjectRef::Session(id) => Some(id.clone()),
            _ => None,
        },
        _ => None,
    };
    let Some(id) = id else {
        st.toast = Some(crate::Toast::warn("No terminal is shown in this pane"));
        return vec![];
    };
    st.stage_vm.layer = None;
    vec![Cmd::SendKeys {
        id,
        bytes: crate::termkeys::F1.to_vec(),
    }]
}

fn act_on(
    st: &mut UiState,
    scope: Scope,
    action: &'static StageAction,
    k: &Press,
    ctx: &ReduceCtx,
) -> Vec<Cmd> {
    // §11: inside the cancel window `Esc` cancels and `Enter` sends now.
    let first_key = (st.stage_vm.pane()).is_some_and(|p| p.input.prev != PrevEvent::Text);
    if let Some(out) = send_delay::key(st, action, first_key, ctx) {
        return out;
    }
    if *action == act::SEND_F1 {
        return send_f1(st);
    }
    if coming(st, action) {
        return vec![];
    }
    if *action == act::NEXT_ITEM {
        // §6.5 rule 3: `Down` on a handled item goes back to the queue; it skips nothing.
        if st.stage_vm.pane().is_none_or(|p| p.handled.is_none()) {
            skip(st);
        }
        next(st);
    } else if *action == act::BACK {
        // `Esc` clears a selection first; with none it goes back (§6.2).
        if k.sel.is_none() {
            esc(st, ctx);
        }
    } else if *action == act::FILTERS_OFF {
        return profile::filters_off(st);
    } else if *action == act::UNDO {
        return recover::undo(st, ctx);
    } else if *action == act::CHECK_NOW {
        // `r` (§11): one check by the limiter, else the notice. Nothing is read here.
        return handoff::check(st, true, k.now_ms);
    } else if let Some(lens) = LensId::of_action(action) {
        open(st, ObjectRef::Lens(lens));
    } else if term_find::key(st, action, ctx) {
        // B53: the scrollback and the history search of the session's terminal.
    } else if pr_pane::on_find(st, action) {
        // §6.3: `/` on a pull request is the search of its diff view.
    } else if let Some(layer) = Layer::opened_by(action) {
        if layer == Layer::Help {
            // From a terminal the sheet has the keyboard: typing never reaches the program
            // under it (I11); the pane keeps showing it, `send F1 to the terminal` finds it.
            leave_terminal(st);
            // F1 opens the Do tab, `?` the keys.
            st.help_page = if *action == act::HELP_DO {
                layers::DO_PAGE
            } else {
                0
            };
        }
        st.stage_vm.layer = Some(layer);
    } else if *action == act::NEW_SESSION {
        open_dialog(st, Dialog::NewSession);
    } else if *action == act::THEME {
        // `Ctrl+T` (§12.1): the theme is the app's state; the window draws it, the prefs keep
        // it (16.8: the stage had no route, the key did nothing).
        st.light_theme = !st.light_theme;
    } else if *action == act::LEAVE_TERMINAL {
        // §12.2: `Ctrl+Shift+T` gives the keyboard back to Neil. The pane stays.
        leave_terminal(st);
    } else if visit::key(st, action, k, ctx) {
        // §8.3: `Ctrl+Shift+L` the same item as a full pane, `Esc` back to the terminal.
    } else if let Some(item) = strip::look(st, action, k.now_ms) {
        // §12.2: `Ctrl+Shift+L` looks at the strip's item (a visit, §8.3).
        visit::look(st, &item, ctx, k.now_ms);
    } else if strip::key(st, action, k.now_ms) {
        // §12.2: `Ctrl+Shift+N` puts the strip's item off; both chords drop in the hold.
    } else if panes::key(st, action, ctx) {
        // §8: split, close, the next pane, the related object beside.
    } else if *action == act::REFRESH
        && matches!(
            lens::lens_in_focus(st),
            Some(LensId::Sessions | LensId::Queue)
        )
    {
        // §12.4, §17 row 30: `r` in a list lens checks the sources now (one limiter, I20).
        return handoff::check(st, true, k.now_ms);
    } else if let Some(out) = lens::key(st, scope, action, ctx) {
        // §12.4: the rows, the marks and the acts of a lens.
        return out;
    } else {
        return answer::on_pane(st, scope, action, k, ctx);
    }
    vec![]
}

/// `Esc`: back one layer (§12.1). The layers of a pane first (a confirm, the lock), then
/// the way back. A drawn selection and an open [`Layer`] are closed before this.
fn esc(st: &mut UiState, ctx: &ReduceCtx) {
    if let Some(p) = st.stage_vm.pane_mut() {
        let i = &mut p.input;
        if i.confirm.take().is_some() || i.locked.take().is_some() || i.note.take().is_some() {
            return;
        }
        // The why view is a layer of the pane too.
        if std::mem::take(&mut i.why) {
            return;
        }
    }
    // §6.3: the diff view of a pull request goes back to its evidence first.
    if pr_pane::peel(st) {
        return;
    }
    // §9.5: a hub view in a lens peels its own layer (a picker, a prompt) first.
    if hub_lens::peel(st, ctx) || wf_lens::peel(st) || named_lens::peel(st) {
        return;
    }
    // §9.4: `Esc` in a lens with marks clears the marks.
    if lens::clear_marks(st) {
        return;
    }
    let from = st.stage_vm.pane().map(|p| p.object.clone());
    // §6.5 rule 3: the way back to an answered item shows it in the handled state.
    if back(st, ctx) {
        recover::mark_handled(st, ctx);
        // §9.1: a lens that comes back keeps its selection only for the row it opened.
        if let Some(l) = lens::lens_in_focus(st) {
            lens::reopened(st, l, from.as_ref());
        }
    }
}

/// A key while a [`Layer`] has the keyboard (a dialog reads its own keys first,
/// [`commit::dialog_key`]). Phase 5 models a layer as open or closed:
/// `Esc` closes it, the chord that opened it closes it, another layer's chord and a lens
/// chord replace it. The menu reads its keys itself ([`menu::key`]). The `.` list has its
/// rows ([`dot`]): `Up` `Down` choose, `Enter`
/// presses the key of a chosen row. Every other key is used up: text for its field, a row
/// move, an `Enter` on a row that phase 10 gives a meaning. Nothing here answers (I1).
fn layer_key(
    st: &mut UiState,
    scope: Scope,
    action: Option<&'static StageAction>,
    k: &Press,
    ctx: &ReduceCtx,
) -> Vec<Cmd> {
    let Some(layer) = st.stage_vm.layer else {
        return vec![];
    };
    // The menu has a field, a list and its own closers (§9.6).
    if layer == Layer::Menu {
        return menu::key(st, action, k, ctx);
    }
    // The group picker and the title field of an own group are modal (B49).
    if matches!(layer, Layer::GroupPick | Layer::GroupName) {
        return own_groups::layer_key(st, layer, action, k);
    }
    // The text field over the stage is modal too (B53).
    if layer == Layer::Text {
        return text_field::layer_key(st, action, k);
    }
    // `/` over a session's terminal: the search of its history (B53).
    if layer == Layer::Find && term_find::find_key(st, action, k, ctx) {
        return vec![];
    }
    // `/` in a lens: the filter field of the lens reads its keys.
    if layer == Layer::Find && lens::filter_key(st, action, k, ctx) {
        return vec![];
    }
    // `/` over a pull request: the search field of its diff view (§6.3).
    if layer == Layer::Find && pr_pane::find_key(st, action, k) {
        return vec![];
    }
    // `,` in the sheet is the menu, as its hint says (find a name there).
    if layer == Layer::Help && k.chord.key == "," && !(k.chord.ctrl || k.chord.alt || k.chord.meta)
    {
        if !k.repeat {
            st.stage_vm.layer = Some(Layer::Menu);
        }
        return vec![];
    }
    // `Tab` in the sheet: How do I → Keys → What can I do (its own overlay).
    if layer == Layer::Help
        && k.chord.key == "tab"
        && !(k.chord.ctrl || k.chord.alt || k.chord.shift || k.chord.meta)
    {
        if k.repeat {
            return vec![];
        }
        if layers::tab_of(st.help_page) == crate::help::HelpTab::Do {
            st.help_page = 0;
            return vec![];
        }
        st.stage_vm.layer = None;
        return vec![Cmd::OpenCapabilities];
    }
    let Some(action) = action else {
        let plain = !(k.chord.ctrl || k.chord.alt || k.chord.shift);
        if layer == Layer::Help && plain && matches!(k.chord.key.as_str(), "pagedown" | "pageup") {
            // Help pages (B38): view only; the page is clamped where it is drawn.
            st.help_page = layers::page_step(st.help_page, k.chord.key == "pagedown");
        } else if k.repeat {
        } else if layer == Layer::Help && Layer::opened_by_chord(k.chord) == Some(Layer::Help) {
            st.stage_vm.layer = None;
        } else if scope.stray() == Stray::Lock && k.class != PrevEvent::NonText {
            // The `.` list has no field: a text key that is no key of it locks the pane.
            st.stage_vm.layer = None;
            answer::stray(st, scope, k);
        }
        return vec![];
    };
    if k.repeat && !action.repeats() {
        return vec![];
    }
    if *action == act::BACK {
        // `Esc` in the filter field clears the filter and closes the field (§9.1).
        if layer == Layer::Find {
            lens::clear_filter(st);
        }
        st.stage_vm.layer = None;
    } else if layer == Layer::Profile && *action == act::DOT_UP {
        profile::move_row(st, -1);
    } else if layer == Layer::Profile && *action == act::DOT_DOWN {
        profile::move_row(st, 1);
    } else if layer == Layer::Profile && *action == act::DOT_ENTER {
        return profile::choose(st, k.dot_armed);
    } else if *action == act::DOT_UP {
        dot::move_row(st, -1, ctx);
    } else if *action == act::DOT_DOWN {
        dot::move_row(st, 1, ctx);
    } else if *action == act::DOT_ENTER {
        // §12.3: only on a chosen row, only directly after `Up`, `Down` or a click.
        return dot::enter(st, k.dot_armed, k, ctx);
    } else if layer == Layer::Help
        && (*action == act::HELP_DO || *action == act::HELP)
        && (layers::tab_of(st.help_page) == crate::help::HelpTab::Do) != (*action == act::HELP_DO)
    {
        // F1 on the keys tab shows the tasks, `?` on the tasks shows the keys; on its own tab
        // the chord closes the sheet.
        st.help_page = if *action == act::HELP_DO {
            layers::DO_PAGE
        } else {
            0
        };
    } else if let Some(l) = Layer::opened_by(action) {
        st.stage_vm.layer = (l != layer).then_some(l);
    } else if *action == act::NEW_SESSION {
        open_dialog(st, Dialog::NewSession);
    } else if *action == act::THEME {
        // `Ctrl+T` (§12.1): the theme is the app's state; the window draws it, the prefs keep
        // it (16.8: the stage had no route, the key did nothing).
        st.light_theme = !st.light_theme;
    } else if let Some(lens) = LensId::of_action(action) {
        st.stage_vm.layer = None;
        open(st, ObjectRef::Lens(lens));
    }
    vec![]
}

/// An event that is no key still counts for T3 (`prev`) and ends a selection (R1): a
/// click on a row, a click in the terminal (F4).
fn note_event(st: &mut UiState, class: PrevEvent) {
    if let Some(p) = st.stage_vm.pane_mut() {
        p.input.selection = None;
        p.input.prev = class;
    }
}

/// The next act of the person ends the notice (§11). Written only when there is one.
fn end_notice(st: &mut UiState) {
    if st.stage_vm.notice.is_some() {
        st.stage_vm.notice = None;
    }
}

/// A key or a click of the person ends the wait for the focus gain of a hand-off (F2).
fn end_hand_off(st: &mut UiState) {
    if st.stage_vm.handed_off {
        st.stage_vm.handed_off = false;
    }
}

/// The app changed the stage (not an act of the person: the advance on delivery and the
/// advance of a hand-off):
/// the hold of §11 starts (I6). It never ends a hold early, and a hold that a focus gain
/// started keeps restarting on a dropped key. A click, `Down`, `Esc` and an open are the
/// person's acts and start none; the start does not either (see [`event`]).
fn app_changed(st: &mut UiState, now_ms: i64) {
    let vm = &mut st.stage_vm;
    vm.hold_until = Some(
        vm.hold_until
            .map_or(now_ms + HOLD_MS, |t| t.max(now_ms + HOLD_MS)),
    );
}

/// Whether a hold drops the key (§11, F3): every text key, safe keys too, and `Enter`.
/// `Esc`, chords (`Ctrl+Z`, `Ctrl+Enter`, `Alt+…`) and the other keys without text
/// (`Down`, `Tab`, the arrows) are live.
///
/// Readings: `Shift+Enter` is an `Enter` here, in every scope where Neil has the keys, a
/// layer and a field too (F3 says "after every focus gain"). In terminal focus no key is
/// held: §8.1 and §12.2 give every key but the reserved chords to the PTY, the window
/// routes it before the reducer sees it (`termkeys::stage_route`), and the reserved
/// chords are chords, which F3 never holds. The keyboard is there by the person's own
/// act (I11), and the hold changes neither that nor I21. The hold still runs by the
/// clock, so it is on for Neil's keys when the person leaves the terminal inside it; a
/// key the PTY got is not a dropped key and does not restart it.
fn held(chord: &KeyChord, class: PrevEvent) -> bool {
    let enter = chord.key == "enter" && !(chord.ctrl || chord.alt || chord.meta);
    class != PrevEvent::NonText || enter
}

/// A key a hold drops: it does not act and is not queued. For T3 it is a text event
/// unless it is a non-text key (`Enter`); a safe key is a text event here. A hold after a
/// focus gain starts again (F3).
///
/// Reading: like every key it ends a drawn selection (R1), so an `Enter` after the hold
/// never sends a selection from before it.
fn drop_key(st: &mut UiState, class: PrevEvent, now_ms: i64) {
    let vm = &mut st.stage_vm;
    if vm.hold_restarts {
        vm.hold_until = Some(now_ms + HOLD_MS);
    }
    if let Some(p) = vm.pane_mut() {
        p.input.selection = None;
        p.input.prev = match class {
            PrevEvent::NonText => PrevEvent::NonText,
            PrevEvent::Safe | PrevEvent::Text => PrevEvent::Text,
        };
    }
}

/// Puts `object` into the pane in focus (the first pane of an empty stage) as an act of
/// the person: no hold. The stage before goes onto `back`; an empty stage is a step only
/// under a lens.
fn show(st: &mut UiState, object: ObjectRef) {
    let term_focus = leave_terminal(st);
    // The short pane of a visit closes when the stage under it changes ([`visit`]).
    st.stage_vm.inset = None;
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
    let opened = match &object {
        ObjectRef::Lens(l) => Some(*l),
        _ => None,
    };
    let pane = Pane::new(object, vm.kind);
    vm.focus = vm.focus.min(vm.panes.len().saturating_sub(1));
    match vm.pane_mut() {
        Some(p) => *p = pane,
        None => vm.panes.push(pane),
    }
    // §9.1: a lens that is opened starts at its first row.
    if let Some(l) = opened {
        lens::opened(st, l);
    }
}

/// The keyboard comes back to Neil when the pane a terminal is in changes or loses the
/// focus. Returns whether a terminal had it.
fn leave_terminal(st: &mut UiState) -> bool {
    let had = matches!(st.mode, Mode::Terminal { .. });
    if had {
        st.mode = Mode::Normal;
        // The strip notice of a held-back `Ctrl+Enter` is about terminal focus (§12.2).
        st.stage_vm.commit_held = false;
    }
    had
}

#[cfg(test)]
mod notice_tests {
    use super::*;

    fn time(t: i64) -> String {
        format!("t{t}")
    }

    /// The parts say what the one-line text says, in the same order.
    #[test]
    fn the_parts_of_a_notice_are_its_words() {
        let all = [
            Notice::Checked {
                ago_s: 12,
                next_at: 90,
            },
            Notice::TookBack {
                act: ActKind::Snoozed,
                title: "Rotate auth tokens".into(),
            },
            Notice::Sent {
                key: AnswerKey::Yes,
                title: "Migrate cron".into(),
                delivered: true,
            },
            Notice::Opened {
                title: "Rotate auth tokens".into(),
            },
            Notice::NotAttached {
                reason: "no login.".into(),
            },
            Notice::OldKey {
                old: "Ctrl+K".into(),
                new: "menu",
            },
            Notice::DraftKept {
                chord: "Ctrl+,".into(),
            },
            Notice::AllowedHere {
                rules: vec!["Bash(git status)".into(), "Bash(ls)".into()],
            },
            Notice::AllowSet {
                rule: "Bash(git status)".into(),
                accept: true,
            },
            Notice::AllowSet {
                rule: "Bash(git status)".into(),
                accept: false,
            },
            Notice::AllowRefused {
                rule: "Bash(git status)".into(),
                accept: true,
                reason: "program on the deny-list".into(),
            },
        ];
        for n in all {
            let p = n.parts(&time);
            let mut words = vec![p.lead.clone(), p.subject.clone(), p.text.clone()];
            words.extend(p.cap.map(|(c, w)| format!("{c} {w}")));
            let joined = words.join(" ");
            let line = n.text(&time);
            assert_eq!(
                joined.split_whitespace().collect::<Vec<_>>(),
                line.split_whitespace().collect::<Vec<_>>(),
                "{n:?}"
            );
        }
    }

    /// Only the hand-off names a key, and it is `Ctrl+Z` (§7.4).
    #[test]
    fn only_the_hand_off_has_a_key_and_an_accent_word() {
        let p = (Notice::Opened { title: "A".into() }).parts(&time);
        assert_eq!(p.lead, "opened");
        assert_eq!(p.subject, "A");
        assert_eq!(p.text, "on claude.ai · set aside 10 min");
        assert_eq!(p.cap, Some(("Ctrl+Z", "put back")));
        let q = (Notice::TookBack {
            act: ActKind::Opened,
            title: "A".into(),
        })
        .parts(&time);
        assert_eq!(
            (q.lead.as_str(), q.subject.as_str(), q.cap),
            ("put back", "A", None)
        );
        let w = (Notice::OldKey {
            old: "x".into(),
            new: "y",
        })
        .parts(&time);
        assert!(w.lead.is_empty());
    }
}
