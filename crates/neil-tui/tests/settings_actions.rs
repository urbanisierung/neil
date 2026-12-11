//! 06-setup: the two action rows at the end of the Settings sections ("Setup repositories..."
//! and "Reset Neil...") and the reset dialog. Snapshots: `tests/snapshots/layers/reset_*.snap`.

use neil_tui::app::{App, Fleet};
use neil_tui::rt::test::TestLoop;
use neil_tui::views::layers::Layer;

fn open(cols: u16, rows: u16) -> TestLoop<App> {
    let app = App::with_fleet(Fleet::demo(5));
    let mut t = TestLoop::new(app, cols, rows);
    t.proto = neil_tui::rt::input::Proto::Legacy;
    t.press("ctrl+6");
    assert!(t.core.app.settings.open);
    // The sections are always listed now (E2): the action rows are the last three.
    t.press("end");
    t
}

#[test]
fn the_rows_are_listed_and_enter_opens_the_setup_layer() {
    let mut t = open(120, 40);
    let s = t.render();
    assert!(s.contains("Setup repositories..."), "{s}");
    assert!(s.contains("Reset Neil..."), "{s}");
    t.press("k").press("k").press("enter");
    assert_eq!(t.core.app.layers, vec![Layer::Scope]);
}

#[test]
fn the_config_sync_row_opens_the_sync_layer() {
    let mut t = open(120, 40);
    assert!(t.render().contains("Config sync..."));
    t.press("k").press("enter");
    assert_eq!(t.core.app.layers, vec![Layer::Sync]);
}

#[test]
fn the_reset_row_confirms_then_names_the_command_and_moves_nothing() {
    for (c, r) in [(80, 24), (120, 40)] {
        let mut t = open(c, r);
        t.press("enter");
        assert_eq!(t.core.app.layers, vec![Layer::Reset]);
        let s = t.render();
        assert!(s.contains("starts Neil from scratch"), "{s}");
        assert!(
            !s.contains("neil reset [--with-config]"),
            "not before confirm:\n{s}"
        );
        t.snapshot("layers", &format!("reset_confirm_{c}x{r}"));
        t.press("enter");
        let s = t.render();
        assert!(s.contains("run: neil reset [--with-config]"), "{s}");
        assert!(s.contains("Nothing has been moved"), "{s}");
        t.snapshot("layers", &format!("reset_command_{c}x{r}"));
        t.press("esc");
        assert!(t.core.app.layers.is_empty());
    }
}

#[test]
fn esc_cancels_the_confirm() {
    let mut t = open(120, 40);
    t.press("enter").press("esc");
    assert!(t.core.app.layers.is_empty());
    assert!(
        !t.core.app.settings.open,
        "the lens made room for the dialog"
    );
}
