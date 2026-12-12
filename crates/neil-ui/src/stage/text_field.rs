//! The modal text field of Stage (B53): one line of Neil's own text over the stage, for the
//! acts of a lens or of the session in focus that need a field of their own. It is the
//! title field of an own group (B49, [`super::own_groups`]) made general: the same keys
//! (the note field of §12.5: text, `Enter` save, `Ctrl+Z` undo, `Esc` cancel), the same
//! drawing (the views), the layer [`Layer::Text`] with its state in
//! `StageVm::text` ([`TextDraft`]), there exactly while the layer is open.
//!
//! What it is for ([`TextUse`]):
//! - **A value of the Settings form** (a text or number field, the id of a new entry, the
//!   new name of an entry): the Settings view's own editor (`hub.settings.editor`) is
//!   committed by the view ([`crate::views::settings::commit_text`]): its parser, its
//!   refusals, its draft. Nothing is written: the draft is saved by name (a confirm).
//! - **A diary prompt** (a topic `area / topic`, a learning, an edited learning): the
//!   Diary view's own submit ([`crate::views::diary::submit`]) gives the command the app
//!   runs off the UI thread (`Cmd::Diary`), into Neil's own database.
//! - **The note of a session** from the Diary: `Cmd::Overlay` (Neil's own overlay).
//!
//! Every one is inside Neil: `Enter` saves, as the note field does. A refusal (an empty
//! text, a topic path of three levels, a value the form does not take) keeps the field open
//! with the text and says why. Every other key is used up while the field is open
//! (`Ctrl+Shift+P` excepted, as in every layer): nothing behind it acts.
//!
//! The layer is opened where a view sets the classic mode of its field (`Mode::ViewEdit`,
//! `Mode::Diary`, `Mode::Note`): [`from_mode`] takes the mode over, so the lens never
//! holds a field it cannot type in.
use super::{Layer, Press, keys::StageAction, keys::act};
use crate::{
    Cmd, Toast, UiState,
    lineedit::LineEdit,
    model::{DiaryInput, Mode},
};
use neil_core::SessionId;
use neil_orchestrator::OverlayEdit;

/// What the open field is for.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum TextUse {
    /// The editor of the Settings form (a value, a new id, a new name).
    Settings,
    /// A diary prompt for a session (`id`), or for none (a learning of the Ledger).
    Diary {
        kind: DiaryInput,
        id: Option<SessionId>,
    },
    /// The personal note of a session.
    Note(SessionId),
    /// A message to a cloud session (`claude -p "<message>" --cloud <id>`): `Cmd::SendCloud`.
    CloudSend(SessionId),
    /// A claude.ai session link to follow ([`Cmd::FollowThread`]): kept as a cloud row or
    /// teleported, as the row the field was opened from says.
    Thread(neil_orchestrator::ThreadHow),
}

/// The open field (`StageVm::text`).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct TextDraft {
    pub what: TextUse,
    pub edit: LineEdit,
    /// Why the last `Enter` was refused; shown under the field until the next edit.
    pub error: Option<String>,
}

/// What a key did to a title or text field (the keys of the note field, §12.5).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Step {
    /// The text or the cursor changed, or the key was used up.
    Edited,
    /// `Enter`.
    Save,
    /// `Esc`.
    Cancel,
}

/// The keys of a modal field of Neil's own text (the title of an own group too): text and
/// the editing keys edit, `Ctrl+Z` undoes, `Enter` saves, `Esc` cancels. Every other key
/// is used up.
pub(super) fn step(edit: &mut LineEdit, action: Option<&'static StageAction>, k: &Press) -> Step {
    match action {
        None => {
            super::commit::edit(edit, k);
            Step::Edited
        }
        Some(a) if *a == act::BACK => Step::Cancel,
        Some(a) if *a == act::NOTE_SAVE => Step::Save,
        Some(a) if *a == act::FIELD_UNDO => {
            edit.handle(k.chord);
            Step::Edited
        }
        Some(_) => Step::Edited,
    }
}

/// Opens the field over the stage. A multi-line text keeps its lines; `Shift+Enter` adds
/// one (`Enter` saves).
pub(crate) fn open(st: &mut UiState, what: TextUse, text: &str, multiline: bool) {
    let edit = LineEdit::with_text(text, multiline);
    st.stage_vm.text = Some(TextDraft {
        what,
        edit,
        error: None,
    });
    st.stage_vm.layer = Some(Layer::Text);
}

fn close(st: &mut UiState) {
    if matches!(
        st.stage_vm.text.as_ref().map(|t| &t.what),
        Some(TextUse::Settings)
    ) {
        st.hub.settings.editor = None;
    }
    st.stage_vm.text = None;
    st.stage_vm.layer = None;
}

/// A view set the mode of its field (`after`): the field opens here instead and the mode
/// goes back. Returns whether it was such a mode.
pub(super) fn from_mode(st: &mut UiState, after: &Mode) -> bool {
    let (what, text, multi) = match after {
        Mode::ViewEdit => match &st.hub.settings.editor {
            Some(e) => (TextUse::Settings, e.line.text.clone(), e.line.multiline),
            None => return false,
        },
        Mode::Diary { kind, buf, id } => (
            TextUse::Diary {
                kind: *kind,
                id: id.clone(),
            },
            buf.text.clone(),
            false,
        ),
        Mode::Note { buf, id } => (TextUse::Note(id.clone()), buf.text.clone(), false),
        Mode::CloudSend { buf, id } => (TextUse::CloudSend(id.clone()), buf.text.clone(), false),
        _ => return false,
    };
    open(st, what, &text, multi);
    true
}

/// "assign a topic…", "add a learning…" by name (B53): the diary prompt of the session in
/// focus (a session pane, else the selected row of the Sessions lens), as classic
/// `Shift+T` and `Shift+L` on a session. A topic starts with the session's own. Returns
/// whether `a` was one of them.
pub(super) fn session_act(st: &mut UiState, a: &StageAction, _ctx: &crate::ReduceCtx) -> bool {
    let kind = if *a == act::ASSIGN_TOPIC {
        DiaryInput::Topic
    } else if *a == act::ADD_LEARNING {
        DiaryInput::Learning
    } else {
        return false;
    };
    let Some(id) = super::session_in_focus(st) else {
        st.toast = Some(Toast::warn("No session selected"));
        return true;
    };
    let text = match kind {
        DiaryInput::Topic => crate::views::diary::sessions::topic_line(st, id.as_str())
            .map(|t| t.trim_end_matches(" ?").to_string())
            .unwrap_or_default(),
        _ => String::new(),
    };
    open(st, TextUse::Diary { kind, id: Some(id) }, &text, false);
    true
}

/// A key while the field has the keyboard.
pub(super) fn layer_key(
    st: &mut UiState,
    action: Option<&'static StageAction>,
    k: &Press,
) -> Vec<Cmd> {
    if action.is_some_and(|a| k.repeat && !a.repeats()) {
        return vec![];
    }
    let Some(t) = st.stage_vm.text.as_mut() else {
        st.stage_vm.layer = None;
        return vec![];
    };
    let before = t.edit.text.clone();
    match step(&mut t.edit, action, k) {
        Step::Edited => {
            if t.edit.text != before {
                t.error = None;
            }
            vec![]
        }
        Step::Cancel => {
            close(st);
            vec![]
        }
        Step::Save => save(st),
    }
}

/// `Enter`: the view's own commit. A refusal keeps the field open and says why.
fn save(st: &mut UiState) -> Vec<Cmd> {
    let Some(t) = st.stage_vm.text.clone() else {
        return vec![];
    };
    let text = t.edit.text.clone();
    let refused = |st: &mut UiState, why: String| {
        if let Some(t) = st.stage_vm.text.as_mut() {
            t.error = Some(why.clone());
        }
        st.toast = Some(Toast::warn(why));
        vec![]
    };
    match t.what {
        TextUse::Settings => match crate::views::settings::commit_text(st, &text) {
            Ok(()) => {
                close(st);
                vec![]
            }
            Err(why) => refused(st, why),
        },
        TextUse::Diary { kind, id } => {
            let out = crate::views::diary::submit(st, kind, text, id);
            // The view sets its mode again when it refuses the text (and says why).
            if matches!(st.mode, Mode::Diary { .. }) {
                st.mode = Mode::Normal;
                let why = (st.toast.as_ref()).map_or_else(String::new, |t| t.text.clone());
                return refused(st, why);
            }
            close(st);
            out
        }
        TextUse::CloudSend(id) => {
            let message = text.trim().to_string();
            if message.is_empty() {
                return refused(st, "Type the message for the cloud session".into());
            }
            close(st);
            vec![Cmd::SendCloud { id, message }]
        }
        TextUse::Thread(how) => {
            let found = neil_core::claude_ai::session_links_in(&text);
            let csid = match found.as_slice() {
                [one] => one.clone(),
                [] => {
                    return refused(
                        st,
                        "Paste a https://claude.ai/code/session_… link (a project link has no session)"
                            .into(),
                    );
                }
                _ => return refused(st, "Paste one session link at a time".into()),
            };
            // The project is only a guess when it is clear: the filter the user set, else
            // the repository of the session in focus (never asked).
            let repo = super::session_in_focus(st)
                .and_then(|id| st.rail.get(&id).map(|f| f.repo.clone()))
                .filter(|r| !r.is_empty());
            let hint = neil_orchestrator::ThreadHint {
                project: st.project_filter.clone(),
                repo,
            };
            close(st);
            vec![Cmd::FollowThread { csid, how, hint }]
        }
        TextUse::Note(id) => {
            close(st);
            let note = (!text.trim().is_empty()).then_some(text);
            vec![Cmd::Overlay {
                id,
                edit: OverlayEdit::Note(note),
            }]
        }
    }
}

/// The words over the field: what is typed, and for what.
pub fn title(st: &UiState, t: &TextDraft) -> String {
    use crate::views::settings::Target;
    match &t.what {
        TextUse::Settings => match st.hub.settings.editor.as_ref().map(|e| &e.target) {
            Some(Target::Field { id, field, .. }) if id.is_empty() => {
                format!("Settings · {}", field.name)
            }
            Some(Target::Field { id, field, .. }) => format!("Settings · {id} · {}", field.name),
            Some(Target::NewId(_)) => "Settings · the id of the new entry".into(),
            Some(Target::Rename(_, id)) => format!("Settings · a new name for {id}"),
            Some(Target::KeyFilter) => "Settings · filter the keys".into(),
            None => "Settings".into(),
        },
        TextUse::Diary { kind, .. } => match kind {
            DiaryInput::Topic => "Topic · area / topic".into(),
            DiaryInput::Learning => "Add a learning".into(),
            DiaryInput::EditLearning(_) => "Edit the learning".into(),
        },
        TextUse::Note(_) => "Note".into(),
        TextUse::CloudSend(_) => "Message to the cloud session · the reply shows here".into(),
        TextUse::Thread(neil_orchestrator::ThreadHow::Cloud) => {
            "claude.ai session link · kept as a cloud row".into()
        }
        TextUse::Thread(neil_orchestrator::ThreadHow::Teleport) => {
            "claude.ai session link · teleported to this machine".into()
        }
    }
}

/// The grey text of an empty field.
pub fn placeholder(t: &TextDraft) -> &'static str {
    match &t.what {
        TextUse::Settings => "the value",
        TextUse::Diary { kind, .. } => match kind {
            DiaryInput::Topic => "area / topic",
            _ => "one line · rule: … for a rule, todo: … for a to-do",
        },
        TextUse::Note(_) => "a note for yourself",
        TextUse::CloudSend(_) => "sent with claude -p … --cloud <id>",
        TextUse::Thread(_) => "https://claude.ai/code/session_…",
    }
}
