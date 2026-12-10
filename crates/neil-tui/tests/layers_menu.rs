//! Plan 4.1: the menu layer (palette): type narrows, Enter acts only on an arrow-chosen row.
//! Snapshots: `tests/snapshots/layers/menu_*.snap`.

use neil_tui::app::{App, Fleet};
use neil_tui::rt::input::Proto;
use neil_tui::rt::test::TestLoop;
use neil_ui::keymap::Action;
use neil_ui::palette::{PaletteItem, search};

fn shell(cols: u16, rows: u16) -> TestLoop<App> {
    TestLoop::new(App::with_fleet(Fleet::demo(20)), cols, rows)
}

fn rows(t: &TestLoop<App>) -> usize {
    t.core.app.lu.menu.rows().len()
}

#[test]
fn opens_with_every_command_and_closes_with_esc() {
    let mut t = shell(120, 40);
    t.press("ctrl+k");
    assert_eq!(t.core.app.layers.len(), 1);
    assert!(rows(&t) > 10);
    assert!(t.render().contains("Menu"));
    assert_eq!(t.core.app.lu.menu.selected(), None);
    t.press("esc");
    assert!(t.core.app.layers.is_empty());
}

#[test]
fn typing_narrows_and_backspace_widens() {
    let mut t = shell(120, 40);
    t.press("ctrl+k");
    let all = rows(&t);
    t.type_text("pin");
    t.type_text("jk");
    assert_eq!(t.core.app.selected, 0, "typed j/k belong to the field");
    t.press("backspace").press("backspace");
    let narrowed = rows(&t);
    assert!(narrowed > 0 && narrowed < all, "{narrowed} of {all}");
    assert_eq!(t.core.app.lu.menu.query(), "pin");
    assert!(
        t.core.app.lu.menu.rows()[0]
            .label
            .to_lowercase()
            .contains("pin")
    );
    t.press("backspace").press("backspace").press("backspace");
    assert_eq!(rows(&t), all);
    t.paste("zzzzqqqq");
    assert_eq!(rows(&t), 0);
    assert!(t.render().contains("No match"));
}

#[test]
fn enter_without_an_arrow_does_nothing() {
    let mut t = shell(120, 40);
    t.press("ctrl+k").type_text("pin").press("enter");
    assert_eq!(t.core.app.layers.len(), 1);
    assert!(t.core.app.lu.pending.is_empty());
}

#[test]
fn down_enter_runs_the_chosen_action_and_closes() {
    let mut t = shell(120, 40);
    t.press("ctrl+k").type_text("pin");
    let want = t.core.app.lu.menu.rows()[0].action.clone();
    t.press("down");
    assert_eq!(t.core.app.lu.menu.selected(), Some(0));
    t.press("enter");
    assert!(t.core.app.layers.is_empty());
    assert_eq!(t.core.app.lu.pending, vec![want]);
    // typing again resets the arrow choice
    t.press("ctrl+k").press("down").type_text("a");
    assert_eq!(t.core.app.lu.menu.selected(), None);
}

#[test]
fn up_wraps_to_the_last_row_and_legacy_keys_work() {
    let mut t = shell(120, 40);
    t.proto = Proto::Legacy;
    t.press("ctrl+k").press("up");
    assert_eq!(t.core.app.lu.menu.selected(), Some(rows(&t) - 1));
    t.press("ctrl+p").press("ctrl+n").press("ctrl+n");
    assert_eq!(t.core.app.lu.menu.selected(), Some(rows(&t) - 1));
    t.press("enter");
    assert_eq!(t.core.app.lu.pending.len(), 1);
}

#[test]
fn hits_extend_the_list_off_thread_seam() {
    let mut t = shell(120, 40);
    t.press("ctrl+k");
    let n = rows(&t);
    neil_tui::views::layers::menu::extend_hits(
        &mut t.core.app,
        vec![PaletteItem {
            label: "Demo hit".into(),
            detail: "note · demo".into(),
            keys: None,
            action: Action::Refresh,
            light: None,
        }],
    );
    assert_eq!(rows(&t), n + 1);
    assert_eq!(t.core.app.lu.menu.rows().last().unwrap().label, "Demo hit");
    assert_eq!(
        search(t.core.app.lu.menu.rows(), "demo hit")[0].label,
        "Demo hit"
    );
}

#[test]
fn snapshots_at_three_sizes() {
    for (c, r) in [(80, 24), (120, 40), (200, 60)] {
        let mut t = shell(c, r);
        t.press("ctrl+k").type_text("s").press("down");
        let s = t.render();
        assert!(s.contains("Menu"), "{c}x{r}:\n{s}");
        t.snapshot("layers", &format!("menu_{c}x{r}"));
    }
}
