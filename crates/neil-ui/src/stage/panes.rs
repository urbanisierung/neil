//! The panes of a Focus stage (stage-spec §4.1, §8, §12.1, §12.3; PLAN task 12.2): the
//! reducer part. The window draws n panes with phase 13.
//!
//! - **`Alt+V`** ([`split`]): a new pane right of the pane in focus. It shows the Queue lens
//!   until something is opened in it, and it has the focus. The stage is a Focus stage.
//! - **`Alt+C`** ([`close`]): the pane in focus closes, not its process (§10). It is a
//!   housekeeping act (§1): one entry on the `Ctrl+Z` stack, none in Handled.
//! - **`Tab`, `Shift+Tab`** ([`step`]): the next and the previous pane, round.
//! - **A click on a pane out of the focus** ([`click`]): the focus goes there, as by `Tab`; the click acts on nothing.
//! - **`Shift+O`** ([`related`], [`open_beside`]): the related object in a pane beside; the
//!   focus stays. At a one-pane width it replaces the pane and the stage before goes onto
//!   `back`.
//! - **The pane count** is at most [`max`] of the width class (§4.1: 1, 1, 2, 3). When
//!   the class shrinks, panes close from the right and the stage before goes onto `back`
//!   ([`fit_width`]; the window calls it when its width changed).
//! - **`Alt+B`** is `answer::on_pane` (the facts column of the pane in focus).
//!
//! Readings (the spec is silent; the choice that keeps the invariants):
//! - **A pane keeps what it shows** when a split makes a Triage stage a Focus stage: its
//!   facts column and its terminal view stay as they were (§19.1, S8: "`t` first when the
//!   pane does not show the terminal"). The defaults of Focus are for a new pane.
//! - **`Alt+V` with the Queue lens in a pane already** moves the focus to that pane: two
//!   panes of the same list with one selection show nothing more.
//! - **`Alt+V` at the pane count of the width class, and `Alt+C` on the only pane, do
//!   nothing** (§2: a stage has one to three panes).
//! - **`Shift+O` with the related object in a pane already** changes nothing: the focus
//!   stays. **With the pane count at its most** (and more than one) the pane beside (the
//!   right one, else the left one) shows the related object and the stage before goes onto
//!   `back`, as for every pane whose object is replaced.
//! - **The related object** (§12.3): a session's pull request is the one whose checks
//!   failed, else its first (as `f` start a session on it… reads it). A pull request's
//!   session is the session whose first pull request it is, the one that changed last. A
//!   run does not say which session it started, so it has none yet and no key (§2.1).
//! - **A stage that comes back** (`Esc`, `Ctrl+Z`) with more panes than the width has now
//!   loses them from the right, with no new step.
//! - **The grid** (I14): a split, a close and a pane beside are acts of the person, so the
//!   hosted session of the pane whose width changed is asked for its grid.
//! - **One pane that is a lens** is a Lens stage: after a close or a shrink the kind says so.
use super::{
    HousekeepingAct, ObjectRef, Pane, StageAction, StageKind, StageSnapshot, UNDO_MAX, act,
    fit::StageClass, lens, recover,
};
use crate::{ReduceCtx, UiState};

/// The most panes the width of the window has room for (§4.1).
pub fn max(st: &UiState) -> usize {
    usize::from(StageClass::of(st.win_w).panes_max())
}

/// The divider between two panes (§4.2).
pub const DIVIDER_PX: f32 = 1.0;

/// The widths of `n` panes in a stage `w` px wide (§4.1: 1; ½ + ½; ⅓ + ⅓ + ⅓ of the
/// width without the dividers). One pane has the whole width, exactly.
pub fn widths(w: f32, n: usize) -> Vec<f32> {
    let n = n.max(1);
    let each = if n == 1 {
        w
    } else {
        (w - DIVIDER_PX * (n - 1) as f32) / n as f32
    };
    vec![each; n]
}

/// The width of the pane in focus.
pub fn focus_width(st: &UiState) -> f32 {
    let vm = &st.stage_vm;
    let w = widths(st.win_w, vm.panes.len());
    w[vm.focus.min(w.len() - 1)]
}

/// A key of the panes ([`super::act_on`]). `false`: the action is none of them.
pub(super) fn key(st: &mut UiState, action: &StageAction, ctx: &ReduceCtx) -> bool {
    if *action == act::SPLIT_RIGHT {
        split(st, ctx);
    } else if *action == act::CLOSE_PANE {
        close(st, ctx);
    } else if *action == act::NEXT_PANE {
        step(st, true, ctx);
    } else if *action == act::PREV_PANE {
        step(st, false, ctx);
    } else if *action == act::RELATED {
        let o = st.stage_vm.pane().map(|p| p.object.clone());
        if let Some(rel) = o.and_then(|o| related(st, &o, ctx)) {
            open_beside(st, rel, ctx);
        }
    } else {
        return false;
    }
    true
}

/// The pane in focus got another width by an act of the person: its hosted session is
/// asked for its grid (I14).
fn grid(st: &mut UiState, at: usize, ctx: &ReduceCtx) {
    if let Some(ObjectRef::Session(id)) = st.stage_vm.panes.get(at).map(|p| p.object.clone())
        && ((ctx.guard)(&id).is_some() || st.shells.has(&id))
    {
        super::ask_grid(st, &id);
    }
}

/// `Alt+V`: split right. Returns whether the stage changed.
pub(super) fn split(st: &mut UiState, ctx: &ReduceCtx) -> bool {
    let queue = ObjectRef::Lens(super::LensId::Queue);
    let vm = &st.stage_vm;
    if vm.panes.is_empty() {
        return false;
    }
    if let Some(i) = vm.panes.iter().position(|p| p.object == queue) {
        let moved = i != vm.focus;
        if moved {
            st.stage_vm.focus = i;
        }
        return moved;
    }
    if vm.panes.len() >= max(st) {
        return false;
    }
    let from = vm.focus.min(vm.panes.len() - 1);
    let vm = &mut st.stage_vm;
    vm.kind = StageKind::Focus;
    vm.panes
        .insert(from + 1, Pane::new(queue, StageKind::Focus));
    vm.focus = from + 1;
    lens::opened(st, super::LensId::Queue);
    grid(st, from, ctx);
    true
}

/// `Alt+C`: the pane in focus closes; the pane that takes its place has the focus.
/// `Ctrl+Z` puts the stage back. Returns whether a pane closed.
pub(super) fn close(st: &mut UiState, ctx: &ReduceCtx) -> bool {
    let vm = &mut st.stage_vm;
    if vm.panes.len() < 2 || vm.focus >= vm.panes.len() {
        return false;
    }
    let before = vm.snapshot(false);
    let closed = vm.panes.remove(vm.focus);
    vm.focus = vm.focus.min(vm.panes.len() - 1);
    one_lens(vm);
    let key = recover::key_of(st, &closed.object).unwrap_or_else(|| {
        // A lens is no item: the entry is about the pane, and the snapshot names it.
        super::ItemKey::new(super::ItemKind::Neil, "pane")
    });
    let vm = &mut st.stage_vm;
    vm.undo.push(HousekeepingAct {
        key,
        more: vec![],
        act: super::ActKind::ClosedPane,
        stage: before,
        note: None,
        snoozed_until: None,
    });
    if vm.undo.len() > UNDO_MAX {
        let over = vm.undo.len() - UNDO_MAX;
        vm.undo.drain(..over);
    }
    let at = vm.focus;
    grid(st, at, ctx);
    true
}

/// The name of the pane a `Ctrl+Z` brought back, for its notice.
pub(super) fn closed_title(st: &UiState, snap: &StageSnapshot, ctx: &ReduceCtx) -> String {
    match snap.panes.get(snap.focus).map(|p| &p.object) {
        Some(ObjectRef::Session(id)) => recover::title(st, id, ctx),
        Some(ObjectRef::Lens(l)) => lens::title(*l).into(),
        Some(
            ObjectRef::Pr(id)
            | ObjectRef::Run(id)
            | ObjectRef::ConfigChange(id)
            | ObjectRef::NeilItem(id),
        ) => id.clone(),
        None => String::new(),
    }
}

/// `Tab` and `Shift+Tab`: the focus goes to the next or the previous pane, round.
pub(super) fn step(st: &mut UiState, forward: bool, ctx: &ReduceCtx) -> bool {
    let n = st.stage_vm.panes.len();
    if n < 2 {
        return false;
    }
    let at = st.stage_vm.focus.min(n - 1);
    focus_pane(st, if forward { at + 1 } else { at + n - 1 } % n, ctx)
}

/// The focus goes to pane `to`, as `Tab` does it: terminal focus ends, and the hosted
/// session of the new pane in focus is asked for its grid (I14). `false`: no such pane, or
/// it has the focus.
fn focus_pane(st: &mut UiState, to: usize, ctx: &ReduceCtx) -> bool {
    let n = st.stage_vm.panes.len();
    if to >= n || to == st.stage_vm.focus.min(n - 1) {
        return false;
    }
    super::leave_terminal(st);
    st.stage_vm.focus = to;
    grid(st, to, ctx);
    true
}

/// A click on pane `at` ([`super::Click::Pane`], §8): a pane out of the focus gets it, and
/// that is all the click does. Reading: it never acts on what it hit (a chip, a row, the
/// terminal snapshot), so a stray click cannot act on an object nobody was looking at
/// (I7); the next click acts. It never gives a terminal the keyboard (I11: the terminal
/// is live only after the pane has the focus, and `Click::Terminal` then asks for keys).
pub(super) fn click(st: &mut UiState, at: usize, ctx: &ReduceCtx) -> bool {
    focus_pane(st, at, ctx)
}

/// The pane under `x` px (window, unzoomed) of `n` panes in a stage `w` px wide.
pub fn pane_at(w: f32, n: usize, x: f32) -> usize {
    let mut end = 0.0;
    for (i, pw) in widths(w, n).into_iter().enumerate() {
        end += pw;
        if x < end + DIVIDER_PX / 2.0 {
            return i;
        }
        end += DIVIDER_PX;
    }
    n.saturating_sub(1)
}

/// Where a turn of the wheel goes ([`wheel_target`]).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Wheel {
    /// Over the pane in focus that shows a session: the window sends it to the live
    /// terminal (terminal focus, the application asked for the mouse) or to the scrollback.
    Terminal,
    /// Over a lens pane: its list scrolls ([`wheel_lens`]).
    Lens(super::LensId),
    /// Nothing takes it: a snapshot is read-only, and the other panes are no scroll lists.
    None,
}

/// The wheel at `x` px over the stage (§4.3: "the wheel goes to the pane or column under the
/// pointer"). Reading: the pane under the pointer takes it, whatever pane has the focus,
/// and it changes neither focus nor selection. A session pane gets [`Wheel::Terminal`] only
/// when it is the pane in focus: a pane out of the focus shows a snapshot, and no PTY of it
/// gets a wheel (I11). Read-only, so the window can ask without a write.
pub fn wheel_target(st: &UiState, x: f32) -> Wheel {
    let n = st.stage_vm.panes.len();
    if n == 0 {
        return Wheel::None;
    }
    let at = pane_at(st.win_w, n, x);
    match st.stage_vm.panes.get(at).map(|p| &p.object) {
        Some(ObjectRef::Lens(l)) => Wheel::Lens(*l),
        Some(ObjectRef::Session(_)) if at == st.stage_vm.focus.min(n - 1) => Wheel::Terminal,
        _ => Wheel::None,
    }
}

/// The wheel over a lens pane: its page moves by `rows` (up: negative).
pub fn wheel_lens(st: &mut UiState, lens: super::LensId, rows: i32) -> bool {
    lens::scroll(st, lens, rows)
}

/// The related object of `o` (§12.3): session → its pull request; pull request → its
/// session. `None`: there is none, and `Shift+O` is no key of the object (§2.1).
pub(super) fn related(st: &UiState, o: &ObjectRef, ctx: &ReduceCtx) -> Option<ObjectRef> {
    match o {
        ObjectRef::Session(id) => {
            let v = (ctx.view)(id)?;
            let red = v.prs.iter().find(|p| p.light == neil_core::Light::Red);
            let pr = red.or(v.prs.first())?;
            Some(ObjectRef::Pr(format!("{}#{}", pr.repo, pr.number)))
        }
        ObjectRef::Pr(id) => {
            let (repo, number) = id.rsplit_once('#')?;
            let number: u64 = number.parse().ok()?;
            (st.rail.iter())
                .filter(|(_, f)| f.pr == Some(number) && !f.archived)
                .filter(|(id, _)| {
                    (ctx.view)(id).is_some_and(|v| {
                        (v.prs.iter()).any(|p| p.number == number && p.repo == repo)
                    })
                })
                .max_by_key(|(id, f)| (f.last_change, (*id).clone()))
                .map(|(id, _)| ObjectRef::Session(id.clone()))
                // A pull request Neil's runner opened names its session (phase 14).
                .or_else(|| super::pr_pane::related_session(st, id).map(ObjectRef::Session))
        }
        // A run: the session it started (§12.3).
        ObjectRef::Run(id) => super::other_pane::started_session(st, id).map(ObjectRef::Session),
        _ => None,
    }
}

/// `object` in a pane beside the pane in focus; the focus stays (§8). Returns whether the
/// stage changed.
pub(super) fn open_beside(st: &mut UiState, object: ObjectRef, ctx: &ReduceCtx) -> bool {
    let vm = &st.stage_vm;
    if vm.panes.iter().any(|p| p.object == object) {
        return false;
    }
    let (n, most) = (vm.panes.len(), max(st));
    // A one-pane width, an empty stage, a lens (it takes the whole stage).
    if n == 0 || most < 2 || matches!(object, ObjectRef::Lens(_)) {
        super::show(st, object);
        return true;
    }
    let at = vm.focus.min(n - 1);
    let vm = &mut st.stage_vm;
    let pane = Pane::new(object, StageKind::Focus);
    if n < most {
        vm.panes.insert(at + 1, pane);
    } else {
        let snap = vm.snapshot(false);
        vm.push_back(snap);
        let beside = if at + 1 < n { at + 1 } else { at - 1 };
        vm.panes[beside] = pane;
    }
    vm.kind = StageKind::Focus;
    vm.focus = at;
    grid(st, at, ctx);
    true
}

/// The window has another width (§4.1): when the class has room for fewer panes than the
/// stage has, they close from the right and the stage before goes onto `back`. A terminal
/// keeps the keyboard when its pane stays. Returns whether a pane closed.
pub fn fit_width(st: &mut UiState) -> bool {
    let most = max(st);
    if st.stage_vm.panes.len() <= most {
        return false;
    }
    let term = matches!(st.mode, crate::Mode::Terminal { .. });
    let vm = &mut st.stage_vm;
    let snap = vm.snapshot(term);
    vm.push_back(snap);
    if trim(&mut vm.panes, &mut vm.focus, most) {
        super::leave_terminal(st);
    }
    one_lens(&mut st.stage_vm);
    true
}

/// The panes of a stage that comes back, cut to the width of the window now
/// ([`super::restore`]). Returns whether the pane in focus closed.
pub(super) fn trim_snapshot(st: &UiState, snap: &mut StageSnapshot) -> bool {
    let lost = trim(&mut snap.panes, &mut snap.focus, max(st));
    if snap.panes.len() == 1
        && matches!(snap.panes[0].object, ObjectRef::Lens(_))
        && snap.kind == StageKind::Focus
    {
        snap.kind = StageKind::Lens;
    }
    lost
}

/// Panes beyond `most` close from the right. Returns whether the pane in focus closed;
/// the focus is then on the last pane.
fn trim(panes: &mut Vec<Pane>, focus: &mut usize, most: usize) -> bool {
    if panes.len() <= most {
        return false;
    }
    panes.truncate(most);
    let lost = *focus >= most;
    if lost {
        *focus = most.saturating_sub(1);
    }
    lost
}

/// One pane that is a lens is a Lens stage.
fn one_lens(vm: &mut super::StageVm) {
    if vm.kind == StageKind::Focus
        && let [p] = vm.panes.as_slice()
        && matches!(p.object, ObjectRef::Lens(_))
    {
        vm.kind = StageKind::Lens;
    }
}

#[cfg(test)]
mod wheel_tests {
    use super::*;

    #[test]
    fn the_pane_under_the_pointer_is_found_by_x() {
        // 3 panes of 100 px and two dividers: 0..100, 101..201, 202..302.
        let w = 302.0;
        let at = |x| pane_at(w, 3, x);
        assert_eq!(
            [at(0.0), at(99.0), at(101.0), at(200.0), at(250.0)],
            [0, 0, 1, 1, 2]
        );
        assert_eq!([at(301.0), at(900.0), at(-5.0)], [2, 2, 0]);
        assert_eq!(pane_at(500.0, 1, 499.0), 0);
    }

    #[test]
    fn the_wheel_goes_to_the_pane_under_the_pointer() {
        let mut st = UiState {
            win_w: 302.0,
            ..UiState::default()
        };
        let lens = super::super::LensId::Queue;
        st.stage_vm.panes = vec![
            Pane::new(
                ObjectRef::Session(neil_core::SessionId::new()),
                StageKind::Focus,
            ),
            Pane::new(ObjectRef::Lens(lens), StageKind::Focus),
            Pane::new(ObjectRef::Pr("p".into()), StageKind::Focus),
        ];
        st.stage_vm.focus = 0;
        assert_eq!(wheel_target(&st, 50.0), Wheel::Terminal);
        // The lens pane scrolls though the focus is elsewhere.
        assert_eq!(wheel_target(&st, 150.0), Wheel::Lens(lens));
        assert_eq!(st.stage_vm.focus, 0);
        // A pane out of the focus that shows a session gets no wheel, and so no PTY.
        st.stage_vm.focus = 1;
        assert_eq!(wheel_target(&st, 50.0), Wheel::None);
        assert_eq!(wheel_target(&st, 280.0), Wheel::None);
        st.stage_vm.panes.clear();
        assert_eq!(wheel_target(&st, 50.0), Wheel::None);
    }
}
