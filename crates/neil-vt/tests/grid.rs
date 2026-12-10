use neil_vt::grid::{self, BOLD, CONT, INVERSE, WIDE};
use neil_vt::{Color, Size, Vt100Engine, VtEngine};

fn e(b: &[u8]) -> Vt100Engine {
    let mut e = Vt100Engine::new(Size { rows: 6, cols: 10 });
    e.feed(b);
    e
}

#[test]
fn cells_colours_and_flags() {
    let g = grid::grid_trimmed(&e(b"\x1b[31;1mA\x1b[0mb\x1b[7mC\x1b[38;2;255;0;16mD"));
    assert_eq!(g.cols, 10);
    assert_eq!(g.rows.len(), 1);
    let c = &g.rows[0].cells;
    assert_eq!(c.len(), 10);
    assert_eq!(
        (c[0].ch.as_str(), c[0].fg, c[0].flags),
        ("A", Color::Idx(1), BOLD)
    );
    assert_eq!(
        (c[1].ch.as_str(), c[1].fg, c[1].flags),
        ("b", Color::Default, 0)
    );
    assert_eq!(c[2].flags, INVERSE);
    assert_eq!(c[3].fg, Color::Rgb(255, 0, 16));
    assert_eq!(c[4].ch.as_str(), "");
    assert_eq!(g.cursor, Some((0, 4)));
}

#[test]
fn trimmed_like_html_and_row_hash_follows_content() {
    let g = grid::grid_trimmed(&e(b"one\r\ntwo\r\none\r\n"));
    // three rows of text and the cursor row
    assert_eq!(g.rows.len(), 4);
    assert_eq!(g.rows[0].hash, g.rows[2].hash);
    assert_ne!(g.rows[0].hash, g.rows[1].hash);
    assert_eq!(g.cursor, Some((3, 0)));
    let (t, at) = g.rows[1].text();
    assert_eq!(t.iter().collect::<String>().trim_end(), "two");
    assert_eq!(at[..3], [0, 1, 2]);
}

#[test]
fn wide_cells_take_two_columns() {
    let g = grid::grid_trimmed(&e("a\u{4e2d}b".as_bytes()));
    let c = &g.rows[0].cells;
    assert_eq!(c[1].ch.as_str(), "\u{4e2d}");
    assert_eq!(c[1].flags & WIDE, WIDE);
    assert_eq!(c[2].flags & CONT, CONT);
    assert_eq!(c[3].ch.as_str(), "b");
    let (t, at) = g.rows[0].text();
    assert_eq!(&t[..3], &['a', '\u{4e2d}', 'b']);
    assert_eq!(&at[..3], &[0, 1, 3]);
}
