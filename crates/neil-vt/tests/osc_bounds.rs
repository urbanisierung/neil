//! A program can not make the terminal buffer an OSC string or keep a title without limit.
use neil_vt::{Size, Vt100Engine, VtEngine};

#[test]
fn unterminated_osc_is_bounded_and_title_is_capped() {
    let mut e = Vt100Engine::new(Size { rows: 4, cols: 20 });
    // Title longer than the cap, properly terminated.
    let mut t = b"\x1b]0;".to_vec();
    t.extend(std::iter::repeat_n(b'a', 100));
    t.push(7);
    e.feed(&t);
    assert_eq!(e.title().map(|s| s.len()), Some(100));
    // 8 MiB of unterminated OSC: finishes, and no title longer than the cap appears.
    let mut big = b"\x1b]0;".to_vec();
    big.extend(std::iter::repeat_n(b'b', 8 * 1024 * 1024));
    e.feed(&big);
    e.feed(b"\x07");
    assert!(e.title().is_none_or(|s| s.chars().count() <= 256));
}
