use neil_vt::*;

fn e(b: &[u8]) -> Box<dyn VtEngine> {
    let mut e = new_engine(Size { rows: 1, cols: 6 });
    e.feed(b);
    e
}
const O: HtmlOpts = HtmlOpts {
    class_prefix: "vt",
    show_cursor: false,
};

#[test]
fn escapes() {
    let h = render_html(&*e(b"<&>"), &O);
    assert!(h.contains("&lt;&amp;&gt;"), "{h}");
}

#[test]
fn coalesces_runs() {
    let h = render_html(&*e(b"abc"), &O);
    assert_eq!(h.matches("<span").count(), 1, "{h}");
}

#[test]
fn golden() {
    let h = render_html(&*e(b"\x1b[31;1mA\x1b[0mb\x1b[38;2;255;0;16mC"), &O);
    assert_eq!(
        h,
        "<pre class=\"vt\"><div class=\"vt-row\"><span class=\"vt-fg-1 vt-b\">A</span><span>b</span><span style=\"color:#ff0010;\">C</span><span>   </span></div></pre>"
    );
}

#[test]
fn cursor_span() {
    let h = render_html(
        &*e(b"ab"),
        &HtmlOpts {
            class_prefix: "vt",
            show_cursor: true,
        },
    );
    assert!(h.contains("<span class=\"vt-cursor\"> </span>"), "{h}");
}

#[test]
fn trimmed_drops_blank_tail_but_keeps_cursor_row() {
    let mut v = new_engine(Size { rows: 6, cols: 6 });
    v.feed(b"a\r\nb\r\n");
    assert_eq!(used_rows(&*v), 3); // two text rows + the cursor row
    assert_eq!(render_html_trimmed(&*v, &O).matches("vt-row").count(), 3);
    assert_eq!(render_html(&*v, &O).matches("vt-row").count(), 6);
}
