//! The hub views as lenses (stage-spec §9.5, §12.4; PLAN task 11.2): pull requests, Feed,
//! Ledger, Diary and Settings. "Each shows the existing view body inside the lens frame
//! of §9.1 with the keys of §12.4." The lens has no rows of its own: the body is the view's
//! (`views::screen`, drawn by the one `ViewScreen` component), the selection is the list
//! of the view (`hub.<view>.list`), and a key of the lens is the key of the view
//! (`views::reduce_in`). Nothing here is a second reducer, and nothing is a second gate.
//!
//! - **Keys.** Row keys move the view's list; `Enter` opens the row (a session on the
//!   stage, an external pull request in the browser, the form of Settings); `[` `]` are
//!   the group heads (pull requests) or the periods (Ledger); `v` the list mode; `r`
//!   reloads the view; `/` is the filter field of the lens (its text is the view's
//!   filter, [`filtered`]); `Space` toggles the switch under the cursor in Settings.
//! - **Approve (I9).** `Shift+A`, `Shift+M` and `Ctrl+Shift+A` in the PR lens call the
//!   classic keys of the view (`views::prs`: `approve_one`, `auto_merge`, `approve_all`,
//!   with their gate: not mine, policy, ready, head known). The classic confirm they open
//!   is taken over by the stage confirm of the pane ([`Confirm::ApprovePrs`]): the same
//!   targets, each pinned to the head shown then. It leaves on `Ctrl+Enter` only, never
//!   on a repeat event, and every other key closes it (T2). At the commit each target is
//!   checked again against the gate ([`accept`]).
//! - **Start of the selection (§9.1, S4).** The PR lens lists what is ready to approve
//!   first: when it is opened the selection is the first row that passes the gate of
//!   approve all, else the first row that is no group head.
//! - **Settings.** The draft is the view's (`hub.settings.edits`): it stays when the lens
//!   is left, and the Line shows `settings: unsaved` (`line.rs`). `Shift+X` asks to
//!   discard it ([`Confirm::DiscardSettings`]); `Ctrl+Enter` does. Saving is not a key
//!   of the lens (it is `Ctrl+S` in the Settings view of the classic layout).
//! - **Text fields (B53).** An act of the view that opens a field of its own text (a value,
//!   an id or a name of the Settings form; a topic, a learning or a note of the Diary; a
//!   learning of the Ledger) opens the text field over the stage ([`super::text_field`]),
//!   which the view's own commit ends. Save and undo the last save of Settings are by
//!   name and through a confirm ([`Confirm::WriteSettings`]). Any other mode the view
//!   would set is closed again and the toast says so: the lens never holds a field it
//!   cannot type in.
use super::{Confirm, LensId, ObjectRef, StageAction, act};
use crate::{
    Action, Cmd, ReduceCtx, UiState,
    lineedit::LineEdit,
    model::{ConfirmKind, Mode, Toast},
    registry::ViewId,
    views::{self, ledger, list, prs, settings},
};
use std::collections::BTreeSet;

/// The hub view the lens in focus shows.
pub fn view_in_focus(st: &UiState) -> Option<ViewId> {
    super::lens::lens_in_focus(st).and_then(LensId::view)
}

/// Whether the Settings lens is in focus.
pub(super) fn in_settings(st: &UiState) -> bool {
    super::lens::lens_in_focus(st) == Some(LensId::Settings)
}

/// §9.5: the Settings lens was in focus before the event (`was`) and is not now, and the
/// draft is not empty: the notice says it is kept and names the key back, the registry's
/// chord for the lens (`Ctrl+,`; the mockups of round 5 had `Alt+,`).
pub(super) fn note_draft_kept(st: &mut UiState, was: bool) {
    if !was || in_settings(st) || settings::changes(st) == 0 {
        return;
    }
    let chord = super::Scope::all().into_iter().find_map(|s| {
        s.bindings()
            .iter()
            .find(|b| b.action.is_some_and(|a| a == &act::SETTINGS))
            .map(|b| super::keys::key_words(&b.chord))
    });
    let Some(chord) = chord else { return };
    st.stage_vm.notice = Some(super::Notice::DraftKept { chord });
}

/// The lens was opened (§9.1): the selection starts at the first row that is not a group
/// head; in the PR lens at the first row that is ready to approve.
pub(super) fn opened(st: &mut UiState, lens: LensId) {
    let Some(v) = lens.view() else { return };
    let rows = views::rows_of(st, v);
    let vis = list::visible(&rows, views::list_of(st, v));
    let ready: BTreeSet<String> = match v {
        ViewId::Prs => (prs::approvable(&st.hub.data.prs).iter())
            .map(|t| format!("{}#{}", t.repo, t.number))
            .collect(),
        _ => BTreeSet::new(),
    };
    let at = (vis.iter().position(|r| !r.header && ready.contains(&r.key)))
        .or_else(|| vis.iter().position(|r| !r.header))
        .unwrap_or(0);
    let l = views::list_mut(st, v);
    l.sel = at;
    l.insp_top = 0;
}

/// The filter of the lens changed: it is the filter of the view, and the selection starts
/// again (the view's own rule for its field).
pub(super) fn filtered(st: &mut UiState, lens: LensId) {
    let Some(v) = lens.view() else { return };
    let text = super::lens::state(st, lens).map_or_else(String::new, |s| s.filter.text.clone());
    let l = views::list_mut(st, v);
    if l.filter.text != text {
        l.filter = LineEdit::with_text(&text, false);
    }
    l.editing = false;
    l.sel = 0;
}

/// `Esc` in a hub lens: the layer of the view that is open (a Settings prompt, picker or
/// an entry) is peeled first. Returns whether it was one. Settings leaves with its draft
/// kept (§9.5): the classic leave prompt is not asked.
pub(super) fn peel(st: &mut UiState, ctx: &ReduceCtx) -> bool {
    if view_in_focus(st) != Some(ViewId::Settings) {
        return false;
    }
    let s = &st.hub.settings;
    let open = s.prompt.is_some() || s.picker.is_some() || s.focus != settings::Focus::Sections;
    if !open {
        return false;
    }
    let before = st.mode.clone();
    let out = views::reduce_in(ViewId::Settings, st, &Action::Cancel, ctx);
    drop(out);
    settle(st, ViewId::Settings, &before);
    true
}

/// Stage actions that are keys of a lens whose view has no use for them: they do nothing
/// there, they do not lock the pane.
pub(super) fn idle(a: &StageAction) -> bool {
    [
        &act::EXTEND_DOWN,
        &act::EXTEND_UP,
        &act::GO_TYPE,
        &act::SORT,
        &act::TERMINAL_VIEW,
        &act::ARCHIVE,
        &act::ARCHIVE_MARKED,
        &act::UNREAD,
        &act::COLLAPSE,
        &act::SNOOZE,
        &act::PIN,
        &act::MUTE,
        &act::GROUP_MOVE_TO,
        &act::GROUP_NEW,
        &act::GROUP_RENAME,
        &act::GROUP_UP,
        &act::GROUP_DOWN,
        &act::MARK,
    ]
    .into_iter()
    .any(|x| x == a)
}

/// A key of the hub lens `lens`, whose view is `v` (§12.4). `None`: not a key of a lens
/// (a key of §12.1 that the pane takes).
pub(super) fn key(
    st: &mut UiState,
    lens: LensId,
    v: ViewId,
    action: &'static StageAction,
    ctx: &ReduceCtx,
) -> Option<Vec<Cmd>> {
    let is = |a: &StageAction| action == a;
    let classic = |a: Action| Some(a);
    let mapped = if is(&act::ROW_DOWN) {
        classic(Action::SelectDown)
    } else if is(&act::ROW_UP) {
        classic(Action::SelectUp)
    } else if is(&act::ROW_HOME) {
        classic(Action::SelectBy(i32::MIN / 2))
    } else if is(&act::ROW_END) {
        classic(Action::SelectBy(i32::MAX / 2))
    } else if is(&act::PAGE_DOWN) {
        classic(Action::SelectBy(PAGE))
    } else if is(&act::PAGE_UP) {
        classic(Action::SelectBy(-PAGE))
    } else if is(&act::FOLD) {
        classic(Action::FoldTree)
    } else if is(&act::UNFOLD) {
        classic(Action::UnfoldTree)
    } else if is(&act::LAYOUT) {
        classic(Action::ListMode)
    } else if is(&act::REFRESH) {
        classic(Action::Refresh)
    } else if is(&act::ROW_OPEN) {
        return Some(open_row(st, v, ctx));
    } else if is(&act::GROUP_PREV) || is(&act::GROUP_NEXT) {
        group_step(st, v, is(&act::GROUP_NEXT));
        return Some(vec![]);
    } else if v == ViewId::Prs && is(&act::APPROVE) {
        classic(Action::Prs(prs::Act::Approve))
    } else if v == ViewId::Prs && is(&act::AUTO_MERGE) {
        classic(Action::Prs(prs::Act::AutoMerge))
    } else if v == ViewId::Prs && is(&act::APPROVE_ALL) {
        classic(Action::Prs(prs::Act::ApproveAll))
    } else if v == ViewId::Prs && is(&act::PR_SCOPE) {
        classic(Action::Prs(prs::Act::ToggleScope))
    } else if v == ViewId::Prs && is(&act::START_SESSION_ON) {
        start_on_selected(st, ctx);
        return Some(vec![]);
    } else if v == ViewId::Ledger && is(&act::PERIOD_PREV) {
        classic(Action::Ledger(ledger::Act::PeriodPrev))
    } else if v == ViewId::Ledger && is(&act::PERIOD_NEXT) {
        classic(Action::Ledger(ledger::Act::PeriodNext))
    } else if v == ViewId::Settings && is(&act::MARK) {
        classic(Action::Settings(settings::Act::Toggle))
    } else if v == ViewId::Settings && is(&act::DISCARD) {
        if settings::changes(st) > 0
            && let Some(p) = st.stage_vm.pane_mut()
        {
            p.input.confirm = Some(Confirm::DiscardSettings);
        }
        return Some(vec![]);
    } else if idle(action) || is(&act::PERIOD_PREV) || is(&act::PERIOD_NEXT) || is(&act::DISCARD) {
        return Some(vec![]);
    } else {
        None
    };
    let a = mapped?;
    let _ = lens;
    Some(run(st, v, &a, ctx))
}

/// `f` in the PR lens (B41): the selected pull request opens on the stage with its start a
/// session on it… field, as `f` on its pane. Nothing opens when it names nothing that can
/// start (an unknown repository); the key never locks.
fn start_on_selected(st: &mut UiState, ctx: &ReduceCtx) {
    let Some((repo, n)) = prs::selected_pr(st) else {
        return;
    };
    let o = ObjectRef::Pr(format!("{repo}#{n}"));
    if super::commit::start_on(st, &o, ctx).is_some() {
        super::open(st, o);
        super::commit::open_start(st, ctx);
    }
}

/// §9.6: the acts of a hub view that §12.4 gives no key, by their registry names. A lens
/// in focus offers them by name in the menu ([`by_name`]); the menu runs the view's own act
/// ([`run_by_name`]), with the view's own gate. An act that needs a field of its own (a
/// topic, a learning, a note, a value or an id of the Settings form) opens the text field
/// over the stage (B53, [`super::text_field`]). An act that writes the config file (save,
/// undo the last save) only opens its confirm ([`Confirm::WriteSettings`]); `Ctrl+Enter`
/// writes. Not here, on purpose: what starts a run (`diary.summarise`) and what needs a
/// dialog Stage does not have. The act that approves goes through the stage confirm
/// ([`settle`]). The second word is the label in the menu when the registry's does not name
/// the view.
const BY_NAME: &[(&str, Option<&str>)] = &[
    ("ledger.larger", None),
    ("ledger.smaller", None),
    ("ledger.usd", None),
    ("ledger.learning_accept", None),
    ("ledger.learning_reject", None),
    ("ledger.learning_copy", None),
    ("ledger.learning_edit", Some("ledger: edit the learning…")),
    ("ledger.learning_add", Some("ledger: add a learning…")),
    ("feed.mark_read", None),
    ("feed.mark_all_read", None),
    ("feed.toggle_pause", None),
    ("prs_toggle_watch_filter", None),
    ("prs_toggle_mark", None),
    ("prs_approve_selected", None),
    ("diary.accept", None),
    ("diary.reject", None),
    ("diary.topic", Some("diary: assign a topic… (area / topic)")),
    ("diary.learning", Some("diary: add a learning…")),
    ("diary.note", Some("diary: edit the note…")),
    ("diary.memory", Some("diary: memory files of the repo")),
    ("settings.save", Some("settings: save the draft…")),
    ("settings.undo", Some("settings: undo the last save…")),
    (
        "settings.reset",
        Some("settings: reset the value (removes the key)"),
    ),
    ("settings.diff", Some("settings: show the draft as a diff")),
    ("settings.add", Some("settings: add an entry…")),
    ("settings.rename", Some("settings: rename the entry…")),
    (
        "settings.make_default",
        Some("settings: make the entry the default"),
    ),
];

/// The rows the menu offers by name while a hub lens is in focus: the label of the
/// registry row and its act. Nothing while another object has the stage.
pub(super) fn by_name(st: &UiState) -> Vec<(&'static str, Action)> {
    let Some(v) = view_in_focus(st) else {
        return vec![];
    };
    (BY_NAME.iter())
        .filter_map(|(n, label)| {
            let s = crate::registry::SPECS.iter().find(|s| s.name == *n)?;
            Some((s, label.unwrap_or(s.label)))
        })
        .filter(|(s, _)| s.scope == crate::registry::Scope::View(v))
        .map(|(s, label)| (label, (s.action)()))
        .collect()
}

/// A row of [`by_name`], chosen in the menu: the view's act on the lens in focus. Save and
/// undo the last save only open their confirm (§10).
pub(super) fn run_by_name(st: &mut UiState, a: &Action, ctx: &ReduceCtx) -> Vec<Cmd> {
    let write = match a {
        Action::Settings(settings::Act::Save) => Some(super::SettingsWrite::Save),
        Action::Settings(settings::Act::Undo) => Some(super::SettingsWrite::Undo),
        _ => None,
    };
    if let Some(w) = write {
        let why = match w {
            super::SettingsWrite::Save if settings::changes(st) == 0 => {
                Some("Nothing to save: the draft is empty")
            }
            super::SettingsWrite::Undo if !st.hub.data.settings.can_undo => Some("No save to undo"),
            _ if st.hub.data.settings.read_only.is_some() => {
                Some("The config file cannot be written here")
            }
            _ => None,
        };
        match (why, st.stage_vm.pane_mut()) {
            (Some(m), _) => st.toast = Some(Toast::warn(m)),
            (None, Some(p)) => p.input.confirm = Some(Confirm::WriteSettings(w)),
            (None, None) => {}
        }
        return vec![];
    }
    let Some(v) = view_in_focus(st) else {
        return vec![];
    };
    // The view's reducer is the classic one: with no row or no data it does nothing, and a
    // row of the menu must not end in nothing.
    let (hub, mode) = (st.hub.clone(), format!("{:?}", st.mode));
    let out = run(st, v, a, ctx);
    if out.is_empty() && st.hub == hub && format!("{:?}", st.mode) == mode {
        st.toast = Some(crate::Toast::warn(
            "Nothing to do here: no row or data for it",
        ));
    }
    out
}

/// Rows a `PgUp` or `PgDn` moves.
const PAGE: i32 = 10;

/// An action of the view, by the view's reducer. A mode the view opens that the lens
/// cannot hold is settled ([`settle`]).
fn run(st: &mut UiState, v: ViewId, a: &Action, ctx: &ReduceCtx) -> Vec<Cmd> {
    let before = st.mode.clone();
    let out = views::reduce_in(v, st, a, ctx).unwrap_or_default();
    settle(st, v, &before);
    out
}

/// `Enter` on the row (§12.4): a row of a session opens it on the stage, with `Esc` back
/// to the lens; any other row is the view's own `Enter` (an external pull request opens
/// in the browser, a header folds, Settings opens its section).
fn open_row(st: &mut UiState, v: ViewId, ctx: &ReduceCtx) -> Vec<Cmd> {
    let rows = views::rows_of(st, v);
    let row = list::selected(&rows, views::list_of(st, v));
    if let Some(id) = row.filter(|r| !r.header).and_then(|r| r.session) {
        super::open(st, ObjectRef::Session(id));
        return vec![];
    }
    run(st, v, &Action::AnswerEnter, ctx)
}

/// `[` `]` in the lens: the first row of the group before or after (§12.4). With no group
/// below the key does nothing; with no head above `[` goes to the first row.
fn group_step(st: &mut UiState, v: ViewId, next: bool) {
    let rows = views::rows_of(st, v);
    let vis = list::visible(&rows, views::list_of(st, v));
    let at = views::list_of(st, v).sel.min(vis.len().saturating_sub(1));
    let first_of = |h: usize| (h + 1..vis.len()).find(|i| !vis[*i].header);
    let head_before = |i: usize| (0..i).rev().find(|h| vis[*h].header);
    let to = if next {
        (at + 1..vis.len())
            .find(|i| vis[*i].header)
            .and_then(first_of)
    } else {
        match head_before(at) {
            None => (0..at).find(|i| !vis[*i].header),
            Some(h) => first_of(h).filter(|f| *f < at).or_else(|| {
                head_before(h)
                    .and_then(first_of)
                    .or_else(|| (0..h).find(|i| !vis[*i].header))
            }),
        }
    };
    if let Some(to) = to {
        views::list_mut(st, v).sel = to;
    }
}

/// The mode the view opened over the lens, after one of its keys. The stage has the
/// confirms of the PR lens ([`Confirm`]): the classic confirm is taken over with its
/// targets, and the mode is closed. A mode with a field the lens cannot type in (a value
/// of the form, a note) is closed too, and the toast says where to do it.
fn settle(st: &mut UiState, v: ViewId, before: &Mode) {
    if !matches!(before, Mode::Normal) || matches!(st.mode, Mode::Normal) {
        return;
    }
    let after = std::mem::replace(&mut st.mode, before.clone());
    let l = views::list_mut(st, v);
    l.editing = false;
    // B53: a field of the view's own text (a Settings value, a diary prompt, a note) opens
    // as the text field over the stage ([`super::text_field`]).
    if super::text_field::from_mode(st, &after) {
        return;
    }
    if v == ViewId::Settings {
        st.hub.settings.editor = None;
    }
    let confirm = match after {
        Mode::Confirm(c) => match c.kind {
            ConfirmKind::ApprovePrs(items, skipped) => Some(Confirm::ApprovePrs(items, skipped)),
            ConfirmKind::AutoMergePr(t) => Some(Confirm::AutoMergePr(t)),
            _ => None,
        },
        _ => None,
    };
    match (confirm, st.stage_vm.pane_mut()) {
        (Some(c), Some(p)) => p.input.confirm = Some(c),
        _ => {
            st.toast = Some(Toast::warn(
                "This key needs a text field, which this lens does not have yet",
            ));
        }
    }
}

/// `Ctrl+Enter` in the confirm of a hub lens: the command the classic confirm gives for
/// the same act. Each pull request is checked against the gate again (it may have changed
/// while the confirm was open) and goes at the head shown when the key was pressed; the
/// app writes only if that is still the head (`PrWrite`).
pub(super) fn accept(st: &mut UiState, c: Confirm) -> Vec<Cmd> {
    match c {
        Confirm::ApprovePrs(items, skipped) => {
            let d = &st.hub.data.prs;
            let items: Vec<_> = (items.into_iter())
                .filter(|t| {
                    let one = BTreeSet::from([(t.repo.clone(), t.number)]);
                    !prs::selected(d, &one).0.is_empty()
                })
                .collect();
            if items.is_empty() {
                return vec![];
            }
            // Sent: the marks are done with, as classic.
            st.hub.prs.marked.clear();
            vec![Cmd::ApprovePrs(items, skipped)]
        }
        Confirm::AutoMergePr(t) => {
            if prs::auto_mergeable(&st.hub.data.prs, &t) {
                vec![Cmd::AutoMergePr(t)]
            } else {
                vec![]
            }
        }
        Confirm::DiscardSettings => settings::discard(st),
        // The Settings view's own save and undo: their checks again, then the writer
        // (`views::settings::io`), off the UI thread.
        Confirm::WriteSettings(w) => settings::write(st, w == super::SettingsWrite::Undo),
        _ => vec![],
    }
}

/// The words of the confirms of a hub lens (§9.7); `None`: not one of them.
pub(super) fn confirm_text(c: &Confirm) -> Option<String> {
    Some(match c {
        Confirm::ApprovePrs(items, skipped) => {
            let q = prs::approve_confirm(items, skipped);
            match items.as_slice() {
                [_] => q.title,
                _ => {
                    let named: Vec<String> = (items.iter().take(12))
                        .map(|t| format!("{}#{}", t.repo, t.number))
                        .collect();
                    let more = items.len().saturating_sub(12);
                    let more = if more > 0 {
                        format!(" and {more} more")
                    } else {
                        String::new()
                    };
                    format!("{} {}{more}", q.title, named.join(", "))
                }
            }
        }
        Confirm::AutoMergePr(t) => prs::auto_merge_confirm(t).title,
        Confirm::DiscardSettings => {
            "Discard the draft of the settings? The file is read again. Nothing is written."
                .to_string()
        }
        Confirm::WriteSettings(super::SettingsWrite::Save) => {
            "Save the draft of the settings into your config file? \"settings: undo the last save…\" puts it back."
                .to_string()
        }
        Confirm::WriteSettings(super::SettingsWrite::Undo) => {
            "Put the config file back as it was before the last save? Your draft stays."
                .to_string()
        }
        Confirm::AllowRule { .. } => return super::allow_lens::confirm_text(c),
        _ => return None,
    })
}

/// The words a hub lens shows over its body: the open confirm or the lock (§9.7), one line.
/// `None`: nothing is open.
pub fn layer_words(st: &UiState) -> Option<String> {
    (view_in_focus(st).is_some()
        || super::wf_lens::in_focus(st)
        || super::named_lens::in_focus(st).is_some()
        || super::allow_lens::in_focus(st))
    .then_some(())?;
    let p = st.stage_vm.pane()?;
    if let Some(c) = &p.input.confirm {
        let text = confirm_text(c)?;
        let k = super::keys::accept_key();
        return Some(format!("{text} {k} does it, Esc keeps."));
    }
    let typed = p.input.locked.as_ref()?;
    let words: Vec<String> = typed
        .iter()
        .map(|k| format!("`{}`", super::keys::chord_text(k)))
        .collect();
    Some(format!(
        "Keys are off. You typed {}. Nothing was sent. Esc, Ctrl+Z or Ctrl+K.",
        words.join(" ")
    ))
}
