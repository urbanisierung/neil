//! Plan 6.10 (Prompts page) and 6.7 (`Ctrl+P` paste): a pasted prompt never ends with a
//! newline, is bracketed only when the pane's app asked for it, and never sends.
//! Snapshots: `tests/snapshots/home/prompts_*`.

#[path = "support/home_rig.rs"]
mod rig;

use neil_tui::app::App;
use neil_tui::msg::Msg;
use neil_tui::rt::test::TestLoop;
use neil_tui::views::home::Msg as Home;
use neil_tui::views::home::paste::{Dest, Msg as PasteMsg};
use neil_tui::views::home::store::Store;
use neil_tui::views::stage::{self, watched};
use neil_ui::Cmd;
use neil_tui::views::home::Page;
use neil_tui::views::home::paste::{PaneTarget, pane_bytes};
use neil_tui::views::home::store::PromptLine;
use rig::{Fake, Rig, rig as mk};
use std::sync::{Arc, Mutex};

fn fake() -> Fake {
    Fake {
        prompts: vec![
            PromptLine {
                name: "review".into(),
                body: "Review the diff.\nBe brief.\n".into(),
                vars: vec![],
            },
            PromptLine {
                name: "fix-issue".into(),
                body: "Fix issue {{issue}} in {{repo}}.\n".into(),
                vars: vec!["issue".into(), "repo".into()],
            },
        ],
        ..Default::default()
    }
}

fn pane(g: &mut Rig, bracketed: bool) -> Arc<Mutex<Vec<u8>>> {
    let out: Arc<Mutex<Vec<u8>>> = Arc::default();
    let o = out.clone();
    g.t.core.app.home.paste.pane = Some(PaneTarget {
        bracketed,
        write: Arc::new(move |b| o.lock().unwrap().extend(b)),
    });
    out
}

#[test]
fn pane_paste_ends_without_newline_and_is_bracketed_only_when_enabled() {
    for bracketed in [false, true] {
        let mut g = mk(fake(), 120, 30);
        let out = pane(&mut g, bracketed);
        g.press("ctrl+p");
        assert!(g.screen().contains("Saved prompts"), "{}", g.screen());
        // `fix-issue` takes two variables, asked one per line.
        g.type_text("fix");
        g.press("enter");
        g.type_text("42");
        g.press("enter");
        g.type_text("acme/api");
        g.press("enter");
        let b = out.lock().unwrap().clone();
        let s = String::from_utf8(b.clone()).unwrap();
        if bracketed {
            assert!(s.starts_with("\x1b[200~") && s.ends_with("\x1b[201~"), "{s:?}");
            let inner = &s["\x1b[200~".len()..s.len() - "\x1b[201~".len()];
            assert_eq!(inner, "Fix issue 42 in acme/api.");
        } else {
            assert_eq!(s, "Fix issue 42 in acme/api.");
        }
        assert!(!b.ends_with(b"\r") && !b.ends_with(b"\n"));
        assert!(g.t.core.app.home.paste.picker.is_none());
    }
}

#[test]
fn multi_line_prompts_use_cr_between_lines_and_none_at_the_end() {
    let b = pane_bytes("a\nb\n\n", false);
    assert_eq!(b, b"a\rb");
    let b = pane_bytes("a\nb\n", true);
    assert_eq!(b, b"\x1b[200~a\rb\x1b[201~");
}

/// The watch pane of a cloud session with its reply field open (as tests/watched.rs).
fn reply_open() -> (TestLoop<App>, Rig2) {
    use neil_board::SessionView;
    use neil_core::{Light, Location, SessionId, config::load_str};
    use neil_rules::SessionFacts;
    const NOW: i64 = 2_000_000_000;
    let v = SessionView {
        facts: SessionFacts {
            id: "auth".parse().unwrap(),
            repo: Some("acme/api".into()),
            status: "exited".into(),
            state: "cloud_waiting".into(),
            light: Light::Red,
            age_secs: 7_200,
            unread: 0,
            context: None,
            blocked_children: 0,
        },
        parent: None,
        title: "Demo cloud task".into(),
        overlay: Default::default(),
        prs: vec![],
        archived: false,
        attention: vec![],
        profile: "default".into(),
        cloud_session_id: Some("session_01Demo".into()),
        location: Location::Cloud,
        agent: Default::default(),
        discovered: true,
        subagents: vec![],
        branch: None,
        status_child: false,
        last_change: NOW - 7_200,
        last_seen: None,
        work_dir: None,
        checkout: None,
        clone_plan: None,
    };
    let g = mk(fake(), 120, 40);
    let mut app = g.t.core.app;
    let cfg = load_str(include_str!("../../../examples/neil.toml")).unwrap();
    app.host = neil_tui::views::lens::host::Host::new(Arc::new(cfg));
    app.host.feed_views(vec![v], NOW);
    let mut t = TestLoop::new(app, 120, 40);
    let id: SessionId = "auth".parse().unwrap();
    t.press("alt+s");
    t.msg(Msg::Stage(stage::Msg::Watched(watched::Msg::Open(id))));
    t.press("shift+d");
    t.press("ctrl+enter");
    assert!(t.core.app.watched.reply.is_some(), "{}", t.render());
    (t, Rig2 { store: g.store })
}

struct Rig2 {
    store: Arc<Fake>,
}

#[test]
fn reply_field_gets_the_text_and_nothing_is_sent() {
    let (mut t, r) = reply_open();
    t.type_text("so far: ");
    t.press("ctrl+p");
    assert!(t.render().contains("Saved prompts"), "{}", t.render());
    // The picker's job answers through the loop: the page has no jobs here, so feed it.
    let lines = r.store.prompts();
    t.msg(Msg::Home(Home::Paste(PasteMsg::Loaded(Dest::Reply, lines))));
    t.press("enter"); // `review`, no variables
    let text = t.core.app.watched.reply.as_ref().unwrap().text();
    assert_eq!(text, "so far: Review the diff.\nBe brief.");
    assert!(
        !t.core.app.host.unrun.iter().any(|c| matches!(c, Cmd::SendCloud { .. })),
        "a send was made"
    );
}

#[test]
fn ctrl_p_is_not_taken_without_a_target() {
    let mut g = mk(fake(), 120, 30);
    g.press("ctrl+p");
    assert!(g.t.core.app.home.paste.picker.is_none());
    assert!(g.store.calls().is_empty());
}

#[test]
fn escape_closes_the_picker_and_pastes_nothing() {
    let mut g = mk(fake(), 120, 30);
    let out = pane(&mut g, false);
    g.press("ctrl+p");
    g.press("esc");
    assert!(g.t.core.app.home.paste.picker.is_none());
    assert!(out.lock().unwrap().is_empty());
}

#[test]
fn the_plan_field_takes_a_prompt_too() {
    let mut g = mk(fake(), 120, 30);
    g.open(Page::Plan);
    g.press("ctrl+p");
    g.press("enter");
    assert!(g.screen().contains("Review the diff."), "{}", g.screen());
    assert!(g.store.calls().is_empty(), "{:?}", g.store.calls());
}

#[test]
fn page_enter_pastes_into_the_plan_prompt() {
    let mut g = mk(fake(), 120, 30);
    g.open(Page::Prompts);
    g.press("enter");
    assert_eq!(g.t.core.app.home.page, Some(Page::Plan));
    assert_eq!(g.t.core.app.home.plan.field.text(), "Review the diff.\nBe brief.");
    // Into a terminal pane: the page closes, the pane gets bytes.
    let mut g = mk(fake(), 120, 30);
    let out = pane(&mut g, true);
    g.open(Page::Prompts);
    g.press("enter");
    assert!(g.t.core.app.home.page.is_none());
    assert_eq!(out.lock().unwrap().as_slice(), b"\x1b[200~Review the diff.\rBe brief.\x1b[201~");
}

#[test]
fn delete_asks_first() {
    let mut g = mk(fake(), 120, 30);
    g.open(Page::Prompts);
    g.press("d");
    assert!(g.screen().contains("Delete review?"), "{}", g.screen());
    g.press("n");
    assert!(g.store.calls().is_empty());
    g.press("d");
    g.press("y");
    assert_eq!(g.store.calls(), ["prompt_remove:review"]);
}

#[test]
fn snapshots() {
    for (c, r) in [(80, 24), (120, 30)] {
        let mut g = mk(fake(), c, r);
        g.open(Page::Prompts);
        g.t.snapshot("home", &format!("prompts_{c}x{r}"));
    }
}

#[test]
fn dbg() {
    let mut g = mk(fake(), 120, 30);
    let _out = pane(&mut g, false);
    g.press("ctrl+p");
    g.type_text("fix");
    println!("{}", g.screen());
    g.press("enter");
    println!("{}", g.screen());
    g.type_text("42");
    g.press("enter");
    println!("{}", g.screen());
}
