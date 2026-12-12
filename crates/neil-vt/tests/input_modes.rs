use neil_vt::{CursorPlace, InputModes, MouseMode, Size, Vt100Engine, VtEngine};

#[test]
fn vt100_reports_the_input_modes_the_app_set() {
    let mut e = Vt100Engine::new(Size { rows: 5, cols: 20 });
    assert_eq!(e.input_modes(), InputModes::default());
    e.feed(b"\x1b[?1h\x1b[?2004h\x1b[?1002h\x1b[?1006h");
    let m = e.input_modes();
    assert!(m.app_cursor && m.bracketed_paste && m.sgr_mouse);
    assert_eq!(m.mouse, MouseMode::ButtonMotion);
    e.feed(b"\x1b[?1l\x1b[?2004l\x1b[?1002l\x1b[?1006l");
    assert_eq!(e.input_modes(), InputModes::default());
}

/// stage-spec §8.3: the cursor row and DEC mode 1049, as a visit's placement reads them.
#[test]
fn vt100_reports_the_cursor_row_and_the_alternate_screen() {
    let mut e = Vt100Engine::new(Size { rows: 24, cols: 80 });
    let at = |e: &Vt100Engine| CursorPlace::of(e);
    assert_eq!(
        at(&e),
        CursorPlace {
            alt_screen: Some(false),
            cursor_row: 0,
            rows: 24
        }
    );
    e.feed(b"\x1b[18;1H$ ");
    assert_eq!((at(&e).alt_screen, at(&e).cursor_row), (Some(false), 17));
    e.feed(b"\x1b[?1049h\x1b[2;1H");
    assert_eq!((at(&e).alt_screen, at(&e).cursor_row), (Some(true), 1));
    e.feed(b"\x1b[?1049l");
    assert_eq!((at(&e).alt_screen, at(&e).cursor_row), (Some(false), 17));
}
