//! Read-only scrollback: the history view never moves the live screen.
use neil_vt::*;

fn lines(n: usize) -> Vec<u8> {
    (0..n)
        .map(|i| format!("line {i}\r\n"))
        .collect::<String>()
        .into_bytes()
}

fn engine() -> Vt100Engine {
    Vt100Engine::new(Size { rows: 4, cols: 20 })
}

#[test]
fn history_is_kept_and_bounded() {
    let mut e = engine();
    e.feed(&lines(10));
    // 10 lines + the empty cursor row on a 4-row screen: 7 lines scrolled off
    assert_eq!(e.scrollback_len(), 7);
    e.feed(&lines(Vt100Engine::SCROLLBACK + 50));
    assert_eq!(e.scrollback_len(), Vt100Engine::SCROLLBACK);
}

#[test]
fn view_ends_back_lines_above_the_bottom_and_clamps() {
    let mut e = engine();
    e.feed(&lines(10));
    assert_eq!(e.screen_text(), "line 7\nline 8\nline 9");
    let (v, n) = e.scrollback_view(2).unwrap();
    assert_eq!(n, 2);
    assert_eq!(v.screen_text(), "line 5\nline 6\nline 7\nline 8");
    let (v, n) = e.scrollback_view(1000).unwrap();
    assert_eq!(n, 7, "clamped to the history");
    assert_eq!(v.row_text(0), "line 0");
    assert_eq!(v.size(), e.size());
}

#[test]
fn view_never_changes_the_live_screen() {
    let mut e = engine();
    e.feed(&lines(10));
    let (text, generation, cursor) = (e.screen_text(), e.generation(), e.cursor());
    let fp = probe(&e, &ProbePatterns::default()).fingerprint;
    let html = render_html_trimmed(&e, &HtmlOpts::default());
    for back in [1, 3, 7, 50] {
        let (mut v, _) = e.scrollback_view(back).unwrap();
        v.feed(b"\x1b[2Jtyped into a view"); // a view is frozen
        assert_eq!(e.screen_text(), text);
        assert_eq!(e.generation(), generation);
        assert_eq!(e.cursor(), cursor);
        assert_eq!(probe(&e, &ProbePatterns::default()).fingerprint, fp);
        assert_eq!(render_html_trimmed(&e, &HtmlOpts::default()), html);
    }
}

#[test]
fn scrolled_view_hides_the_cursor_and_uses_the_same_renderer() {
    let mut e = engine();
    e.feed(&lines(10));
    let (v, _) = e.scrollback_view(2).unwrap();
    let h = render_html_trimmed(&*v, &HtmlOpts::default());
    assert!(
        h.starts_with("<pre class=\"vt\">") && h.contains("line 5"),
        "{h}"
    );
    assert!(!h.contains("vt-cursor"), "cursor is below the view: {h}");
}

#[test]
fn no_history_yet() {
    let mut e = engine();
    e.feed(b"hi");
    assert_eq!(e.scrollback_len(), 0);
    let (v, n) = e.scrollback_view(5).unwrap();
    assert_eq!((n, v.screen_text()), (0, "hi".to_string()));
}

// ---- iteration 5: search in history, plain text of a history page ----

#[test]
fn search_finds_history_and_live_lines_newest_first() {
    let mut e = engine();
    e.feed(&lines(10)); // history: line 0..=6, live: line 7..=9 + cursor row
    let n = e.scrollback_len();
    assert_eq!(n, 7);
    // "line 1" is history line 1: the view `n - 1` back shows it on its top row
    let hits = neil_vt::search::search(&e, "LINE 1");
    assert_eq!(hits, vec![n - 1]);
    let (v, _) = e.scrollback_view(hits[0]).unwrap();
    assert_eq!(v.row_text(0), "line 1");
    // every line matches "line": live ones merge into 0, history newest first
    let all = neil_vt::search::search(&e, "line");
    assert_eq!(all, vec![0, 1, 2, 3, 4, 5, 6, 7]);
    for (back, want) in [(1, "line 6"), (7, "line 0")] {
        let (v, _) = e.scrollback_view(back).unwrap();
        assert_eq!(v.row_text(0), want);
    }
    assert!(neil_vt::search::search(&e, "nothing here").is_empty());
    assert!(neil_vt::search::search(&e, "  ").is_empty());
    assert!(neil_vt::search::search(&e, &"x".repeat(201)).is_empty());
}

#[test]
fn search_and_text_at_never_move_the_live_screen() {
    let mut e = engine();
    e.feed(&lines(10));
    let before = (e.screen_text(), e.cursor(), e.generation());
    let _ = neil_vt::search::search(&e, "line");
    assert_eq!(neil_vt::search::text_at(&e, 0), before.0);
    assert_eq!(
        neil_vt::search::text_at(&e, 2),
        "line 5\nline 6\nline 7\nline 8"
    );
    assert_eq!(
        neil_vt::search::text_at(&e, 1000),
        "line 0\nline 1\nline 2\nline 3"
    );
    assert_eq!((e.screen_text(), e.cursor(), e.generation()), before);
}

/// Review finding 4: searching a full history copies the screen once (the old way scrolled a
/// fresh copy per page: quadratic, seconds under the terminal lock).
#[test]
fn search_over_a_full_history_is_fast_and_matches_page_views() {
    let mut e = Vt100Engine::new(Size { rows: 24, cols: 80 });
    e.feed(&lines(Vt100Engine::SCROLLBACK + 100));
    let n = e.scrollback_len();
    assert_eq!(n, Vt100Engine::SCROLLBACK);
    let t = std::time::Instant::now();
    let all = e.history_lines();
    let hits = neil_vt::search::search(&e, "line 150");
    let took = t.elapsed();
    assert!(took.as_millis() < 500, "{took:?}");
    assert_eq!(all.len(), n + 24);
    // every history line is where the page views put it
    for back in [n, n - 1, 1000, 1] {
        let (v, _) = e.scrollback_view(back).unwrap();
        assert_eq!(v.row_text(0), all[n - back], "{back}");
    }
    // "line 150" plus "line 1500".."line 1509": newest first
    assert_eq!(hits.len(), 11, "{hits:?}");
    let (v, _) = e.scrollback_view(*hits.last().unwrap()).unwrap();
    assert_eq!(v.row_text(0), "line 150");
}

/// B50: the tail of the history, as many lines as asked, oldest first, over several pages
/// of history; the live screen is not moved; no history: the screen.
#[test]
fn tail_text_reads_the_last_lines_across_history_pages() {
    let mut e = engine();
    e.feed(&lines(10));
    let before = (e.screen_text(), e.cursor(), e.generation());
    use neil_vt::search::tail_text;
    assert_eq!(tail_text(&e, 2), "line 8\nline 9");
    assert_eq!(tail_text(&e, 3), before.0, "the screen's content");
    assert_eq!(tail_text(&e, 4), "line 6\nline 7\nline 8\nline 9");
    // Two pages of a 4-row history.
    let want: Vec<String> = (1..10).map(|i| format!("line {i}")).collect();
    assert_eq!(tail_text(&e, 9), want.join("\n"));
    // More than there is: all of it.
    let all: Vec<String> = (0..10).map(|i| format!("line {i}")).collect();
    assert_eq!(tail_text(&e, 500), all.join("\n"));
    assert_eq!((e.screen_text(), e.cursor(), e.generation()), before);
    let mut short = engine();
    short.feed(b"one\r\ntwo");
    assert_eq!(tail_text(&short, 40), "one\ntwo");
}
