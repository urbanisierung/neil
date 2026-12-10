//! Plan 4.2: help (`?`, F1) and the capabilities dialog, generated from the registry.
//! Snapshots: `tests/snapshots/layers/help_*`, `tests/snapshots/dialogs/capabilities_*`.

use neil_core::config::Config;
use neil_tui::app::{App, Fleet};
use neil_tui::rt::RtMsg;
use neil_tui::rt::test::TestLoop;
use neil_tui::views::layers::Layer;
use neil_ui::keymap::{Action, Keymap};

fn shell(cols: u16, rows: u16) -> TestLoop<App> {
    TestLoop::new(App::with_fleet(Fleet::demo(20)), cols, rows)
}

fn caps(cols: u16, rows: u16) -> TestLoop<App> {
    let mut t = shell(cols, rows);
    t.msg(neil_tui::Msg::Rt(RtMsg::OpenLayer(Layer::Capabilities)));
    t
}

#[test]
fn question_mark_opens_and_esc_closes() {
    let mut t = shell(120, 40);
    t.press("?");
    assert_eq!(t.core.app.layers, vec![Layer::Help]);
    let s = t.render();
    assert!(s.contains("Help") && s.contains("Search:"), "{s}");
    t.press("esc");
    assert!(t.core.app.layers.is_empty());
    // `?` again closes while the search is empty
    t.press("?").press("?");
    assert!(t.core.app.layers.is_empty());
}

#[test]
fn typing_filters_and_esc_clears_then_closes() {
    let mut t = shell(120, 40);
    t.press("?");
    let before = t.render();
    t.type_text("palette");
    let s = t.render();
    assert!(s.contains("palette▏"), "{s}");
    assert_ne!(before, s);
    assert!(s.to_lowercase().contains("palette"));
    t.type_text("zzzz");
    assert!(t.render().contains("no shortcut matches"));
    t.press("backspace")
        .press("backspace")
        .press("backspace")
        .press("backspace");
    assert!(t.render().contains("palette▏"));
    t.press("esc");
    assert_eq!(t.core.app.layers.len(), 1, "first Esc clears the search");
    assert!(t.render().contains("type to search"));
    t.press("esc");
    assert!(t.core.app.layers.is_empty());
}

#[test]
fn paste_goes_to_the_search() {
    let mut t = shell(120, 40);
    t.press("?").paste("pal\nette");
    assert!(t.render().contains("palette▏"));
}

#[test]
fn pgdn_pages_and_pgup_returns() {
    let mut t = shell(80, 24);
    t.press("?");
    let first = t.render();
    assert!(first.contains("page 1/"), "{first}");
    t.press("pagedown");
    let second = t.render();
    assert!(second.contains("page 2/"), "{second}");
    assert_ne!(first, second);
    t.press("pageup");
    assert_eq!(t.render(), first);
    // arrows scroll a line
    t.press("down");
    assert_ne!(t.render(), first);
}

#[test]
fn f1_in_help_shows_how_do_i() {
    let mut t = shell(120, 40);
    t.press("?").press("f1");
    let s = t.render();
    assert!(s.contains("[How do I…]"), "{s}");
    t.press("tab");
    assert_eq!(t.core.app.layers, vec![Layer::Capabilities]);
    t.press("tab");
    assert_eq!(t.core.app.layers, vec![Layer::Help]);
}

/// The unfiltered help (all pages) lists every entry of the registry's sections.
#[test]
fn every_line_comes_from_the_registry() {
    let (km, cfg) = (Keymap::defaults(), Config::default());
    let sections = neil_ui::help::sections(&km, &cfg);
    assert!(sections.iter().map(|s| s.hints.len()).sum::<usize>() > 20);
    let mut t = shell(200, 60);
    t.press("?");
    let mut all = String::new();
    for _ in 0..30 {
        all.push_str(&t.render());
        t.press("pagedown");
    }
    for s in &sections {
        assert!(all.contains(&s.title), "section {}", s.title);
        for h in &s.hints {
            let label: String = h.label.chars().take(20).collect();
            assert!(all.contains(&label), "{} / {}", h.keys, h.label);
        }
    }
    // a default binding shows with the key the keymap reports
    let key = km.key_for(&Action::Palette).expect("palette has a key");
    assert!(all.contains(&key), "{key}");
}

#[test]
fn capabilities_rows_come_from_the_registry_and_run_goes_to_pending() {
    let mut t = caps(120, 40);
    let s = t.render();
    assert!(s.contains("Capabilities") && s.contains("Filter:"), "{s}");
    let rows = neil_ui::capabilities::rows(
        &neil_core::capabilities::Ctx {
            cfg: &Config::default(),
            checklist: None,
            workflows: 0,
            tools: 0,
            plugins: 0,
        },
        None,
    );
    assert!(s.contains(&rows[0].title[..10]) || s.contains("Sessions"));
    t.press("down").press("enter");
    assert!(t.core.app.layers.is_empty(), "Run closes the dialog");
    assert_eq!(t.core.app.lu.pending.len(), 1);
}

#[test]
fn capabilities_filter_and_esc() {
    let mut t = caps(120, 40);
    t.press("/").type_text("rules");
    let s = t.render();
    assert!(s.contains("rules▏") && !s.contains("/ to filter"), "{s}");
    t.press("esc");
    assert_eq!(t.core.app.layers, vec![Layer::Capabilities]);
    t.press("esc");
    assert!(t.core.app.layers.is_empty());
}

#[test]
fn snapshots() {
    for (c, r) in [(80, 24), (120, 40), (200, 60)] {
        let mut t = shell(c, r);
        t.press("?");
        t.snapshot("layers", &format!("help_{c}x{r}"));
        let t = caps(c, r);
        t.snapshot("dialogs", &format!("capabilities_{c}x{r}"));
    }
    let mut t = shell(120, 40);
    t.press("?").type_text("quit");
    t.snapshot("layers", "help_search_120x40");
}
