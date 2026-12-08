//! The cancel window (stage-spec §11 "Cancel window", `ui.send_delay_s`; §10 T3; PLAN
//! task 15.3).
//!
//! With `ui.send_delay_s` off (0, the default) nothing here runs: `Enter` on a drawn
//! selection sends at once ([`answer`]). With a delay, the `Enter` that would have sent
//! holds the answer instead ([`hold`]): [`Pending`] in `StageVm::pending_send`, no
//! command. The answer then leaves in one of two ways, each with exactly the command of
//! the path without a delay ([`answer::leave`]):
//! - `Enter` again, "send now" ([`key`]);
//! - the time: one [`super::Input::Tick`] at or after [`Pending::due_ms`] ([`tick`]).
//!
//! `Esc` cancels it: no command, ever. The stage does not advance before the delivery
//! (§11): a held answer moves nothing, and a sent one advances as always
//! ([`answer::delivered`]).
//!
//! One timer, off the UI thread: the reducer has none. [`super::next_clock`] names
//! [`Pending::due_ms`], and the app's one stage clock (`gui/app.rs`, `arm_hold`: one
//! sleeping task, the same one that ends a hold) sleeps until then and sends the tick.
//! Nothing polls and nothing is written per frame. The time on the card is
//! [`Pending::at`], written once at the `Enter`; there is no countdown.
//!
//! Readings (the choice that keeps the invariants):
//! - **The guard** is issued at the press or tick that sends, against the screen as it is
//!   then, as on the path without a delay (§10 "the guard is issued per key press against
//!   the live screen"). The `Enter` that starts the window needs a guard too: without one
//!   it is "Not sent" at once, as before. A guard is not kept over the window: it has an
//!   age, and the screen it was issued for may be gone.
//! - **"The app loses the item"** (§11): the pane in focus no longer shows the session, or
//!   the session no longer shows the question the selection was drawn on
//!   ([`answer::ask_id`]), or no guard is given at the send. The queue is not asked: a
//!   session that is out of the queue can be on the stage and answered
//!   ([`answer::ask_key`]). Nothing is sent; when the pane still shows the session its
//!   card says "Not sent" or "Answered elsewhere" (§17 rows 13 and 11).
//! - **The window lives while `Esc` and `Enter` are its keys.** A layer (the menu, help,
//!   the `.` list, find, a dialog), a field, a confirm, the lock and terminal focus take
//!   those two keys; the send is cancelled when one of them opens, and the card says so
//!   ([`CardNote::Cancelled`]). So the line "`Esc` cancel · `Enter` send now" is never
//!   drawn while it is false, and nothing leaves from behind another surface (I1).
//! - **Other keys** (§10): the answer keys are off inside the window (T3), so an answer
//!   key is a stray key: it locks the pane (T5) and, by the rule above, cancels the send.
//!   So does every other stray text key. No second send stacks. A key of the hosted
//!   session that opens nothing (`t`, `w`, `Alt+B`, `[`, `]`, pin) does what it does and
//!   the send stays. A key that moves the stage on (`Down`, snooze, mute, a lens chord, a
//!   click on another row) loses the item.
//! - **Send now is a first key** (T3), like the `Enter` of the away card: after a text
//!   key it locks the pane and cancels. A repeat event never sends (F5). A hold (F3, §11)
//!   drops `Enter` and leaves `Esc` live; the time still sends.
//! - **`{option}` and I10**: the line "Sending 2 · {option} to {title} at 14:02:09" is
//!   the status line of the decision card ([`answer::Card::SendingAt`]), where question
//!   and option text live. The Line, the strip and the notice show none of it: there is
//!   no notice inside the window, and the notice at the send is the one of §6.5 rule 2,
//!   the key and never the option's text.
//! - **In a visit** (§8.3) `Esc` is the visit's "back": it leaves the pane, which loses
//!   the item, so it cancels there too.
use super::{
    AnswerKey, CardNote, ObjectRef, answer,
    keys::{ObjectKind, StageAction, act},
};
use crate::{Cmd, Mode, ReduceCtx, UiState};
use neil_core::SessionId;

/// `ui.send_delay_s` is at most this many seconds. Reading: the spec names no limit; a
/// longer wait is no cancel window, and the prefs file takes enumerated values only.
pub const MAX_DELAY_S: u8 = 60;

/// An answer that waits for its time (§11). It holds the key, never the option's text.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Pending {
    /// The session the answer is for; its item key is [`answer::ask_key`].
    pub id: SessionId,
    /// The question the selection was drawn on ([`answer::ask_id`]).
    pub ask: u64,
    pub key: AnswerKey,
    /// When it leaves, unix seconds: the time the card shows, written once.
    pub at: i64,
    /// The same moment on the reducer's clock (`now_ms`): the one timer sleeps until it.
    pub due_ms: i64,
}

/// `Enter` on a drawn selection that passed the guard, with `ui.send_delay_s` on: the
/// answer is held, nothing leaves. `now` is unix seconds, `now_ms` the reducer's clock.
/// Returns whether it was held; `false`: the delay is off and the caller sends.
pub(super) fn hold(
    st: &mut UiState,
    id: &SessionId,
    ask: u64,
    key: AnswerKey,
    now: i64,
    now_ms: i64,
) -> bool {
    let delay = i64::from(st.stage_vm.send_delay_s.min(MAX_DELAY_S));
    if delay == 0 {
        return false;
    }
    st.stage_vm.pending_send = Some(Pending {
        id: id.clone(),
        ask,
        key,
        at: now.saturating_add(delay),
        due_ms: now_ms.saturating_add(delay * 1000),
    });
    true
}

/// The held answer to `id`, while the session still shows the question it was drawn on.
/// The scope ([`super::scope`]) and the card ([`answer::card`]) read the window through
/// this, so they never show one the screen has already ended.
pub fn waiting<'a>(st: &'a UiState, id: &SessionId, ctx: &ReduceCtx) -> Option<&'a Pending> {
    let p = st.stage_vm.pending_send.as_ref().filter(|p| &p.id == id)?;
    let d = answer::decision(id, ctx)?;
    (answer::ask_id(&d) == p.ask).then_some(p)
}

/// The pane in focus shows `id` with nothing over it: `Esc` and `Enter` are the window's.
fn in_front(st: &UiState, id: &SessionId) -> bool {
    let vm = &st.stage_vm;
    let Some(p) = vm.pane() else { return false };
    let i = &p.input;
    matches!(&p.object, ObjectRef::Session(s) if s == id)
        && !matches!(st.mode, Mode::Terminal { .. })
        && vm.layer.is_none()
        && i.field.is_none()
        && i.confirm.is_none()
        && i.locked.is_none()
}

/// Ends a window that can no longer send (module doc, "the app loses the item" and "the
/// window lives while `Esc` and `Enter` are its keys"). [`super::event`] calls it before
/// and after every event; it emits nothing. The card of a pane that still shows the
/// session says why nothing was sent.
pub(super) fn settle(st: &mut UiState, ctx: &ReduceCtx) {
    let Some(p) = &st.stage_vm.pending_send else {
        return;
    };
    let id = p.id.clone();
    let asks = waiting(st, &id, ctx).is_some();
    if asks && in_front(st, &id) {
        return;
    }
    st.stage_vm.pending_send = None;
    let note = if asks {
        CardNote::Cancelled
    } else if answer::decision(&id, ctx).is_some() {
        CardNote::NotSent
    } else {
        CardNote::AnsweredElsewhere
    };
    say(st, &id, note);
}

/// The card of the pane in focus says `note`, when that pane shows `id`.
fn say(st: &mut UiState, id: &SessionId, note: CardNote) {
    if let Some(p) = st.stage_vm.pane_mut()
        && matches!(&p.object, ObjectRef::Session(s) if s == id)
    {
        p.input.note = Some(note);
    }
}

/// The held answer leaves now: the checks and the command of the path without a delay,
/// with a guard issued now. The question must be the one the selection was drawn on.
fn fire(st: &mut UiState, ctx: &ReduceCtx) -> Vec<Cmd> {
    let Some(p) = st.stage_vm.pending_send.take() else {
        return vec![];
    };
    let kind = super::live_kind(st, &ObjectRef::Session(p.id.clone()), ctx);
    match answer::checked(kind, p.key, &p.id, ctx) {
        Some(c) if c.ask == p.ask => answer::leave(st, &p.id, p.key, c, ctx),
        _ => {
            say(st, &p.id, CardNote::NotSent);
            vec![]
        }
    }
}

/// The clock moved ([`super::Input::Tick`]): a held answer whose time has come leaves.
/// Only the tick sends by time: a key at that moment is still the person's key.
pub(super) fn tick(st: &mut UiState, ctx: &ReduceCtx, now_ms: i64) -> Vec<Cmd> {
    match &st.stage_vm.pending_send {
        Some(p) if now_ms >= p.due_ms => fire(st, ctx),
        _ => vec![],
    }
}

/// A key of the scope inside the window ([`ObjectKind::HostedSending`]). `Some`: the key
/// was the window's and is used up. `first_key`: the event before was no text key (T3).
pub(super) fn key(
    st: &mut UiState,
    action: &StageAction,
    first_key: bool,
    ctx: &ReduceCtx,
) -> Option<Vec<Cmd>> {
    let id = st.stage_vm.pending_send.as_ref()?.id.clone();
    if *action == act::SEND_NOW {
        if first_key {
            return Some(fire(st, ctx));
        }
        // T3: not a first key. The caller locks the pane; the lock ends the window.
        return None;
    }
    // `Esc`: the window's own key, the visit's "back" and the way back all cancel, and
    // do nothing else.
    if [&act::CANCEL_SEND, &act::VISIT_BACK, &act::BACK].contains(&action) {
        st.stage_vm.pending_send = None;
        say(st, &id, CardNote::Cancelled);
        return Some(vec![]);
    }
    None
}

/// The kind of a hosted ask whose answer waits: its answer keys are off (T3).
pub(super) fn kind_of(st: &UiState, id: &SessionId, ctx: &ReduceCtx) -> Option<ObjectKind> {
    waiting(st, id, ctx).map(|_| ObjectKind::HostedSending)
}

/// `14:02:09` in the zone `offset` seconds east of UTC.
pub fn clock(t: i64, offset: i32) -> String {
    let s = (t + i64::from(offset)).rem_euclid(86_400);
    format!("{:02}:{:02}:{:02}", s / 3600, s % 3600 / 60, s % 60)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_clock_has_seconds_and_a_zone() {
        assert_eq!(clock(0, 0), "00:00:00");
        assert_eq!(clock(14 * 3600 + 2 * 60 + 9, 0), "14:02:09");
        assert_eq!(clock(86_400 + 5, 3600), "01:00:05");
        assert_eq!(clock(5, -3600), "23:00:05");
    }

    #[test]
    fn no_delay_holds_nothing() {
        let mut st = UiState::default();
        let id: SessionId = "s1".parse().unwrap();
        assert!(!hold(&mut st, &id, 7, AnswerKey::Yes, 100, 100_000));
        assert_eq!(st.stage_vm.pending_send, None);
        // The delay is capped, and the time is written once, on both clocks.
        st.stage_vm.send_delay_s = 200;
        assert!(hold(&mut st, &id, 7, AnswerKey::Yes, 100, 100_500));
        let p = st.stage_vm.pending_send.clone().unwrap();
        assert_eq!((p.at, p.due_ms), (160, 160_500));
        assert_eq!(super::super::next_clock(&st), Some(160_500));
    }
}
