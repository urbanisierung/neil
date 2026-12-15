//! Recovery on the stage (stage-spec §6.5, §2.2, §2.3; PLAN task 6.3): Handled, `Ctrl+Z`,
//! the handled state of a pane, and the stage that comes back at the next start.
//!
//! - **Handled** (`StageVm::handled`, `ui.handled`): every act on an item is written by
//!   [`did`], the newest first, at most [`HANDLED_MAX`]: item key, act, time. No text.
//! - **`Ctrl+Z`** ([`undo`]): the newest housekeeping act of `StageVm::undo` is taken
//!   back: the opposite command of the classic path (the overlay edit off,
//!   `Cmd::Unarchive`), an opened item out of the opened state, and the stage as it was
//!   before the act. An answer is no housekeeping act: it writes Handled and leaves the
//!   list alone.
//! - **The handled state** ([`mark_handled`], [`still_handled`]): `Esc` back to an item an
//!   answer or a reply was sent to. Its keys are the registry's `handled_hosted` (`i`, `t`)
//!   or `handled` (none); `Down` takes the next item and marks nothing skipped.
//! - **`ui.last_stage`** ([`LastStage`], [`last_stage`]): what [`super::start`] restores.
//!
//! Readings (the choice that keeps the invariants):
//! - **The queue position** of an item is its rank (§3), made by `queue::build` at a board
//!   read from the overlay, `StageData::opened` and `StageData::skipped`. The reducer never
//!   builds the queue, so `Ctrl+Z` puts back those inputs and nothing else: an item that is
//!   still in the cached queue is at its place at once (no act removes it from the cache or
//!   moves it there; `Down` only marks it), and one that a board read took out comes back
//!   at its rank with the next read. Until then the stage shows it like any session that
//!   is no queue item.
//! - **The stage** comes back as the snapshot of the act. A pane that showed the same
//!   object before `Ctrl+Z` keeps its input state (a lock stays a lock, a draft stays);
//!   any other pane starts like a new one. When the newest step of `back` is that
//!   snapshot (the act's own advance) it is used up; else the stage the person was on
//!   goes onto `back`, so `Esc` leads there.
//! - **`Ctrl+Z` that cannot be done does nothing**: an overlay edit that `overlay.allow`
//!   forbids now is not sent, and the act stays on the list.
//! - **An act that was taken back is no act**: its entry leaves Handled.
//! - **Putting an opened item back** takes the whole hand-off back: the away card has its
//!   `Enter` again. A text stream cannot do that (`Ctrl+Z` is a chord), and each open is
//!   still one `Enter` of the person.
//! - **The handled state ends** when the pane shows another object, and when the session
//!   asks a question that is not the answered one: a new ask is an ask.
//! - **`ui.last_stage` is written on a change**, off the UI thread, by the path that saves
//!   the view preferences: the file holds the last stage when Neil exits, and no write
//!   waits for the exit (a write there would block the UI thread or be lost).
use super::{
    ActKind, HANDLED_MAX, HandledAct, HousekeepingAct, LensId, Notice, ObjectRef, PaneInput,
    StageKind, StageSnapshot, UNDO_MAX, answer,
    queue::{ItemKey, ItemKind},
};
use crate::{Cmd, ReduceCtx, UiState};
use neil_core::SessionId;
use neil_orchestrator::OverlayEdit;

/// `ui.last_stage` (§2.2): stage kind, item on stage, open lens. No text: the item is its
/// key.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct LastStage {
    /// The kind of the stage the item was on (under the lens, when one was open).
    pub kind: StageKind,
    /// The item in the pane in focus; with a lens open, the item the lens covered.
    pub item: Option<ItemKey>,
    pub lens: Option<LensId>,
}

/// The key of a session in Handled and on the undo list: the key of its queue item, else
/// [`answer::ask_key`] (see [`HandledAct`]).
pub fn item_key(st: &UiState, id: &SessionId) -> ItemKey {
    (st.stage.queue.items.iter())
        .find(|i| i.kind.session() && i.key.id == id.as_str())
        .map_or_else(|| answer::ask_key(id), |i| i.key.clone())
}

/// The key of an object that can be a queue item.
pub(super) fn key_of(st: &UiState, o: &ObjectRef) -> Option<ItemKey> {
    Some(match o {
        ObjectRef::Session(id) => item_key(st, id),
        ObjectRef::Pr(id) => ItemKey::new(ItemKind::Pr, id.as_str()),
        ObjectRef::Run(id) => ItemKey::new(ItemKind::Run, id.as_str()),
        ObjectRef::ConfigChange(id) => ItemKey::new(ItemKind::Config, id.as_str()),
        ObjectRef::NeilItem(id) => ItemKey::new(ItemKind::Neil, id.as_str()),
        ObjectRef::Lens(_) => return None,
    })
}

/// The name of a session in a notice: its title as Neil draws it. Never question, option
/// or command text (I10).
pub(super) fn title(st: &UiState, id: &SessionId, ctx: &ReduceCtx) -> String {
    (ctx.view)(id)
        .map(|v| crate::rail::clean_title(&v.title))
        .or_else(|| {
            let q = &st.stage.queue.items;
            (q.iter()
                .find(|i| i.kind.session() && i.key.id == id.as_str()))
            .map(|i| i.title.clone())
        })
        .unwrap_or_else(|| id.to_string())
}

/// The person did `act` on session `id`: one entry of Handled, the newest first. With
/// `before` (the stage before the act) it is a housekeeping act and goes on the undo
/// list too; the oldest goes beyond [`UNDO_MAX`]. `note`: the note before a `Noted` act.
pub(super) fn did(
    st: &mut UiState,
    id: &SessionId,
    act: ActKind,
    before: Option<StageSnapshot>,
    note: Option<String>,
    ctx: &ReduceCtx,
) {
    did_on(st, item_key(st, id), act, before, note, ctx);
}

/// [`did`] on an item by its key: a pull request and a run are no session.
pub(super) fn did_on(
    st: &mut UiState,
    key: ItemKey,
    act: ActKind,
    before: Option<StageSnapshot>,
    note: Option<String>,
    ctx: &ReduceCtx,
) {
    let vm = &mut st.stage_vm;
    let at = ctx.now;
    vm.handled.insert(
        0,
        HandledAct {
            key: key.clone(),
            act,
            at,
        },
    );
    vm.handled.truncate(HANDLED_MAX);
    if let Some(stage) = before {
        vm.undo.push(HousekeepingAct {
            key,
            more: vec![],
            act,
            stage,
            note,
            snoozed_until: None,
        });
        if vm.undo.len() > UNDO_MAX {
            let over = vm.undo.len() - UNDO_MAX;
            vm.undo.drain(..over);
        }
    }
}

/// The command that takes `act` back on one session, as the classic path emits it.
/// `Ok(None)`: the act is taken back inside the reducer. `Err`: not allowed now.
/// One bulk act on the rows of a lens (§6.5 rule 4, §9.4): a line each in Handled, and
/// one entry for `Ctrl+Z` that holds them all.
pub(super) fn did_many(
    st: &mut UiState,
    ids: &[SessionId],
    act: ActKind,
    before: StageSnapshot,
    ctx: &ReduceCtx,
) {
    let mut keys: Vec<ItemKey> = ids.iter().map(|id| item_key(st, id)).collect();
    if keys.is_empty() {
        return;
    }
    let vm = &mut st.stage_vm;
    for key in &keys {
        let (key, at) = (key.clone(), ctx.now);
        vm.handled.insert(0, HandledAct { key, act, at });
    }
    vm.handled.truncate(HANDLED_MAX);
    let key = keys.remove(0);
    vm.undo.push(HousekeepingAct {
        key,
        more: keys,
        act,
        stage: before,
        note: None,
        snoozed_until: None,
    });
    if vm.undo.len() > UNDO_MAX {
        let over = vm.undo.len() - UNDO_MAX;
        vm.undo.drain(..over);
    }
}

fn opposite(a: &HousekeepingAct, id: &SessionId, ctx: &ReduceCtx) -> Result<Option<Cmd>, ()> {
    let (act, note) = (a.act, &a.note);
    // A snooze that ran before the act runs again for what is left of it.
    let left = (a.snoozed_until)
        .map(|t| t - ctx.now)
        .filter(|s| *s > 0)
        .and_then(|s| u32::try_from(s).ok())
        .map(|s| s.min(OverlayEdit::MAX_SNOOZE_SECS));
    let edit = match act {
        ActKind::Snoozed => OverlayEdit::Snooze(left),
        ActKind::Pinned => OverlayEdit::Pin(false),
        ActKind::Muted => OverlayEdit::Mute(false),
        ActKind::Noted => OverlayEdit::Note(note.clone()),
        ActKind::Archived => return Ok(Some(Cmd::Unarchive(id.clone()))),
        // A started session is no housekeeping act: it is never on the undo list.
        // A closed pane comes back with the stage; nothing left Neil.
        ActKind::Opened
        | ActKind::Answered(_)
        | ActKind::Replied
        | ActKind::Started
        | ActKind::ClosedPane
        | ActKind::Kept
        | ActKind::Discarded => {
            return Ok(None);
        }
    };
    if !ctx.cfg.overlay.allow.iter().any(|a| a == edit.kind()) {
        return Err(());
    }
    Ok(Some(Cmd::Overlay {
        id: id.clone(),
        edit,
    }))
}

/// `Ctrl+Z` (§6.5 rule 4, §7.4): the newest housekeeping act is taken back: the item (the
/// opposite command), its queue position (module doc) and the stage, with a notice that
/// names the item. One entry is one step, also when it holds several items (a bulk act).
/// Nothing on the list: nothing happens. It is the person's act: no hold follows, and it
/// is live inside one (`super::held`).
pub(super) fn undo(st: &mut UiState, ctx: &ReduceCtx) -> Vec<Cmd> {
    let Some(a) = st.stage_vm.undo.last() else {
        return vec![];
    };
    let ids: Vec<SessionId> = (std::iter::once(&a.key).chain(&a.more))
        .filter(|k| k.kind.session())
        .filter_map(|k| k.id.parse().ok())
        .collect();
    let mut out = vec![];
    for id in &ids {
        match opposite(a, id, ctx) {
            Ok(c) => out.extend(c),
            Err(()) => return vec![],
        }
    }
    // An item that is no session has its overlay in Neil (`item_overlay`): the edit that
    // takes the act back, checked before anything is changed.
    let mut edits = vec![];
    for key in (std::iter::once(&a.key).chain(&a.more)).filter(|k| !k.kind.session()) {
        match super::item_overlay::opposite(a.act, a.snoozed_until, ctx) {
            Ok(e) => edits.extend(e.map(|e| (key.clone(), e))),
            Err(()) => return vec![],
        }
    }
    let Some(a) = st.stage_vm.undo.pop() else {
        return vec![];
    };
    for (key, edit) in edits {
        st.stage.items.edit(&key, edit, ctx.now);
        out.push(Cmd::ItemOverlay { key, edit });
    }
    if a.act == ActKind::Kept {
        // A kept config change waits for its decision again (`other_pane::unkeep`).
        out.extend(super::other_pane::unkeep(st));
    }
    if a.act == ActKind::Opened {
        for id in &ids {
            super::handoff::forget(st, id);
            st.stage_vm.sent.remove(&answer::ask_key(id));
        }
    }
    let vm = &mut st.stage_vm;
    for key in std::iter::once(&a.key).chain(&a.more) {
        if let Some(at) = (vm.handled.iter()).position(|h| h.key == *key && h.act == a.act) {
            vm.handled.remove(at);
        }
    }
    let name = if a.act == ActKind::ClosedPane {
        super::panes::closed_title(st, &a.stage, ctx)
    } else {
        (ids.first()).map_or_else(
            || super::item_overlay::title(st, &a.key),
            |id| title(st, id, ctx),
        )
    };
    put_back(st, a.stage, ctx);
    // §8.3: a visit on the item has the keys of its card again.
    for key in std::iter::once(&a.key).chain(&a.more) {
        super::visit::took_back(st, key);
    }
    st.stage_vm.notice = Some(Notice::TookBack {
        act: a.act,
        title: name,
    });
    out
}

/// The stage of `snap` again (module doc, "The stage").
fn put_back(st: &mut UiState, mut snap: StageSnapshot, ctx: &ReduceCtx) {
    let term = matches!(st.mode, crate::Mode::Terminal { .. });
    let now = st.stage_vm.snapshot(term);
    if now == snap {
        return;
    }
    let vm = &mut st.stage_vm;
    if vm.back.last() == Some(&snap) {
        vm.back.pop();
    } else if !vm.panes.is_empty() {
        vm.push_back(now);
    }
    for p in &mut snap.panes {
        let same = vm.panes.iter_mut().find(|q| q.object == p.object);
        p.input = same.map_or_else(PaneInput::default, |q| std::mem::take(&mut q.input));
    }
    super::restore(st, snap, ctx);
}

/// `Esc` went back to a pane (§6.5 rule 3): when the newest act on its session is an
/// answer or a reply, and the session does not ask another question now, the pane is in
/// the handled state.
pub(super) fn mark_handled(st: &mut UiState, ctx: &ReduceCtx) {
    let Some(ObjectRef::Session(id)) = st.stage_vm.pane().map(|p| p.object.clone()) else {
        return;
    };
    let act = (st.stage_vm.handled.iter())
        .find(|h| h.key.kind.session() && h.key.id == id.as_str())
        .filter(|h| matches!(h.act, ActKind::Answered(_) | ActKind::Replied))
        .cloned();
    let handled = act.filter(|_| !asks_anew(st, &id, ctx));
    if let Some(p) = st.stage_vm.panes.get_mut(st.stage_vm.focus)
        && p.handled != handled
    {
        p.handled = handled;
    }
}

/// The session shows a pending question that is not the one an answer was sent to.
fn asks_anew(st: &UiState, id: &SessionId, ctx: &ReduceCtx) -> bool {
    answer::decision(id, ctx).is_some_and(|d| {
        let sent = st.stage_vm.sent.get(&answer::ask_key(id));
        sent.is_none_or(|s| s.ask != answer::ask_id(&d))
    })
}

/// The handled state of the pane in focus ends when its session asks anew (module doc).
/// [`super::event`] calls it after [`answer::forget_left`].
pub(super) fn still_handled(st: &mut UiState, ctx: &ReduceCtx) {
    let Some(p) = st.stage_vm.pane().filter(|p| p.handled.is_some()) else {
        return;
    };
    let over = match &p.object {
        ObjectRef::Session(id) => asks_anew(st, id, ctx),
        _ => true,
    };
    if over && let Some(p) = st.stage_vm.panes.get_mut(st.stage_vm.focus) {
        p.handled = None;
    }
}

/// `ui.last_stage` of the state now. With nothing on the stage it is what the start has
/// not restored yet (`StageVm::last_stage`), so a save before the first board read does
/// not lose it.
pub fn last_stage(st: &UiState) -> Option<LastStage> {
    let vm = &st.stage_vm;
    let Some(p) = vm.stage_pane() else {
        return vm.last_stage.clone();
    };
    Some(match &p.object {
        ObjectRef::Lens(l) => {
            let under = vm.back.last();
            let pane = under.and_then(|s| s.panes.get(s.focus));
            LastStage {
                kind: under.map_or(StageKind::Triage, |s| s.kind),
                item: pane.and_then(|p| key_of(st, &p.object)),
                lens: Some(*l),
            }
        }
        o => LastStage {
            kind: vm.kind,
            item: key_of(st, o),
            lens: None,
        },
    })
}
