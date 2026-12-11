//! Plan 3.3: the watch pane of a cloud session, its away card, the hand-off and the reply
//! field, on demo data. Snapshots: `tests/snapshots/stage/watched-*`, `ui/textarea-*`.

use neil_board::SessionView;
use neil_core::{Event, Light, Location, SessionId, config::load_str};
use neil_rules::SessionFacts;
use neil_tui::app::{App, Fleet};
use neil_tui::msg::Msg;
use neil_tui::rt::input::Proto;
use neil_tui::rt::test::TestLoop;
use neil_tui::rt::{Fx, Program};
use neil_tui::ui::Node;
use neil_tui::ui::textarea::TextArea;
use neil_tui::views::lens::host::Host;
use neil_tui::views::stage::{self, watched};
use neil_ui::Cmd;
use neil_ui::model::SessionDetail;
use serde_json::json;
use std::sync::Arc;

const NOW: i64 = 2_000_000_000;
const ASK: &str = "Every active token now reads from tokens_v2. Drop the legacy token table? The options and the diff are on claude.ai.";

fn view(id: &str, state: &str, linked: bool) -> SessionView {
    SessionView {
        facts: SessionFacts {
            id: id.parse().unwrap(),
            repo: Some("acme/api".into()),
            status: "exited".into(),
            state: state.into(),
            light: Light::Red,
            age_secs: 7_200,
            unread: 0,
            context: None,
            blocked_children: 0,
        },
        parent: None,
        title: format!("Demo cloud task {id}"),
        overlay: Default::default(),
        prs: vec![],
        archived: false,
        attention: vec![],
        profile: "default".into(),
        cloud_session_id: linked.then(|| "session_01Demo".into()),
        location: Location::Cloud,
        agent: Default::default(),
        discovered: true,
        subagents: vec![],
        branch: Some("claude/demo-branch".into()),
        status_child: false,
        last_change: NOW - 7_200,
        last_seen: None,
        work_dir: None,
        checkout: None,
        clone_plan: None,
    }
}

fn ev(id: i64, sid: &str, kind: &str, at: i64, data: serde_json::Value) -> Event {
    Event {
        id,
        session_id: sid.parse().unwrap(),
        ts: time::OffsetDateTime::from_unix_timestamp(at).unwrap(),
        kind: kind.into(),
        data,
    }
}

fn detail(sid: &str, state: &str) -> SessionDetail {
    let status = |id, at, extra: serde_json::Value| {
        let mut d = json!({"state": state, "detail": "", "recap": "", "pending_action": ""});
        d.as_object_mut()
            .unwrap()
            .extend(extra.as_object().unwrap().clone());
        ev(id, sid, "session.cloud_status", at, d)
    };
    let events = match state {
        "cloud_failed" => vec![
            ev(1, sid, "session.discovered", NOW - 9_000, json!({})),
            status(
                2,
                NOW - 7_200,
                json!({"detail": "git push rejected: non-fast-forward. Fetch first."}),
            ),
        ],
        _ => vec![
            ev(1, sid, "session.discovered", NOW - 9_000, json!({})),
            status(
                2,
                NOW - 7_200,
                json!({
                    "recap": "Moved token issuance to the new table and added a dual-read path.",
                    "last_message": ASK,
                }),
            ),
        ],
    };
    SessionDetail {
        events,
        now: NOW,
        ..Default::default()
    }
}

fn app(state: &str, linked: bool) -> App {
    let mut a = App::with_fleet(Fleet::demo(3));
    let cfg = load_str(include_str!("../../../examples/neil.toml")).unwrap();
    a.host = Host::new(Arc::new(cfg));
    a.host.feed_views(
        vec![view("auth", state, linked), view("dark", state, true)],
        NOW,
    );
    a
}

fn w(m: watched::Msg) -> Msg {
    Msg::Stage(stage::Msg::Watched(m))
}

fn open(state: &str, linked: bool, cols: u16, rows: u16) -> TestLoop<App> {
    let mut t = TestLoop::new(app(state, linked), cols, rows);
    let id: SessionId = "auth".parse().unwrap();
    t.press("alt+s");
    t.msg(w(watched::Msg::Open(id.clone())));
    t.msg(w(watched::Msg::Detail(id, Arc::new(detail("auth", state)))));
    t
}

fn sends(t: &TestLoop<App>) -> Vec<String> {
    (t.core.app.host.unrun.iter())
        .filter_map(|c| match c {
            Cmd::SendCloud { message, .. } => Some(message.clone()),
            _ => None,
        })
        .collect()
}

/// The pane with the reply field open (`Shift+D`, the attach confirm, `Ctrl+Enter`: the
/// reducer's confirm key, which a legacy terminal cannot send yet; 1.7 maps it).
fn reply(t: &mut TestLoop<App>) {
    let proto = t.proto;
    t.proto = Proto::Kitty;
    t.press("shift+d");
    t.press("ctrl+enter");
    t.proto = proto;
    assert!(
        t.core.app.watched.reply.is_some(),
        "no reply field:\n{}\nunrun {:?}",
        t.render(),
        t.core.app.host.unrun
    );
}

#[test]
fn the_away_card_snapshots() {
    for (c, r) in [(80, 24), (120, 40), (200, 60)] {
        let t = open("cloud_waiting", true, c, r);
        assert!(watched::shown(&t.core.app).is_some());
        let s = t.render();
        // Compact: the strip says it; else the away card.
        let want = if c < 100 {
            "answer on claude.ai"
        } else {
            "ANSWER ON CLAUDE.AI"
        };
        assert!(s.contains(want), "{c}x{r}:\n{s}");
        t.snapshot("stage", &format!("watched-away_{c}x{r}"));
    }
}

#[test]
fn the_no_link_and_stuck_cards() {
    let t = open("cloud_waiting", false, 120, 40);
    let s = t.render();
    assert!(s.contains("NO CLAUDE.AI LINK"), "{s}");
    t.snapshot("stage", "watched-nolink_120x40");
    let t = open("cloud_failed", true, 120, 40);
    let s = t.render();
    assert!(s.contains("FAILED ON CLAUDE.AI"), "{s}");
    t.snapshot("stage", "watched-stuck_120x40");
}

#[test]
fn enter_on_the_away_card_opens_it_on_claude_ai_and_sends_nothing() {
    let mut t = open("cloud_waiting", true, 120, 40);
    t.press("enter");
    let u = &t.core.app.host.unrun;
    assert!(
        u.iter().any(|c| matches!(c, Cmd::OpenClaude { .. })),
        "{u:?}"
    );
    assert!(sends(&t).is_empty());
}

#[test]
fn the_reply_field_snapshots() {
    for (c, r) in [(80, 24), (120, 40), (200, 60)] {
        let mut t = open("cloud_waiting", true, c, r);
        reply(&mut t);
        t.type_text("Keep the legacy table");
        t.press("enter");
        t.type_text("for one more release.");
        let s = t.render();
        assert!(s.contains("Alt+Enter send"), "{c}x{r}:\n{s}");
        assert!(s.contains("for one more release."), "{c}x{r}:\n{s}");
        assert!(t.core.cursor().is_some());
        t.snapshot("stage", &format!("watched-reply_{c}x{r}"));
        assert!(sends(&t).is_empty());
    }
}

#[test]
fn alt_enter_sends_once_in_every_terminal() {
    for proto in [Proto::Legacy, Proto::Kitty] {
        let mut t = open("cloud_waiting", true, 120, 40);
        t.proto = proto;
        reply(&mut t);
        t.type_text("Keep it");
        t.press("enter");
        t.type_text("two lines");
        t.press("alt+enter");
        assert_eq!(sends(&t), ["Keep it\ntwo lines"], "{proto:?}");
        // The field closed: another Alt+Enter sends nothing more.
        assert!(t.core.app.watched.reply.is_none());
        t.press("alt+enter");
        assert_eq!(sends(&t).len(), 1, "{proto:?}");
    }
}

#[test]
fn ctrl_enter_sends_once_in_kitty_and_is_a_new_line_in_legacy() {
    let mut t = open("cloud_waiting", true, 120, 40);
    reply(&mut t);
    t.type_text("yes");
    t.press("ctrl+enter");
    assert_eq!(sends(&t), ["yes"]);

    let mut t = open("cloud_waiting", true, 120, 40);
    t.proto = Proto::Legacy;
    reply(&mut t);
    t.type_text("yes");
    t.press("ctrl+enter");
    assert!(sends(&t).is_empty());
    assert_eq!(t.core.app.watched.reply.as_ref().unwrap().text(), "yes\n");
}

#[test]
fn enter_and_paste_never_send() {
    let mut t = open("cloud_waiting", true, 120, 40);
    reply(&mut t);
    t.press("enter");
    t.type_text("a");
    t.press("enter");
    t.paste("pasted\r\nline\u{1b}[13;3u\r");
    t.paste(&"z".repeat(100_000));
    assert!(sends(&t).is_empty());
    let text = t.core.app.watched.reply.as_ref().unwrap().text();
    assert!(text.starts_with("\na\npasted\nline[13;3u\n"), "{text:?}");
    assert!(text.chars().count() <= neil_tui::ui::textarea::MAX_CHARS);
    // An empty message is refused by the reducer and the field stays.
    let mut t = open("cloud_waiting", true, 120, 40);
    reply(&mut t);
    t.press("alt+enter");
    assert!(sends(&t).is_empty());
    assert!(t.core.app.watched.reply.is_some());
    // Esc closes it without sending.
    t.type_text("draft");
    t.press("esc");
    assert!(t.core.app.watched.reply.is_none());
    assert!(sends(&t).is_empty());
}

#[test]
fn a_click_never_answers_or_sends() {
    let mut t = open("cloud_waiting", true, 120, 40);
    // The pane: under the Line (row 0), above the action row (the last row), whose chips
    // are buttons by design (E4: a click on a chip is its action; none answers or sends).
    for y in 1..39 {
        for x in (0..120).step_by(7) {
            t.click(x, y);
        }
    }
    let u = &t.core.app.host.unrun;
    assert!(u.is_empty(), "{u:?}");
    reply(&mut t);
    t.type_text("abc");
    let unrun = t.core.app.host.unrun.len();
    for y in 1..39 {
        for x in (0..120).step_by(5) {
            t.click(x, y);
        }
    }
    assert!(sends(&t).is_empty());
    assert_eq!(t.core.app.host.unrun.len(), unrun);
    assert!(t.core.app.watched.reply.is_some());
}

// ---------------------------------------------------------------------------------------
// The text area alone
// ---------------------------------------------------------------------------------------

struct Field(TextArea);

impl Program for Field {
    type Msg = ();
    fn update(&mut self, _: (), _: &mut Fx) {}
    fn view(&self) -> Node<()> {
        use neil_tui::ui::col;
        col(
            "grow border",
            [Node::leaf("h-6", self.0.view("field", "type here", true))],
        )
        .title("Reply")
    }
}

#[test]
fn the_textarea_snapshots() {
    let text = "Wrapped at words: the quick brown fox jumps over the lazy dog, again and again and again.\nSecond line\nThird\nFourth\nFifth\nSixth\nSeventh";
    for (c, r) in [(80, 24), (120, 40), (200, 60)] {
        let t = TestLoop::new(Field(TextArea::with_text(text)), c, r);
        assert!(t.core.cursor().is_some());
        t.snapshot("ui", &format!("textarea-text_{c}x{r}"));
        let t = TestLoop::new(Field(TextArea::default()), c, r);
        assert!(t.render().contains("type here"));
        t.snapshot("ui", &format!("textarea-empty_{c}x{r}"));
    }
}
