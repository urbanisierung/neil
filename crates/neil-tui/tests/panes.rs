//! Plan 1.4: the focus panes. Pane count per width class, `Alt+V` / `Alt+C` / `Tab`, a click
//! on a pane out of the focus, border drag with its clamp across a terminal resize, the head
//! words against the reducer's, snapshots (`tests/snapshots/stage/`) and the build time of
//! the view on fixture F (2,000 sessions).
#[path = "support/stage.rs"]
mod stage;

use neil_tui::App;
use neil_tui::rt::test::TestLoop;
use neil_tui::views::stage::{self as sv, MIN_PANE_COLS, Msg as StageMsg};
use neil_ui::stage::ObjectRef;
use stage::*;

/// The fixture at `cols` x `rows` after the first tick (the queue's head is on the stage).
fn on(fx: Fixture, cols: u16, rows: u16) -> TestLoop<App> {
    let (mut t, c) = tui(fx, cols, rows);
    let at = c.get();
    t.msg(neil_tui::Msg::Stage(StageMsg::Tick(at)));
    t
}

fn staged(cols: u16, rows: u16) -> TestLoop<App> {
    on(hosted_asks(), cols, rows)
}

fn panes(t: &TestLoop<App>) -> Vec<ObjectRef> {
    (t.core.app.host.st.stage_vm.panes.iter())
        .map(|p| p.object.clone())
        .collect()
}

fn focus(t: &TestLoop<App>) -> usize {
    t.core.app.host.st.stage_vm.focus
}

/// As many panes as the width has room for: `Alt+V` opens the Queue lens beside, `Down`
/// `Enter` there opens its next item in that pane, and again.
fn fill(t: &mut TestLoop<App>) {
    for _ in 0..4 {
        let n = panes(t).len();
        t.press("alt+v");
        if panes(t).len() == n {
            break;
        }
        t.press("down").press("enter");
    }
    t.press("alt+v");
}

/// The x of a cell inside pane `i` (its body), as drawn.
fn inside(t: &TestLoop<App>, i: usize) -> u16 {
    let (x, w) = t.core.app.stage_local.drawn()[i];
    x + w / 2
}

fn widths(t: &TestLoop<App>) -> Vec<u16> {
    (t.core.app.stage_local.drawn().iter())
        .map(|p| p.1)
        .collect()
}

#[test]
fn pane_count_follows_the_width_class() {
    for (cols, rows, want) in [(80, 24, 1), (120, 40, 1), (160, 50, 2), (200, 60, 3)] {
        let mut t = staged(cols, rows);
        fill(&mut t);
        assert_eq!(panes(&t).len(), want, "{cols} cols: {:?}", panes(&t));
        assert_eq!(widths(&t).len(), want, "{cols} cols drawn");
        let top = t.render().lines().nth(1).unwrap().to_string();
        assert_eq!(top.matches('┬').count(), want - 1, "{cols} cols:\n{top}");
        // one more split changes nothing
        t.press("alt+v");
        assert!(panes(&t).len() <= want);
    }
}

#[test]
fn alt_c_closes_and_tab_moves_the_focus_round() {
    let mut t = staged(200, 60);
    fill(&mut t);
    assert_eq!(panes(&t).len(), 3);
    assert_eq!(focus(&t), 2);
    t.press("tab");
    assert_eq!(focus(&t), 0);
    t.press("tab");
    assert_eq!(focus(&t), 1);
    t.press("shift+tab").press("shift+tab");
    assert_eq!(focus(&t), 2);
    let before = panes(&t);
    t.press("tab").press("alt+c");
    assert_eq!(panes(&t), before[1..].to_vec());
    assert_eq!(focus(&t), 0);
    assert_eq!(widths(&t).len(), 2);
    t.press("alt+c");
    assert_eq!(panes(&t).len(), 1);
    // the only pane stays
    t.press("alt+c");
    assert_eq!(panes(&t).len(), 1);
    assert!(
        t.core.app.host.unrun.is_empty(),
        "{:?}",
        t.core.app.host.unrun
    );
}

#[test]
fn a_click_in_a_pane_out_of_the_focus_only_focuses_it() {
    let mut t = staged(200, 60);
    fill(&mut t);
    let before = panes(&t);
    assert_eq!(focus(&t), 2);
    // in the body of pane 0
    t.click(inside(&t, 0), 10);
    assert_eq!(focus(&t), 0);
    assert_eq!(panes(&t), before);
    // again, now in focus: nothing
    t.click(inside(&t, 0), 10);
    assert_eq!(focus(&t), 0);
    // on the head of pane 1 (the top border row)
    t.click(inside(&t, 1), 1);
    assert_eq!(focus(&t), 1);
    assert_eq!(panes(&t), before);
    assert!(
        t.core.app.host.unrun.is_empty(),
        "{:?}",
        t.core.app.host.unrun
    );
    assert_eq!(t.core.app.host.st.stage_vm.layer, None);
}

#[test]
fn the_wheel_moves_no_focus_and_no_pane() {
    let mut t = staged(200, 60);
    fill(&mut t);
    let before = panes(&t);
    t.wheel(inside(&t, 0), 10, 3);
    t.wheel(inside(&t, 2), 10, -2);
    assert_eq!(focus(&t), 2);
    assert_eq!(panes(&t), before);
    assert!(t.core.app.host.unrun.is_empty());
}

#[test]
fn border_drag_resizes_and_clamps() {
    let mut t = staged(200, 60);
    fill(&mut t);
    let w0 = widths(&t);
    let total: u16 = w0.iter().sum();
    let border = t.core.app.stage_local.drawn()[1].0 - 1;
    t.drag((border, 20), (border + 10, 20));
    let w = widths(&t);
    assert_eq!(w[0], w0[0] + 10, "{w0:?} -> {w:?}");
    assert_eq!(w[1], w0[1] - 10);
    assert_eq!(w[2], w0[2]);
    assert_eq!(w.iter().sum::<u16>(), total);
    // far left: pane 0 stops at the minimum
    let border = t.core.app.stage_local.drawn()[1].0 - 1;
    t.drag((border, 20), (0, 20));
    let w = widths(&t);
    assert_eq!(w[0], MIN_PANE_COLS, "{w:?}");
    assert_eq!(w.iter().sum::<u16>(), total);
    // the drag moved no focus and opened nothing
    assert_eq!(focus(&t), 2);
    assert!(t.core.app.host.unrun.is_empty());
    // a wider terminal keeps the proportions, a narrower one the minimum
    t.resize(240, 60);
    let w = widths(&t);
    assert_eq!(w.len(), 3);
    assert!(w[0] >= MIN_PANE_COLS && w[0] < w[1] && w[0] < w[2], "{w:?}");
    t.resize(200, 60);
    let w = widths(&t);
    assert_eq!(w[0], MIN_PANE_COLS, "{w:?}");
    assert_eq!(w.iter().sum::<u16>(), total);
    // mid has room for two: the right pane closes, the widths are equal again
    t.resize(160, 50);
    assert_eq!(panes(&t).len(), 2);
    let w = widths(&t);
    assert!(w.iter().all(|&x| x >= MIN_PANE_COLS), "{w:?}");
    assert!(w[0].abs_diff(w[1]) <= 1, "{w:?}");
}

#[test]
fn the_head_has_the_words_of_the_reducer() {
    let mut t = staged(200, 60);
    fill(&mut t);
    let app = &t.core.app;
    let now = app.host.st.stage_clock;
    let screens = sv::drive::with_ctx(&app.src, app.now_ms(), |ctx| {
        neil_ui::stage::pane::screens_with(
            &app.host.st,
            ctx,
            &Default::default(),
            app.host.st.win_w,
            now,
        )
    });
    let mut seen = 0;
    for (i, s) in screens.iter().enumerate() {
        let neil_ui::stage::pane::StageScreen::Pane(vm) = &s.screen else {
            continue;
        };
        let (h, g) = (sv::head(app, i).unwrap(), &vm.head);
        assert_eq!(h.position, g.position, "pane {i}");
        assert_eq!(h.mark, g.mark, "pane {i}");
        assert_eq!(h.boxed, g.boxed, "pane {i}");
        assert_eq!(h.title, g.title, "pane {i}");
        assert_eq!(h.repo, g.repo, "pane {i}");
        assert_eq!(h.pr, g.pr, "pane {i}");
        assert_eq!(h.because, g.because, "pane {i}");
        assert_eq!(h.cloud, g.cloud, "pane {i}");
        seen += 1;
    }
    assert!(seen >= 2, "{seen}");
    // the triage head of a fresh stage too, and it says why the item is here
    let t = staged(120, 40);
    let h = sv::head(&t.core.app, 0).unwrap();
    assert!(h.because.starts_with("here because: oldest ask"), "{h:?}");
    assert!(t.render().contains(&h.because), "{}", t.render());
}

#[test]
fn a_head_never_shows_the_question() {
    let mut t = staged(200, 60);
    fill(&mut t);
    let s = t.render();
    let p = pool(false);
    for i in [ASK_YES_NO, ASK_NUMBERED, NUMBERED_2] {
        let q = &p.meta[i].ask.as_ref().unwrap().question;
        assert!(!s.contains(q.as_str()), "{q}");
    }
}

#[test]
fn no_item_is_the_clear_stage() {
    // one working session: nothing waits
    let t = on(part(&[100]), 120, 40);
    assert!(panes(&t).is_empty());
    let ui = &t.core.app.host.st;
    let vm = neil_ui::stage::clear::clear_vm(ui, ui.stage_clock).unwrap();
    let s = t.render();
    assert!(s.contains(vm.state.word()), "{s}");
    assert!(s.contains(&vm.text), "{s}");
}

#[test]
fn snapshots_one_two_three_panes() {
    for (cols, rows, name) in [
        (80, 24, "one_80x24"),
        (120, 40, "one_120x40"),
        (160, 50, "two_160x50"),
        (200, 60, "three_200x60"),
    ] {
        let mut t = staged(cols, rows);
        fill(&mut t);
        t.snapshot("stage", name);
    }
}

#[test]
fn the_view_builds_fast_on_fixture_f() {
    let mut t = on(fixture_f(), 200, 60);
    fill(&mut t);
    assert_eq!(panes(&t).len(), 3);
    let app = &t.core.app;
    let mut v: Vec<std::time::Duration> = (0..200)
        .map(|_| {
            let s = std::time::Instant::now();
            let n = sv::view(app);
            let d = s.elapsed();
            drop(n);
            d
        })
        .collect();
    v.sort();
    let p99 = v[197];
    // debug build: a sanity bound; the release budget is 200 us (G1)
    assert!(
        p99 < std::time::Duration::from_millis(2),
        "p99 {p99:?}, p50 {:?}",
        v[100]
    );
}
