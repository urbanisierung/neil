//! "Organize sessions": the palette entry and the overlay's keys (Enter accepts one, `a`
//! accepts all, `d` dismisses). Nothing is applied without one of those keys.
mod common;
use common::*;
use neil_ui::{
    Action, Cmd, KeyChord, ReduceCtx, UiState,
    organize::{OrgCmd, OrgEvent, OrgItem, OrganizeUi, reduce, view},
    palette, reduce as reduce_action,
};

fn item(id: &str) -> OrgItem {
    OrgItem {
        id: id.into(),
        title: format!("New group {id}"),
        reason: "same repo".into(),
        sessions: "a, b".into(),
    }
}

fn key(u: &mut OrganizeUi, k: &str) -> Vec<OrgCmd> {
    reduce(u, OrgEvent::Key(KeyChord::plain(k)))
}

fn loaded(n: usize) -> OrganizeUi {
    let (mut u, cmds) = OrganizeUi::open();
    assert_eq!(cmds, [OrgCmd::Load { refresh: false }]);
    let items = (0..n).map(|i| item(&format!("i{i}"))).collect();
    assert!(reduce(&mut u, OrgEvent::Loaded(Ok((items, None)))).is_empty());
    u
}

#[test]
fn keys_accept_dismiss_and_apply_all() {
    let mut u = loaded(3);
    assert!(key(&mut u, "x").is_empty());
    key(&mut u, "j");
    assert_eq!(key(&mut u, "enter"), [OrgCmd::Apply(Some("i1".into()))]);
    // Busy until the answer comes: keys wait.
    assert!(key(&mut u, "d").is_empty());
    assert_eq!(
        reduce(&mut u, OrgEvent::Done(Ok("ok".into()))),
        [OrgCmd::Load { refresh: false }]
    );
    reduce(
        &mut u,
        OrgEvent::Loaded(Ok((vec![item("i0"), item("i2")], None))),
    );
    assert_eq!(key(&mut u, "d"), [OrgCmd::Dismiss("i2".into())]);
    reduce(&mut u, OrgEvent::Done(Ok("Dismissed".into())));
    reduce(&mut u, OrgEvent::Loaded(Ok((vec![item("i0")], None))));
    assert_eq!(key(&mut u, "a"), [OrgCmd::Apply(None)]);
    reduce(&mut u, OrgEvent::Loaded(Ok((vec![item("i0")], None))));
    assert_eq!(key(&mut u, "r"), [OrgCmd::Load { refresh: true }]);
}

#[test]
fn empty_list_does_nothing_and_esc_closes() {
    let mut u = loaded(0);
    assert!(
        key(&mut u, "enter").is_empty()
            && key(&mut u, "a").is_empty()
            && key(&mut u, "d").is_empty()
    );
    assert_eq!(u.note.as_deref(), Some("Nothing to suggest right now"));
    assert!(view(&u).rows.is_empty());
    key(&mut u, "esc");
    assert!(u.closed);
}

#[test]
fn view_marks_the_cursor_and_lists_the_keys() {
    let mut u = loaded(8);
    for _ in 0..7 {
        key(&mut u, "j");
    }
    let v = view(&u);
    assert!(v.rows.iter().any(|r| r.cursor && r.item.id == "i7"));
    let keys: Vec<&str> = v.hints.iter().map(|h| h.keys.as_str()).collect();
    assert!(keys.contains(&"Enter") && keys.contains(&"a") && keys.contains(&"d"));
}

#[test]
fn palette_offers_organize_and_it_reduces() {
    let c = cfg();
    let items = palette::snapshot(&UiState::default(), &c, None, None, 0);
    assert!(
        items
            .iter()
            .any(|i| i.label == "Organize sessions" && i.action == Action::OpenOrganize)
    );
    let mut st = UiState::default();
    let ctx = ReduceCtx {
        cfg: &c,
        guard: &|_| None,
        has_decision: &|_| false,
        view: &|_| None,
        screen: &|_| None,
        now: 0,
    };
    let cmds = reduce_action(&mut st, Action::OpenOrganize, &ctx);
    assert!(matches!(cmds.as_slice(), [Cmd::OpenOrganize]));
}
