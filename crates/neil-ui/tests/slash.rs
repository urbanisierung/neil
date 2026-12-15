//! Claude slash commands in the palette and the reducer (no live guard here: the refusal
//! paths; the send path is the existing `SendLine`).
mod common;
use common::*;
use neil_core::Light;
use neil_ui::{Action, Mode, ReduceCtx, UiState, lineedit::LineEdit, palette, reduce};

#[test]
fn slash_items_free_entry_and_refusal() {
    let c = cfg();
    let mut v = view("a", Light::Green, "working", None);
    v.facts.status = "running".into();
    let mut st = UiState::default();
    let items = palette::snapshot(&st, &c, Some(&v), None, 0);
    assert!(
        items
            .iter()
            .any(|i| i.label == "/review" && i.detail.starts_with("claude · built-in"))
    );
    assert!(items.iter().any(|i| i.action == Action::SlashPicker));
    st.palette = items;
    st.mode = Mode::Palette;
    st.input = LineEdit::with_text("/", false);
    let hits = palette::hits(&st);
    assert!(hits.iter().all(|i| matches!(i.action, Action::Slash(_))));
    st.input = LineEdit::with_text("/myplugin:go 3", false);
    let hits = palette::hits(&st);
    assert_eq!(hits.len(), 1);
    assert_eq!(hits[0].action, Action::SlashLine("/myplugin:go 3".into()));
    st.input = LineEdit::with_text("/review", false);
    assert!(
        palette::hits(&st)
            .iter()
            .all(|i| !matches!(i.action, Action::SlashLine(_)))
    );
    // Not live: nothing is sent, a toast says why.
    let ctx = ReduceCtx {
        cfg: &c,
        guard: &|_| None,
        has_decision: &|_| false,
        view: &|_| None,
        screen: &|_| None,
        now: 0,
    };
    st.mode = Mode::Normal;
    assert!(reduce(&mut st, Action::Slash("cost".into()), &ctx).is_empty());
    assert!(st.toast.is_some());
}
