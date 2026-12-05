use neil_runner::feedback::{EnvFacts, Kind};
use neil_ui::feedback::{FeedbackEvent, FeedbackUi, Field};
mod common;
use neil_ui::{Action, Cmd, KeyChord, ReduceCtx, UiState};

fn ui() -> FeedbackUi {
    FeedbackUi::new(
        Kind::Bug,
        EnvFacts::new(&["gui"], true, Some("2.1.4")),
        Some("/home/me".into()),
    )
}

fn ctrl(key: &str) -> KeyChord {
    KeyChord {
        ctrl: true,
        ..KeyChord::plain(key)
    }
}

fn k(f: &mut FeedbackUi, key: &str, text: Option<&str>) -> FeedbackEvent {
    f.key(&KeyChord::plain(key), text)
}

fn type_str(f: &mut FeedbackUi, s: &str) {
    for ch in s.chars() {
        let t = ch.to_string();
        k(f, &t, Some(&t));
    }
}

#[test]
fn tab_walks_the_fields_and_wraps() {
    let mut f = ui();
    assert_eq!(f.focus, Field::Title);
    for want in [
        Field::Text,
        Field::Env,
        Field::Send,
        Field::Kind,
        Field::Title,
    ] {
        k(&mut f, "tab", None);
        assert_eq!(f.focus, want);
    }
    let mut c = KeyChord::plain("tab");
    c.shift = true;
    f.key(&c, None);
    assert_eq!(f.focus, Field::Kind);
}

#[test]
fn kind_changes_with_arrows_and_letters() {
    let mut f = ui();
    f.focus = Field::Kind;
    k(&mut f, "right", None);
    assert_eq!(f.kind, Kind::Feature);
    k(&mut f, "i", None);
    assert_eq!(f.kind, Kind::Improvement);
    k(&mut f, "right", None);
    assert_eq!(f.kind, Kind::Bug);
}

#[test]
fn typing_edits_title_and_text_and_enter_breaks_lines_in_text() {
    let mut f = ui();
    type_str(&mut f, "Crash");
    k(&mut f, "enter", None);
    assert_eq!(f.focus, Field::Text);
    type_str(&mut f, "a");
    k(&mut f, "enter", None);
    type_str(&mut f, "b");
    k(&mut f, "backspace", None);
    assert_eq!(f.title, "Crash");
    assert_eq!(f.text, "a\n");
}

#[test]
fn send_needs_title_and_text_then_yields_the_link() {
    let mut f = ui();
    let ctrl_enter = KeyChord {
        ctrl: true,
        ..KeyChord::plain("enter")
    };
    assert!(matches!(
        f.key(&ctrl_enter, None),
        FeedbackEvent::Invalid(_)
    ));
    type_str(&mut f, "T");
    assert!(matches!(
        f.key(&ctrl_enter, None),
        FeedbackEvent::Invalid(_)
    ));
    f.focus = Field::Text;
    type_str(&mut f, "body");
    match f.key(&ctrl_enter, None) {
        FeedbackEvent::Open(u) => {
            assert!(u.starts_with("https://github.com/urbanisierung/neil/issues/new?"));
            assert!(u.contains("description=body"));
        }
        e => panic!("{e:?}"),
    }
    assert_eq!(k(&mut f, "esc", None), FeedbackEvent::Close);
}

#[test]
fn environment_checkbox_changes_the_preview() {
    let mut f = ui();
    assert!(f.view().preview.iter().any(|l| l.starts_with("Neil:")));
    f.focus = Field::Env;
    k(&mut f, " ", None);
    assert!(!f.include_env);
    assert!(!f.view().preview.iter().any(|l| l.starts_with("Neil:")));
}

#[test]
fn preview_reports_what_was_hidden() {
    let mut f = ui();
    type_str(&mut f, "x");
    f.focus = Field::Text;
    type_str(&mut f, "mail a@b.io from /home/me/repo");
    let v = f.view();
    assert!(
        v.hidden.contains("emails") && v.hidden.contains("home paths"),
        "{}",
        v.hidden
    );
    let all = v.preview.join("\n");
    assert!(!all.contains("a@b.io") && !all.contains("/home/me"));
}

#[test]
fn the_palette_offers_it_and_the_action_asks_the_shell() {
    let c = common::cfg();
    let items = neil_ui::palette::snapshot(&UiState::default(), &c, None, None, 0);
    let it = items
        .iter()
        .find(|p| p.label == "Send feedback to Neil…")
        .expect("entry");
    assert_eq!(it.action, Action::SendFeedback);
    let mut st = UiState::default();
    let ctx = ReduceCtx {
        cfg: &c,
        guard: &|_| None,
        has_decision: &|_| false,
        view: &|_| None,
        screen: &|_| None,
        now: 0,
    };
    let cmds = neil_ui::reduce(&mut st, Action::SendFeedback, &ctx);
    assert!(matches!(cmds.as_slice(), [Cmd::OpenFeedback]));
}

#[test]
fn ctrl_g_asks_for_a_draft_once_and_the_answer_fills_the_dialog() {
    let mut f = ui();
    f.focus = Field::Text;
    type_str(&mut f, "palette loses focus");
    let ev = f.key(&ctrl("g"), None);
    assert_eq!(
        ev,
        FeedbackEvent::Draft {
            kind: Kind::Bug,
            note: "palette loses focus".into()
        }
    );
    assert!(f.busy && f.view().busy);
    // A second press while the run is under way starts nothing.
    assert_eq!(f.key(&ctrl("g"), None), FeedbackEvent::None);
    f.apply_draft(
        "Palette focus".into(),
        "Body".into(),
        "Drafted by AI".into(),
    );
    assert!(!f.busy);
    let v = f.view();
    assert_eq!(v.note.as_deref(), Some("Drafted by AI"));
    assert!(v.can_send, "the draft is complete and still editable");
    f.focus = Field::Title;
    type_str(&mut f, "!");
    assert_eq!(f.title, "Palette focus!");
    // Only a kind: the note is empty and that is allowed.
    let mut g = ui();
    g.kind = Kind::Feature;
    assert_eq!(
        g.key(&ctrl("g"), None),
        FeedbackEvent::Draft {
            kind: Kind::Feature,
            note: String::new()
        }
    );
    g.draft_failed("no".into());
    assert!(!g.busy);
}

#[test]
fn an_agent_draft_opens_prefilled_and_can_be_discarded() {
    let d = neil_runner::feedback::AgentDraft::new(
        Kind::Improvement,
        "claude",
        "Faster rail\nThe rail is slow.",
        5,
        None,
    )
    .unwrap();
    let mut f = FeedbackUi::from_agent(&d, EnvFacts::new(&["gui"], true, None), None);
    assert_eq!(
        (f.kind, f.title.as_str()),
        (Kind::Improvement, "Faster rail")
    );
    assert_eq!(f.draft_id.as_deref(), Some(d.id.as_str()));
    assert!(f.view().note.unwrap().contains("claude"));
    assert!(f.view().hints.iter().any(|h| h.keys == "Ctrl+D"));
    // One action opens the link; the dialog never opens a browser itself.
    assert!(matches!(
        f.key(&ctrl("enter"), None),
        FeedbackEvent::Open(u) if u.starts_with("https://github.com/urbanisierung/neil/issues/new")
    ));
    assert_eq!(
        f.key(&ctrl("d"), None),
        FeedbackEvent::Discard(d.id.clone())
    );
}

#[test]
fn opening_a_draft_from_the_queue_asks_the_shell_and_a_gone_draft_toasts() {
    let c = common::cfg();
    let mut st = UiState::default();
    let ctx = ReduceCtx {
        cfg: &c,
        guard: &|_| None,
        has_decision: &|_| false,
        view: &|_| None,
        screen: &|_| None,
        now: 0,
    };
    neil_ui::reduce(&mut st, Action::OpenFeedbackDraft("x".into()), &ctx);
    assert!(st.toast.is_some());
    st.feedback_drafts = neil_runner::feedback::AgentDraft::new(Kind::Bug, "a", "t", 1, None)
        .into_iter()
        .collect();
    let id = st.feedback_drafts[0].id.clone();
    let cmds = neil_ui::reduce(&mut st, Action::OpenFeedbackDraft(id.clone()), &ctx);
    assert!(matches!(cmds.as_slice(), [Cmd::OpenFeedbackDraft(i)] if *i == id));
}
