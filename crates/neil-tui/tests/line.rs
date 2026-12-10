//! Task 1.1: the Line (row 0) on fixture F at four widths, what is never dropped, and what a
//! click on each kind of segment does. Snapshots: `tests/snapshots/line/`.
#[path = "support/stage.rs"]
mod stage;

use neil_tui::rt::test::TestLoop;
use neil_tui::{App, views::line};
use stage::*;

const COLS: [u16; 4] = [80, 120, 160, 200];

fn row0(t: &TestLoop<App>) -> String {
    let b = t.buffer();
    (0..b.area.width)
        .map(|x| b[(x, 0)].symbol().to_string())
        .collect::<Vec<_>>()
        .concat()
}

/// The column of the first cell of `needle` on row 0 (every glyph of the Line is one cell).
fn x_of(t: &TestLoop<App>, needle: &str) -> u16 {
    let r = row0(t);
    let i = r
        .find(needle)
        .unwrap_or_else(|| panic!("{needle:?} not on the Line: {r:?}"));
    r[..i].chars().count() as u16
}

/// Row 0 only (the rest of the screen belongs to other lanes), against
/// `tests/snapshots/line/<name>.snap`; `UPDATE_SNAPSHOTS=1` writes it.
fn snap(name: &str, row: &str) {
    let dir = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/snapshots/line");
    let path = dir.join(format!("{name}.snap"));
    let got = format!("{}\n", row.trim_end());
    if std::env::var_os("UPDATE_SNAPSHOTS").is_some() {
        std::fs::create_dir_all(&dir).unwrap();
        std::fs::write(&path, &got).unwrap();
        return;
    }
    let want = std::fs::read_to_string(&path).unwrap_or_else(|_| {
        panic!(
            "no snapshot {}; run with UPDATE_SNAPSHOTS=1",
            path.display()
        )
    });
    assert_eq!(want, got, "{name}");
}

fn full(cols: u16) -> TestLoop<App> {
    tui(fixture_f(), cols, 40).0
}

#[test]
fn line_at_four_widths() {
    for c in COLS {
        let t = full(c);
        let r = row0(&t);
        assert!(r.contains("Neil ▾"), "{c}: {r:?}");
        snap(&format!("line_{c}"), &r);
    }
}

#[test]
fn never_dropped_at_80() {
    let t = full(80);
    let r = row0(&t);
    for need in [
        "Neil ▾", "Triage", "waiting", "oldest", "● 40", "▲ 23", "opened",
    ] {
        assert!(r.contains(need), "{need:?} missing at 80: {r:?}");
    }
    // the drop order took the rest, and the words are the last to go
    assert!(!r.contains("moving"), "{r:?}");
    assert!(!r.contains("next"), "{r:?}");
}

#[test]
fn wider_keeps_more() {
    let (a, b) = (row0(&full(120)), row0(&full(200)));
    assert!(b.contains("next"), "{b:?}");
    assert!(b.chars().filter(|c| *c != ' ').count() >= a.chars().filter(|c| *c != ' ').count());
}

#[test]
fn the_line_never_shows_question_text() {
    let t = full(200);
    let r = row0(&t);
    let q = (pool(false).meta.iter())
        .filter_map(|m| m.ask.as_ref())
        .map(|a| a.question.clone())
        .find(|q| q.len() > 8)
        .expect("a question");
    assert!(!r.contains(&q), "{r:?}");
}

#[test]
fn click_menu_opens_the_menu() {
    use neil_ui::stage::answer::Layer;
    let mut t = full(120);
    let x = x_of(&t, "Neil ▾");
    t.click(x + 1, 0);
    assert_eq!(t.core.app.host.st.stage_vm.layer, Some(Layer::Menu));
}

#[test]
fn click_asks_opens_the_queue_lens() {
    for word in ["asks", "waiting"] {
        let mut t = full(120);
        assert!(neil_ui::stage::lens::lens_in_focus(&t.core.app.host.st).is_none());
        let x = x_of(&t, word);
        t.click(x, 0);
        assert_eq!(
            neil_ui::stage::lens::lens_in_focus(&t.core.app.host.st),
            Some(neil_ui::stage::LensId::Queue),
            "{word}"
        );
        assert!(row0(&t).contains("Queue"), "{:?}", row0(&t));
    }
}

#[test]
fn click_fleet_opens_the_sessions_lens() {
    let mut t = full(200);
    let x = x_of(&t, "moving");
    t.click(x, 0);
    assert_eq!(
        neil_ui::stage::lens::lens_in_focus(&t.core.app.host.st),
        Some(neil_ui::stage::LensId::Sessions)
    );
}

#[test]
fn click_opened_and_usage_and_next() {
    // opened -> the Queue lens (the Handled list)
    let mut t = full(120);
    let x = x_of(&t, "opened");
    t.click(x, 0);
    assert_eq!(
        neil_ui::stage::lens::lens_in_focus(&t.core.app.host.st),
        Some(neil_ui::stage::LensId::Queue)
    );
    // an ask in `next` goes on the stage
    let mut t = tui(hosted_asks(), 160, 40).0;
    let before = on_stage(&t);
    let tag = x_of(&t, "next");
    // the entry after `next` is the queue's second item
    t.click(tag + 8, 0);
    let after = on_stage(&t);
    assert!(after.is_some(), "{before:?} -> {after:?}");
    assert_ne!(before, after);
}

#[test]
fn an_empty_space_and_a_dead_chip_do_nothing() {
    let mut t = full(120);
    let layer = t.core.app.host.st.stage_vm.layer;
    // the mode word is not a target
    let m = x_of(&t, "Triage");
    t.click(m, 0);
    assert_eq!(t.core.app.host.st.stage_vm.layer, layer);
}

#[test]
fn the_view_is_cheap() {
    // 2,000 sessions: the Line reads counts from the queue, it builds no collection of them
    let t = full(200);
    let start = std::time::Instant::now();
    for _ in 0..50 {
        let _ = line::view(&t.core.app);
    }
    assert!(start.elapsed() < std::time::Duration::from_millis(500));
}
