//! The hand-off and the opened state (stage-spec §7.4, §11, §17 row 19; PLAN task 6.4).
//!
//! `Enter` on the away card, `Alt+Enter` on a watched ask and a click on the card's button
//! open the session's page on claude.ai ([`super::answer::open_claude`]). The item is then
//! **opened**: Neil's own state, three maps of `StageData`, each session in one at most:
//!
//! - `opened` (session → opened at): set aside. While it still asks and for
//!   [`OPENED_SECS`] it is out of the queue and out of the total, and counted as
//!   `[opened] n` (`queue::classify`; the relations of §3.1 hold with it, I16).
//! - `returned` (session → opened at): it still waited 10 min after the open. It is back
//!   in the queue at its rank (nothing here ranks: with no entry in `opened` it is an ask
//!   like any other), with the head note `opened 10m ago · still waits` ([`head_note`]).
//! - `moved` (session → [`Moved`]): a check saw it moving. The item is done; its Activity
//!   has `you opened it on claude.ai · it moved again after 40s` ([`activity`]).
//!
//! [`settle`] moves an entry from one map to the next. It reads the rail's facts of the
//! last board read (what the last check said) and a clock value that the caller passes: no
//! timer, no wall clock, nothing that blocks. It runs in `queue::refresh` (a board read)
//! and at every event of the stage reducer (`Tick` too).
//!
//! The advance: with `ui.advance = auto` the next queue item comes at the hand-off, as
//! after a delivery, and the hold of §11 follows ([`super::answer::open_claude`]).
//!
//! The cloud check on demand ([`check`]): `r` on a watched object and a window focus gain
//! ask the cloud source's own task for one check (`Cmd::CloudCheck`). One limiter,
//! [`CLOUD_CHECK_MS`], holds both (I20). The reducer checks nothing itself.
//!
//! Set aside ([`set_aside`]): the block of the right column of Triage, one row per opened
//! item with what the last check said. View-model data only.
//!
//! Readings (the choice that keeps the invariants):
//! - **"The stage advances after the hold"** (§7.4): the hand-off advances the stage at
//!   once, as an app-driven change, and the one hold of §11 follows on the item that came
//!   (I6; round 6: "each hand-off advances the stage, and the hold follows every
//!   app-driven advance"). So S18 is `Enter`, hold, `Enter`. With `ui.advance` `key` or
//!   `off` nothing moves and no hold starts.
//! - **"A check sees it moving"** is read from the rail's bucket of the last board read:
//!   every bucket but `Needs` and `Stuck`. A session that failed (`Stuck`) is a stuck item
//!   of the queue, not "moving again": its entry goes without a word. A session with no
//!   view is forgotten.
//! - **A moved item that asks again is a new ask**: its `opened` entry went when it moved,
//!   so it is in the queue at once and its away card has `Enter` again.
//! - **"After 40s"** is the time from the open to the session's change as Neil recorded
//!   it (the rail's `since`); when that is not after the open, the time to the check.
//! - **The return asks for a board read** (`Cmd::Refresh`, once): the reducer never builds
//!   the queue, and without a read the cached queue would keep the item out.
//! - **`r` inside the limiter** writes `next check at` as whole unix seconds, rounded
//!   down; the notice is the clock time of the window.
//! - **`r` in a lens** (`refresh / check now`, §12.4) is the lens phase's; only the
//!   object key `check_now` is bound here.
use super::{CLOUD_CHECK_MS, Notice, age::age_text, answer, queue::OPENED_SECS};
use crate::{
    Cmd, UiState,
    rail::{self, Bucket},
};
use neil_board::SessionView;
use neil_core::SessionId;

/// An opened item that a check saw moving (§7.4).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Moved {
    /// Unix seconds of the hand-off.
    pub opened_at: i64,
    /// Seconds from the hand-off to the change.
    pub after_s: i64,
}

impl Moved {
    /// Unix seconds of the change: the time of its Activity row.
    pub fn at(&self) -> i64 {
        self.opened_at + self.after_s
    }

    /// `you opened it on claude.ai · it moved again after 40s`: the text of its Activity
    /// row (§7.4).
    pub fn activity_text(&self) -> String {
        let at = self.opened_at.max(1);
        format!(
            "you opened it on claude.ai · it moved again after {}",
            age_text(at, at + self.after_s)
        )
    }
}

/// What the last check said about one item (§7.4).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Said {
    /// It still asks. `checked`: unix seconds of the last good cloud check, if any.
    StillWaits {
        checked: Option<i64>,
    },
    MovingAgain,
}

/// One row of the block **Set aside**.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct AsideRow {
    pub id: SessionId,
    /// The session's title as Neil draws it. Never question text (I10).
    pub title: String,
    /// Unix seconds of the hand-off.
    pub opened_at: i64,
    pub said: Said,
}

impl AsideRow {
    /// `still waits · checked 12s ago` / `moving again`. `now`: the age clock.
    pub fn said_text(&self, now: i64) -> String {
        match self.said {
            Said::StillWaits { checked: Some(t) } => {
                format!("still waits · checked {} ago", age_text(t, now))
            }
            Said::StillWaits { checked: None } => "still waits".into(),
            Said::MovingAgain => "moving again".into(),
        }
    }
}

/// The rows of **Set aside**, the oldest hand-off first: every item that is set aside and
/// every item that moved again, for [`OPENED_SECS`] after its hand-off. Empty: the block
/// is not drawn. The clock is the age clock (`UiState::stage_clock`); nothing is read.
pub fn set_aside(st: &UiState) -> Vec<AsideRow> {
    let (s, now) = (&st.stage, st.stage_clock);
    let checked = st.source_as_of.cloud;
    let title =
        |id: &SessionId| (st.rail.get(id)).map_or_else(|| id.to_string(), |f| f.title.clone());
    let waits = (s.opened.iter()).map(|(id, at)| (id, *at, Said::StillWaits { checked }));
    let moved = (s.moved.iter()).map(|(id, m)| (id, m.opened_at, Said::MovingAgain));
    let mut rows: Vec<AsideRow> = (waits.chain(moved))
        .filter(|(_, at, _)| now - at < OPENED_SECS)
        .map(|(id, opened_at, said)| AsideRow {
            id: id.clone(),
            title: title(id),
            opened_at,
            said,
        })
        .collect();
    neil_core::sort::by(&mut *rows, |a, b| {
        (a.opened_at, &a.id).cmp(&(b.opened_at, &b.id))
    });
    rows
}

/// What the pane of a watched ask knows of its ask (§17 row 12).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Away {
    /// The pane has not seen the session ask (a lens row, a moving session).
    #[default]
    Unseen,
    /// The session asks, and is an item of the queue.
    Waits,
    /// It asked while on the stage and moves again: someone answered on claude.ai.
    Answered,
}

/// The words of the head note of [`Away::Answered`] (§17 row 12).
pub const ANSWERED_AWAY: &str = "Answered on claude.ai · moving again";

/// Follows the watched asks on the stage (§17 row 12): a pane whose session was an ask of the
/// queue and is now neither an ask, nor stuck, nor set aside by Neil's own hand-off (that has
/// its own words, §7.4) says it was answered on claude.ai. Reads the queue and the rail
/// only; the pane stays where the person is reading.
pub(super) fn track_away(st: &mut UiState) {
    let mut now_state = Vec::new();
    for p in &st.stage_vm.panes {
        let super::ObjectRef::Session(id) = &p.object else {
            continue;
        };
        let was = st.stage_vm.away.get(id).copied().unwrap_or_default();
        let item = st
            .stage
            .queue
            .items
            .iter()
            .find(|q| q.key.id == id.as_str());
        let away = match (item, st.rail.get(id)) {
            (Some(q), _) if q.kind == super::queue::ItemKind::Ask && q.watched => Away::Waits,
            (Some(_), _) => Away::Unseen,
            (None, Some(f))
                if was != Away::Unseen
                    && !f.archived
                    && !st.stage.opened.contains_key(id)
                    && !st.stage.returned.contains_key(id)
                    && !matches!(f.bucket, Bucket::Needs | Bucket::Stuck) =>
            {
                Away::Answered
            }
            (None, _) if st.stage.opened.contains_key(id) => Away::Unseen,
            (None, _) => was,
        };
        if away != was {
            now_state.push((id.clone(), away));
        }
    }
    for (id, away) in now_state {
        st.stage_vm.away.insert(id, away);
    }
}

/// The head note of an item that came back (§7.4, §17 row 19): `opened 10m ago · still
/// waits`. `None`: the session did not come back from a hand-off.
pub fn head_note(st: &UiState, id: &SessionId) -> Option<String> {
    let at = *st.stage.returned.get(id)?;
    Some(format!(
        "opened {} ago · still waits",
        age_text(at, st.stage_clock.max(at))
    ))
}

/// The Activity row of an opened item that moved (§7.4), source `neil`, at
/// [`Moved::at`]: `you opened it on claude.ai · it moved again after 40s`.
pub fn activity(st: &UiState, id: &SessionId) -> Option<String> {
    st.stage.moved.get(id).map(Moved::activity_text)
}

/// The session was opened at `now` (unix s): set aside, and no longer "returned" or
/// "moved" from a hand-off before.
pub(super) fn opened(st: &mut UiState, id: &SessionId, now: i64) {
    forget(st, id);
    st.stage.opened.insert(id.clone(), now);
}

/// `Ctrl+Z` on a hand-off, and a session that is gone: no trace of the hand-off is left.
pub(super) fn forget(st: &mut UiState, id: &SessionId) {
    let s = &mut st.stage;
    s.opened.remove(id);
    s.returned.remove(id);
    s.moved.remove(id);
}

/// The next time (unix s) an opened item comes back by the clock (§7.4): the oldest entry
/// of `opened` plus [`OPENED_SECS`]. [`settle`] at that time takes it out of `opened`.
pub fn next_return(st: &UiState) -> Option<i64> {
    (st.stage.opened.values().min()).map(|at| at.saturating_add(OPENED_SECS))
}

/// Where the entries of `opened` and `returned` stand at `now` (unix s), by what the last
/// board read said (module doc). `view` is asked only for a session the rail has no fact
/// of. Returns whether an item came back into the queue: the cached queue is then out of
/// date (`queue::refresh` rebuilds it; the reducer asks for a board read).
///
/// An item that left the opened state has its away card's `Enter` again (T3: "until the
/// item leaves").
pub fn settle(
    st: &mut UiState,
    view: &dyn Fn(&SessionId) -> Option<SessionView>,
    now: i64,
) -> bool {
    enum Fate {
        Stays,
        Back,
        Moved(i64),
        Gone,
    }
    if st.stage.opened.is_empty() && st.stage.returned.is_empty() {
        return false;
    }
    // The bucket and the time of the last change.
    let state = |id: &SessionId| match st.rail.get(id) {
        Some(f) => (!f.archived).then_some((f.bucket, f.since)),
        None => view(id)
            .filter(|v| !v.archived)
            .map(|v| (rail::bucket(&v, now), v.last_change)),
    };
    let fate = |id: &SessionId, at: i64, back: bool| match state(id) {
        None | Some((Bucket::Stuck, _)) => Fate::Gone,
        Some((Bucket::Needs, _)) if back || now - at < OPENED_SECS => Fate::Stays,
        Some((Bucket::Needs, _)) => Fate::Back,
        Some((_, since)) if since > at => Fate::Moved(since - at),
        Some(_) => Fate::Moved((now - at).max(0)),
    };
    let s = &st.stage;
    let fates: Vec<(SessionId, i64, Fate)> = (s.opened.iter().map(|e| (e, false)))
        .chain(s.returned.iter().map(|e| (e, true)))
        .map(|((id, at), back)| (id.clone(), *at, fate(id, *at, back)))
        .filter(|(_, _, f)| !matches!(f, Fate::Stays))
        .collect();
    let mut came_back = false;
    for (id, opened_at, fate) in fates {
        forget(st, &id);
        match fate {
            Fate::Back => {
                st.stage.returned.insert(id.clone(), opened_at);
                came_back = true;
            }
            Fate::Moved(after_s) => {
                st.stage
                    .moved
                    .insert(id.clone(), Moved { opened_at, after_s });
            }
            Fate::Stays | Fate::Gone => {}
        }
        // Only the entry of a hand-off: an answer that was sent keeps its own.
        let key = answer::ask_key(&id);
        if st.stage_vm.sent.get(&key).is_some_and(|s| s.ask == 0) {
            st.stage_vm.sent.remove(&key);
        }
    }
    came_back
}

/// One cloud check on demand at `now_ms`, if the limiter lets it through (§11, I20): the
/// command for the cloud source's own task. `by_key`: `r` asked; inside the limiter it
/// checks nothing and sets the notice `checked 12s ago · next check at {time}`, written
/// once. A window focus gain inside the limiter does nothing.
pub(super) fn check(st: &mut UiState, by_key: bool, now_ms: i64) -> Vec<Cmd> {
    let vm = &mut st.stage_vm;
    match vm.cloud_checked {
        Some(last) if now_ms - last < CLOUD_CHECK_MS => {
            if by_key {
                vm.notice = Some(Notice::Checked {
                    ago_s: (now_ms - last).max(0) / 1000,
                    next_at: (last + CLOUD_CHECK_MS) / 1000,
                });
            }
            vec![]
        }
        _ => {
            vm.cloud_checked = Some(now_ms);
            vec![Cmd::CloudCheck]
        }
    }
}
