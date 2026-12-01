mod common;
use common::*;
use neil_board::BoardFilter;
use neil_core::Light;
use neil_ui::*;

#[test]
fn golden() {
    let c = cfg();
    let v = vec![
        view("a", Light::Red, "needs_me", None),
        view("b", Light::Green, "w", Some("a")),
    ];
    let b = board(&c, &v, BoardFilter::default());
    let html = fleet_html(&b, Some(&sid("a")));
    assert_eq!(
        html,
        "<ul class=\"fleet\"><li class=\"group light-red\"><span class=\"glyph\">●</span> <span class=\"title\">acme/api</span><ul>\
<li class=\"node light-red sel\" data-id=\"a\"><span class=\"glyph\">●</span> <span class=\"title\">t-a&lt;x&gt;</span>\
<ul><li class=\"node light-green\" data-id=\"b\"><span class=\"glyph\">●</span> <span class=\"title\">t-b&lt;x&gt;</span></li></ul></li>\
</ul></li></ul>"
    );
    assert_eq!(light_glyph(Light::Unknown), "?");
    assert_ne!(light_glyph(Light::Grey), light_glyph(Light::Green));
}
