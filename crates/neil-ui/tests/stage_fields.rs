//! The text field over the stage (B53, `stage::text_field`) and what it is for: a value of
//! the Settings form (with save, undo the last save, reset, the diff and the entry keys
//! by name), the diary prompts of the Diary and Ledger lenses (a topic, a learning, an
//! edited learning, a note) and of the session in focus (assign a topic…, add a
//! learning…). The field has the keys of the note field (§12.5): `Enter` saves, `Esc`
//! cancels; a refusal keeps it open. Every write to the config file goes through a confirm
//! and `Ctrl+Enter`, by the Settings view's writer. Every test drives the real reducer on
//! fixture F.
#[path = "support/stage_driver.rs"]
mod stage_driver;
#[path = "support/stage_fixture.rs"]
mod stage_fixture;

use neil_ui::{
    Cmd,
    registry::ViewId,
    stage::{
        Confirm, Layer, SettingsWrite,
        layers::{self, LayerVm, TextFieldVm},
    },
    views::settings,
};
use stage_driver::*;

/// The section, the entry and the field of a number: Notifications, `general`,
/// `dedupe_secs` (60 in `examples/neil.toml`).
const TO_DEDUPE: &str = "j j j j j j enter enter j j";

fn settings_lens() -> H {
    let mut h = H::new();
    let example = include_str!("../../../examples/neil.toml");
    h.fx.state.hub.data.settings = settings::Data {
        loaded: true,
        path: Some("/home/u/.config/neil/neil.toml".into()),
        text: Some(example.into()),
        layered: Some(Box::new(neil_core::config::load_str(example).unwrap())),
        ..Default::default()
    };
    h.press("ctrl+,");
    h
}

fn field(h: &mut H) -> Option<TextFieldVm> {
    match h.with(|st, ctx| layers::view(st, ctx, 900.0)) {
        Some(LayerVm::Text(t)) => Some(t),
        _ => None,
    }
}

fn confirm(h: &H) -> Option<Confirm> {
    (h.fx.state.stage_vm.pane()).and_then(|p| p.input.confirm.clone())
}

fn reloads(cmds: &[Cmd]) -> bool {
    cmds.iter()
        .any(|c| matches!(c, Cmd::ReloadView(ViewId::Settings)))
}

// ---------------------------------------------------------------------------------------
// Settings
// ---------------------------------------------------------------------------------------

/// `Enter` on a value of the form opens the field with the value; `Enter` there puts the
/// new value into the draft. Nothing is written: no command.
#[test]
fn enter_on_a_value_opens_the_field_and_enter_takes_it_into_the_draft() {
    let mut h = settings_lens();
    h.press(TO_DEDUPE).press("enter");
    assert_eq!(h.layer(), Some(Layer::Text));
    let f = field(&mut h).expect("the field");
    assert_eq!(f.title, "Settings · general · dedupe_secs");
    assert_eq!(f.edit.text, "60");
    assert_eq!(settings::changes(&h.fx.state), 0);
    h.press("backspace backspace").text("90").press("enter");
    assert_eq!(h.layer(), None, "taken");
    assert_eq!(settings::changes(&h.fx.state), 1, "one change in the draft");
    assert!(h.take().is_empty(), "nothing is written");
}

/// A value the form does not take keeps the field open with the reason; `Esc` cancels and
/// the draft is as it was.
#[test]
fn a_refused_value_keeps_the_field_and_esc_cancels() {
    let mut h = settings_lens();
    h.press(TO_DEDUPE).press("enter backspace backspace");
    h.text("soon").press("enter");
    assert_eq!(h.layer(), Some(Layer::Text), "still open");
    let f = field(&mut h).unwrap();
    assert!(f.error.is_some(), "it says why");
    assert_eq!(f.edit.text, "soon", "the text stays");
    h.press("esc");
    assert_eq!(h.layer(), None);
    assert_eq!(settings::changes(&h.fx.state), 0);
    assert!(h.fx.state.hub.settings.editor.is_none());
}

/// The field holds every key: a lens chord typed there is text or nothing, never a move.
#[test]
fn the_field_takes_the_keys() {
    let mut h = settings_lens();
    h.press(TO_DEDUPE).press("enter end");
    h.text("jk");
    assert_eq!(field(&mut h).unwrap().edit.text, "60jk");
    h.press("ctrl+z");
    assert_ne!(
        field(&mut h).unwrap().edit.text,
        "60jk",
        "Ctrl+Z undoes in the field"
    );
}

/// Save by name opens the confirm only; `Ctrl+Enter` saves by the view's writer (the app
/// takes the request off the UI thread and the view is read again).
#[test]
fn save_by_name_asks_and_ctrl_enter_writes() {
    let mut h = settings_lens();
    h.by_name("settings: save the draft");
    assert_eq!(confirm(&h), None, "nothing to save: no confirm");
    assert!(h.toast().contains("Nothing to save"), "{}", h.toast());
    h.press(TO_DEDUPE)
        .press("enter backspace backspace")
        .text("90")
        .press("enter");
    h.by_name("settings: save the draft");
    assert_eq!(
        confirm(&h),
        Some(Confirm::WriteSettings(SettingsWrite::Save))
    );
    assert!(h.take().is_empty(), "the name only asks");
    h.press("esc");
    assert_eq!(confirm(&h), None);
    assert!(h.take().is_empty(), "Esc writes nothing");
    h.by_name("settings: save the draft");
    h.press("ctrl+enter");
    assert!(
        reloads(&h.take()),
        "saved by the writer, the view is read again"
    );
    assert_eq!(h.fx.state.hub.settings.msg.as_deref(), Some("Saving…"));
}

/// Undo the last save: only when there is one, and through its confirm.
#[test]
fn undo_the_last_save_by_name_asks_first() {
    let mut h = settings_lens();
    h.by_name("settings: undo the last save");
    assert_eq!(confirm(&h), None);
    assert!(h.toast().contains("No save to undo"), "{}", h.toast());
    h.fx.state.hub.data.settings.can_undo = true;
    h.by_name("settings: undo the last save");
    assert_eq!(
        confirm(&h),
        Some(Confirm::WriteSettings(SettingsWrite::Undo))
    );
    assert!(h.take().is_empty());
    h.press("ctrl+enter");
    assert!(reloads(&h.take()));
}

/// Reset and the diff by name change the draft and the view only.
#[test]
fn reset_and_diff_by_name() {
    let mut h = settings_lens();
    // Repos, `acme/api`, `match`: set in the file.
    h.press("j j j enter enter j j");
    h.by_name("settings: reset the value");
    assert_eq!(
        settings::changes(&h.fx.state),
        1,
        "the key is removed in the draft"
    );
    assert!(!h.fx.state.hub.settings.diff);
    h.by_name("settings: show the draft as a diff");
    assert!(h.fx.state.hub.settings.diff);
    assert!(h.take().is_empty(), "nothing is written");
}

/// Add an entry by name opens the field for its id; the entry is in the draft after
/// `Enter`.
#[test]
fn add_an_entry_by_name_asks_for_its_id() {
    let mut h = settings_lens();
    // Environments: an entry list.
    h.press("j j enter");
    h.by_name("settings: add an entry");
    assert_eq!(h.layer(), Some(Layer::Text));
    assert_eq!(
        field(&mut h).unwrap().title,
        "Settings · the id of the new entry"
    );
    h.text("staging").press("enter");
    assert_eq!(h.layer(), None);
    assert!(settings::changes(&h.fx.state) > 0);
    assert!(h.take().is_empty());
}

// ---------------------------------------------------------------------------------------
// The Diary and Ledger lenses, and the session in focus
// ---------------------------------------------------------------------------------------

use neil_core::diary::{Data as DiaryData, Entry, Learning, Topic};
use neil_ui::views::diary::DiaryCmd;

/// The session of the diary entry: a session of fixture F.
fn diary_lens(on: Option<&str>) -> (H, neil_core::SessionId) {
    let mut h = H::new();
    let id = h.id(STUCK);
    h.fx.state.hub.data.diary = DiaryData {
        entries: vec![Entry {
            id: id.to_string(),
            title: "Retry webhooks".into(),
            repo: Some("acme/api".into()),
            created_at: h.fx.now - 7200,
            updated_at: h.fx.now - 600,
            topic: Some(2),
            note: Some("follow up on dead-letter queue".into()),
            ..Default::default()
        }],
        topics: vec![
            Topic {
                id: 1,
                parent: None,
                title: "payments".into(),
                archived: false,
            },
            Topic {
                id: 2,
                parent: Some(1),
                title: "retries".into(),
                archived: false,
            },
        ],
        learnings: vec![Learning {
            id: 9,
            topic_id: Some(2),
            kind: "rule".into(),
            text: "integration tests need REDIS_URL".into(),
            status: "proposed".into(),
            origin: "user".into(),
            ..Default::default()
        }],
        offset: 0,
        today: "2026-12-03".into(),
    };
    if let Some(keys) = on {
        h.press(keys);
    }
    (h, id)
}

fn diary(cmds: &[Cmd]) -> Vec<DiaryCmd> {
    (cmds.iter())
        .filter_map(|c| match c {
            Cmd::Diary(d) => Some(d.clone()),
            _ => None,
        })
        .collect()
}

/// The Diary lens, its topics, `retries`, `l` into its sessions.
const TO_ENTRY: &str = "alt+d v j l";

/// Assign a topic by name: the field starts with the entry's own; `Enter` assigns.
#[test]
fn diary_topic_by_name_opens_the_field_and_enter_assigns() {
    let (mut h, id) = diary_lens(Some(TO_ENTRY));
    h.by_name("diary: assign a topic");
    assert_eq!(h.layer(), Some(Layer::Text));
    let f = field(&mut h).unwrap();
    assert_eq!(f.title, "Topic · area / topic");
    assert_eq!(f.edit.text, "payments / retries");
    assert!(h.take().is_empty(), "the name only opens the field");
    h.press("end").text(" / x").press("enter");
    assert_eq!(h.layer(), Some(Layer::Text), "three levels: refused");
    assert!(field(&mut h).unwrap().error.is_some());
    assert!(h.take().is_empty());
    for _ in 0..4 {
        h.press("backspace");
    }
    h.press("enter");
    assert_eq!(h.layer(), None);
    assert_eq!(
        diary(&h.take()),
        vec![DiaryCmd::AssignTopic {
            id,
            path: "payments / retries".into()
        }]
    );
}

/// Add a learning: an empty text is refused and the field stays.
#[test]
fn diary_learning_by_name() {
    let (mut h, id) = diary_lens(Some(TO_ENTRY));
    h.by_name("diary: add a learning");
    h.press("enter");
    assert_eq!(h.layer(), Some(Layer::Text), "empty: refused");
    h.text("rule: run the migration first").press("enter");
    assert_eq!(
        diary(&h.take()),
        vec![DiaryCmd::AddLearning {
            id: Some(id),
            text: "rule: run the migration first".into()
        }]
    );
}

/// The note of the entry: `Enter` saves it on the session (Neil's own overlay).
#[test]
fn diary_note_by_name_saves_the_note() {
    let (mut h, id) = diary_lens(Some(TO_ENTRY));
    h.by_name("diary: edit the note");
    assert_eq!(
        field(&mut h).unwrap().edit.text,
        "follow up on dead-letter queue"
    );
    h.text(" today").press("enter");
    let out = h.take();
    assert!(
        matches!(&out[..], [Cmd::Overlay { id: i, edit: neil_orchestrator::OverlayEdit::Note(Some(n)) }]
            if *i == id && n == "follow up on dead-letter queue today"),
        "{out:?}"
    );
}

/// The memory files of the entry's repository: the overlay opens (a read).
#[test]
fn diary_memory_by_name_opens_the_memory_files() {
    let (mut h, id) = diary_lens(Some(TO_ENTRY));
    h.by_name("diary: memory files");
    assert!(
        h.take()
            .iter()
            .any(|c| matches!(c, Cmd::OpenMemory(i) if *i == id)),
        "the memory overlay"
    );
}

/// Ledger learnings: add and edit by name, each in the field.
#[test]
fn ledger_learnings_by_name() {
    // `v` five times: the Learnings list mode.
    let (mut h, _) = diary_lens(Some("alt+l v v v v v home"));
    assert_eq!(
        h.fx.state.hub.ledger.list.mode,
        neil_ui::views::ledger::LEARNINGS_MODE
    );
    h.by_name("ledger: edit the learning");
    assert_eq!(h.layer(), Some(Layer::Text));
    assert_eq!(
        field(&mut h).unwrap().edit.text,
        "integration tests need REDIS_URL"
    );
    h.text(" and PG_URL").press("enter");
    assert_eq!(
        diary(&h.take()),
        vec![DiaryCmd::EditLearning {
            id: 9,
            text: "integration tests need REDIS_URL and PG_URL".into()
        }]
    );
    h.by_name("ledger: add a learning");
    h.text("todo: write it down").press("enter");
    assert_eq!(
        diary(&h.take()),
        vec![DiaryCmd::AddLearning {
            id: None,
            text: "todo: write it down".into()
        }]
    );
}

/// Assign a topic… and add a learning… on the session in focus (a pane, or the selected
/// row of the Sessions lens), by name.
#[test]
fn a_topic_and_a_learning_for_the_session_in_focus() {
    let (mut h, id) = diary_lens(None);
    h.event(neil_ui::stage::Input::Click(&neil_ui::stage::Click::Row(
        id.clone(),
    )));
    h.by_name("assign a topic…");
    assert_eq!(field(&mut h).unwrap().edit.text, "payments / retries");
    h.press("esc");
    assert_eq!(h.layer(), None);
    assert!(h.take().is_empty(), "Esc: nothing");
    h.by_name("add a learning…");
    h.text("keep the queue small").press("enter");
    assert_eq!(
        diary(&h.take()),
        vec![DiaryCmd::AddLearning {
            id: Some(id),
            text: "keep the queue small".into()
        }]
    );
    // The Sessions lens: its selected row.
    let mut h = H::new();
    h.press("alt+s");
    h.by_name("add a learning…");
    assert_eq!(h.layer(), Some(Layer::Text));
}
