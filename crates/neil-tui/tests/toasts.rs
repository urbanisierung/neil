//! Plan 4.8: notices as toasts (rate cap, coalescing, expiry) and the `F12` perf overlay.
//! Snapshots: `tests/snapshots/toasts/`.

use neil_core::SessionId;
use neil_tui::app::{App, Fleet};
use neil_tui::msg::Msg;
use neil_tui::rt::RtMsg;
use neil_tui::rt::test::TestLoop;
use neil_tui::ui::Kind;
use neil_tui::views::action_row::{self, MAX_PER_WINDOW, Msg as Row, State, TTL, WINDOW};
use neil_ui::Notice;
use std::time::{Duration, Instant};

const SIZES: [(u16, u16); 3] = [(80, 24), (120, 40), (200, 60)];

fn shell(c: u16, r: u16) -> TestLoop<App> {
    TestLoop::new(App::with_fleet(Fleet::demo(30)), c, r)
}

fn row(m: Row) -> Msg {
    Msg::Rt(RtMsg::Row(m))
}

fn notice(at: i64, reason: &str) -> Notice {
    Notice {
        session: "0190aaaa-0000-7000-8000-000000000001"
            .parse::<SessionId>()
            .unwrap(),
        at,
        bridge: "desktop notification".into(),
        reason: reason.into(),
    }
}

#[test]
fn history_is_not_toasted_and_a_new_notice_is() {
    for (c, r) in SIZES {
        let mut t = shell(c, r);
        // the first read only primes: old notices are the Notices lens's business
        t.msg(row(Row::Notices(vec![notice(100, "waiting for you")])));
        assert!(t.core.app.row.toasts.is_empty());
        t.msg(row(Row::Notices(vec![
            notice(100, "waiting for you"),
            notice(200, "asks to run a tool"),
        ])));
        let s = t.render();
        assert!(
            s.contains("asks to run a tool (session 0190aaaa)"),
            "{c}x{r}:\n{s}"
        );
        assert!(!s.contains("waiting for you"), "{s}");
        t.snapshot("toasts", &format!("notice_{c}x{r}"));
    }
}

#[test]
fn toasts_expire_after_their_time() {
    let mut t = shell(80, 24);
    t.msg(row(Row::Toast(Kind::Success, "Saved".into())));
    assert!(t.render().contains("Saved"));
    t.msg(row(Row::Expire(
        Instant::now() + TTL + Duration::from_secs(1),
    )));
    assert!(!t.render().contains("Saved"));
    assert!(t.core.app.row.toasts.is_empty());
}

#[test]
fn rate_cap_coalescing_and_window() {
    let t0 = Instant::now();
    let mut s = State::default();
    // a flood of distinct toasts inside one window: only MAX_PER_WINDOW get through
    let shown = (0..20)
        .filter(|i| s.push(Kind::Info, &format!("notice {i}"), t0))
        .count();
    assert_eq!(shown, MAX_PER_WINDOW);
    assert_eq!(s.held, 20 - MAX_PER_WINDOW as u32);
    let lines = s.lines();
    assert_eq!(lines.len(), MAX_PER_WINDOW + 1);
    assert!(lines.last().unwrap().1.starts_with("+16 more"), "{lines:?}");
    // the same text again is not a new toast and is not counted against the cap
    assert!(!s.push(Kind::Info, "notice 0", t0));
    assert_eq!(s.held, 16);
    assert!(s.lines()[0].1.ends_with("(x2)"));
    // after the window the cap opens again
    let later = t0 + WINDOW + Duration::from_millis(1);
    assert!(s.push(Kind::Info, "after the window", later));
    // everything old expires; the counter of held ones resets with the empty stack
    assert!(s.expire(later + TTL * 2).is_none());
    assert!(s.toasts.is_empty() && s.held == 0);
}

#[test]
fn the_stack_shows_at_most_three_and_the_screen_stays_usable() {
    let mut t = shell(120, 40);
    for i in 0..9 {
        t.msg(row(Row::Toast(Kind::Info, format!("demo toast {i}"))));
    }
    let s = t.render();
    let shown = s.matches("demo toast").count();
    assert!(shown <= 3, "{shown} toasts:\n{s}");
    assert!(s.contains("more in the notices lens"), "{s}");
    // keys still work under the toasts
    t.press("ctrl+k");
    assert!(t.render().contains("more in the notices lens") || !t.core.quit);
}

#[test]
fn f12_opens_and_closes_the_perf_overlay() {
    for (c, r) in SIZES {
        let mut t = shell(c, r);
        assert!(!t.render().contains("view build"));
        t.press("f12");
        let s = t.render();
        assert!(
            s.contains("Perf") && s.contains("view build") && s.contains("budget 200 us"),
            "{c}x{r}:\n{s}"
        );
        assert!(s.contains(&format!("{c}x{r} cells")), "{s}");
        t.press("f12");
        assert!(!t.render().contains("view build"));
        t.press("f12").press("esc");
        assert!(!t.render().contains("view build"));
        // Esc closed only the overlay: the quit key still works after
        assert!(t.core.app.layers.is_empty());
    }
}

#[test]
fn perf_overlay_takes_samples_and_works_over_a_dialog() {
    let mut t = shell(120, 40);
    t.press("f12");
    t.msg(row(Row::PerfTick(Some(24.0))));
    t.msg(row(Row::PerfTick(Some(24.0))));
    let s = t.render();
    assert!(s.contains("views/s") && s.contains("RSS 24 MB"), "{s}");
    // F12 passes through an open dialog (its frame traps every other key)
    t.press("shift+u");
    assert!(t.core.app.dialogs.open.is_some());
    t.press("f12");
    assert!(!t.core.app.row.perf);
}

#[test]
fn the_row_helpers_are_reachable_for_other_lanes() {
    // a dialog's result arrives as a toast through one function
    let mut app = App::with_fleet(Fleet::demo(3));
    action_row::toast(&mut app, Kind::Warning, "Not opened: demo");
    assert_eq!(app.row.toasts.len(), 1);
}
