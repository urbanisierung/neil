use neil_vt::*;

fn eng(r: u16, c: u16) -> Box<dyn VtEngine> {
    new_engine(Size { rows: r, cols: c })
}

#[test]
fn plain_and_crlf() {
    let mut e = eng(5, 20);
    e.feed(b"hello\r\nworld");
    assert_eq!(e.row_text(0), "hello");
    assert_eq!(e.screen_text(), "hello\nworld");
    assert_eq!(e.cursor(), (1, 5));
}

#[test]
fn cup_and_erase() {
    let mut e = eng(10, 20);
    e.feed(b"\x1b[5;10Hx");
    assert_eq!(e.cell(4, 9).unwrap().ch, "x");
    e.feed(b"\x1b[2J");
    assert_eq!(e.screen_text(), "");
}

#[test]
fn sgr() {
    let mut e = eng(3, 20);
    e.feed(b"\x1b[31;1mA\x1b[0m\x1b[38;2;1;2;3mB");
    let a = e.cell(0, 0).unwrap();
    assert_eq!((a.fg, a.bold), (Color::Idx(1), true));
    let b = e.cell(0, 1).unwrap();
    assert_eq!((b.fg, b.bold), (Color::Rgb(1, 2, 3), false));
}

#[test]
fn resize_keeps_content() {
    let mut e = eng(3, 10);
    e.feed(b"abc");
    e.resize(Size { rows: 6, cols: 30 });
    assert_eq!(e.size(), Size { rows: 6, cols: 30 });
    assert_eq!(e.row_text(0), "abc");
}

#[test]
fn wide_char() {
    let mut e = eng(2, 10);
    e.feed("日本".as_bytes());
    assert_eq!(e.row_text(0), "日本");
    assert_eq!(e.cursor(), (0, 4));
}

#[test]
fn generation_only_on_change() {
    let mut e = eng(3, 10);
    let g0 = e.generation();
    e.feed(b"a");
    let g1 = e.generation();
    assert!(g1 > g0);
    e.feed(b"");
    assert_eq!(e.generation(), g1);
    e.feed(b"\x1b[1;1Ha"); // rewrite same content, cursor ends at col 1 as before
    assert_eq!(e.generation(), g1);
    e.feed(b"b");
    assert!(e.generation() > g1);
}

#[test]
fn title() {
    let mut e = eng(2, 10);
    assert_eq!(e.title(), None);
    e.feed(b"\x1b]2;hi\x07");
    assert_eq!(e.title().as_deref(), Some("hi"));
}

#[test]
fn painter_stub() {
    let e = eng(1, 1);
    assert!(matches!(
        VelloPainter.paint(&*e),
        Err(VtError::NotSupported(_))
    ));
}
