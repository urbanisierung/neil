//! Commit on the stage (stage-spec §9.7, §10 T1 T2 T4, §12.5; PLAN task 6.2): the
//! confirms, the fields whose content leaves Neil, and the four dialogs.
//!
//! An act with an outside effect that is no answer leaves here, and only on a new
//! key-down of `Ctrl+Enter` (T1): in an open confirm ([`accept`]), in an open field
//! ([`field_key`]) or in an open dialog ([`dialog_key`]). The key that opens a confirm or
//! a field only asks ([`ask`], [`open_field`]). Every command is the one the classic
//! layout emits for the same act (`actions.rs`, `view.rs::reduce_local`); no act has a
//! backend path of its own.
//!
//! - **Confirm** (T2): the registry binds `Ctrl+Enter` and nothing else in
//!   `Scope::Confirm`, so every other key is a stray key that closes it
//!   ([`super::answer::stray`]). A repeat event is no key-down: it neither accepts nor
//!   closes. What a confirm may do is checked when it opens and again at the commit
//!   ([`offered`]): the object can change while the confirm is open.
//! - **Field** (§12.5): text and `Enter` (a new line) edit the draft; `Esc` closes the
//!   field and keeps the draft in the pane (`PaneInput::drafts`) until the pane shows
//!   another object; `Ctrl+Enter` sends the draft and closes the field. A commit that
//!   sent nothing (an empty draft, no guard at the press) leaves the field as it is.
//! - **Dialog** (§9.7): a [`Layer`], so nothing under it answers. Its draft is kept in
//!   `StageVm::drafts` when it closes.
//!
//! Readings (the choice that keeps the invariants):
//! - **Archive hides, it stops nothing** (§10 "inside Neil (it hides; `Ctrl+Z`)"): the
//!   stage emits `Cmd::Archive` alone. Classic also ends the session's shells
//!   (`LocalCmd::CloseAll`) and refuses a running session; here `Ctrl+Z` must bring back
//!   what the archive took, and it cannot bring back a process. Terminate ends the shells
//!   as classic does.
//! - **Archive is an advance** (§6.5 rule 1): the next queue item comes into the pane,
//!   with no hold (it is the person's act).
//! - **A skipped request is no run-locally request** any more ([`request`]): the object
//!   is a watched session again and has none of the request's keys.
//! - **`Shift+S` with the shell of the request already open** shows that tab and pastes
//!   nothing again (classic: "opening again opens no second shell").
//! - **A reply to a pending ask is a send** (T3): the answer keys of that question are
//!   off until the question leaves the screen, as after an answer. The reply has no
//!   delivery report, so the entry is forgotten as soon as the question is gone.
//! - **The result of a run-locally request** goes the way classic's result preview goes
//!   (`Action::LocalReturn`): onto the clipboard, with the session's page on claude.ai
//!   opened and the audit line (lengths only). Neil has no route that writes into a
//!   cloud session.
//! - **Follow up… on a hosted session** (task 6.7) is text into the session: it leaves by
//!   the guarded send route of the reply (`Cmd::SendLine`, the guard issued at the
//!   `Ctrl+Enter` press), and like a reply it turns the answer keys of a pending question
//!   off. Classic has no one-field follow-up for a session that runs (its "follow-up"
//!   opens the new-session wizard for a session that ended); the registry gives `f` here
//!   a send route (`needs: send`), so it is no new session. With no guard nothing leaves.
//! - **Start a session on it…** (`f` on a pull request, a run, a failed watched session
//!   with a pull request; §7.5: "a new session, not a send route") has one field: the
//!   task. `Ctrl+Enter` emits classic's `Cmd::Spawn`, in the shape the spawn wizard gives
//!   it: the repository of the object, accepted only when the spawn wizard lists it
//!   (`next_steps::prefilled_wizard`); for a session the place and the login it ran with
//!   (as classic's follow-up); every other choice is left to the spawn path's own
//!   defaults (the profile's `default_location`, its agent). The stage guesses nothing,
//!   and the orchestrator checks the request as it checks every spawn. The field opens
//!   with one line that names the object ([`StartOn::note`]; for a session classic's
//!   follow-up note), which the person sees and may edit; that line alone is no task.
//! - **Browser check…** (`b`) is classic's Narro check (`Cmd::Narro`, the UI test) on the
//!   URL in the field, which opens with the last URL checked for the session. It exists
//!   only while `integrations.narro` is on: else `b` opens nothing. A draft that is no
//!   single word (a URL has no blank) starts nothing.
//! - **A confirm holds no command text** (I10 keeps it off every surface but the card):
//!   the `Shift+S` confirm says what will happen, the card shows the command.
//! - **Dialogs**: phase 6 has one draft per dialog and no fields yet (the menu, task 9.2,
//!   opens three of them). `Ctrl+Enter` commits what the draft names: run workflow… a
//!   workflow by its name, resume session… a resumable session by its title or id; edit
//!   config with Claude… starts the configure session (classic's command carries no
//!   text). New session… has the fields of the classic form in its one draft
//!   ([`new_session_fields`]): the first line is the repository and, after a blank, the
//!   place; the lines after it are the task. A draft without a listed repository or
//!   without a task starts nothing: a start from a task alone would guess the rest.
use super::{
    ActKind, Confirm, Dialog, Field, FieldUse, Layer, Notice, ObjectRef, Press, Sent, StageAction,
    act, answer, keys, lens, reach, recover,
};
use crate::{
    Cmd, ReduceCtx, UiState,
    lineedit::LineEdit,
    shells::{Job, TermTab},
    view::LocalCmd,
};
use neil_core::SessionId;
use neil_orchestrator::handoff::{self, Capture, LocalRequest, Route};

use super::queue::ItemKind;

/// The run-locally request of a watched session, as the board read found it; `None` once
/// the person skipped it.
pub(super) fn request<'a>(st: &'a UiState, id: &SessionId) -> Option<&'a LocalRequest> {
    let l = &st.cloud_loop;
    (l.found.get(id)).filter(|r| !l.skipped.contains(&(id.clone(), r.command.clone())))
}

// ---------------------------------------------------------------------------------------
// Confirms
// ---------------------------------------------------------------------------------------

/// The confirm a key of the object opens (§10, the `Shift` keys and `a`).
pub(super) fn confirm_of(a: &StageAction) -> Option<Confirm> {
    [
        (&act::ARCHIVE, Confirm::Archive),
        (&act::TERMINATE, Confirm::Terminate),
        (&act::SKIP, Confirm::Skip),
        (&act::SHELL_WITH_COMMAND, Confirm::ShellWithCommand),
        (&act::ATTACH, Confirm::Attach),
        (&act::TELEPORT, Confirm::Teleport),
        (&act::FROM_PR, Confirm::FromPr),
        (&act::ALONGSIDE, Confirm::Alongside),
    ]
    .into_iter()
    .find_map(|(l, c)| (l == a).then_some(c))
}

/// Whether the act of `c` can be done on session `id` now. Read when the key asks and
/// again at `Ctrl+Enter`; what cannot be read is not offered.
/// - Archive: the session is not archived yet.
/// - Terminate: Neil's process for it has not ended, and this window can stop it (as
///   `Action::Terminate`).
/// - Skip, shell with the command: the request is still there.
/// - Attach: `reach.attach` is `offered` (§10; never while Neil's own process runs, never
///   for a login that is marked unavailable).
pub(super) fn offered(st: &UiState, c: &Confirm, id: &SessionId, ctx: &ReduceCtx) -> bool {
    let Some(v) = (ctx.view)(id) else {
        return false;
    };
    match c {
        Confirm::Archive => !v.archived,
        Confirm::Terminate => match v.facts.status.as_str() {
            "running" => (ctx.guard)(id).is_some(),
            s => matches!(s, "queued" | "spawning"),
        },
        Confirm::Skip | Confirm::ShellWithCommand => request(st, id).is_some(),
        Confirm::Attach => {
            let r = reach::reach(&v, st.attach_unavailable.contains(&v.profile));
            r.attach == reach::Attach::Offered
        }
        Confirm::Teleport | Confirm::FromPr | Confirm::Alongside => blocker(c, &v).is_none(),
        // Only while the checkout is the one thing missing, and a clone can be planned.
        Confirm::CloneFirst(flow) => {
            v.clone_plan.is_some() && blocker(&flow.confirm(), &v) == Some(Blocker::NoCheckout)
        }
        Confirm::EndShell(n) => st.shells.get(id, *n).is_some(),
        // Of a lens, not of a session ([`accept`]).
        Confirm::ArchiveRows(_)
        | Confirm::ApprovePrs(..)
        | Confirm::AutoMergePr(_)
        | Confirm::DiscardSettings
        | Confirm::WriteSettings(_)
        | Confirm::RerunRun(_)
        | Confirm::DiscardConfig
        | Confirm::AllowRule { .. } => false,
    }
}

/// `r` in the clone confirm: closes it and opens Settings → Repositories on the slug, as the
/// by-name `add its checkout in Settings…` does. `None`: the key is no such act here.
pub(super) fn clone_set_path(st: &mut UiState, ctx: &ReduceCtx) -> Option<Vec<Cmd>> {
    let p = st.stage_vm.pane()?;
    if !matches!(p.input.confirm, Some(Confirm::CloneFirst(_))) {
        return None;
    }
    let id = confirm_session(st)?;
    let v = (ctx.view)(&id)?;
    let slug = v
        .facts
        .repo
        .clone()
        .filter(|r| !r.is_empty())
        .or_else(|| v.clone_plan.as_ref().map(|c| c.repo.clone()))?;
    st.stage_vm.pane_mut()?.input.confirm = None;
    Some(vec![Cmd::OpenSetupRepo(slug)])
}

/// A key of the object that opens a confirm: the confirm opens when its act is
/// [`offered`], and nothing else happens. Returns whether `action` is such a key (it is
/// used up either way).
pub(super) fn ask(st: &mut UiState, action: &StageAction, id: &SessionId, ctx: &ReduceCtx) -> bool {
    let Some(c) = confirm_of(action) else {
        return false;
    };
    if offered(st, &c, id, ctx)
        && let Some(p) = st.stage_vm.pane_mut()
    {
        p.input.confirm = Some(c);
        p.input.confirm_for = Some(id.clone());
    } else if let Some(v) = (ctx.view)(id)
        && blocker(&c, &v) == Some(Blocker::NoCheckout)
    {
        // The repository is on claude.ai but not here. With a clone possible the confirm
        // names the clone and the Settings way; else the toast says where to add it.
        let flow = match c {
            Confirm::Teleport => Some(super::CloneFlow::Teleport),
            Confirm::FromPr => Some(super::CloneFlow::FromPr),
            Confirm::Alongside => Some(super::CloneFlow::Alongside),
            _ => None,
        };
        match (flow, st.stage_vm.pane_mut()) {
            (Some(flow), Some(p)) if v.clone_plan.is_some() => {
                p.input.confirm = Some(Confirm::CloneFirst(flow));
                p.input.confirm_for = Some(id.clone());
            }
            _ => st.toast = Some(crate::Toast::warn(no_checkout_text(&v))),
        }
    } else if let Some(why) = (ctx.view)(id).and_then(|v| refusal(&c, &v)) {
        // A refusal says why; a key never ends in nothing.
        st.toast = Some(crate::Toast::warn(why));
    }
    true
}

/// What a by-name key of a session says when no one session is selected.
pub(super) const NO_SESSION: &str = "Select one session first: this acts on one session";

/// The session an open session confirm is about: the pane's session, or, in a lens, the
/// session the confirm was opened for (never the row selected now).
fn confirm_session(st: &UiState) -> Option<SessionId> {
    let p = st.stage_vm.pane()?;
    match &p.object {
        ObjectRef::Session(id) => Some(id.clone()),
        ObjectRef::Lens(_) => p.input.confirm_for.clone(),
        _ => None,
    }
}

/// The session a key of an object acts on: the session of the pane, or, in the Sessions
/// and Queue lenses, the session of the selected row (the object `Enter` would open). `None`
/// where the pane shows another object, or the selected row is not one session.
pub(super) fn object_session(st: &UiState) -> Option<SessionId> {
    match &st.stage_vm.pane()?.object {
        ObjectRef::Session(id) => Some(id.clone()),
        ObjectRef::Lens(l) => lens::selected_session(st, *l),
        _ => None,
    }
}

/// Why a confirm that follows a cloud session cannot be done now.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Blocker {
    Text(&'static str),
    /// The session's repository has no checkout on this machine (see
    /// `neil_board::SessionView::checkout`).
    NoCheckout,
}

/// The words of [`Blocker::NoCheckout`]: where the checkout is added.
pub(super) fn no_checkout_text(v: &neil_board::SessionView) -> String {
    match v.facts.repo.as_deref().filter(|r| !r.is_empty()) {
        Some(r) => {
            format!("No checkout of {r} known: add it under Settings → Repositories (slug + path)")
        }
        None => "Neil knows no repository of this session, so no checkout".into(),
    }
}

/// The one place where the guards of the confirms that follow a cloud session are read:
/// what stops `c` on `v` now; `None` when nothing does (or `c` has no such guard).
/// [`offered`] and [`ask`] both read it.
pub(super) fn blocker(c: &Confirm, v: &neil_board::SessionView) -> Option<Blocker> {
    match c {
        Confirm::Teleport => teleport_why(v, false),
        Confirm::FromPr => teleport_why(v, true),
        Confirm::Alongside => alongside_why(v),
        _ => None,
    }
}

/// [`blocker`] in words for a toast.
pub(super) fn refusal(c: &Confirm, v: &neil_board::SessionView) -> Option<String> {
    Some(match blocker(c, v)? {
        Blocker::Text(t) => t.to_string(),
        Blocker::NoCheckout => no_checkout_text(v),
    })
}

/// Why a teleport (or a from-PR) of `v` cannot start now; `None` when it can. The same
/// rules as classic's `CloudTeleport`, plus a checkout (claude works in it).
fn teleport_why(v: &neil_board::SessionView, pr: bool) -> Option<Blocker> {
    let csid = v.cloud_session_id.as_deref();
    if v.location != neil_core::Location::Cloud
        || !csid.is_some_and(neil_core::claude_ai::valid_session_id)
    {
        Some(Blocker::Text(
            "Only a cloud session with a known claude.ai id can be worked on here",
        ))
    } else if v.archived || matches!(v.facts.status.as_str(), "queued" | "spawning" | "running") {
        Some(Blocker::Text(
            "The session is still running here (or archived)",
        ))
    } else if v.checkout_dir().is_none() {
        Some(Blocker::NoCheckout)
    } else if pr && v.prs.is_empty() {
        Some(Blocker::Text(
            "Neil has found no pull request of this session yet",
        ))
    } else {
        None
    }
}

/// Why a local session alongside `v` cannot start now; `None` when it can. Unlike a
/// teleport it is offered while the cloud session runs (it never touches it); it needs the
/// session's branch and a checkout.
fn alongside_why(v: &neil_board::SessionView) -> Option<Blocker> {
    if v.location != neil_core::Location::Cloud
        || !v
            .cloud_session_id
            .as_deref()
            .is_some_and(neil_core::claude_ai::valid_session_id)
    {
        Some(Blocker::Text(
            "Only a cloud session with a known claude.ai id can have a local one alongside",
        ))
    } else if v.archived {
        Some(Blocker::Text("The session is archived"))
    } else if v.branch.as_deref().is_none_or(str::is_empty) {
        Some(Blocker::Text("Neil knows no branch of this session yet"))
    } else if v.checkout_dir().is_none() {
        Some(Blocker::NoCheckout)
    } else {
        None
    }
}

/// `Ctrl+Enter` in an open confirm (T1): the confirm closes and its act is done, when it
/// is still [`offered`].
pub(super) fn accept(st: &mut UiState, ctx: &ReduceCtx) -> Vec<Cmd> {
    let Some(p) = st.stage_vm.pane_mut() else {
        return vec![];
    };
    let (c, object) = (p.input.confirm.take(), p.object.clone());
    let opened_for = p.input.confirm_for.take();
    // The confirm of a lens is about its rows (§9.3, §9.4).
    if let Some(Confirm::ArchiveRows(ids)) = &c {
        return lens::archive(st, ids, ctx);
    }
    // The confirms of a hub view in a lens (§9.5).
    if matches!(
        c,
        Some(
            Confirm::ApprovePrs(..)
                | Confirm::AutoMergePr(_)
                | Confirm::DiscardSettings
                | Confirm::WriteSettings(_)
        )
    ) {
        return c.map_or_else(Vec::new, |c| super::hub_lens::accept(st, c));
    }
    // The Allow rules lens (improve 12.4): the write of the user config.
    if matches!(c, Some(Confirm::AllowRule { .. })) {
        return c.map_or_else(Vec::new, |c| super::allow_lens::accept(st, c));
    }
    // The confirms of a run and a config change (§6.1; `other_pane`).
    if matches!(c, Some(Confirm::RerunRun(_) | Confirm::DiscardConfig)) {
        return c.map_or_else(Vec::new, |c| super::other_pane::accept(st, c, ctx));
    }
    // The confirm of a session key in a lens is about the selected row ([`object_session`]).
    let id = match object {
        ObjectRef::Session(id) => Some(id),
        ObjectRef::Lens(_) => opened_for,
        _ => None,
    };
    let (Some(c), Some(id)) = (c, id) else {
        return vec![];
    };
    if !offered(st, &c, &id, ctx) {
        return vec![];
    }
    match c {
        Confirm::Archive => archive(st, &id, ctx),
        // The session's shells stop with it (decision D3), as in classic.
        Confirm::Terminate => {
            let mut out = crate::shells::close_all(st, [&id]);
            // Its shell tabs are gone: the pane shows the agent tab.
            show_selected(st, &id);
            out.push(Cmd::Terminate(id));
            out
        }
        Confirm::Skip => {
            if let Some(command) = request(st, &id).map(|r| r.command.clone()) {
                st.cloud_loop.skipped.insert((id, command));
            }
            vec![]
        }
        Confirm::ShellWithCommand => shell_with_command(st, &id, ctx),
        Confirm::Attach => {
            // Claude answers later: the login is marked unavailable (`attach_settle`).
            st.stage_vm.attach_tried = (ctx.view)(&id).map(|v| v.profile);
            // claude refuses `--cloud <id>` without `-p`: ask for a message to send.
            super::text_field::open(st, super::text_field::TextUse::CloudSend(id), "", false);
            vec![]
        }
        Confirm::Teleport => vec![Cmd::FollowCloud(
            id,
            neil_orchestrator::CloudFollow::Teleport,
        )],
        Confirm::FromPr => match (ctx.view)(&id).and_then(|v| v.prs.first().map(|p| p.number)) {
            Some(n) => vec![Cmd::FollowCloud(
                id,
                neil_orchestrator::CloudFollow::FromPr(n as u32),
            )],
            None => vec![],
        },
        Confirm::Alongside => match (ctx.view)(&id).and_then(|v| v.branch) {
            Some(b) => vec![Cmd::Alongside(id, b)],
            None => vec![],
        },
        Confirm::CloneFirst(flow) => {
            let v = (ctx.view)(&id);
            let then = match (flow, v) {
                (super::CloneFlow::Teleport, _) => Some(crate::CloneThen::Follow(
                    neil_orchestrator::CloudFollow::Teleport,
                )),
                (super::CloneFlow::FromPr, Some(v)) => v.prs.first().map(|p| {
                    crate::CloneThen::Follow(neil_orchestrator::CloudFollow::FromPr(
                        p.number as u32,
                    ))
                }),
                (super::CloneFlow::Alongside, Some(v)) => v.branch.map(crate::CloneThen::Alongside),
                _ => None,
            };
            then.map_or_else(Vec::new, |then| vec![Cmd::CloneCheckout { id, then }])
        }
        Confirm::EndShell(n) => end_shell(st, &id, n),
        Confirm::ArchiveRows(_)
        | Confirm::ApprovePrs(..)
        | Confirm::AutoMergePr(_)
        | Confirm::DiscardSettings
        | Confirm::WriteSettings(_)
        | Confirm::RerunRun(_)
        | Confirm::DiscardConfig
        | Confirm::AllowRule { .. } => vec![],
    }
}

/// §17 row 22: the login of an attach in flight was marked unavailable (the board read
/// brought `attach_unavailable`): `Not attached — {reason}. Nothing changed.` is said once
/// and the key is gone for that login ([`offered`] reads the same list). Nothing else
/// changes. Writes only when it says something.
pub fn attach_settle(st: &mut UiState) {
    let refused = (st.stage_vm.attach_tried.as_deref())
        .is_some_and(|p| st.attach_unavailable.iter().any(|u| u == p));
    if refused {
        st.stage_vm.attach_tried = None;
        st.stage_vm.notice = Some(Notice::NotAttached {
            reason: super::ATTACH_REFUSED.into(),
        });
    }
}

/// The attach command failed with `why` (the orchestrator's own reason): the same notice.
/// The app calls it with the error of `Cmd::FollowCloud(_, Attach)`.
pub fn attach_failed(st: &mut UiState, why: &str) {
    st.stage_vm.attach_tried = None;
    st.stage_vm.notice = Some(Notice::NotAttached {
        reason: why.trim().to_string(),
    });
}

/// The shell-tab chords of a hosted session (§10 "Shell tabs"; the stated case of I7, by
/// chord only). `None`: `action` is neither.
/// - `Alt+T`: an empty shell with no command, by the `Cmd` classic uses
///   (`LocalCmd::Open`); its tab is shown in the pane and the keyboard goes to it (§8.1).
/// - `Alt+X` on a shell tab: a shell that is idle at its prompt ends at once
///   (`LocalCmd::Close`; `Ctrl+Z` does not bring back a process, so nothing goes onto its
///   stack); with a running job the confirm [`Confirm::EndShell`] opens and nothing ends
///   (T2). On the agent tab and the history tab it does nothing.
///
/// Whether a job runs is `ShellTab::job`, a view-model (I14: no PTY handle is read).
/// Reading: the terminal backend does not know a shell's foreground job today, so
/// nothing feeds the flag and it stays [`Job::Unknown`]. An unknown state asks like a
/// running job (it fails to the side that ends nothing); only a shell the feed calls
/// idle closes at once. The feed comes with the backend that knows it.
pub(super) fn shell_key(
    st: &mut UiState,
    action: &StageAction,
    chord: &crate::KeyChord,
    id: &SessionId,
    ctx: &ReduceCtx,
) -> Option<Vec<Cmd>> {
    if *action == act::SHELL_TAB {
        // `Alt+1`–`5`: shell `n` of the session; on the shell that is shown, back to the
        // agent tab. A shell that does not exist: nothing.
        let n = chord.key.parse::<u8>().ok()?;
        let shown = st.stage_vm.pane().map(|p| p.tab);
        if shown == Some(TermTab::Shell(n)) {
            crate::shells::select(st, id, TermTab::Agent);
        } else if st.shells.get(id, n).is_some() {
            crate::shells::select(st, id, TermTab::Shell(n));
        }
        show_selected(st, id);
        return Some(vec![]);
    }
    if *action == act::SHELL_HISTORY {
        // `Alt+H`: the history tab (classic's read of it, `LocalCmd::History`); on the
        // history tab, back to the agent tab.
        let shown = st.stage_vm.pane().map(|p| p.tab);
        let out = if shown == Some(TermTab::History) {
            crate::shells::select(st, id, TermTab::Agent);
            vec![]
        } else {
            crate::shells::select(st, id, TermTab::History);
            vec![crate::shells::load(st, id)]
        };
        show_selected(st, id);
        return Some(out);
    }
    if *action == act::SHELL_NEW {
        let v = (ctx.view)(id)?;
        let out = crate::shells::open(st, &v, String::new());
        if !out.is_empty() {
            // The short pane of a visit has no terminal of its own (§8.3): it is the full
            // pane first, as for `Alt+Enter`, so no terminal has the keyboard under it
            // (I11).
            super::visit::fill(st);
        }
        show_selected(st, id);
        if !out.is_empty() {
            // The new tab is shown and has the keyboard (§8.1): the person's act (I14).
            if let Some(p) = st.stage_vm.pane_mut() {
                p.term = true;
            }
            super::ask_grid(st, id);
        }
        return Some(out);
    }
    if *action != act::SHELL_CLOSE {
        return None;
    }
    let shown = st.stage_vm.pane().map(|p| p.tab);
    let Some(TermTab::Shell(n)) = shown else {
        return Some(vec![]);
    };
    Some(match st.shells.get(id, n).map(|t| t.job) {
        Some(Job::Idle) => end_shell(st, id, n),
        // A job runs, or the backend has not said: the confirm.
        Some(Job::Running | Job::Unknown) => {
            if let Some(p) = st.stage_vm.pane_mut() {
                p.input.confirm = Some(Confirm::EndShell(n));
            }
            vec![]
        }
        None => vec![],
    })
}

/// Ends shell `n` of `id` (`LocalCmd::Close`); the pane shows the tab the selection
/// moved to: the shell before it, else the agent.
fn end_shell(st: &mut UiState, id: &SessionId, n: u8) -> Vec<Cmd> {
    let out = crate::shells::close(st, id, n);
    show_selected(st, id);
    out
}

/// The pane in focus shows the tab that is selected for session `id`.
fn show_selected(st: &mut UiState, id: &SessionId) {
    let tab = st.shells.selected(id);
    if let Some(p) = st.stage_vm.pane_mut()
        && p.tab != tab
    {
        p.tab = tab;
    }
}

/// The one place an archive from the stage is applied: `Cmd::Archive` (Neil only: the
/// session is hidden, nothing stops), then the advance (§6.5 rule 1).
///
/// It is a housekeeping act (§6.5 rule 4): recorded before the advance, with the stage as
/// it is on entry; `Ctrl+Z` takes it back with `Cmd::Unarchive` ([`recover::undo`]).
fn archive(st: &mut UiState, id: &SessionId, ctx: &ReduceCtx) -> Vec<Cmd> {
    let out = vec![Cmd::Archive(id.clone())];
    let before = st.stage_vm.snapshot(false);
    recover::did(st, id, ActKind::Archived, Some(before), None, ctx);
    super::visit::put_away(st);
    out
}

/// `Shift+S`, accepted (I15, T4): the shell of the request opens with the command on its
/// prompt line (`LocalCmd::Open`; the shell host pastes it and never runs it), and the
/// keyboard stays where it was. The command is masked as on the card.
fn shell_with_command(st: &mut UiState, id: &SessionId, ctx: &ReduceCtx) -> Vec<Cmd> {
    let (Some(v), Some(r)) = ((ctx.view)(id), request(st, id).cloned()) else {
        return vec![];
    };
    let show = |st: &mut UiState, n: u8| {
        if let Some(p) = st.stage_vm.pane_mut() {
            p.tab = TermTab::Shell(n);
        }
    };
    if let Some(n) = st.shells.handoff(id).map(|t| t.n) {
        show(st, n);
        return vec![];
    }
    // `shells::open` gives the keyboard to the new shell (classic); T4 keeps it here.
    let mode = st.mode.clone();
    let command = neil_runner::Redactor::default().redact(&r.command);
    let mut out = crate::shells::open(st, &v, command);
    st.mode = mode;
    if let Some(Cmd::Local(LocalCmd::Open { n, .. })) = out.first() {
        show(st, *n);
        out.push(Cmd::Record(handoff::record(
            id,
            handoff::Stage::Run,
            &r,
            None,
        )));
    }
    out
}

/// The words of the confirm in the pane in focus (§9.7): what will happen and to which
/// object, by its name. The key caps (`Ctrl+Enter`, `Esc`) are chips, not words. `None`
/// with no confirm open.
///
/// On a watched session no confirm says "live", "tail" or "terminal" (I19), and the
/// archive confirm says that the session keeps running (§7). No confirm holds question
/// or command text (I10).
pub fn confirm_text(st: &UiState, ctx: &ReduceCtx) -> Option<String> {
    let p = st.stage_vm.pane()?;
    let c = p.input.confirm.as_ref()?;
    if let Confirm::ArchiveRows(ids) = c {
        return Some(lens::archive_text(ids, st, ctx));
    }
    if let Some(text) = super::hub_lens::confirm_text(c) {
        // §6.3: the confirm of a pull request says how many files were opened.
        return Some(match super::pr_pane::confirm_note(st, c) {
            Some(n) => format!("{text} {n}"),
            None => text,
        });
    }
    if let Some(text) = super::other_pane::confirm_text(st, c) {
        return Some(text);
    }
    let id = &confirm_session(st)?;
    let v = (ctx.view)(id);
    let title = (v.as_ref()).map_or_else(String::new, |v| crate::rail::clean_title(&v.title));
    let watched = (v.as_ref()).is_some_and(|v| reach::reach(v, false).watched());
    Some(match c {
        Confirm::Archive if watched => format!(
            "Archive {title} in Neil? It keeps running on claude.ai. Neil stops showing it."
        ),
        Confirm::Archive => {
            format!("Archive {title} in Neil? The session keeps running. Neil stops showing it.")
        }
        Confirm::Terminate => {
            format!(
                "Terminate {title}? Its agent and its shells end. Ctrl+Z does not bring them back."
            )
        }
        Confirm::Skip => format!(
            "Skip the request of {title}? The command is not run. The session keeps waiting."
        ),
        Confirm::ShellWithCommand => format!(
            "Open a shell for {title} with the command pasted? Neil does not run it. The keyboard stays here."
        ),
        Confirm::Attach => {
            let login = (v.as_ref())
                .map_or_else(String::new, |v| crate::profiles::label_of(st, &v.profile));
            format!(
                "Send a message to {title} as {login}? You type it next; Neil runs claude -p … --cloud on this machine and shows the reply."
            )
        }
        Confirm::Teleport | Confirm::FromPr => {
            let v = v.as_ref()?;
            let pr = (*c == Confirm::FromPr)
                .then(|| v.prs.first().map(|p| p.number))
                .flatten();
            let repo = st.rail.get(id).map_or("", |f| f.repo_full.as_str());
            super::links::teleport_words(
                &title,
                repo,
                v.cloud_session_id.as_deref().unwrap_or(""),
                pr,
            )
        }
        Confirm::Alongside => {
            let v = v.as_ref()?;
            let repo = st.rail.get(id).map_or("", |f| f.repo_full.as_str());
            super::links::alongside_words(
                &title,
                repo,
                v.cloud_session_id.as_deref().unwrap_or(""),
                v.branch.as_deref().unwrap_or(""),
            )
        }
        Confirm::CloneFirst(flow) => {
            let v = v.as_ref()?;
            let plan = v.clone_plan.as_ref()?;
            let tail = match flow {
                super::CloneFlow::Teleport => "to work on the session here",
                super::CloneFlow::FromPr => "to work on its pull request here",
                super::CloneFlow::Alongside => "for a local session alongside",
            };
            format!(
                "Clone {} to {} {tail}?\nUses your git credentials \u{b7} cancel leaves no folder \u{b7} \
                 or set a path in Settings \u{2192} Repositories (r)",
                plan.repo, plan.target
            )
        }
        Confirm::EndShell(n) => format!("End shell {n} and its running job?"),
        Confirm::ArchiveRows(_)
        | Confirm::ApprovePrs(..)
        | Confirm::AutoMergePr(_)
        | Confirm::DiscardSettings
        | Confirm::WriteSettings(_)
        | Confirm::RerunRun(_)
        | Confirm::DiscardConfig
        | Confirm::AllowRule { .. } => return None,
    })
}

// ---------------------------------------------------------------------------------------
// Fields
// ---------------------------------------------------------------------------------------

/// The field a key of a session opens, empty or with its draft. `e` is [`open_note`],
/// `b` [`open_browser_check`], `f` start a session on it… [`open_start`].
pub(super) fn field_of(a: &StageAction) -> Option<FieldUse> {
    [
        (&act::REPLY, FieldUse::Reply),
        (&act::FOLLOW_UP, FieldUse::FollowUp),
        (&act::RESULT, FieldUse::Result),
    ]
    .into_iter()
    .find_map(|(l, f)| (l == a).then_some(f))
}

/// Opens the field in the pane in focus, with the draft the pane kept for it. The key
/// only opens: nothing leaves.
pub(super) fn open_field(st: &mut UiState, what: FieldUse) {
    open_with(st, what, String::new);
}

/// Opens field `what` in the pane in focus with the draft the pane kept, else with
/// `text` in it.
fn open_with(st: &mut UiState, what: FieldUse, text: impl FnOnce() -> String) {
    let Some(p) = st.stage_vm.pane_mut() else {
        return;
    };
    let i = &mut p.input;
    let kept = i.drafts.iter().position(|f| f.what == what);
    i.field = Some(match kept {
        Some(at) => i.drafts.remove(at),
        None => Field {
            what,
            buf: LineEdit::with_text(&text(), what != FieldUse::Note),
        },
    });
}

/// Whether browser checks are on (`integrations.narro`), as classic's `NarroTest` asks.
pub(super) fn browser_checks_on(ctx: &ReduceCtx) -> bool {
    (ctx.cfg.integrations.narro.as_ref()).is_some_and(|n| n.enabled)
}

/// `b`: the browser check… field of a hosted session, with the last URL checked for it
/// (as classic's `Mode::Narro`). Nothing opens while browser checks are off. The key
/// only opens: nothing runs.
pub(super) fn open_browser_check(st: &mut UiState, id: &SessionId, ctx: &ReduceCtx) {
    if !browser_checks_on(ctx) {
        return;
    }
    let last = st.narro_url.get(id).cloned().unwrap_or_default();
    open_with(st, FieldUse::BrowserCheck, || last);
}

/// What `f` start a session on it… starts on (module doc).
#[derive(Clone, Debug, PartialEq, Eq)]
pub(super) struct StartOn {
    /// `owner/name`, a repository the spawn wizard lists.
    repo: neil_core::RepoSlug,
    /// A watched session: where it ran. Else the spawn path's default.
    place: Option<neil_core::Location>,
    /// The login the new session runs with; `None`: the active one.
    profile: Option<String>,
    /// The line the field opens with: which object the task is about. Titles and
    /// numbers only, never question, comment or command text.
    pub(super) note: String,
}

/// A watched session that failed, or whose pull request has failed checks (§7.6). The
/// status of Neil's own launcher says nothing about a watched session and is not read.
pub(super) fn failed(v: &neil_board::SessionView) -> bool {
    v.facts.state == "cloud_failed" || v.prs.iter().any(|p| p.light == neil_core::Light::Red)
}

/// What a new session on `o` would start on. `None`: nothing can start (no pull request,
/// no repository, a repository the spawn wizard does not list), so `f` opens nothing
/// and the `.` list has no row for it (§2.1 key rule).
pub(super) fn start_on(st: &UiState, o: &ObjectRef, ctx: &ReduceCtx) -> Option<StartOn> {
    let listed = |repo: &str, place| {
        crate::next_steps::prefilled_wizard(ctx.cfg, repo, place).and(repo.parse().ok())
    };
    let known = |p: &str| neil_core::config::profile(ctx.cfg, p).is_some();
    let active = || Some(st.profile.clone()).filter(|p| !p.is_empty());
    match o {
        // Its pull request: the one whose checks failed, else the first.
        ObjectRef::Session(id) => {
            let v = (ctx.view)(id)?;
            let red = v.prs.iter().find(|p| p.light == neil_core::Light::Red);
            let pr = red.or(v.prs.first())?;
            Some(StartOn {
                repo: listed(&pr.repo, Some(v.location))?,
                place: Some(v.location),
                profile: Some(v.profile.clone()).filter(|p| known(p)).or_else(active),
                note: crate::next_steps::follow_up_note(&v),
            })
        }
        ObjectRef::Pr(id) | ObjectRef::Run(id) => {
            let (kind, word) = match o {
                ObjectRef::Pr(_) => (ItemKind::Pr, "Pull request"),
                _ => (ItemKind::Run, "Workflow run"),
            };
            let q = &st.stage.queue.items;
            let clean =
                |t: &str| -> String { t.chars().filter(|c| !c.is_control()).take(80).collect() };
            if let Some(item) = q.iter().find(|i| i.kind == kind && i.key.id == *id) {
                return Some(StartOn {
                    repo: listed(&item.repo, None)?,
                    place: None,
                    profile: Some(item.profile.clone())
                        .filter(|p| known(p))
                        .or_else(active),
                    note: format!("{word} {id}: {}", clean(&item.title)),
                });
            }
            // B41: a pull request opened from the lens is no queue item; the hub's data
            // names it.
            let ObjectRef::Pr(_) = o else { return None };
            let (repo, n) = super::pr_pane::split_id(id)?;
            let title = super::pr_pane::title_of(st, repo, n)?;
            Some(StartOn {
                repo: listed(repo, None)?,
                place: None,
                profile: active(),
                note: format!("{word} {id}: {}", clean(&title)),
            })
        }
        _ => None,
    }
}

/// `f` on a pull request, a run or a failed watched session: the start a session on it…
/// field, with the line that names the object. The key only opens: nothing starts.
pub(super) fn open_start(st: &mut UiState, ctx: &ReduceCtx) {
    let Some(o) = st.stage_vm.pane().map(|p| p.object.clone()) else {
        return;
    };
    if let Some(t) = start_on(st, &o, ctx) {
        open_with(st, FieldUse::StartSession, || format!("{}\n", t.note));
    }
}

/// `Ctrl+Enter` in the start a session on it… field (T1): classic's new-session command
/// with the draft as the task. The line the field opened with is no task alone.
fn start_session(st: &mut UiState, o: &ObjectRef, text: &str, ctx: &ReduceCtx) -> Vec<Cmd> {
    let Some(t) = start_on(st, o, ctx) else {
        return vec![];
    };
    let task = text.trim();
    if task.is_empty() || task == t.note.trim() {
        return vec![];
    }
    // As the wizard does when it is done.
    let by = t.profile.clone().unwrap_or_else(|| st.profile.clone());
    crate::recents::note(&mut st.recent_repos, &by, t.repo.as_str());
    // §6.5: the start is an act on the item; Handled holds the act, never the task.
    if let Some(key) = recover::key_of(st, o) {
        recover::did_on(st, key, ActKind::Started, None, None, ctx);
    }
    vec![Cmd::Spawn(neil_orchestrator::SpawnRequest {
        repo: Some(t.repo),
        task: task.to_string(),
        location: t.place,
        profile: t.profile,
        ..Default::default()
    })]
}

/// `e`: the note field of the session, with the note it has (as classic's `EditNote`), or
/// with the draft the pane kept. Nothing opens when `overlay.allow` has no `note`.
pub(super) fn open_note(st: &mut UiState, id: &SessionId, ctx: &ReduceCtx) {
    if !ctx.cfg.overlay.allow.iter().any(|a| a == "note") {
        return;
    }
    let Some(p) = st.stage_vm.pane_mut() else {
        return;
    };
    let i = &mut p.input;
    let kept = i.drafts.iter().position(|f| f.what == FieldUse::Note);
    i.field = Some(match kept {
        Some(at) => i.drafts.remove(at),
        None => {
            let note = (ctx.view)(id).and_then(|v| v.overlay.note);
            Field {
                what: FieldUse::Note,
                buf: LineEdit::with_text(&note.unwrap_or_default(), false),
            }
        }
    });
}

/// `Enter` in the note field: the note is saved by the overlay edit of the classic path
/// (a blank note clears it) and the field closes. Inside Neil; one `Ctrl+Z` entry, which
/// writes the note the session had. The stage does not move.
fn save_note(st: &mut UiState, id: &SessionId, text: String, ctx: &ReduceCtx) -> Vec<Cmd> {
    let old = (ctx.view)(id).and_then(|v| v.overlay.note);
    if let Some(p) = st.stage_vm.pane_mut() {
        p.input.field = None;
    }
    let before = st.stage_vm.snapshot(false);
    recover::did(st, id, ActKind::Noted, Some(before), old, ctx);
    vec![Cmd::Overlay {
        id: id.clone(),
        edit: neil_orchestrator::OverlayEdit::Note(Some(text)),
    }]
}

/// A key that is no key of the field or dialog edits the draft: text is typed (F5: a
/// repeat types too), the editing keys of [`LineEdit`] move and delete. Nothing else
/// happens, whatever the key (`Stray::Text`).
pub(super) fn edit(buf: &mut LineEdit, k: &Press) {
    let c = k.chord;
    let chorded = c.ctrl || c.alt || c.meta;
    let typed = (k.typed).filter(|t| !t.is_empty() && !t.chars().any(char::is_control));
    match typed {
        Some(t) if !chorded => buf.insert_text(t),
        None if keys::is_text_key(c) => buf.insert_text(&c.key),
        // The outcome (a copy, a paste asked for) is the window's; the reducer has no
        // clipboard.
        _ => {
            buf.handle(c);
        }
    }
}

/// The keys of an open draft that the registry binds: a new line, the field's own undo.
/// Returns whether `action` was one of them.
fn draft_key(buf: &mut LineEdit, action: &StageAction, k: &Press) -> bool {
    if *action == act::FIELD_NEWLINE {
        buf.insert_text("\n");
    } else if *action == act::FIELD_UNDO {
        buf.handle(k.chord);
    } else {
        return false;
    }
    true
}

/// A key while a field of the pane in focus is open. `None`: the key is not the field's
/// (a chord that works in every field, §12 mark §); the caller runs it.
pub(super) fn field_key(
    st: &mut UiState,
    action: Option<&'static StageAction>,
    k: &Press,
    ctx: &ReduceCtx,
) -> Option<Vec<Cmd>> {
    let p = st.stage_vm.pane_mut()?;
    let f = p.input.field.as_mut()?;
    let Some(action) = action else {
        edit(&mut f.buf, k);
        return Some(vec![]);
    };
    // F5: a held `Ctrl+Enter` or `Esc` is no new key-down.
    if k.repeat && !action.repeats() {
        return Some(vec![]);
    }
    if draft_key(&mut f.buf, action, k) {
        return Some(vec![]);
    }
    if *action == act::BACK {
        // §12.5: the draft is kept until the item leaves.
        if let Some(f) = p.input.field.take().filter(|f| !f.buf.is_empty()) {
            p.input.drafts.push(f);
        }
        return Some(vec![]);
    }
    if *action != act::FIELD_SEND && *action != act::NOTE_SAVE {
        return None;
    }
    let (what, text) = (f.what, f.buf.text.clone());
    let object = p.object.clone();
    let out = match object {
        // A new session on a pull request or a run: the object is no session.
        _ if what == FieldUse::StartSession => start_session(st, &object, &text, ctx),
        ObjectRef::Session(id) if *action == act::NOTE_SAVE => {
            return Some(save_note(st, &id, text, ctx));
        }
        ObjectRef::Session(id) if !text.trim().is_empty() => send(st, what, &id, text, ctx),
        _ => vec![],
    };
    if !out.is_empty()
        && let Some(p) = st.stage_vm.pane_mut()
    {
        p.input.field = None;
    }
    Some(out)
}

/// `Ctrl+Enter` in a field (T1): what leaves is the draft, as typed. Empty: nothing left
/// and the field stays open with its draft.
fn send(
    st: &mut UiState,
    what: FieldUse,
    id: &SessionId,
    text: String,
    ctx: &ReduceCtx,
) -> Vec<Cmd> {
    match what {
        // The guard is issued now, at this press, for the session in the pane. A follow-up
        // goes the same way (module doc).
        FieldUse::Reply | FieldUse::FollowUp => {
            let Some(guard) = (ctx.guard)(id) else {
                return vec![];
            };
            if let Some(d) = answer::decision(id, ctx) {
                let sent = Sent {
                    ask: answer::ask_id(&d),
                    delivered: true,
                    key: None,
                };
                st.stage_vm.sent.insert(answer::ask_key(id), sent);
            }
            // Handled holds the act, never the reply.
            recover::did(st, id, ActKind::Replied, None, None, ctx);
            vec![Cmd::SendLine { guard, line: text }]
        }
        FieldUse::Result => {
            let Some(r) = request(st, id).cloned() else {
                return vec![];
            };
            let capture = Capture { text, cut: false };
            let ev = handoff::record(
                id,
                handoff::Stage::Returned(Route::Copy),
                &r,
                Some(&capture),
            );
            let mut out = vec![Cmd::Record(ev), Cmd::CopyText(capture.text)];
            out.extend(answer::open_claude(st, id, None, ctx));
            out
        }
        // Classic's check (`Mode::Narro` at `Enter`): the URL as typed, remembered for the
        // next check of this session. The orchestrator checks it against the allowed hosts.
        FieldUse::BrowserCheck => {
            let url = text.trim();
            if !browser_checks_on(ctx) || url.chars().any(char::is_whitespace) {
                return vec![];
            }
            st.narro_url.insert(id.clone(), url.to_string());
            vec![Cmd::Narro {
                id: id.clone(),
                kind: neil_narro::CheckKind::UiTest,
                url: url.to_string(),
            }]
        }
        // Neither leaves here: [`start_session`], [`save_note`].
        FieldUse::StartSession | FieldUse::Note => vec![],
    }
}

// ---------------------------------------------------------------------------------------
// Dialogs
// ---------------------------------------------------------------------------------------

/// The fields of the new session… dialog, read from its draft: the first line names the
/// repository and, after a blank, the place (`cloud` or `local`; none: the profile's
/// default); the lines after it are the task. `None`: a field the start needs is missing
/// or names nothing the spawn wizard lists, so nothing can start.
pub fn new_session_fields(text: &str, ctx: &ReduceCtx) -> Option<NewSession> {
    let (head, task) = text.trim().split_once('\n')?;
    let mut words = head.split_whitespace();
    let repo = words.next()?;
    let place = match words.next() {
        Some(w) => Some(w.parse::<neil_core::Location>().ok()?),
        None => None,
    };
    let task = task.trim();
    if words.next().is_some() || task.is_empty() {
        return None;
    }
    crate::next_steps::prefilled_wizard(ctx.cfg, repo, place)?;
    Some(NewSession {
        repo: repo.parse().ok()?,
        place,
        task: task.to_string(),
    })
}

/// What the new session… dialog starts ([`new_session_fields`]).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct NewSession {
    pub repo: neil_core::RepoSlug,
    pub place: Option<neil_core::Location>,
    pub task: String,
}

/// `Ctrl+Enter` in new session… (T1): classic's `Cmd::Spawn`, in the shape the spawn
/// wizard gives it when it is done, under the active login.
fn new_session(st: &mut UiState, text: &str, ctx: &ReduceCtx) -> Vec<Cmd> {
    let Some(f) = new_session_fields(text, ctx) else {
        return vec![];
    };
    let profile = Some(st.profile.clone()).filter(|p| !p.is_empty());
    crate::recents::note(&mut st.recent_repos, &st.profile.clone(), f.repo.as_str());
    vec![Cmd::Spawn(neil_orchestrator::SpawnRequest {
        repo: Some(f.repo),
        task: f.task,
        location: f.place,
        profile,
        ..Default::default()
    })]
}

/// Opens a dialog (§9.7): `Ctrl+K` calls it for new session…; the menu (phase 9) for the
/// three that are found by name. Returns whether it opened. While it is open,
/// `StageVm::layer` is `Layer::Dialog`: text and plain `Enter` stay in the dialog (`Enter`
/// is the next field, or a new line), `Esc` closes it and keeps the draft, and only
/// `Ctrl+Enter` starts, resumes, runs or sends (T1; [`dialog_key`]).
///
/// A dialog takes the keyboard from a terminal too: what is typed into it must not reach
/// a shell.
pub fn open_dialog(st: &mut UiState, dialog: Dialog) -> bool {
    super::leave_terminal(st);
    let vm = &mut st.stage_vm;
    vm.layer = Some(Layer::Dialog(dialog));
    if !vm.drafts.iter().any(|(d, _)| *d == dialog) {
        vm.drafts.push((dialog, LineEdit::new(true)));
    }
    true
}

/// A key while dialog `d` is open. `None`: the key is not the dialog's own (`Esc`, a
/// chord that works in every field); the caller runs it as for every layer.
pub(super) fn dialog_key(
    st: &mut UiState,
    d: Dialog,
    action: Option<&'static StageAction>,
    k: &Press,
    ctx: &ReduceCtx,
) -> Option<Vec<Cmd>> {
    let at = st.stage_vm.drafts.iter().position(|(x, _)| *x == d)?;
    let buf = &mut st.stage_vm.drafts[at].1;
    let Some(action) = action else {
        edit(buf, k);
        return Some(vec![]);
    };
    if k.repeat && !action.repeats() {
        return Some(vec![]);
    }
    if draft_key(buf, action, k) {
        return Some(vec![]);
    }
    if *action != act::FIELD_SEND {
        return None;
    }
    let text = buf.text.clone();
    // The anu composer has two steps: the preview, then the post (B53).
    if d == Dialog::AnuPost {
        return Some(super::anu::commit(st, text));
    }
    let out = start(st, d, text.trim(), ctx);
    if !out.is_empty() {
        // Done: the dialog closes and its draft is used up.
        st.stage_vm.drafts.remove(at);
        st.stage_vm.layer = None;
    }
    Some(out)
}

/// `Ctrl+Enter` in a dialog (T1): the classic command of the act, when the draft names
/// what to act on (module doc, "Dialogs"). Nothing named: nothing starts and the dialog
/// stays open.
fn start(st: &mut UiState, d: Dialog, text: &str, ctx: &ReduceCtx) -> Vec<Cmd> {
    match d {
        Dialog::NewSession => new_session(st, text, ctx),
        Dialog::ResumeSession => {
            let mut hits =
                (st.resumable.iter()).filter(|(id, title)| id.as_str() == text || title == text);
            match (hits.next(), hits.next()) {
                (Some((id, _)), None) => vec![Cmd::Resume(id.clone())],
                _ => vec![],
            }
        }
        Dialog::RunWorkflow => match st.workflows.iter().find(|w| *w == text).cloned() {
            Some(name) => {
                st.wf_log_open = true;
                vec![Cmd::RunWorkflow(name)]
            }
            None => vec![],
        },
        Dialog::EditConfig => vec![Cmd::ConfigureWithClaude(None)],
        // [`dialog_key`] commits it ([`super::anu::commit`]).
        Dialog::AnuPost => vec![],
    }
}
