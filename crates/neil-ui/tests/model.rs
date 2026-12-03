mod common;
use common::*;
use neil_core::Light;
use neil_ui::*;

#[test]
fn header_and_inspector() {
    let v = view("a", Light::Red, "needs_me", None);
    let h = header(&v);
    assert_eq!(
        (h.light, h.state.as_str(), h.age.as_str()),
        (Light::Red, "needs_me", "2m")
    );
    assert_eq!(
        (h.repo.as_deref(), h.context.map(|c| c.percent)),
        (Some("acme/api"), Some(40))
    );
    assert_eq!((Layout::LEFT_PX, Layout::RIGHT_PX), (280, 300));
}
