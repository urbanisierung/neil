//! The action row, the `.` list and right click (plan 1.6): chips from the live registry,
//! every shown key dispatches, no hint for a chord a legacy terminal cannot send, clicks
//! never answer. Snapshots: `tests/snapshots/actions/`.
#[path = "support/stage.rs"]
mod stage;

use neil_tui::rt::input::{Proto, deliver};
use neil_tui::views::action_row::{self, CHIP};
use neil_tui::{App, Msg, rt::test::TestLoop};
use neil_ui::stage::answer::Layer;
use stage::*;

fn start(cols: u16, rows: u16) -> TestLoop<App> {
    let (mut t, _) = tui(hosted_asks(), cols, rows);
    let at = t.core.app.now_ms();
    t.msg(Msg::Stage(neil_tui::views::stage::Msg::Tick(at)));
    t
}

fn last_row(t: &TestLoop<App>) -> String {
    t.render().lines().last().unwrap_or_default().to_string()
}

/// Row snapshot: the bottom row only (the rest belongs to other areas).
fn snap(name: &str, text: &str) {
    let dir = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/snapshots/actions");
    let path = dir.join(format!("{name}.snap"));
    let got = format!("{}\n", text.trim_end());
    if std::env::var_os("UPDATE_SNAPSHOTS").is_some() {
        std::fs::create_dir_all(&dir).unwrap();
        std::fs::write(&path, &got).unwrap();
        return;
    }
    let want = std::fs::read_to_string(&path)
        .unwrap_or_else(|_| panic!("no snapshot {}; UPDATE_SNAPSHOTS=1\n{got}", path.display()));
    assert_eq!(want, got, "{name}");
}

fn state(t: &TestLoop<App>) -> (neil_ui::stage::StageVm, usize) {
    (
        t.core.app.host.st.stage_vm.clone(),
        t.core.app.host.unrun.len(),
    )
}

fn sends(t: &TestLoop<App>) -> usize {
    (t.core.app.host.unrun.iter())
        .filter(|c| {
            matches!(
                c,
                neil_ui::Cmd::Answer { .. } | neil_ui::Cmd::SendLine { .. }
            )
        })
        .count()
}

fn find(t: &TestLoop<App>, s: &str) -> Option<(u16, u16)> {
    let r = t.render();
    let (y, l) = r.lines().enumerate().find(|(_, l)| l.contains(s))?;
    Some((l[..l.find(s)?].chars().count() as u16, y as u16))
}

/// The chips on the row now, with the place of each cap on screen.
fn chips(t: &TestLoop<App>) -> action_row::Shown {
    action_row::shown(&t.core.app, t.core.app.cols)
}

fn chord_of(c: &neil_ui::stage::pane::Chip) -> String {
    let k = &c.chords[0];
    let mut s = String::new();
    for (on, m) in [(k.ctrl, "ctrl+"), (k.alt, "alt+"), (k.shift, "shift+")] {
        if on {
            s.push_str(m);
        }
    }
    s.push_str(if k.key == " " { "space" } else { &k.key });
    s
}

#[test]
fn the_row_is_the_registrys_at_three_widths() {
    for c in [80u16, 120, 200] {
        let t = start(c, 40);
        let row = last_row(&t);
        assert!(row.contains("Ctrl+Q quit"), "{c}: {row}");
        let s = chips(&t);
        assert!(!s.chips.is_empty());
        // The first act of a hosted ask, `.` and `,` are never dropped.
        assert!(row.contains("y n select"), "{c}: {row}");
        assert!(row.contains("all actions"), "{c}: {row}");
        assert!(row.contains(", menu"), "{c}: {row}");
        for ch in &s.chips {
            assert!(row.contains(&ch.label), "{c}: {} in {row}", ch.label);
        }
        snap(&format!("row_{c}"), &row);
    }
    // Wider shows more acts than narrower.
    assert!(chips(&start(200, 40)).chips.len() > chips(&start(80, 40)).chips.len());
}

#[test]
fn no_hint_for_an_unreachable_chord() {
    for open_field in [false, true] {
        for c in [80u16, 120, 200] {
            let mut t = start(c, 40);
            if open_field {
                t.press("i");
            }
            for ch in chips(&t).chips {
                for k in &ch.chords {
                    assert!(
                        deliver(&k.clone().normalized(), Proto::Legacy).is_some(),
                        "{c} field={open_field}: {} {}",
                        ch.cap,
                        ch.label
                    );
                }
            }
        }
    }
    // Whatever chord of the scope a legacy terminal cannot send has no chip.
    let t = start(200, 40);
    let scope = neil_tui::views::stage::drive::scope(&t.core.app, t.core.app.now_ms());
    let drawn = chips(&t);
    for b in scope.bindings() {
        if deliver(&b.chord.clone().normalized(), Proto::Legacy).is_none() {
            assert!(
                !drawn.chips.iter().any(|c| c.chords.contains(&b.chord)),
                "{:?} drawn",
                b.chord
            );
        }
    }
}

/// Every chip drawn dispatches: its key, pressed on a fresh stage, changes the reducer's
/// state (or sends, for the keys that send); a dim chip is the documented no-op.
#[test]
fn every_shown_key_dispatches() {
    for open_field in [false, true] {
        for c in [120u16, 200] {
            let base = start(c, 40);
            let n = {
                let mut t = start(c, 40);
                if open_field {
                    t.press("i");
                }
                chips(&t).chips.len()
            };
            assert!(n >= 3);
            for i in 0..n {
                let mut t = start(c, 40);
                if open_field {
                    t.press("i");
                }
                let ch = chips(&t).chips[i].clone();
                if ch.inert {
                    continue;
                }
                let before = state(&t);
                t.press(&chord_of(&ch));
                assert_ne!(
                    before,
                    state(&t),
                    "{c} field={open_field}: key {} ({}) did nothing",
                    ch.cap,
                    ch.label
                );
            }
            drop(base);
        }
    }
}

/// Every clickable chip dispatches as the chip of the reducer, and no click answers.
#[test]
fn every_clickable_chip_dispatches_and_no_click_sends() {
    for open_field in [false, true] {
        for c in [120u16, 200] {
            let n = {
                let mut t = start(c, 40);
                if open_field {
                    t.press("i");
                }
                chips(&t).chips.len()
            };
            let mut clicked = 0;
            for i in 0..n {
                let mut t = start(c, 40);
                if open_field {
                    t.press("i");
                }
                let ch = chips(&t).chips[i].clone();
                let y = t.core.app.rows - 1;
                let text = if ch.cap.is_empty() {
                    ch.label.clone()
                } else {
                    format!("{} {}", ch.cap, ch.label)
                };
                let (x, _) = find(&t, &text).unwrap_or_else(|| panic!("{text} on the row"));
                let hit = t.core.hits().at(x, y).map(|h| (h.id.to_string(), h.item));
                let before = state(&t);
                t.click(x, y);
                assert_eq!(sends(&t), 0, "a click sent: {text}");
                match hit {
                    Some((id, item)) => {
                        assert_eq!((id.as_str(), item), (CHIP, Some(i)), "{text}");
                        assert_ne!(
                            before,
                            state(&t),
                            "{c} field={open_field}: {text} did nothing"
                        );
                        clicked += 1;
                    }
                    // Not clickable: dim, or a key that sends (H7).
                    None => assert_eq!(before, state(&t), "{text}"),
                }
            }
            assert!(clicked >= 2, "{c} field={open_field}: {clicked}");
        }
    }
}

#[test]
fn send_chips_are_not_clickable() {
    let mut t = start(120, 40);
    t.press("y"); // selected: `Enter send` is on the row
    let s = chips(&t);
    let send = s
        .chips
        .iter()
        .position(|c| c.label == "send")
        .expect("send chip");
    let y = t.core.app.rows - 1;
    let (x, _) = find(&t, &format!("{} send", s.chips[send].cap)).expect("on the row");
    assert!(t.core.hits().at(x, y).is_none_or(|h| h.id.as_ref() != CHIP));
    t.click(x, y);
    assert_eq!(sends(&t), 0);
    assert!(answers(&t).is_empty());
}

#[test]
fn dot_opens_the_list_from_the_reducer() {
    let mut t = start(120, 40);
    t.press(".");
    assert_eq!(t.core.app.host.st.stage_vm.layer, Some(Layer::DotList));
    let screen = t.render();
    assert!(screen.contains("Actions"), "{screen}");
    let rows = neil_tui::views::stage::drive::with_ctx(&t.core.app.src, t.core.app.now_ms(), |c| {
        neil_ui::stage::dot_rows(&t.core.app.host.st, c)
    });
    assert!(rows.len() > 5);
    for r in &rows {
        assert!(screen.contains(r.action.label), "{}", r.action.label);
    }
    snap("dot_list_120", &list_text(&t));
    // Up / Down choose, Esc closes.
    assert_eq!(t.core.app.host.st.stage_vm.dot_row, None);
    t.press("down");
    assert_eq!(t.core.app.host.st.stage_vm.dot_row, Some(0));
    t.press("down");
    assert_eq!(t.core.app.host.st.stage_vm.dot_row, Some(1));
    t.press("up");
    assert_eq!(t.core.app.host.st.stage_vm.dot_row, Some(0));
    t.press("esc");
    assert_eq!(t.core.app.host.st.stage_vm.layer, None);
    assert!(!t.render().contains("Actions"));
}

/// The screen rows that belong to the list (between its frame, for the snapshot).
fn list_text(t: &TestLoop<App>) -> String {
    t.render()
        .lines()
        .skip(8)
        .take(26)
        .map(|l| l.to_string())
        .collect::<Vec<_>>()
        .join("\n")
}

#[test]
fn enter_on_a_chosen_row_presses_its_key_and_a_click_chooses() {
    let mut t = start(120, 40);
    t.press(".");
    let rows = neil_tui::views::stage::drive::with_ctx(&t.core.app.src, t.core.app.now_ms(), |c| {
        neil_ui::stage::dot_rows(&t.core.app.host.st, c)
    });
    // Click the second row: it is chosen, the list stays open, nothing is sent.
    let label = rows[1].action.label;
    let (x, y) = find(&t, label).expect("row on screen");
    t.click(x, y);
    assert_eq!(t.core.app.host.st.stage_vm.layer, Some(Layer::DotList));
    assert_eq!(t.core.app.host.st.stage_vm.dot_row, Some(1));
    assert_eq!(sends(&t), 0);
    // Enter acts: the list closes and the row's key was pressed.
    t.press("enter");
    assert_eq!(t.core.app.host.st.stage_vm.layer, None);
    assert_eq!(sends(&t), 0);
}

#[test]
fn right_click_on_the_stage_opens_the_same_list() {
    let mut t = start(120, 40);
    let (x, y) = (50, 12);
    t.right_click(x, y);
    assert_eq!(t.core.app.host.st.stage_vm.layer, Some(Layer::DotList));
    let a = list_text(&t);
    t.press("esc");
    assert_eq!(t.core.app.host.st.stage_vm.layer, None);
    t.press(".");
    assert_eq!(a, list_text(&t));
    // Right click on the Line or the left column is not the stage's.
    t.press("esc");
    t.right_click(2, 0);
    assert_eq!(t.core.app.host.st.stage_vm.layer, None);
    // Nothing is sent by it, and a right click with a field open does not type.
    t.press("i");
    let before = state(&t);
    t.right_click(x, y);
    assert_eq!(before, state(&t));
    assert_eq!(sends(&t), 0);
}
