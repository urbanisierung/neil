//! Plan 6.10 (Prompts page) and 6.7 (`Ctrl+P` paste): a pasted prompt never ends with a
//! newline, is bracketed only when the pane's app asked for it, and never sends.
//! Snapshots: `tests/snapshots/home/prompts_*`.

#[path = "support/home_rig.rs"]
mod rig;

use neil_tui::app::App;
use neil_tui::msg::Msg;
use neil_tui::rt::test::TestLoop;
use neil_tui::views::home::Msg as Home;
use neil_tui::views::home::Page;
use neil_tui::views::home::paste::{Dest, Msg as PasteMsg};
use neil_tui::views::home::paste::{PaneTarget, pane_bytes};
use neil_tui::views::home::store::PromptLine;
use neil_tui::views::home::store::Store;
use neil_tui::views::stage::{self, watched};
use neil_ui::Cmd;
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
            assert!(
                s.starts_with("\x1b[200~") && s.ends_with("\x1b[201~"),
                "{s:?}"
            );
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
    // The picker's job answers through the loop: feed its answer by hand.
    let lines = r.store.prompts();
    t.msg(Msg::Home(Home::Paste(PasteMsg::Loaded(Dest::Reply, lines))));
    assert!(t.render().contains("Saved prompts"), "{}", t.render());
    t.press("enter"); // `review`, no variables
    let text = t.core.app.watched.reply.as_ref().unwrap().text();
    assert_eq!(text, "so far: Review the diff.\nBe brief.");
    assert!(
        !t.core
            .app
            .host
            .unrun
            .iter()
            .any(|c| matches!(c, Cmd::SendCloud { .. })),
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
    assert_eq!(
        g.t.core.app.home.plan.field.text(),
        "Review the diff.\nBe brief."
    );
    // Into a terminal pane: the page closes, the pane gets bytes.
    let mut g = mk(fake(), 120, 30);
    let out = pane(&mut g, true);
    g.open(Page::Prompts);
    g.press("enter");
    assert!(g.t.core.app.home.page.is_none());
    assert_eq!(
        out.lock().unwrap().as_slice(),
        b"\x1b[200~Review the diff.\rBe brief.\x1b[201~"
    );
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

fn find(g: &Rig, needle: &str) -> (u16, u16) {
    let s = g.screen();
    for (y, l) in s.lines().enumerate() {
        if let Some(x) = l.find(needle) {
            return (l[..x].chars().count() as u16 + 1, y as u16);
        }
    }
    panic!("{needle} not on screen:\n{s}");
}

#[test]
fn picker_click_selects_and_confirms_a_row() {
    let mut g = mk(fake(), 120, 30);
    let out = pane(&mut g, false);
    g.press("ctrl+p");
    let (x, y) = find(&g, "› review");
    g.t.click(x, y);
    g.pump();
    assert!(g.t.core.app.home.paste.picker.is_none());
    let b = out.lock().unwrap().clone();
    assert_eq!(b, pane_bytes("Review the diff.\nBe brief.", false), "{b:?}");
    // A row with variables asks for them after the click.
    g.press("ctrl+p");
    let (x, y) = find(&g, "fix-issue");
    g.t.click(x, y);
    g.pump();
    assert!(g.screen().contains("fix-issue: issue"), "{}", g.screen());
}

#[test]
fn picker_wheel_scrolls_the_rows() {
    let many = Fake {
        prompts: (0..40)
            .map(|i| PromptLine {
                name: format!("p{i:02}"),
                body: format!("Body {i}\n"),
                vars: vec![],
            })
            .collect(),
        ..Default::default()
    };
    let mut g = mk(many, 120, 30);
    pane(&mut g, false);
    g.press("ctrl+p");
    assert!(g.screen().contains("p00") && !g.screen().contains("p30"));
    let (x, y) = find(&g, "p00");
    g.t.wheel(x, y, 10);
    g.pump();
    let s = g.screen();
    assert!(!s.contains("p00") && s.contains("p30"), "{s}");
    assert!(g.t.core.app.home.paste.picker.is_some());
}

#[test]
fn n_makes_a_new_prompt_with_a_name_and_a_body() {
    let mut g = mk(fake(), 120, 30);
    g.open(Page::Prompts);
    g.press("n");
    // A bad name is refused and nothing is saved.
    g.type_text("Bad Name");
    g.press("tab");
    g.type_text("text");
    g.press("alt+enter");
    assert!(g.screen().contains("lower-case"), "{}", g.screen());
    // An existing name too.
    g.press("tab");
    for _ in 0..8 {
        g.press("backspace");
    }
    g.type_text("review");
    g.press("alt+enter");
    assert!(g.screen().contains("exists"), "{}", g.screen());
    assert!(
        g.store
            .calls()
            .iter()
            .all(|c| !c.starts_with("prompt_save"))
    );
    for _ in 0..6 {
        g.press("backspace");
    }
    g.type_text("deploy-notes");
    g.press("tab");
    g.press("enter");
    g.type_text("Write notes for {{env}}");
    g.press("alt+enter");
    let c = g.store.calls();
    assert!(
        c.contains(&"prompt_save:deploy-notes:text\nWrite notes for {{env}}".to_string()),
        "{c:?}"
    );
    assert!(g.t.core.app.home.prompts.form.is_none());
}
