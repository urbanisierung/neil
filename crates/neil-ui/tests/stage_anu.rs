//! The anu composer in Stage (stage-spec §9.6, §9.7; B53): "post to anu…" by name opens a
//! dialog. `Enter` is a new line; the first `Ctrl+Enter` asks the app for the preview (a
//! local render, nothing leaves); the dialog then shows it, and only a second `Ctrl+Enter`,
//! on exactly the text the preview showed, posts it with the preview's code. An edit
//! drops the preview. "anu: use identity …" switches the identity posts go out as. Every
//! test drives the real reducer on fixture F.
#[path = "support/stage_driver.rs"]
mod stage_driver;
#[path = "support/stage_fixture.rs"]
mod stage_fixture;

use neil_ui::{
    AnuAct, AnuLine, Cmd,
    stage::{Dialog, Layer, layers},
};
use stage_driver::*;

const TEXT: &str = "Hiring two Rust engineers";

fn with_anu() -> H {
    let mut h = H::new();
    h.fx.state.anu = vec![
        AnuLine {
            name: "me".into(),
            handle: Some("@me".into()),
            active: true,
        },
        AnuLine {
            name: "work".into(),
            handle: None,
            active: false,
        },
    ];
    h
}

fn anu(cmds: &[Cmd]) -> Vec<AnuAct> {
    (cmds.iter())
        .filter_map(|c| match c {
            Cmd::Anu(a) => Some(a.clone()),
            _ => None,
        })
        .collect()
}

fn opened() -> H {
    let mut h = with_anu();
    h.by_name("post to anu");
    assert_eq!(h.layer(), Some(Layer::Dialog(Dialog::AnuPost)));
    assert!(h.take().is_empty(), "the name only opens the dialog");
    h
}

/// The app's answer to the preview (`AnuAct::Preview`), as the window gives it.
fn previewed(h: &mut H, text: &str) {
    neil_ui::anu_previewed(
        &mut h.fx.state,
        text.into(),
        "K7Q2".into(),
        format!("┌ me\n│ {text}\n└ code K7Q2"),
    );
}

#[test]
fn no_identity_no_dialog() {
    let mut h = H::new();
    h.by_name("post to anu");
    assert_eq!(h.layer(), None);
    assert!(h.toast().contains("No anu identity"), "{}", h.toast());
    assert!(h.take().is_empty());
}

/// `Ctrl+Enter` first asks for the preview only; the dialog stays.
#[test]
fn the_first_ctrl_enter_asks_for_the_preview_only() {
    let mut h = opened();
    h.text(TEXT).press("enter").text("in Berlin");
    let want = format!("{TEXT}\nin Berlin");
    assert!(h.take().is_empty(), "Enter is a new line; nothing leaves");
    h.press("ctrl+enter");
    assert_eq!(anu(&h.take()), vec![AnuAct::Preview(want)]);
    assert_eq!(h.layer(), Some(Layer::Dialog(Dialog::AnuPost)));
}

/// With the preview of exactly this text shown, `Ctrl+Enter` posts it with its code; the
/// dialog closes.
#[test]
fn the_second_ctrl_enter_posts_what_the_preview_showed() {
    let mut h = opened();
    h.text(TEXT).press("ctrl+enter");
    h.take();
    previewed(&mut h, TEXT);
    let d = match h.with(|st, ctx| layers::view(st, ctx, 900.0)) {
        Some(layers::LayerVm::Dialog(d)) => d,
        other => panic!("{other:?}"),
    };
    assert!(
        d.preview
            .as_deref()
            .is_some_and(|p| p.contains("code K7Q2"))
    );
    assert_eq!(d.ready.as_deref(), Some("posts it as me"));
    h.press("ctrl+enter");
    assert_eq!(
        anu(&h.take()),
        vec![AnuAct::Post {
            text: TEXT.into(),
            code: "K7Q2".into()
        }]
    );
    assert_eq!(h.layer(), None);
}

/// An edit after the preview drops it: `Ctrl+Enter` asks again and posts nothing. A
/// preview of another text is not taken.
#[test]
fn an_edit_drops_the_preview() {
    let mut h = opened();
    h.text(TEXT).press("ctrl+enter");
    h.take();
    previewed(&mut h, TEXT);
    h.text("!");
    h.press("ctrl+enter");
    assert_eq!(anu(&h.take()), vec![AnuAct::Preview(format!("{TEXT}!"))]);
    previewed(&mut h, "something else");
    h.press("ctrl+enter");
    assert_eq!(
        anu(&h.take()),
        vec![AnuAct::Preview(format!("{TEXT}!"))],
        "still no post"
    );
}

/// `Esc` closes and keeps the draft; a held `Ctrl+Enter` posts nothing; an empty draft
/// asks for nothing.
#[test]
fn esc_keeps_the_draft_and_a_repeat_posts_nothing() {
    let mut h = opened();
    h.press("ctrl+enter");
    assert!(h.take().is_empty(), "nothing to preview");
    h.text(TEXT).press("ctrl+enter");
    h.take();
    previewed(&mut h, TEXT);
    let c = chord("ctrl+enter");
    h.event(neil_ui::stage::Input::Key {
        chord: &c,
        typed: None,
        repeat: true,
    });
    assert!(h.take().is_empty(), "a repeat is no new key-down");
    h.press("esc");
    assert_eq!(h.layer(), None);
    assert!(h.take().is_empty());
    h.by_name("post to anu");
    let d = match h.with(|st, ctx| layers::view(st, ctx, 900.0)) {
        Some(layers::LayerVm::Dialog(d)) => d,
        other => panic!("{other:?}"),
    };
    assert_eq!(d.edit.text, TEXT, "the draft is kept");
}

/// The identity posts go out as: by name, a local switch.
#[test]
fn use_an_identity_by_name() {
    let mut h = with_anu();
    h.by_name("anu: use identity work");
    assert_eq!(anu(&h.take()), vec![AnuAct::Use("work".into())]);
    assert_eq!(h.layer(), None);
}
