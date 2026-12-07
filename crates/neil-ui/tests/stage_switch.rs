//! `global.layout` / `NEIL_LAYOUT` resolution, as used at start and on config reload.
use neil_ui::model::{LayoutKind, UiState, resolve_layout};

#[test]
fn env_wins_and_invalid_is_ignored() {
    use LayoutKind::*;
    assert_eq!(resolve_layout(Classic, None), Classic);
    assert_eq!(resolve_layout(Stage, None), Stage);
    assert_eq!(resolve_layout(Classic, Some("Stage")), Stage);
    assert_eq!(resolve_layout(Stage, Some(" CLASSIC ")), Classic);
    assert_eq!(resolve_layout(Stage, Some("bogus")), Stage);
    assert_eq!(resolve_layout(Classic, Some("")), Classic);
}

#[test]
fn switch_round_trips_through_reload() {
    let mut st = UiState::default();
    assert_eq!(st.layout, LayoutKind::Classic);
    for cfg in [LayoutKind::Stage, LayoutKind::Classic, LayoutKind::Stage] {
        st.layout = resolve_layout(cfg, None);
        assert_eq!(st.layout, cfg);
    }
}
