use neil_vt::{InputModes, MouseMode, Size, Vt100Engine, VtEngine};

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
