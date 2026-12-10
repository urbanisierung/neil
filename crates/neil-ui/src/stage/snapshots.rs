//! The terminal snapshots of the panes that have not the focus (stage-spec §8): "Only
//! the terminal of the focused pane is live. Other panes show a snapshot, refreshed at
//! most once a second and only when its generation changed."
//!
//! Three parts, none of which reads a terminal:
//!
//! - [`background_sessions`]: the sessions whose pane has not the focus.
//! - [`SnapPace`]: when the window's loop reads the snapshot of one of them again (at
//!   most once in [`EVERY_MS`], only when the engine's generation moved, forgotten when
//!   the pane closes or gets the focus).
//! - [`Snaps`]: what the panes draw. The window writes it only when a snapshot changed
//!   (PLAN rule 5), so a pane out of the focus costs no read per render.
//!
//! The wheel over a snapshot scrolls it into its scrollback (§4.3; `panes::wheel_snap`):
//! the pane keeps the offset ([`back_of`]), the window reads the snapshot at it at once,
//! and while it is scrolled back new output does not read it again, so the lines the
//! person scrolled to stay where they are. The pane in focus is always at the bottom.
//!
//! B50: a snapshot at the bottom also carries the tail of the session's history
//! ([`TAIL_LINES`] lines of scrollback then the screen, [`Snapshot::tail`]), read in the same
//! read: a pane that draws the screen as lines fills its height with them, the newest at
//! the bottom like a terminal. A snapshot scrolled back has no tail (its pane draws the
//! scrolled screen).
//!
//! A snapshot is read-only: it takes no keys, a click gives it no terminal focus (I11)
//! and nothing here sizes a grid (I14).
use crate::{TermSnap, UiState};
use neil_core::SessionId;
use std::collections::BTreeMap;

use super::ObjectRef;

/// A snapshot is read again at most once in this time (§8: once a second).
pub const EVERY_MS: u64 = 1000;

/// Lines of the tail read with a snapshot at the bottom (B50): twice the most terminal
/// lines a pane draws (`wide::TERMINAL_LINES_MAX`), since a pane drops blank lines.
pub const TAIL_LINES: usize = 2 * super::wide::TERMINAL_LINES_MAX;

/// What the window knows of the generation of a session's screen, asked without a wait
/// for the parser.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Gen {
    /// The engine's generation: it moves when the screen changed.
    Known(u64),
    /// The engine is taking output right now and could not be asked: the screen changes.
    Changing,
    /// No engine in this process to ask (a session that is not hosted here).
    Unknown,
}

impl Gen {
    /// The screen may differ from the one read at `self`.
    fn moved(self, now: Gen) -> bool {
        match (self, now) {
            (Gen::Known(a), Gen::Known(b)) => a != b,
            _ => true,
        }
    }
}

/// The sessions whose terminal the stage shows as a snapshot: the session panes that have
/// not the focus, in pane order. Empty on a stage of one pane (the classic layout has no
/// pane; the window asks in the stage layout only).
/// The session of the pane in focus is never in it (its terminal is the live one).
pub fn background_sessions(st: &UiState) -> Vec<SessionId> {
    let vm = &st.stage_vm;
    let n = vm.panes.len();
    if n < 2 {
        return vec![];
    }
    let focus = vm.focus.min(n - 1);
    let live = match &vm.panes[focus].object {
        ObjectRef::Session(id) => Some(id),
        _ => None,
    };
    let mut out: Vec<SessionId> = Vec::new();
    for (i, p) in vm.panes.iter().enumerate() {
        if let ObjectRef::Session(id) = &p.object
            && i != focus
            && Some(id) != live
            && !out.contains(id)
        {
            out.push(id.clone());
        }
    }
    out
}

/// Lines the snapshot of `id` is scrolled back ([`super::Pane::snap_back`]): that of the
/// first pane out of the focus that shows it, 0 when none is scrolled.
pub fn back_of(st: &UiState, id: &SessionId) -> usize {
    let vm = &st.stage_vm;
    let focus = vm.focus.min(vm.panes.len().saturating_sub(1));
    (vm.panes.iter().enumerate())
        .filter(|(i, p)| *i != focus && matches!(&p.object, ObjectRef::Session(s) if s == id))
        .map(|(_, p)| p.snap_back())
        .next()
        .unwrap_or(0)
}

/// What one pass of the loop does for the snapshots.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Pass {
    /// Read the snapshot of these sessions now (off the UI thread).
    pub read: Vec<SessionId>,
    /// The loop has to pass again at this time (ms of the caller's clock): a screen
    /// changed less than [`EVERY_MS`] after its last read.
    pub due_ms: Option<u64>,
}

/// When the snapshot of a session in a pane out of the focus is read again. The loop
/// asks each pass; a read is started
///
/// - at once for a session that came into a pane out of the focus,
/// - else only when its generation moved ([`Gen::moved`]), and
/// - never sooner than [`EVERY_MS`] after the last read of that session.
///
/// A session that left the set (its pane closed, or got the focus) is forgotten, so it is
/// read at once when it comes back. A snapshot scrolled back ([`back_of`]) is read at once
/// when its offset changed, and not again while it stays there: output does not move it.
#[derive(Debug, Default)]
pub struct SnapPace {
    /// The generation at the last read of a session, when that read started, and the
    /// offset it was read at.
    read: BTreeMap<SessionId, (Gen, u64, usize)>,
}

impl SnapPace {
    /// One pass. `want`: the sessions of [`background_sessions`], each with its
    /// generation now. `now_ms`: a clock that never goes back.
    pub fn pass(&mut self, want: &[(SessionId, Gen)], now_ms: u64) -> Pass {
        let want: Vec<_> = (want.iter()).map(|(id, g)| (id.clone(), *g, 0)).collect();
        self.pass_at(&want, now_ms)
    }

    /// [`Self::pass`] with the offset of each snapshot ([`back_of`]).
    pub fn pass_at(&mut self, want: &[(SessionId, Gen, usize)], now_ms: u64) -> Pass {
        self.read.retain(|id, _| want.iter().any(|w| &w.0 == id));
        let mut out = Pass::default();
        for (id, g, back) in want {
            let due = match self.read.get(id) {
                None => true,
                Some((_, _, was)) if was != back => true,
                Some(_) if *back > 0 => false,
                Some((was, _, _)) if !was.moved(*g) => false,
                Some((_, at, _)) => {
                    let next = at + EVERY_MS;
                    // No engine to ask: nothing says the screen changed, so the loop is
                    // not woken for it; a pass that comes anyway reads it.
                    if now_ms < next && *g != Gen::Unknown {
                        out.due_ms = Some(out.due_ms.map_or(next, |d: u64| d.min(next)));
                    }
                    now_ms >= next
                }
            };
            if due {
                self.read.insert(id.clone(), (*g, now_ms, *back));
                out.read.push(id.clone());
            }
        }
        out
    }

    /// The sessions that have a read on record.
    pub fn len(&self) -> usize {
        self.read.len()
    }

    pub fn is_empty(&self) -> bool {
        self.read.is_empty()
    }
}

/// One snapshot: the screen as it was read, the generation it was read at and when.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Snapshot {
    pub term: TermSnap,
    /// B50: the last [`TAIL_LINES`] lines of the history then the screen, oldest first,
    /// read with the screen when the snapshot is at the bottom. `None`: not read (scrolled
    /// back, or a screen kept from the live terminal); the pane reads `term.text`.
    pub tail: Option<String>,
    /// The generation asked just before the read, so a change during the read is seen.
    pub generation: Gen,
    /// The caller's clock (ms) at the read that brought this screen.
    pub at_ms: u64,
}

/// The snapshots the panes out of the focus draw, by session. The window writes it only
/// through [`Snaps::put`] and [`Snaps::keep`], and only when they would change it
/// ([`Snaps::differs`], [`Snaps::has_other`]).
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Snaps {
    by: BTreeMap<SessionId, Snapshot>,
}

impl Snaps {
    pub fn get(&self, id: &SessionId) -> Option<&Snapshot> {
        self.by.get(id)
    }

    /// The plain text of the snapshot of `id`: what a pane out of the focus reads in the
    /// place of the session's screen.
    pub fn text(&self, id: &SessionId) -> Option<String> {
        self.by.get(id).map(|s| s.term.text.clone())
    }

    /// B50: the tail of the history of `id` (scrollback then the screen), when the
    /// snapshot has one: what a pane that draws lines shows, to fill its height.
    pub fn tail(&self, id: &SessionId) -> Option<&str> {
        self.by.get(id).and_then(|s| s.tail.as_deref())
    }

    /// The styled screen of the snapshot of `id`, to draw.
    pub fn html(&self, id: &SessionId) -> Option<&str> {
        self.by.get(id).map(|s| s.term.html.as_str())
    }

    /// The snapshot of `id` as the terminal draws it.
    pub fn term(&self, id: &SessionId) -> Option<&TermSnap> {
        self.by.get(id).map(|s| &s.term)
    }

    pub fn len(&self) -> usize {
        self.by.len()
    }

    pub fn is_empty(&self) -> bool {
        self.by.is_empty()
    }

    /// A read gave `term` for `id` (`None`: no frame): the store would change.
    pub fn differs(&self, id: &SessionId, term: Option<&TermSnap>) -> bool {
        self.differs_with(id, term, None)
    }

    /// [`Self::differs`] for a read that also brought a tail (B50).
    pub fn differs_with(
        &self,
        id: &SessionId,
        term: Option<&TermSnap>,
        tail: Option<&str>,
    ) -> bool {
        match (self.by.get(id), term) {
            (Some(s), Some(t)) => &s.term != t || s.tail.as_deref() != tail,
            (None, None) => false,
            _ => true,
        }
    }

    /// The result of a read. `true` when the store changed: the same screen again keeps
    /// the snapshot as it is, with the generation and the time it first came.
    pub fn put(
        &mut self,
        id: &SessionId,
        term: Option<TermSnap>,
        generation: Gen,
        at_ms: u64,
    ) -> bool {
        self.put_with(id, term, None, generation, at_ms)
    }

    /// [`Self::put`] with the tail the read brought (B50).
    pub fn put_with(
        &mut self,
        id: &SessionId,
        term: Option<TermSnap>,
        tail: Option<String>,
        generation: Gen,
        at_ms: u64,
    ) -> bool {
        if !self.differs_with(id, term.as_ref(), tail.as_deref()) {
            return false;
        }
        match term {
            Some(term) => {
                let s = Snapshot {
                    term,
                    tail,
                    generation,
                    at_ms,
                };
                self.by.insert(id.clone(), s);
            }
            None => {
                self.by.remove(id);
            }
        }
        true
    }

    /// A snapshot is held for a session that is not in `want`.
    pub fn has_other(&self, want: &[SessionId]) -> bool {
        self.by.keys().any(|id| !want.contains(id))
    }

    /// Drops the snapshot of every session that is not in `want` (its pane closed, or
    /// got the focus). `true` when one was dropped.
    pub fn keep(&mut self, want: &[SessionId]) -> bool {
        let n = self.by.len();
        self.by.retain(|id, _| want.contains(id));
        self.by.len() != n
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::stage::{LensId, Pane, StageKind};

    fn id(s: &str) -> SessionId {
        s.parse().unwrap()
    }

    fn snap(text: &str) -> TermSnap {
        TermSnap {
            grid: None,
            html: format!("<pre>{text}</pre>"),
            text: text.into(),
            back: 0,
            max_back: 0,
        }
    }

    fn stage(objects: &[ObjectRef], focus: usize) -> UiState {
        let mut st = UiState::default();
        st.stage_vm.kind = StageKind::Focus;
        st.stage_vm.panes = (objects.iter())
            .map(|o| Pane::new(o.clone(), StageKind::Focus))
            .collect();
        st.stage_vm.focus = focus;
        st
    }

    fn s(x: &str) -> ObjectRef {
        ObjectRef::Session(id(x))
    }

    /// The sessions of the panes out of the focus; never the session in focus, never a
    /// lens, nothing on one pane.
    #[test]
    fn the_background_sessions_are_the_session_panes_out_of_the_focus() {
        let st = stage(&[s("a"), s("b"), s("c")], 1);
        assert_eq!(background_sessions(&st), [id("a"), id("c")]);
        let st = stage(&[s("a"), ObjectRef::Lens(LensId::Queue), s("c")], 2);
        assert_eq!(background_sessions(&st), [id("a")]);
        // A lens has the focus: both sessions are snapshots.
        let st = stage(&[s("a"), ObjectRef::Lens(LensId::Queue), s("c")], 1);
        assert_eq!(background_sessions(&st), [id("a"), id("c")]);
        assert!(background_sessions(&stage(&[s("a")], 0)).is_empty());
        // A focus index past the end is the last pane.
        let st = stage(&[s("a"), s("b")], 9);
        assert_eq!(background_sessions(&st), [id("a")]);
    }

    /// §8: at most once a second, and only when the generation changed.
    #[test]
    fn a_snapshot_is_read_at_most_once_a_second_and_only_on_a_generation_change() {
        let mut p = SnapPace::default();
        let a = id("a");
        let at = |g: u64| vec![(a.clone(), Gen::Known(g))];
        // A new pane out of the focus: read at once.
        assert_eq!(p.pass(&at(1), 0).read, std::slice::from_ref(&a));
        // The same generation: never again, however long.
        for t in [1, 500, 1000, 60_000] {
            assert_eq!(p.pass(&at(1), t), Pass::default(), "{t}");
        }
        // Read at 70 000; the generation moves 100 ms later: not before a second is over,
        // and the loop is told when.
        assert_eq!(p.pass(&at(2), 70_000).read, std::slice::from_ref(&a));
        for t in [70_100, 70_500, 70_999] {
            let r = p.pass(&at(3), t);
            assert!(r.read.is_empty(), "{t}");
            assert_eq!(r.due_ms, Some(71_000), "{t}");
        }
        let r = p.pass(&at(9), 71_000);
        assert_eq!((r.read, r.due_ms), (vec![a.clone()], None));
        // A burst of changes: one read per second.
        let mut reads = 0;
        for t in (71_000..76_000).step_by(16) {
            reads += p.pass(&at(t), t).read.len();
        }
        assert_eq!(reads, 4, "5 s of changes at 60 Hz after a read at 71 000");
    }

    /// A pane that closes (or gets the focus) is forgotten: nothing is read for it, and
    /// it is read at once when it is out of the focus again.
    #[test]
    fn a_closed_pane_is_dropped_from_the_pace_and_the_store() {
        let mut p = SnapPace::default();
        let (a, b) = (id("a"), id("b"));
        let both = vec![(a.clone(), Gen::Known(1)), (b.clone(), Gen::Known(1))];
        assert_eq!(p.pass(&both, 0).read, [a.clone(), b.clone()]);
        assert_eq!(p.len(), 2);
        let mut s = Snaps::default();
        assert!(s.put(&a, Some(snap("one")), Gen::Known(1), 0));
        assert!(s.put(&b, Some(snap("two")), Gen::Known(1), 0));
        // The pane of `b` closes.
        let only_a = vec![(a.clone(), Gen::Known(1))];
        assert_eq!(p.pass(&only_a, 10), Pass::default());
        assert_eq!(p.len(), 1);
        assert!(s.has_other(std::slice::from_ref(&a)));
        assert!(s.keep(std::slice::from_ref(&a)));
        assert!(!s.has_other(std::slice::from_ref(&a)) && !s.keep(std::slice::from_ref(&a)));
        assert!(s.get(&b).is_none() && s.text(&a).as_deref() == Some("one"));
        // Back 20 ms later with the same generation: read at once.
        assert_eq!(p.pass(&both, 30).read, std::slice::from_ref(&b));
        // No pane out of the focus: everything goes.
        assert_eq!(p.pass(&[], 40), Pass::default());
        assert!(p.is_empty());
        assert!(s.keep(&[]) && s.is_empty());
    }

    /// An engine that is taking output could not be asked: the screen changes, so it is
    /// read once a second and the loop is woken. No engine to ask: a pass that comes
    /// after a second reads, but nothing wakes the loop.
    #[test]
    fn a_generation_that_could_not_be_asked_is_a_change_once_a_second() {
        let mut p = SnapPace::default();
        let a = id("a");
        let busy = vec![(a.clone(), Gen::Changing)];
        assert_eq!(p.pass(&busy, 0).read, std::slice::from_ref(&a));
        let r = p.pass(&busy, 400);
        assert_eq!((r.read.len(), r.due_ms), (0, Some(1000)));
        assert_eq!(p.pass(&busy, 1000).read, std::slice::from_ref(&a));
        // It settles: a known generation after `Changing` is read once more, then rests.
        let known = vec![(a.clone(), Gen::Known(7))];
        assert_eq!(p.pass(&known, 2000).read, std::slice::from_ref(&a));
        assert_eq!(p.pass(&known, 9000), Pass::default());

        let mut p = SnapPace::default();
        let none = vec![(a.clone(), Gen::Unknown)];
        assert_eq!(p.pass(&none, 0).read, std::slice::from_ref(&a));
        assert_eq!(p.pass(&none, 999), Pass::default(), "no wake-up");
        assert_eq!(p.pass(&none, 1000).read, std::slice::from_ref(&a));
    }

    /// B19: a snapshot the wheel moved is read at once at its new offset; while it is
    /// scrolled back, output does not read it again (the lines stay); back at the bottom
    /// the pace of §8 holds again.
    #[test]
    fn a_scrolled_snapshot_is_read_on_a_wheel_and_not_on_output() {
        let mut p = SnapPace::default();
        let a = id("a");
        let at = |g: u64, back: usize| vec![(a.clone(), Gen::Known(g), back)];
        assert_eq!(p.pass_at(&at(1, 0), 0).read, std::slice::from_ref(&a));
        // The wheel: at once, within the second.
        assert_eq!(p.pass_at(&at(1, 12), 10).read, std::slice::from_ref(&a));
        assert_eq!(p.pass_at(&at(1, 15), 20).read, std::slice::from_ref(&a));
        // Output while scrolled back: no read, no wake-up.
        for t in [30, 2000, 60_000] {
            assert_eq!(p.pass_at(&at(t, 15), t), Pass::default(), "{t}");
        }
        // Back at the bottom: read at once, then once a second on output.
        assert_eq!(p.pass_at(&at(7, 0), 60_010).read, std::slice::from_ref(&a));
        let r = p.pass_at(&at(8, 0), 60_500);
        assert_eq!((r.read.len(), r.due_ms), (0, Some(61_010)));
    }

    /// B50: a read at the bottom brings the tail too; a new tail with the same screen is a
    /// change, the same pair is not; a put without a tail (a screen kept from the live
    /// terminal, or scrolled back) has none.
    #[test]
    fn a_snapshot_keeps_the_tail_of_its_history() {
        let mut s = Snaps::default();
        let a = id("a");
        assert!(s.put_with(
            &a,
            Some(snap("one")),
            Some("old\none".into()),
            Gen::Known(1),
            0
        ));
        assert_eq!(s.tail(&a), Some("old\none"));
        assert_eq!(
            s.text(&a).as_deref(),
            Some("one"),
            "the screen stays the screen"
        );
        assert!(!s.differs_with(&a, Some(&snap("one")), Some("old\none")));
        assert!(!s.put_with(
            &a,
            Some(snap("one")),
            Some("old\none".into()),
            Gen::Known(2),
            9
        ));
        assert!(s.differs_with(&a, Some(&snap("one")), Some("older\nold\none")));
        assert!(s.put_with(
            &a,
            Some(snap("one")),
            Some("older\nold\none".into()),
            Gen::Known(3),
            9
        ));
        assert_eq!(s.tail(&a), Some("older\nold\none"));
        assert!(s.put(&a, Some(snap("one")), Gen::Known(4), 10));
        assert_eq!(s.tail(&a), None);
        const { assert!(TAIL_LINES >= super::super::wide::TERMINAL_LINES_MAX) };
    }

    /// PLAN rule 5: the store changes only when a snapshot changed.
    #[test]
    fn the_store_changes_only_when_a_snapshot_changed() {
        let mut s = Snaps::default();
        let a = id("a");
        assert!(!s.differs(&a, None) && !s.put(&a, None, Gen::Unknown, 0));
        assert!(s.put(&a, Some(snap("one")), Gen::Known(1), 5));
        let was = s.clone();
        // The same screen at a later generation: nothing is written.
        assert!(!s.differs(&a, Some(&snap("one"))));
        assert!(!s.put(&a, Some(snap("one")), Gen::Known(2), 2000));
        assert_eq!(s, was);
        assert_eq!(
            s.get(&a).map(|x| (x.generation, x.at_ms)),
            Some((Gen::Known(1), 5))
        );
        assert!(s.put(&a, Some(snap("two")), Gen::Known(3), 3000));
        assert_eq!(s.html(&a), Some("<pre>two</pre>"));
        assert_eq!(s.get(&a).map(|x| x.at_ms), Some(3000));
        // No frame any more: the snapshot goes.
        assert!(s.put(&a, None, Gen::Unknown, 4000) && s.is_empty());
    }
}
