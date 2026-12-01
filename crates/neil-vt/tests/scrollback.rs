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
