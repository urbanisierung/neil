//! The anu composer in Stage (stage-spec §9.6, §9.7; B53): the classic `Mode::AnuCompose`
//! and `Mode::AnuPreview` as one dialog ([`Dialog::AnuPost`]), found by name ("post to
//! anu…"), and the identities by name ("anu: use identity …").
//!
//! Posting leaves Neil, so it goes the way of every outside act of a dialog (§10): only
//! `Ctrl+Enter` commits, and here it takes two of them.
//! 1. `Ctrl+Enter` on a draft asks the app for the preview (`AnuAct::Preview`: a local
//!    render, no network; the app answers through [`crate::anu_previewed`]). Nothing is
//!    posted; the dialog stays.
//! 2. The dialog shows the preview and its code. `Ctrl+Enter` again, on exactly the text
//!    the preview showed, posts it with that code (`AnuAct::Post`, the one place a post is
//!    emitted, as in classic). The dialog closes and its draft is used up.
//!
//! An edit after the preview makes it stale: it is not shown, and the next `Ctrl+Enter` asks
//! for a new one. A held `Ctrl+Enter` (a repeat event) does nothing (F5). `Esc` closes the
//! dialog and keeps the draft (§9.7); the preview goes with it.
use super::{Dialog, Layer, menu::MenuRow, menu::Target};
use crate::{AnuAct, Cmd, Toast, UiState};

/// What "post to anu…" says with no identity for the profile.
pub const OFF: &str = "No anu identity for this profile (add one with `neil anu`)";

/// The preview the app rendered for `text` (`StageVm::anu_preview`).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Preview {
    pub text: String,
    /// The confirm code the post carries.
    pub code: String,
    /// The rendered post, as it will look.
    pub render: String,
}

fn draft(st: &UiState) -> Option<&str> {
    (st.stage_vm.drafts.iter())
        .find(|(d, _)| *d == Dialog::AnuPost)
        .map(|(_, e)| e.text.as_str())
}

/// The preview of the draft as it is now; `None` when there is none or it is stale.
pub fn preview(st: &UiState) -> Option<&Preview> {
    let p = st.stage_vm.anu_preview.as_ref()?;
    (draft(st) == Some(p.text.as_str())).then_some(p)
}

/// The identity posts go out as.
pub fn active(st: &UiState) -> Option<&str> {
    st.anu.iter().find(|a| a.active).map(|a| a.name.as_str())
}

/// The menu rows of the identities that are not in use.
pub(super) fn rows(st: &UiState) -> Vec<MenuRow> {
    (st.anu.iter().filter(|a| !a.active))
        .map(|a| MenuRow {
            label: format!("anu: use identity {}", a.name),
            detail: match &a.handle {
                Some(h) => format!("anu · {h}"),
                None => "anu".into(),
            },
            chord: None,
            target: Target::AnuUse(a.name.clone()),
        })
        .collect()
}

/// `Ctrl+Enter` in the dialog (module doc).
pub(super) fn commit(st: &mut UiState, text: String) -> Vec<Cmd> {
    if text.trim().is_empty() {
        st.toast = Some(Toast::warn("Nothing to post — write something first"));
        return vec![];
    }
    if let Some(p) = preview(st).cloned() {
        let vm = &mut st.stage_vm;
        vm.drafts.retain(|(d, _)| *d != Dialog::AnuPost);
        vm.layer = None;
        vm.anu_preview = None;
        return vec![Cmd::Anu(AnuAct::Post {
            text: p.text,
            code: p.code,
        })];
    }
    st.stage_vm.anu_preview = None;
    vec![Cmd::Anu(AnuAct::Preview(text))]
}

/// The app rendered the preview of `text`: kept while the dialog is open with exactly that
/// draft. Returns whether it was taken.
pub fn previewed(st: &mut UiState, text: &str, code: &str, render: &str) -> bool {
    let open = st.stage_vm.layer == Some(Layer::Dialog(Dialog::AnuPost));
    if !open || draft(st) != Some(text) {
        return false;
    }
    st.stage_vm.anu_preview = Some(Preview {
        text: text.into(),
        code: code.into(),
        render: render.into(),
    });
    true
}
