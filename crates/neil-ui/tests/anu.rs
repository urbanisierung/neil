mod common;
use common::*;
use neil_board::{BoardFilter, SessionView};
use neil_core::Light;
use neil_ui::{Action, *};

fn views() -> Vec<SessionView> {
    vec![view("a", Light::Green, "working", None)]
}

fn guard(_: &neil_core::SessionId) -> Option<neil_runner::PtyGuard> {
    None
}

macro_rules! ctx {
    ($c:expr, $v:expr) => {
        ReduceCtx {
            cfg: &$c,
            guard: &guard,
            has_decision: &|_| false,
            view: &|id| $v.iter().find(|v| &v.facts.id == id).cloned(),
            screen: &|_| None,
            now: 1000,
        }
    };
}

fn line(name: &str, handle: Option<&str>, active: bool) -> AnuLine {
    AnuLine {
        name: name.into(),
        handle: handle.map(str::to_string),
        active,
    }
}

fn state(v: &[SessionView]) -> UiState {
    let mut st = UiState::default();
    set_board(&mut st, board(&cfg(), v, BoardFilter::default()));
    st.anu = vec![
        line("work", Some("@neil"), true),
        line("me", Some("@me"), false),
    ];
    st
}

fn labels(st: &UiState) -> Vec<PaletteItem> {
    palette::snapshot(st, &cfg(), None, None, 1000)
}

fn is_post(c: &Cmd) -> bool {
    matches!(c, Cmd::Anu(AnuAct::Post { .. }))
}

/// Opens the compose box and types `text` (lines joined by Shift+Enter).
fn compose(st: &mut UiState, text: &str, ctx: &ReduceCtx) {
    assert!(reduce(st, Action::AnuComposeOpen, ctx).is_empty());
    for (i, l) in text.split('\n').enumerate() {
        if i > 0 {
            assert!(reduce(st, Action::AnuNewline, ctx).is_empty());
        }
        type_text(st, l);
    }
}

#[test]
fn palette_entries_follow_identities() {
    let v = views();
    let mut st = state(&v);
    let all = labels(&st);
    assert!(all.iter().any(|i| i.label == "Post to anu"));
    let me = all
        .iter()
        .find(|i| i.label == "anu: use identity me")
        .expect("non-active identity listed");
    assert!(me.detail.contains("@me"), "{}", me.detail);
    assert_eq!(me.action, Action::AnuUse("me".into()));
    assert!(
        !all.iter().any(|i| i.label == "anu: use identity work"),
        "the active identity is not offered"
    );

    st.anu.clear();
    let all = labels(&st);
    assert!(!all.iter().any(|i| i.label.contains("anu")));
}

#[test]
fn use_identity_is_a_command_for_the_app() {
    let (c, v) = (cfg(), views());
    let ctx = ctx!(c, v);
    let mut st = state(&v);
    let cmds = reduce(&mut st, Action::AnuUse("me".into()), &ctx);
    assert!(matches!(&cmds[..], [Cmd::Anu(AnuAct::Use(n))] if n == "me"));
}

#[test]
fn compose_without_identity_is_refused() {
    let (c, v) = (cfg(), views());
    let ctx = ctx!(c, v);
    let mut st = state(&v);
    st.anu.clear();
    assert!(reduce(&mut st, Action::AnuComposeOpen, &ctx).is_empty());
    assert!(matches!(st.mode, Mode::Normal));
    assert!(st.toast.is_some());
}

#[test]
fn compose_preview_post_flow() {
    let (c, v) = (cfg(), views());
    let ctx = ctx!(c, v);
    let mut st = state(&v);
    let text = "Neil 1.2 is out\nFaster boards.\nkind: release\nversion: 1.2.0";
    compose(&mut st, text, &ctx);
    assert!(matches!(&st.mode, Mode::AnuCompose { buf } if buf == text));
    let av = view::anu_view(&st).expect("compose box shown");
    assert!(!av.preview);
    assert_eq!(av.lines.len(), 4);
    assert!(av.identity.contains("work") && av.identity.contains("@neil"));
    assert!(av.hint.contains("kind:") && av.hint.contains("version:"));

    // Enter in compose: only a preview request; the text stays in the box.
    let cmds = reduce(&mut st, Action::Submit, &ctx);
    assert!(matches!(&cmds[..], [Cmd::Anu(AnuAct::Preview(t))] if t == text));
    assert!(matches!(&st.mode, Mode::AnuCompose { buf } if buf == text));

    // The app answers with the rendered preview.
    anu_previewed(
        &mut st,
        text.into(),
        "abcdef012345".into(),
        "anu post preview\nconfirm code: abcdef012345".into(),
    );
    assert!(matches!(&st.mode, Mode::AnuPreview { code, .. } if code == "abcdef012345"));
    let av = view::anu_view(&st).unwrap();
    assert!(av.preview);
    assert_eq!(av.lines[1], "confirm code: abcdef012345");
    assert_eq!(av.hint, "Enter: post · Esc: edit");

    // Enter in the preview: the post, with exactly the previewed text and code.
    let cmds = reduce(&mut st, Action::Submit, &ctx);
    match &cmds[..] {
        [Cmd::Anu(AnuAct::Post { text: t, code })] => {
            assert_eq!(t, text);
            assert_eq!(code, "abcdef012345");
        }
        other => panic!("expected one post, got {other:?}"),
    }
    assert!(matches!(st.mode, Mode::Normal));
}

#[test]
fn esc_in_preview_returns_to_compose_with_text() {
    let (c, v) = (cfg(), views());
    let ctx = ctx!(c, v);
    let mut st = state(&v);
    compose(&mut st, "headline\nsummary", &ctx);
    reduce(&mut st, Action::Submit, &ctx);
    anu_previewed(&mut st, "headline\nsummary".into(), "c".into(), "r".into());
    assert!(reduce(&mut st, Action::Cancel, &ctx).is_empty());
    assert!(matches!(&st.mode, Mode::AnuCompose { buf } if buf == "headline\nsummary"));
    // Editing goes on where it was.
    type_text(&mut st, "!");
    backspace(&mut st);
    backspace(&mut st);
    assert!(matches!(&st.mode, Mode::AnuCompose { buf } if buf == "headline\nsummar"));
}

#[test]
fn stale_preview_is_not_shown() {
    let (c, v) = (cfg(), views());
    let ctx = ctx!(c, v);
    let mut st = state(&v);
    compose(&mut st, "one", &ctx);
    reduce(&mut st, Action::Submit, &ctx);
    type_text(&mut st, " more");
    anu_previewed(&mut st, "one".into(), "c".into(), "r".into());
    assert!(matches!(&st.mode, Mode::AnuCompose { buf } if buf == "one more"));
}

#[test]
fn empty_compose_asks_for_nothing() {
    let (c, v) = (cfg(), views());
    let ctx = ctx!(c, v);
    let mut st = state(&v);
    compose(&mut st, "  ", &ctx);
    assert!(reduce(&mut st, Action::Submit, &ctx).is_empty());
    assert!(matches!(st.mode, Mode::AnuCompose { .. }));
    assert!(st.toast.is_some());
}

/// Whatever is pressed outside the preview, no post command comes out: Enter in compose,
/// typing, new lines, Esc, palette entries.
#[test]
fn no_post_without_preview() {
    let (c, v) = (cfg(), views());
    let ctx = ctx!(c, v);
    let mut st = state(&v);
    let mut all = vec![];
    compose(&mut st, "a\nb", &ctx);
    for a in [
        Action::Submit,
        Action::Submit,
        Action::AnuNewline,
        Action::SubmitAlt,
        Action::Submit,
        Action::Cancel,
        Action::Submit,
        Action::AnuComposeOpen,
        Action::Submit,
        Action::AnuUse("me".into()),
        Action::Submit,
    ] {
        all.extend(reduce(&mut st, a, &ctx));
    }
    assert!(!all.iter().any(is_post), "{all:?}");
    // Keys too: in compose, Enter resolves to Submit (preview), Shift+Enter to a new line.
    let km = Keymap::defaults();
    let mode = Mode::AnuCompose { buf: "x".into() };
    let enter = KeyChord::plain("enter");
    let shift_enter = KeyChord {
        shift: true,
        ..KeyChord::plain("enter")
    };
    assert_eq!(km.resolve(&enter, &mode), Some(Action::Submit));
    assert_eq!(km.resolve(&shift_enter, &mode), Some(Action::AnuNewline));
    // In the preview only a plain Enter posts.
    let pv = Mode::AnuPreview {
        text: "x".into(),
        code: "c".into(),
        render: "r".into(),
    };
    assert_eq!(km.resolve(&shift_enter, &pv), None);
    assert_eq!(km.resolve(&enter, &pv), Some(Action::Submit));
}
