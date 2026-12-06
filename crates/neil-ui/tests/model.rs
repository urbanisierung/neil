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
    assert_eq!((Layout::LEFT_PX, Layout::RIGHT_PX), (300, 280));
}

#[test]
fn rail_head_count_cycles_all_local_cloud() {
    use neil_ui::model::{Where, where_label};
    assert_eq!(where_label(Where::All, (9, 54)), "63 · local 9 · cloud 54");
    assert_eq!(where_label(Where::All, (0, 54)), "54");
    assert_eq!(Where::All.next(), Where::Local);
    assert_eq!(where_label(Where::Local, (9, 54)), "local 9 of 63");
    assert_eq!(where_label(Where::Local.next(), (9, 54)), "cloud 54 of 63");
    assert_eq!(Where::Cloud.next(), Where::All);
}
