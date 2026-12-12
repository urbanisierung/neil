//! `global.layout` is a no-op (PLAN 17.3): Stage is the only layout. A config or
//! `NEIL_LAYOUT` that asks for the classic layout gets Stage and one notice at start.
use neil_core::config::UiLayout;
use neil_ui::model::{CLASSIC_GONE, classic_in};

#[test]
fn classic_asked_by_the_file_or_the_environment() {
    use UiLayout::*;
    assert!(!classic_in(Stage, None));
    assert!(classic_in(Classic, None));
    assert!(classic_in(Stage, Some(" CLASSIC ")));
    assert!(!classic_in(Classic, Some("Stage")), "the environment wins");
    assert!(
        classic_in(Classic, Some("bogus")),
        "an invalid value is ignored"
    );
    assert!(!classic_in(Stage, Some("")));
}

#[test]
fn the_notice_names_the_key() {
    assert!(CLASSIC_GONE.contains("layout = \"classic\""));
    assert!(CLASSIC_GONE.len() <= 110, "one prose line (§18)");
}
