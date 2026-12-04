//! The vendored vt100 indexes `visible_row` directly; it must agree with the original
//! `visible_rows().nth(row)` walk (observable through `Screen::rows`) at every scrollback offset.

#[test]
fn cell_matches_rows_at_every_scrollback_offset() {
    let (rows, cols) = (6u16, 12u16);
    let nz = |n| std::num::NonZeroU16::new(n).unwrap();
    let mut p = vt100::Parser::new(nz(rows), nz(cols), 50);
    for i in 0..20 {
        p.process(format!("line{i:02}\r\n").as_bytes());
    }
    p.screen_mut().set_scrollback(usize::MAX);
    let max = p.screen().scrollback();
    assert!(max > usize::from(rows), "need more history than one screen");
    for off in 0..=max {
        p.screen_mut().set_scrollback(off);
        let s = p.screen();
        let expect: Vec<String> = s.rows(0, cols).collect();
        assert_eq!(expect.len(), usize::from(rows));
        for (r, want) in expect.iter().enumerate() {
            let r = u16::try_from(r).unwrap();
            let got: String = (0..cols)
                .filter_map(|c| s.cell(r, c))
                .map(|x| if x.has_contents() { x.contents() } else { " " })
                .collect();
            assert_eq!(got.trim_end(), want.trim_end(), "offset {off} row {r}");
        }
        assert!(s.cell(rows, 0).is_none(), "row past the screen is None");
    }
}
