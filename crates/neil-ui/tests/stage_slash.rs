//! Claude's slash commands in Stage (stage-spec §9.6, §12.5; B53): the menu lists them for a
//! hosted Claude session in focus (type `/` or a name; `slash` lists them all). `Enter` on
//! one only puts its text into the reply field (on an ask) or the follow up… field (any
//! other hosted session), at the cursor, with the draft kept. Nothing leaves before
//! `Ctrl+Enter` (T1). Every test drives the real reducer on fixture F.
#[path = "support/stage_driver.rs"]
mod stage_driver;
#[path = "support/stage_fixture.rs"]
mod stage_fixture;

use neil_ui::{
    Cmd,
    stage::{
        FieldUse, Layer,
        menu::{self, Target},
    },
};
use stage_driver::*;

fn field(h: &H) -> Option<(FieldUse, String)> {
    let p = h.fx.state.stage_vm.pane()?;
    let f = p.input.field.as_ref()?;
    Some((f.what, f.buf.as_str().to_string()))
}

fn slash_rows(h: &H) -> Vec<String> {
    menu::menu(&h.fx.state)
        .map(|m| {
            (m.entries.iter())
                .filter(|r| matches!(r.target, Target::Slash(_)))
                .map(|r| r.label.clone())
                .collect()
        })
        .unwrap_or_default()
}

/// On an ask the chosen command goes into the reply field; nothing is sent until
/// `Ctrl+Enter`, which sends the line as it stands.
#[test]
fn a_slash_command_by_name_fills_the_reply_field_and_sends_nothing() {
    let mut h = H::on(ASK_YES_NO);
    h.by_name("/context");
    assert_eq!(h.layer(), None, "the menu closed");
    assert_eq!(field(&h), Some((FieldUse::Reply, "/context".into())));
    assert!(h.take().is_empty(), "nothing leaves before Ctrl+Enter");
    h.press("ctrl+enter");
    let sent: Vec<String> = (h.take().into_iter())
        .filter_map(|c| match c {
            Cmd::SendLine { line, .. } => Some(line),
            _ => None,
        })
        .collect();
    assert_eq!(sent, vec!["/context".to_string()]);
}

/// A command that takes arguments ends with a blank, for the person to go on typing.
#[test]
fn a_command_with_arguments_leaves_room_for_them() {
    let mut h = H::on(ASK_YES_NO);
    h.by_name("/compact");
    assert_eq!(field(&h), Some((FieldUse::Reply, "/compact ".into())));
}

/// From inside the field (`Ctrl+P` works in every field) the text goes in at the cursor;
/// the draft stays.
#[test]
fn from_the_field_the_text_goes_in_at_the_cursor() {
    let mut h = H::on(ASK_YES_NO);
    h.press("i").text("first ");
    h.by_name("/status");
    assert_eq!(field(&h), Some((FieldUse::Reply, "first /status".into())));
    assert!(h.take().is_empty());
}

/// A hosted session that does not ask: the follow up… field.
#[test]
fn a_session_that_does_not_ask_gets_the_follow_up_field() {
    let mut h = H::on(STUCK);
    h.by_name("/cost");
    assert_eq!(field(&h), Some((FieldUse::FollowUp, "/cost".into())));
    assert!(h.take().is_empty());
}

/// `slash` finds them all; the session's own commands (found on disk off the UI thread,
/// `UiState::slash`) are listed for it, the built-ins for any other.
#[test]
fn slash_lists_them_and_the_sessions_own_commands() {
    let mut h = H::on(STUCK);
    let id = h.id(STUCK);
    let mut own = neil_ui::slash::builtins();
    own.push(neil_ui::slash::SlashCmd {
        name: "deploy-docs".into(),
        description: "Publish the docs".into(),
        arg_hint: None,
        source: neil_ui::slash::Source::Project,
        danger: None,
        menu: false,
    });
    h.fx.state.slash = own;
    h.fx.state.slash_for = Some(id);
    h.press("ctrl+shift+space");
    let rows = slash_rows(&h);
    assert!(rows.contains(&"/deploy-docs".to_string()), "{rows:?}");
    assert!(rows.contains(&"/compact".to_string()));
    h.text("slash");
    let m = menu::menu(&h.fx.state).unwrap();
    assert!(m.rows().count() >= 10, "slash finds the commands");
    assert!(
        m.rows()
            .all(|r| matches!(r.target, Target::Slash(_)) || !r.label.starts_with('/'))
    );
}

/// No Claude terminal here (a lens, a watched session): no slash rows.
#[test]
fn no_rows_without_a_hosted_session_in_focus() {
    let mut h = H::new();
    h.press("alt+s ctrl+shift+space");
    assert!(slash_rows(&h).is_empty());
    assert_eq!(h.layer(), Some(Layer::Menu));
}

/// A command that cannot be undone says so when it goes in; still nothing is sent.
#[test]
fn a_command_that_cannot_be_undone_says_so() {
    let mut h = H::on(ASK_YES_NO);
    h.by_name("/clear");
    assert_eq!(field(&h), Some((FieldUse::Reply, "/clear".into())));
    assert!(
        h.toast().contains("Clears the conversation"),
        "{}",
        h.toast()
    );
    assert!(h.take().is_empty());
}
