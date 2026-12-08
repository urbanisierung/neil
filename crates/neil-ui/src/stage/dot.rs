//! The `.` list and the why view of the object in focus (stage-spec §2.1 key rule, §6,
//! §12.3; PLAN task 6.7). View-models and their keys; nothing here has an outside effect.
//!
//! **The `.` list** ([`rows`], [`note`]) lists the keys of the object with their words. It
//! is made from the registry ([`Scope::object_keys`]) and the key rule of §2.1: a key that
//! cannot act on the object in its state has no row ([`can_act`], the same test the key
//! itself makes). The list ends with one dim line that says why keys are missing.
//!
//! It opens with no row chosen. `Up`, `Down` and a click on a row choose
//! ([`move_row`], [`click`]); `Enter` acts only on a chosen row and only when the event
//! before was one of those three (`StageVm::dot_armed`, which every other event of the
//! person and of the app ends). Then the list closes and the row's key is pressed
//! ([`enter`]): the reducer runs the row's action as if the chord came, so an outside act
//! opens its confirm or its field and nothing more (I8).
//!
//! **The why view** ([`why`], `w`): why the item is in the queue, in words (§6 "The head
//! says why it is here in words"), from the queue as the last board read ranked it (§3).
//! `w` shows and hides it, `Esc` hides it; it is part of the pane's input state and goes
//! when the pane shows another object.
//!
//! Readings (the choice that keeps the invariants):
//! - **No first key in the list.** §12.3: the list "holds no answer key and no `Enter`
//!   send". The away card's `Enter` is gated like an answer key (T3), so it has no row
//!   either; its act is in the list as `Alt+Enter`.
//! - **`Down` next** is a key of every queue item (§12.3, first row) and has a row.
//! - **The last line on a watched object** must not say "live", "tail" or "terminal"
//!   (I19), so the example of §2.1 ("No terminal: this session runs on claude.ai") is
//!   worded "No shell here: this session runs on claude.ai".
//! - **Time is no event**: the clock moving (`Tick`) between `Down` and `Enter` changes
//!   nothing. A focus change, a delivery, a repeat event and a key that a hold drops are
//!   events: after them `Enter` is dropped.
//! - **The marked rows of a lens** (§9.4) have their list in [`lens`]: snooze, pin, mute
//!   the marked rows. A lens with no marks has no rows here.
//! - **The why view holds no text of the session** but its kind, its wait and its place
//!   (I10), and no word of I19.
use super::{
    Confirm, DotRow, Layer, ObjectRef, Press, Scope, StageAction, act, age, answer, commit,
    handoff, lens,
    queue::{ItemKind, QueueItem},
    reach,
};
use crate::{Cmd, ReduceCtx, UiState, shells::TermTab};
use neil_core::SessionId;

/// The scope of the object in the pane in focus, whatever layer is open over it.
fn object_scope(st: &UiState, ctx: &ReduceCtx) -> Option<Scope> {
    let p = st.stage_vm.pane()?;
    let i = &p.input;
    if i.field.is_some() || i.confirm.is_some() || i.locked.is_some() {
        return None;
    }
    Some(super::pane_scope(st, p, ctx)).filter(|s| s.object_kind().is_some())
}

/// Whether the key of `a` can act on object `o` in its state (§2.1 key rule). Each arm is
/// the test the reducer makes when the key comes; an action it does not test acts.
pub(super) fn can_act(st: &UiState, a: &StageAction, o: &ObjectRef, ctx: &ReduceCtx) -> bool {
    let is = |x: &StageAction| a == x;
    if is(&act::START_SESSION_ON) {
        return commit::start_on(st, o, ctx).is_some();
    }
    // §6.1: the keys of a pull request by its row.
    if let Some(r) = super::pr_pane::can_act(st, a, o) {
        return r;
    }
    // §6.1: the keys of a run, a config change and a Neil item.
    if let Some(r) = super::other_pane::can_act(st, a, o) {
        return r;
    }
    let ObjectRef::Session(id) = o else {
        return true;
    };
    let v = (ctx.view)(id);
    let pr = || v.as_ref().is_some_and(|v| !v.prs.is_empty());
    if let Some(c) = commit::confirm_of(a) {
        // The list is drawn by a reader that holds no guard: terminate… has its row while
        // Neil's process for the session has not ended. The key asks for the guard.
        match c {
            Confirm::Terminate => v.as_ref().is_some_and(|v| {
                matches!(v.facts.status.as_str(), "queued" | "spawning" | "running")
            }),
            c => commit::offered(st, &c, id, ctx),
        }
    } else if is(&act::SNOOZE) || is(&act::PIN) || is(&act::MUTE) {
        !answer::queue_order(a, id, ctx).is_empty()
    } else if is(&act::NOTE) {
        ctx.cfg.overlay.allow.iter().any(|k| k == "note")
    } else if is(&act::BROWSER_CHECK) {
        commit::browser_checks_on(ctx)
    } else if is(&act::OPEN_CLAUDE) {
        // §7.6: with no claude.ai link there is no page to open and no key for it.
        v.as_ref().is_some_and(|v| v.cloud_session_id.is_some())
    } else if is(&act::RELATED) {
        related_can_open(o, ctx)
    } else if is(&act::OPEN_ELSEWHERE) {
        pr()
    } else if is(&act::SHELL_CLOSE) {
        let tab = st.stage_vm.pane().map(|p| p.tab);
        matches!(tab, Some(TermTab::Shell(n)) if commit::offered(st, &Confirm::EndShell(n), id, ctx))
    } else {
        true
    }
}

/// Whether `Shift+O` (related beside) acts: the object has a related object (a pull
/// request) and a pane beside can open for it.
///
/// Reading: the panes beside are task 12.2 of PLAN.md (spec §8: `Shift+O` opens the related
/// object in a pane beside); until they exist the key does nothing, so by the key rule
/// (§2.1: a key that cannot act is not drawn and not bound) it is in no action row, no card
/// and no `.` list. Task 12.2 makes [`panes_beside_open`] true; no other change is needed.
pub(super) fn related_can_open(o: &ObjectRef, ctx: &ReduceCtx) -> bool {
    let ObjectRef::Session(id) = o else {
        return false;
    };
    panes_beside_open() && (ctx.view)(id).is_some_and(|v| !v.prs.is_empty())
}

/// Whether a pane beside can open (PLAN 12.2). It cannot yet.
pub(super) const fn panes_beside_open() -> bool {
    false
}

/// A shell-tab row (`Alt+1`–`5`) whose shell does not exist.
pub(super) fn no_such_shell(st: &UiState, row: &DotRow, o: &ObjectRef) -> bool {
    let ObjectRef::Session(id) = o else {
        return false;
    };
    *row.action == act::SHELL_TAB
        && (row.chord.key.parse::<u8>()).is_ok_and(|n| st.shells.get(id, n).is_none())
}

/// [`super::dot_rows`].
pub(super) fn rows(st: &UiState, ctx: &ReduceCtx) -> Vec<DotRow> {
    // §9.4: a lens with marks lists the bulk acts on them.
    if lens::has_marks(st) {
        return lens::dot_rows(st, ctx);
    }
    let (Some(scope), Some(p)) = (object_scope(st, ctx), st.stage_vm.pane()) else {
        return vec![];
    };
    (scope.object_keys().into_iter())
        .filter_map(|b| {
            Some(DotRow {
                chord: b.chord.clone(),
                action: b.action?,
            })
        })
        .filter(|r| !r.action.first_key && can_act(st, r.action, &p.object, ctx))
        .filter(|r| !no_such_shell(st, r, &p.object))
        .collect()
}

/// The dim last line of the `.` list (§2.1): why keys are missing. `None`: the object
/// has all the keys of its kind.
pub fn note(st: &UiState, ctx: &ReduceCtx) -> Option<String> {
    let ObjectRef::Session(id) = &st.stage_vm.pane()?.object else {
        return None;
    };
    let v = (ctx.view)(id)?;
    if reach::reach(&v, false).watched() {
        Some("No shell here: this session runs on claude.ai".into())
    } else if v.prs.is_empty() {
        Some("No pull request yet".into())
    } else {
        None
    }
}

/// The line that says why answer keys are not in the list (§12.3: "it holds no answer key
/// and no `Enter send`"). It is the last line of the list.
pub const NO_ANSWER_KEYS: &str = "Answer keys are not here: press them on the card.";

/// The closing line of the `.` list (task 9.4): the reason of [`note`] when one applies,
/// else [`NO_ANSWER_KEYS`]. Reading: one line, not two, as §2.1 draws the list.
pub fn closing(st: &UiState, ctx: &ReduceCtx) -> String {
    note(st, ctx).unwrap_or_else(|| NO_ANSWER_KEYS.into())
}

/// `Up` (`-1`) and `Down` (`1`) in the list: the first move chooses the first row (`Down`)
/// or the last (`Up`); a move at an end stays there. `Enter` may act next.
pub(super) fn move_row(st: &mut UiState, by: isize, ctx: &ReduceCtx) {
    let n = rows(st, ctx).len();
    if n == 0 {
        return;
    }
    let vm = &mut st.stage_vm;
    let at = match vm.dot_row {
        None if by < 0 => n - 1,
        None => 0,
        Some(i) => i.saturating_add_signed(by).min(n - 1),
    };
    vm.dot_row = Some(at);
    vm.dot_armed = true;
}

/// A click on row `i` of the open list: the row is chosen, the list stays open, `Enter`
/// may act next. Returns whether the list is open and has the row; else the click is a
/// click like any other.
pub(super) fn click(st: &mut UiState, i: usize, ctx: &ReduceCtx) -> bool {
    if st.stage_vm.layer != Some(Layer::DotList) || i >= rows(st, ctx).len() {
        return false;
    }
    st.stage_vm.dot_row = Some(i);
    st.stage_vm.dot_armed = true;
    true
}

/// `Enter` in the list (§12.3). With a row chosen and `armed` (the event before was `Up`,
/// `Down` or a click on a row) the list closes and the row's key is pressed: the action
/// runs in the scope of the object, as the chord would. Else the key is dropped.
pub(super) fn enter(st: &mut UiState, armed: bool, k: &Press, ctx: &ReduceCtx) -> Vec<Cmd> {
    let row = (st.stage_vm.dot_row).and_then(|i| rows(st, ctx).into_iter().nth(i));
    let (true, Some(row)) = (armed, row) else {
        return vec![];
    };
    st.stage_vm.layer = None;
    st.stage_vm.dot_row = None;
    // §9.4: a row of the marked rows is the bulk act; its chord is no key there.
    if lens::has_marks(st) {
        return lens::bulk(st, row.action, ctx);
    }
    let scope = super::scope(st, ctx);
    // The row is a key of the object as it is now, or it is no key.
    if scope.resolve(&row.chord) != Some(row.action) {
        return vec![];
    }
    let press = Press {
        chord: &row.chord,
        typed: None,
        // `Down`, `Up` or a click came before: the row's key is a first key (T3).
        class: k.class,
        repeat: false,
        sel: None,
        now_ms: k.now_ms,
        dot_armed: false,
    };
    super::act_on(st, scope, row.action, &press, ctx)
}

/// The why view of the pane in focus (`w`).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Why {
    /// `here because: ask, waited 19h (asks weigh 4×)`; for an object that is no queue
    /// item, that it is none.
    pub head: String,
    /// More, one fact a line: its place, pinned, skipped, why the wait is a lower bound.
    pub lines: Vec<String>,
}

/// The kind in words, one and many.
fn kind_words(k: ItemKind) -> (&'static str, &'static str) {
    match k {
        ItemKind::Neil => ("Neil item", "Neil items"),
        ItemKind::Ask => ("ask", "asks"),
        ItemKind::Stuck => ("stuck session", "stuck sessions"),
        ItemKind::Pr => ("pull request", "pull requests"),
        ItemKind::Run => ("workflow run", "workflow runs"),
        ItemKind::Config => ("config change", "config changes"),
    }
}

/// The head of a queue item (§6): the oldest of its kind says so, any other says its
/// wait and the weight of its kind (§3).
pub(super) fn head(item: &QueueItem, items: &[QueueItem], now: i64) -> String {
    let (one, many) = kind_words(item.kind);
    let wait = age::wait_text(item.since, now, item.wait_at_least);
    let oldest = (items.iter()).all(|i| i.kind != item.kind || i.since >= item.since);
    if item.kind == ItemKind::Neil {
        "here because: Neil items come first, by age".into()
    } else if oldest && wait.is_empty() {
        format!("here because: oldest {one}")
    } else if oldest {
        format!("here because: oldest {one} ({wait})")
    } else {
        let w = item.kind.weight();
        format!("here because: {one}, waited {wait} ({many} weigh {w}×)")
    }
}

/// Why a session that is no queue item is none.
fn not_queued(st: &UiState, id: &SessionId, ctx: &ReduceCtx) -> Vec<String> {
    let mut out = vec![];
    if st.stage.opened.contains_key(id) {
        out.push("opened on claude.ai · set aside 10 min".into());
    }
    if let Some(v) = (ctx.view)(id) {
        let o = &v.overlay;
        if v.archived {
            out.push("archived".into());
        }
        if o.muted {
            out.push("muted: out until its state changes".into());
        }
        if o.snooze_until.is_some_and(|t| t > ctx.now) {
            out.push("snoozed: out until its time".into());
        }
    }
    if out.is_empty() {
        out.push("it does not wait for you".into());
    }
    out
}

/// The why view of the pane in focus; `None` while it is not shown (`w` shows it). `now`
/// is the age clock of the reader (`ReduceCtx::now`): the text changes with the clock's
/// step, never per frame.
pub fn why(st: &UiState, ctx: &ReduceCtx) -> Option<Why> {
    let p = st.stage_vm.pane().filter(|p| p.input.why)?;
    let items = &st.stage.queue.items;
    let Some(at) = items.iter().position(|i| p.object.is_item(&i.key)) else {
        let lines = match &p.object {
            ObjectRef::Session(id) => not_queued(st, id, ctx),
            _ => vec![],
        };
        return Some(Why {
            head: "not in the queue".into(),
            lines,
        });
    };
    let item = &items[at];
    let mut lines = vec![format!("{} of {} in the queue", at + 1, items.len())];
    if item.pinned {
        lines.push("pinned: before every item that is not pinned".into());
    }
    if item.skipped {
        lines.push("skipped once: after every item that was not skipped".into());
    }
    if item.derived {
        lines.push("stuck by Neil's rule: no event for longer than the stuck limit".into());
    }
    if item.wait_at_least {
        lines.push("the wait counts from the time Neil first saw this state".into());
    }
    if let ObjectRef::Session(id) = &p.object
        && let Some(n) = handoff::head_note(st, id)
    {
        lines.push(n);
    }
    Some(Why {
        head: head(item, items, ctx.now),
        lines,
    })
}
