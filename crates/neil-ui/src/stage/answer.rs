//! The answer path of the stage reducer (stage-spec §6.2, §10, §11; PLAN task 5.3).
//!
//! An answer leaves in one way only (I1, I2): the pane in focus shows a hosted ask, one
//! answer key that was a first key drew a selection (T3), and the very next key is
//! `Enter` ([`enter`]). The guard is issued at that press. Everything else here keeps
//! keys from being an answer: the class of a key ([`class`]), the lock ([`stray`], T5),
//! the confirm (T2), the layers ([`Layer`]) and the items an answer was sent to
//! ([`Sent`], [`forget_left`]).
//!
//! Readings (the choice that keeps the invariants):
//! - **Not sent** clears the selection (§17 row 13, R1): an `Enter` is a key, and a
//!   selection never outlives a key. The card says so until the next selection or `Esc`.
//! - **Answered elsewhere**: `Enter` on a drawn selection whose item no longer asks sends
//!   nothing and says so (§17 row 11); the note stays until `Esc` or until the pane
//!   shows another item.
//! - **A sent item** has no answer keys, so an answer key on it is a stray key and locks
//!   (T5). Its `Enter` does nothing.
//! - **An unbound `[` or `]`** (a pane without facts pages) is a text key that is no key
//!   of the object: it locks (T5), although it is a safe key for T3.
//! - **A digit beyond the options** selects nothing and does not lock: the digit is a key
//!   of the card. It is a text key for T3.
//! - **A repeat event** (F5) never acts, never locks and never closes a confirm (§11: a
//!   confirm needs a new key-down); it ends a selection and counts as its class.
//! - **Help** has no scope of its own in the registry: it reads its chords like the menu
//!   panel (`Scope::Menu`), and every other key is used up.
//!
//! The answer keys `y` `n` `1`–`9` are named in [`answer_key`], the one place outside the
//! registry: the registry binds them to one action (`answer_select`) and cannot say which
//! answer a chord is.
use super::{
    ActKind, Advance, AnswerKey, FieldKind, Notice, ObjectKind, ObjectRef, Pane, Press, PrevEvent,
    Scope, StageAction, Stray, act, commit, handoff, keys, recover, send_delay,
};
use crate::{
    Cmd, KeyChord, ReduceCtx, UiState,
    decision::Decision,
    model::{ClaudeLink, PrLink},
};
use neil_core::SessionId;
use neil_orchestrator::OverlayEdit;
use neil_runner::{Answer, MenuDigit, PtyGuard};
use std::hash::{DefaultHasher, Hash, Hasher};

use super::queue::{ItemKey, ItemKind};

/// The lock card shows what was typed; it keeps at most this many keys (T5).
pub const LOCK_KEYS: usize = 32;
/// `Shift+Down` snoozes for this long (§12.3).
const SNOOZE_SECS: u32 = 3600;

/// What the decision card says after an `Enter` that sent nothing.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum CardNote {
    /// §17 row 13: no guard at the press, or the selection is no option of the question
    /// on the screen. Nothing left. The stage does not advance (§11).
    NotSent,
    /// §17 row 11: the item no longer asks. Nothing left.
    AnsweredElsewhere,
    /// §11: the cancel window was ended by `Esc`, or by a surface that took its keys
    /// ([`super::send_delay`]). Nothing left.
    Cancelled,
    /// §17 row 16: `Shift+A` on a pull request that fails the gate; the reason is the
    /// pane's ([`super::pr_pane::PrView::refused`]). Nothing was sent.
    ApproveRefused,
    /// `Shift+M` on a pull request that fails the gate of auto-merge.
    AutoMergeRefused,
}

/// A layer that takes the keyboard (§9): while one is open, no key answers (I1). Phase 5
/// knows a layer as open or closed; its content comes with phases 6, 9 (the menu,
/// [`super::menu`]) and 10.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Layer {
    /// `?`, `F1`.
    Help,
    /// `,`, `Ctrl+P`, `Ctrl+Shift+Space`: the panel with the find field (§9.6).
    Menu,
    /// `/`: find inside the pane, the filter of a lens.
    Find,
    /// `.`: the list of all actions.
    DotList,
    /// `Shift+P`: the list of profiles (§9.7, task 9.5).
    Profile,
    /// A dialog (§9.7), opened by [`super::open_dialog`].
    Dialog(Dialog),
    /// `Shift+G` in the Sessions lens: the group picker ([`super::own_groups`]).
    GroupPick,
    /// `Ctrl+N`, `F2`, "new group…": the title field of an own group
    /// ([`super::own_groups`]).
    GroupName,
    /// A field of Neil's own text over the stage: a value of the Settings form, a diary
    /// prompt, a note ([`super::text_field`], B53).
    Text,
}

/// The dialogs whose content leaves Neil (§9.7, §10): committed by `Ctrl+Enter` only.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Dialog {
    /// `Ctrl+K`.
    NewSession,
    ResumeSession,
    RunWorkflow,
    /// Edit config with Claude….
    EditConfig,
    /// Post to anu… (B53): the first `Ctrl+Enter` asks for the preview, the second posts
    /// the text it showed ([`super::anu`]).
    AnuPost,
}

impl Dialog {
    pub const ALL: [Dialog; 5] = [
        Dialog::NewSession,
        Dialog::ResumeSession,
        Dialog::RunWorkflow,
        Dialog::EditConfig,
        Dialog::AnuPost,
    ];
}

impl Layer {
    /// The registry scope that reads the keys of the layer.
    pub fn scope(self) -> Scope {
        match self {
            Layer::Help => Scope::Menu,
            Layer::Menu => Scope::FindField,
            Layer::Find => Scope::Field(FieldKind::Filter),
            Layer::DotList | Layer::Profile | Layer::GroupPick => Scope::DotList,
            // A title is Neil's own: the keys of the note field, `Enter` saves.
            Layer::GroupName | Layer::Text => Scope::Field(FieldKind::Note),
            // Reading: the registry has no dialog scope yet (`keys.rs`, "Not in this
            // table yet"). A dialog reads its keys like a field whose content leaves
            // Neil: `Enter` stays inside, `Ctrl+Enter` commits, `Esc` closes.
            Layer::Dialog(_) => Scope::Field(FieldKind::Reply),
        }
    }

    /// The layer an action opens.
    pub fn opened_by(a: &StageAction) -> Option<Layer> {
        [
            (&act::HELP, Layer::Help),
            // Phase 0 seam: F1 opens help until track A adds the Do tab.
            (&act::HELP_DO, Layer::Help),
            (&act::MENU, Layer::Menu),
            (&act::FIND_IN_PANE, Layer::Find),
            (&act::FILTER, Layer::Find),
            (&act::ALL_ACTIONS, Layer::DotList),
            (&act::PROFILE, Layer::Profile),
        ]
        .into_iter()
        .find_map(|(l, layer)| (l == a).then_some(layer))
    }

    /// The layer a chord opens where no layer and no object has the keyboard.
    pub(super) fn opened_by_chord(c: &KeyChord) -> Option<Layer> {
        Scope::Normal.resolve(c).and_then(Layer::opened_by)
    }
}

/// An item an answer was sent to, or an away card whose page was opened (T3).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Sent {
    /// The question it was sent to ([`ask_id`]); `0` for an away card.
    pub ask: u64,
    /// The backend reported the delivery (§11). An away card has no delivery: true.
    pub delivered: bool,
    /// The answer that was sent, for Handled and the notice at the delivery; `None` for a
    /// reply and an away card. The key, never the option's text.
    pub key: Option<AnswerKey>,
}

/// The key of a session's ask in `StageVm::sent`. It does not come from the queue: a
/// session that is out of the queue (snoozed, muted) can be on the stage and answered.
pub fn ask_key(id: &SessionId) -> ItemKey {
    ItemKey::new(ItemKind::Ask, id.as_str())
}

/// The pending question of a hosted session, from its live screen. `None`: not hosted
/// here, no question, or one that cannot be answered now.
pub fn decision(id: &SessionId, ctx: &ReduceCtx) -> Option<Decision> {
    ((ctx.has_decision)(id))
        .then(|| (ctx.screen)(id))
        .flatten()
        .and_then(|s| crate::decision::extract(&s))
        .filter(|d| d.pending)
}

/// Which question this is, to tell it from the next one of the same session. In memory
/// only; never `0`.
pub(super) fn ask_id(d: &Decision) -> u64 {
    let mut h = DefaultHasher::new();
    d.question.hash(&mut h);
    for o in &d.options {
        (o.number, &o.label).hash(&mut h);
    }
    h.finish() | 1
}

/// "Until the item leaves" (T3), for the session in the pane in focus (the only place
/// `sent` is read for keys): the entry goes when the delivery was reported and
/// - a hosted session shows no pending question, or another question; or
/// - a session without a screen here is no ask of the queue and shows no decision.
///
/// Before the delivery nothing forgets the entry but [`not_delivered`]. What cannot be
/// read keeps the entry: the answer keys stay off.
pub(super) fn forget_left(st: &mut UiState, ctx: &ReduceCtx) {
    // §8.3: in a visit a sent item stays sent; a late key reaches nothing.
    let Some(p) = st.stage_vm.pane().filter(|p| !p.visit) else {
        return;
    };
    let ObjectRef::Session(id) = &p.object else {
        return;
    };
    let key = ask_key(id);
    let Some(sent) = st.stage_vm.sent.get(&key) else {
        return;
    };
    if !sent.delivered {
        return;
    }
    let stays = match (decision(id, ctx), (ctx.screen)(id)) {
        (Some(d), _) => ask_id(&d) == sent.ask,
        (None, Some(_)) => false,
        (None, None) => st.stage.queue.items.iter().any(|i| i.key == key) || (ctx.has_decision)(id),
    };
    if !stays {
        st.stage_vm.sent.remove(&key);
    }
}

/// The backend delivered the answer to `id` (§11). `ui.advance = auto`: the next queue
/// item comes into the pane that shows the answered one, when that pane has the focus;
/// the answered item goes onto `back` (§6.5 rule 1). `key` and `off`: nothing moves.
/// Returns whether the app changed the stage (the hold of §11 follows, task 5.4).
///
/// A delivery of nothing that was sent, and a second report, move nothing.
///
/// The delivery is the moment the answer is an act (task 6.3): it goes into Handled, and
/// the notice says `delivered` (§6.5 rule 2), in every [`Advance`] mode.
pub(super) fn delivered(st: &mut UiState, id: &SessionId, ctx: &ReduceCtx) -> bool {
    let Some(sent) = st.stage_vm.sent.get_mut(&ask_key(id)) else {
        return false;
    };
    if sent.delivered {
        return false;
    }
    sent.delivered = true;
    let report = *sent;
    super::visit::report(st, id, true, Some(report));
    let Some(sent) = st.stage_vm.sent.get(&ask_key(id)) else {
        return false;
    };
    if let Some(key) = sent.key {
        recover::did(st, id, ActKind::Answered(key), None, None, ctx);
        st.stage_vm.notice = Some(Notice::Sent {
            key,
            title: recover::title(st, id, ctx),
            delivered: true,
        });
    }
    let vm = &st.stage_vm;
    let on_stage =
        (vm.pane()).is_some_and(|p| matches!(&p.object, ObjectRef::Session(s) if s == id));
    vm.advance == Advance::Auto && on_stage && super::visit::advance(st)
}

/// The backend reports that the answer to `id` was not delivered (the screen changed
/// between the press and the write): the item takes an answer again and its card says
/// "Not sent". No advance (§11). The app calls it; no key does.
pub fn not_delivered(st: &mut UiState, id: &SessionId) {
    if st.stage_vm.sent.remove(&ask_key(id)).is_none() {
        return;
    }
    super::visit::report(st, id, false, None);
    let shows = |p: &&mut Pane| matches!(&p.object, ObjectRef::Session(s) if s == id);
    let vm = &mut st.stage_vm;
    if let Some(p) = vm.inset.iter_mut().chain(vm.panes.iter_mut()).find(shows) {
        p.input.selection = None;
        p.input.note = Some(CardNote::NotSent);
    }
}

/// The class of a key for T3 (§1). A text key types a character with no `Ctrl`, `Alt` or
/// `Cmd` held; `typed` (what the window system made of the key) counts too, so a key
/// with an unknown name that types is a text key. Safe keys: `[` `]` `,` `.` `/` `?`
/// everywhere, `j` `k` `h` `l` `Space` in a lens.
pub fn class(scope: Scope, chord: &KeyChord, typed: Option<&str>) -> PrevEvent {
    let chorded = chord.ctrl || chord.alt || chord.meta;
    let types = typed.is_some_and(|t| t.chars().any(|c| !c.is_control()));
    if chorded || !(keys::is_text_key(chord) || types) {
        return PrevEvent::NonText;
    }
    let key = chord.key.as_str();
    let lens = scope.is_lens() && !chord.shift && ["j", "k", "h", "l", " "].contains(&key);
    if lens || ["[", "]", ",", ".", "/", "?"].contains(&key) {
        PrevEvent::Safe
    } else {
        PrevEvent::Text
    }
}

/// T5: the pane is locked. The selection is gone (the key ended it), and `typed` is the
/// first of the keys the lock card shows.
fn lock(p: &mut Pane, typed: &KeyChord) {
    p.input.selection = None;
    p.input.locked = Some(vec![typed.clone()]);
}

/// A key the scope does not bind ([`keys::Stray`]).
/// - On an object or in a lens: a text key locks the pane (T5); a key without text does
///   nothing, but `Enter` on a drawn selection whose item no longer asks says "answered
///   elsewhere".
/// - In a confirm: the key closes it and is used up (T2).
/// - In a locked pane: a text key is added to what the lock card shows.
/// - In a field: the key edits the draft ([`commit::field_key`]), it never comes here.
///   In terminal focus: nothing here; the key is the PTY's (`termkeys::stage_route`).
pub(super) fn stray(st: &mut UiState, scope: Scope, k: &Press) {
    let Some(p) = st.stage_vm.pane_mut() else {
        return;
    };
    // F5: a repeat event is no key-down.
    if k.repeat {
        return;
    }
    let text = k.class != PrevEvent::NonText;
    match scope.stray() {
        Stray::CloseAndConsume => p.input.confirm = None,
        Stray::Nothing => {
            if let Some(typed) = p
                .input
                .locked
                .as_mut()
                .filter(|t| text && t.len() < LOCK_KEYS)
            {
                typed.push(k.chord.clone());
            }
        }
        Stray::Lock if text => lock(p, k.chord),
        Stray::Lock => {
            if k.sel.is_some() && is_answer_enter(k.chord) {
                p.input.note = Some(CardNote::AnsweredElsewhere);
            }
        }
        Stray::Text | Stray::Pty => {}
    }
}

/// The chord that sends a selection on a hosted ask, by the registry.
fn is_answer_enter(c: &KeyChord) -> bool {
    Scope::Object(ObjectKind::HostedAskYesNo).resolve(c) == Some(&act::ANSWER_ENTER)
}

/// A key the scope binds to the object, the lens or the confirm in focus.
pub(super) fn on_pane(
    st: &mut UiState,
    scope: Scope,
    action: &'static StageAction,
    k: &Press,
    ctx: &ReduceCtx,
) -> Vec<Cmd> {
    let is = |a: &StageAction| action == a;
    if is(&act::CONFIRM_ACCEPT) {
        // T1: the only key that accepts a confirm.
        return commit::accept(st, ctx);
    }
    // §6.3: the keys of a pull request pane (approve, auto-merge, the diff, paging, open).
    if let Some(out) = super::pr_pane::key(st, action, k) {
        return out;
    }
    // §6.1: the keys of a run, a config change and a Neil item.
    if let Some(out) = super::other_pane::key(st, action, k, ctx) {
        return out;
    }
    let Some(p) = st.stage_vm.pane_mut() else {
        return vec![];
    };
    // T3: the event before this key was a non-text key or a safe key.
    let first_key = p.input.prev != PrevEvent::Text;
    let kind = scope.object_kind();
    let session = match &p.object {
        ObjectRef::Session(id) => Some(id.clone()),
        _ => None,
    };
    if is(&act::FACTS_COLUMN) {
        p.facts = !p.facts;
    } else if is(&act::TERMINAL_VIEW) {
        // `t` shows the terminal in the pane, and the blocks again (§8.1). Keys stay
        // with Neil.
        p.term = !p.term;
    } else if is(&act::FACTS_PREV) {
        p.facts_page = p.facts_page.saturating_sub(1);
    } else if is(&act::FACTS_NEXT) {
        p.facts_page = p.facts_page.saturating_add(1);
    } else if is(&act::PAGE_UP) {
        p.evidence_page = p.evidence_page.saturating_sub(1);
    } else if is(&act::PAGE_DOWN) {
        p.evidence_page = p.evidence_page.saturating_add(1);
    }
    if is(&act::WHY) {
        // `w` shows and hides the why view (`dot::why`). Nothing leaves.
        p.input.why = !p.input.why;
    } else if is(&act::START_SESSION_ON) {
        // `f` on a pull request, a run or a failed watched session only opens its field.
        commit::open_start(st, ctx);
        return vec![];
    }
    let (Some(kind), Some(id)) = (kind, session) else {
        // §12.3 "Any queue item": snooze, pin, mute of an item that is no session.
        return super::item_overlay::on_stage(st, action, ctx);
    };
    if is(&act::FACTS_COLUMN) && ((ctx.guard)(&id).is_some() || st.shells.has(&id)) {
        // The pane of a terminal changed its width by the person's key (§8, I14).
        super::ask_grid(st, &id);
    } else if is(&act::TYPE_IN_IT) {
        // `Alt+Enter` gives the keyboard to the session's terminal (§8.1, T4).
        super::give_terminal(st, ctx);
    } else if is(&act::ANSWER_SELECT) {
        if !first_key {
            lock(p, k.chord);
        } else if let Some(key) = answer_key(kind, k.chord, &id, ctx) {
            // I5: a digit, like `y` and `n`, only selects.
            p.input.selection = Some(key);
            p.input.note = None;
        }
    } else if is(&act::ANSWER_ENTER) {
        return enter(st, kind, &id, k, ctx);
    } else if is(&act::SEND_NOW) {
        // §11, T3: "send now" that is no first key ([`send_delay::key`] took a first
        // one). The lock ends the cancel window; nothing leaves.
        lock(p, k.chord);
    } else if is(&act::AWAY_OPEN) {
        if !first_key {
            lock(p, k.chord);
        } else {
            return open_claude(st, &id, Some(k.now_ms), ctx);
        }
    } else if is(&act::OPEN_CLAUDE) {
        // `Alt+Enter` does the same act as the away card's `Enter` (§7.2); a chord is
        // not held to T3.
        let card = (kind == ObjectKind::WatchedAsk).then_some(k.now_ms);
        return open_claude(st, &id, card, ctx);
    } else if is(&act::OPEN_ELSEWHERE) {
        return open_pr(st, &id, ctx);
    } else if let Some(out) = commit::shell_key(st, action, k.chord, &id, ctx) {
        // §10 "Shell tabs": `Alt+T` and `Alt+X`, by chord only.
        return out;
    } else if commit::ask(st, action, &id, ctx) {
        // §10: `a` and the `Shift` keys only open their confirm.
    } else if let Some(what) = commit::field_of(action) {
        // §12.5: `i` and `f` follow up… only open their field.
        commit::open_field(st, what);
    } else if is(&act::BROWSER_CHECK) {
        // `b` only opens its field, while browser checks are on.
        commit::open_browser_check(st, &id, ctx);
    } else if is(&act::NOTE) {
        // `e` only opens its field (the note is saved by `Enter`).
        commit::open_note(st, &id, ctx);
    } else {
        let cmds = queue_order(action, &id, ctx);
        // With the edit not allowed (`overlay.allow`) nothing was done and nothing
        // advances.
        let done = [
            (&act::SNOOZE, ActKind::Snoozed),
            (&act::MUTE, ActKind::Muted),
            (&act::PIN, ActKind::Pinned),
        ]
        .into_iter()
        .find_map(|(a, d)| (is(a) && !cmds.is_empty()).then_some(d));
        if let Some(done) = done {
            // A housekeeping act (§6.5 rule 4): `Ctrl+Z` takes it back, with the stage
            // as it is now, to the state the item had. A pin on a pinned item and a
            // mute on a muted one changed nothing: there is nothing to take back, and
            // `Ctrl+Z` must not unpin or unmute. A snooze on a snoozed item goes back to
            // the time it had.
            let o = (ctx.view)(&id).map(|v| v.overlay);
            let was = |f: fn(&neil_board::Overlay) -> bool| o.as_ref().is_some_and(f);
            let changed = match done {
                ActKind::Pinned => !was(|o| o.pinned),
                ActKind::Muted => !was(|o| o.muted),
                _ => true,
            };
            let before = changed.then(|| st.stage_vm.snapshot(false));
            recover::did(st, &id, done, before, None, ctx);
            let until = (o.and_then(|o| o.snooze_until)).filter(|t| *t > ctx.now);
            if done == ActKind::Snoozed
                && let Some(a) = st.stage_vm.undo.last_mut()
            {
                a.snoozed_until = until;
            }
            // §6.5 rule 1: snooze and mute are an advance; pin keeps the item.
            if done != ActKind::Pinned {
                super::visit::put_away(st);
            }
        }
        return cmds;
    }
    vec![]
}

/// The answer a chord selects on this card. A yes / no ask has `y` `n`, a numbered ask
/// its digits, never both; a digit beyond the options of the question on the screen
/// selects nothing.
fn answer_key(
    kind: ObjectKind,
    c: &KeyChord,
    id: &SessionId,
    ctx: &ReduceCtx,
) -> Option<AnswerKey> {
    match (kind, c.key.as_str()) {
        (ObjectKind::HostedAskYesNo, "y") => Some(AnswerKey::Yes),
        (ObjectKind::HostedAskYesNo, "n") => Some(AnswerKey::No),
        (ObjectKind::HostedAskNumbered, d) => {
            let n: u8 = d.parse().ok()?;
            (decision(id, ctx)?.has_option(n)).then_some(AnswerKey::Option(n))
        }
        _ => None,
    }
}

/// An answer that may leave: the bytes, the question it answers ([`ask_id`]) and the
/// guard issued for this press (§10).
pub(super) struct Checked {
    a: Answer,
    pub(super) ask: u64,
    guard: PtyGuard,
}

/// The checks of a send (I2, §10): `sel` is an answer of the question on the screen now,
/// on a card of this kind, and the session gives a guard now. `None`: nothing may leave.
pub(super) fn checked(
    kind: ObjectKind,
    sel: AnswerKey,
    id: &SessionId,
    ctx: &ReduceCtx,
) -> Option<Checked> {
    let ask = decision(id, ctx)?;
    let a = match (kind, sel) {
        (ObjectKind::HostedAskYesNo, AnswerKey::Yes) => Answer::Yes,
        (ObjectKind::HostedAskYesNo, AnswerKey::No) => Answer::No,
        (ObjectKind::HostedAskNumbered, AnswerKey::Option(n)) if ask.has_option(n) => {
            Answer::Option(MenuDigit::new(n)?)
        }
        _ => return None,
    };
    Some(Checked {
        a,
        ask: ask_id(&ask),
        guard: (ctx.guard)(id)?,
    })
}

/// The answer leaves: the one place `Cmd::Answer` is made on the stage. The item then
/// takes no answer until it leaves (T3). The stage does not move: it advances on
/// delivery ([`delivered`]).
pub(super) fn leave(
    st: &mut UiState,
    id: &SessionId,
    sel: AnswerKey,
    c: Checked,
    ctx: &ReduceCtx,
) -> Vec<Cmd> {
    let sent = Sent {
        ask: c.ask,
        delivered: false,
        key: Some(sel),
    };
    st.stage_vm.sent.insert(ask_key(id), sent);
    // §6.5 rule 2: the key, never the option's text (I10).
    st.stage_vm.notice = Some(Notice::Sent {
        key: sel,
        title: recover::title(st, id, ctx),
        delivered: false,
    });
    vec![Cmd::Answer {
        guard: c.guard,
        a: c.a,
    }]
}

/// `Enter` on a hosted ask. It sends only a drawn selection (I2) that is an answer of the
/// question on the screen now, through the guard issued at this press (§10): at once
/// ([`leave`]), or, with `ui.send_delay_s` on, into the cancel window
/// ([`send_delay::hold`]: nothing leaves yet).
fn enter(
    st: &mut UiState,
    kind: ObjectKind,
    id: &SessionId,
    k: &Press,
    ctx: &ReduceCtx,
) -> Vec<Cmd> {
    let Some(sel) = k.sel else {
        return vec![];
    };
    match checked(kind, sel, id, ctx) {
        Some(c) if send_delay::hold(st, id, c.ask, sel, ctx.now, k.now_ms) => vec![],
        Some(c) => leave(st, id, sel, c, ctx),
        None => {
            if let Some(p) = st.stage_vm.pane_mut() {
                p.input.note = Some(CardNote::NotSent);
            }
            vec![]
        }
    }
}

/// The hand-off (§7.4): the session's page on claude.ai opens. Neil's own act takes the
/// focus away, so the next focus gain counts as a non-text event (F2). With `card` (the
/// reducer's clock at the key), the away card's `Enter` is off from now on (T3), and the
/// item is **opened**: set aside in `StageData::opened` (out of the queue at the next
/// board read), in Handled, on the `Ctrl+Z` list with the stage as it is, and named by
/// the notice. With `ui.advance = auto` the stage advances at once and the hold of §11
/// follows; the item comes back after 10 min if it still waits ([`handoff`]).
/// A session whose id makes no valid page address opens the session list of claude.ai
/// (the card's `Enter` always opens a page of claude.ai, never anything else).
pub(super) fn open_claude(
    st: &mut UiState,
    id: &SessionId,
    card: Option<i64>,
    ctx: &ReduceCtx,
) -> Vec<Cmd> {
    let Some(v) = (ctx.view)(id) else {
        return vec![];
    };
    // §7.6: no claude.ai link, no page to open: the key is not bound for it.
    if v.cloud_session_id.is_none() && super::reach::reach(&v, false).watched() {
        return vec![];
    }
    let link = crate::profiles::session_link(&v).unwrap_or_else(ClaudeLink::home);
    st.stage_vm.handed_off = true;
    if let Some(now_ms) = card {
        let sent = Sent {
            ask: 0,
            delivered: true,
            key: None,
        };
        st.stage_vm.sent.insert(ask_key(id), sent);
        let before = st.stage_vm.snapshot(false);
        recover::did(st, id, ActKind::Opened, Some(before), None, ctx);
        handoff::opened(st, id, ctx.now);
        st.stage_vm.notice = Some(Notice::Opened {
            title: recover::title(st, id, ctx),
        });
        // §7.4: the next item comes now, as after a delivery, and the hold follows (I6).
        if st.stage_vm.advance == Advance::Auto && super::visit::advance(st) {
            super::app_changed(st, now_ms);
        }
    }
    vec![Cmd::OpenClaude {
        link,
        profile: crate::profiles::label_of(st, &v.profile),
        by: v.profile,
    }]
}

/// `o` on a hosted session: the page of its pull request. A hand-off for F2.
fn open_pr(st: &mut UiState, id: &SessionId, ctx: &ReduceCtx) -> Vec<Cmd> {
    let link =
        (ctx.view)(id).and_then(|v| v.prs.first().and_then(|p| PrLink::new(&p.repo, p.number)));
    match link {
        Some(l) => {
            st.stage_vm.handed_off = true;
            vec![Cmd::OpenPr(l)]
        }
        None => vec![],
    }
}

/// The queue-order keys of a session on the stage (§12.3): the overlay edit. The advance
/// is the caller's. Any other action: nothing.
pub(super) fn queue_order(action: &StageAction, id: &SessionId, ctx: &ReduceCtx) -> Vec<Cmd> {
    let edit = if *action == act::SNOOZE {
        OverlayEdit::Snooze(Some(SNOOZE_SECS))
    } else if *action == act::PIN {
        OverlayEdit::Pin(true)
    } else if *action == act::MUTE {
        OverlayEdit::Mute(true)
    } else {
        return vec![];
    };
    if !ctx.cfg.overlay.allow.iter().any(|a| a == edit.kind()) {
        return vec![];
    }
    vec![Cmd::Overlay {
        id: id.clone(),
        edit,
    }]
}

/// What the decision card of the pane in focus says in its status line (§6.2, §11, §17).
/// Question and option text live here and on the card only: never in the Line, the strip
/// or a notice (I10).
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Card {
    /// "Nothing selected. Nothing is sent yet."
    Nothing,
    /// A selection is drawn: what `Enter` will send, in full, and to which session.
    WillSend {
        key: AnswerKey,
        /// `y · Yes`, `2 · Dedicated chart palette, 8 hues`.
        what: String,
        /// The session's title.
        to: String,
    },
    /// §11, the cancel window: the answer waits for its time. `Esc` cancel and `Enter`
    /// send now are chips. Answer keys are off.
    SendingAt {
        key: AnswerKey,
        /// As in `WillSend`.
        what: String,
        to: String,
        /// `14:02:09`: the time it leaves, written once.
        at: String,
    },
    /// Sent, not delivered yet. Answer keys are off.
    Sending,
    /// Delivered, and the stage did not move (`ui.advance` is `key` or `off`).
    Sent,
    NotSent,
    AnsweredElsewhere,
    /// The cancel window was ended and nothing left ([`CardNote::Cancelled`]).
    Cancelled,
}

impl Card {
    /// The status line is drawn red (§17 row 13): nothing was delivered.
    pub fn red(&self) -> bool {
        matches!(self, Card::NotSent)
    }

    /// The words of the status line. The key caps (`Enter` send, `Esc` clear) are chips.
    pub fn text(&self) -> String {
        match self {
            Card::Nothing => "Nothing selected. Nothing is sent yet.".into(),
            Card::WillSend { what, to, .. } => format!("Will send {what} to {to}"),
            Card::SendingAt { what, to, at, .. } => format!("Sending {what} to {to} at {at}"),
            Card::Cancelled => "Send cancelled. Nothing was sent.".into(),
            Card::Sending => "sent · not delivered yet".into(),
            Card::Sent => "sent · Down next".into(),
            Card::NotSent => "Not sent — the question on the screen changed while you \
                              answered. Nothing was delivered. Select again."
                .into(),
            Card::AnsweredElsewhere => "Answered elsewhere. Nothing was sent from here.".into(),
        }
    }
}

/// The status line of the decision card in the pane in focus. `None`: the pane shows no
/// session, or a session with no card state (it does not ask and nothing was sent).
pub fn card(st: &UiState, ctx: &ReduceCtx) -> Option<Card> {
    card_of(st, st.stage_vm.pane()?, ctx)
}

/// [`card`] for pane `p`.
pub(super) fn card_of(st: &UiState, p: &Pane, ctx: &ReduceCtx) -> Option<Card> {
    let ObjectRef::Session(id) = &p.object else {
        return None;
    };
    if let Some(note) = p.input.note {
        return Some(match note {
            CardNote::NotSent => Card::NotSent,
            CardNote::AnsweredElsewhere => Card::AnsweredElsewhere,
            CardNote::Cancelled => Card::Cancelled,
            // A pull request pane draws its own refused card; no session card here.
            CardNote::ApproveRefused | CardNote::AutoMergeRefused => return None,
        });
    }
    let key = ask_key(id);
    if let Some(sent) = st.stage_vm.sent.get(&key) {
        return (sent.ask != 0).then_some(if sent.delivered {
            Card::Sent
        } else {
            Card::Sending
        });
    }
    let d = decision(id, ctx)?;
    let held = send_delay::waiting(st, id, ctx);
    let Some(sel) = held.map(|h| h.key).or(p.input.selection) else {
        return Some(Card::Nothing);
    };
    let what = match sel {
        AnswerKey::Yes => "y · Yes".into(),
        AnswerKey::No => "n · No".into(),
        AnswerKey::Option(n) => {
            // The parser's label is the row as drawn, `2. Label`.
            let row = d.options.iter().find(|o| o.number == n);
            let label = row.map_or("", |o| o.label.split_once(". ").map_or(&*o.label, |l| l.1));
            format!("{n} · {label}")
        }
    };
    let title = (st.stage.queue.items.iter())
        .find(|i| i.key == key)
        .map(|i| i.title.clone())
        .or_else(|| (ctx.view)(id).map(|v| crate::rail::clean_title(&v.title)));
    let to = title.unwrap_or_default();
    Some(match held {
        Some(h) => {
            // The window's zone, as for every clock time the stage writes.
            let at = send_delay::clock(h.at, super::cloud_pane::offset(ctx));
            Card::SendingAt {
                key: sel,
                what,
                to,
                at,
            }
        }
        None => Card::WillSend { key: sel, what, to },
    })
}
