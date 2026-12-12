//! What the stage draws for the layers that are no panel of their own module (B38): help
//! (`?`, `F1`), the profile list (`Shift+P`), the group picker and title field of the
//! Sessions lens (`Shift+G`, `Shift+N`, `F2`; B49) and the dialogs (`Ctrl+N` new session…,
//! resume session…, run workflow…, edit config with Claude…; stage-spec §9.7).
//!
//! The reducer already owns their state ([`super::Layer`], the drafts of
//! [`super::commit::open_dialog`], the rows of [`super::profile`]); this module only
//! reads it into one view-model, [`LayerVm`], that the GUI maps one to one. The menu,
//! the find field and the `.` list are drawn by their own components and are not here.
//!
//! Readings:
//! - **Help is the Stage keymap.** Its sections are the menu map (GO, PANES, NEIL, from
//!   the registry), then the keys of what is under the layer ("Here": the scope of the
//!   pane in focus, or of the clear stage). The notes of §13.3 (`HELP_NOTES`) are on the
//!   "What can I do" tab (r4, 383: the key page was too dense). It reuses the classic help overlay (`help::HelpView`); its search field is not used.
//! - **A dialog names what `Ctrl+Enter` would do.** `ready` is the words of the start
//!   when the draft names something to act on, else `None` and `missing` says what to
//!   type. Nothing here starts anything (T1 stays in [`super::commit::dialog_key`]).
use super::{Dialog, Layer, ReduceCtx};
use crate::{
    UiState,
    help::HelpView,
    lineedit::LineEdit,
    view::{HelpSection, Hint},
};

/// The open layer as drawn; `None` for no layer and for the layers drawn elsewhere.
#[derive(Clone, Debug, PartialEq)]
pub enum LayerVm {
    Help(HelpView),
    Profile(ProfileVm),
    Dialog(DialogVm),
    /// `Shift+G` in the Sessions lens: the group picker (B49).
    GroupPick(GroupPickVm),
    /// `Shift+N`, `F2`, "new group…": the title field of an own group (B49).
    GroupName(GroupNameVm),
    /// A field of Neil's own text: a Settings value, a diary prompt, a note (B53).
    Text(TextFieldVm),
}

/// The group picker (§9.3 "Own groups"): the own groups, then "new group…".
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct GroupPickVm {
    /// `move 3 sessions to`.
    pub title: String,
    pub rows: Vec<GroupRowVm>,
    pub hints: Vec<Hint>,
}

/// A row of the group picker: the label, whether every session that moves is in this
/// group already (`current`), whether it is chosen; no detail (`items` empty).
pub type GroupRowVm = ProfileRowVm;

/// A modal field of Neil's own text (B49, B53): the title of an own group, a value of the
/// Settings form, a diary prompt, a note.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct TextFieldVm {
    /// `New group · 3 sessions`, `Rename group`, `Topic · area / topic`.
    pub title: String,
    pub edit: LineEdit,
    pub placeholder: &'static str,
    /// Why the last `Enter` was refused.
    pub error: Option<String>,
    pub hints: Vec<Hint>,
}

/// The title field of an own group: a new group, or a rename.
pub type GroupNameVm = TextFieldVm;

/// The profile list (§9.7): rows, the chosen one, the keys.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ProfileVm {
    pub rows: Vec<ProfileRowVm>,
    pub hints: Vec<Hint>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ProfileRowVm {
    pub label: String,
    /// `14 items`.
    pub items: String,
    /// The filter in force.
    pub current: bool,
    /// Chosen with `Up` / `Down`: `Enter` acts on it.
    pub chosen: bool,
}

/// An open dialog (§9.7).
#[derive(Clone, Debug, PartialEq)]
pub struct DialogVm {
    pub dialog: Dialog,
    pub title: &'static str,
    /// How to fill the field, one line each.
    pub guide: Vec<String>,
    pub edit: LineEdit,
    pub placeholder: &'static str,
    /// What the draft can name (repositories, sessions, workflows), narrowed by it.
    pub choices: Vec<String>,
    /// `Ctrl+Enter` would do this; `None`: nothing would start.
    pub ready: Option<String>,
    /// What is missing when `ready` is `None`.
    pub missing: Option<String>,
    /// The anu composer: the preview of the draft as it is now (B53).
    pub preview: Option<String>,
    pub hints: Vec<Hint>,
}

/// `PgDn` stops here; the drawn page is clamped to the real count.
pub const MAX_HELP_PAGE: usize = 9;

/// The Do tab of the sheet is the pages from here up (`UiState::help_page` holds the tab and
/// the page in one number; the keys tab is 0..`DO_PAGE`).
pub const DO_PAGE: usize = 1000;

/// The tab a help page number is on.
pub fn tab_of(page: usize) -> crate::help::HelpTab {
    if page >= DO_PAGE {
        crate::help::HelpTab::Do
    } else {
        crate::help::HelpTab::Keys
    }
}

/// `PgDn` (+1) and `PgUp` (-1) inside the tab the page number is on.
pub fn page_step(page: usize, down: bool) -> usize {
    let base = if page >= DO_PAGE { DO_PAGE } else { 0 };
    let p = page - base;
    base + if down {
        (p + 1).min(MAX_HELP_PAGE)
    } else {
        p.saturating_sub(1)
    }
}

/// At most this many choices are listed.
pub const CHOICES: usize = 8;

/// The open layer, as drawn ([`LayerVm`]).
pub fn view(st: &UiState, ctx: &ReduceCtx, height: f32) -> Option<LayerVm> {
    match st.stage_vm.layer? {
        Layer::Help => Some(LayerVm::Help(help(st, ctx, height))),
        Layer::Profile => Some(LayerVm::Profile(profile(st))),
        Layer::Dialog(d) => Some(LayerVm::Dialog(dialog(st, d, ctx))),
        Layer::GroupPick => Some(LayerVm::GroupPick(group_pick(st))),
        Layer::GroupName => group_name(st).map(LayerVm::GroupName),
        Layer::Text => text(st).map(LayerVm::Text),
        Layer::Menu | Layer::Find | Layer::DotList => None,
    }
}

fn hint(keys: &str, label: &str) -> Hint {
    Hint {
        keys: keys.into(),
        label: label.into(),
    }
}

/// The help sections of the Stage: the menu map, the keys here, the notes.
pub fn help_sections(st: &UiState, ctx: &ReduceCtx) -> Vec<HelpSection> {
    use super::keys::key_words;
    let mut out = crate::help::stage_first_page();
    // The scope under the layer: what the keys do once help is closed.
    let scope = super::scope_under_layer(st, ctx);
    let mut here: Vec<Hint> = vec![];
    for b in scope.bindings() {
        let Some(a) = b.action else { continue };
        let keys = key_words(&b.chord);
        // One row per action: the first chord names it; the map rows are not repeated.
        if here.iter().any(|h| h.label == a.label)
            || out.iter().any(|s| s.hints.iter().any(|h| h.keys == keys))
        {
            continue;
        }
        here.push(Hint {
            keys,
            label: a.label.into(),
        });
    }
    if !here.is_empty() {
        out.insert(
            0,
            HelpSection {
                title: "HERE".into(),
                hints: here,
            },
        );
    }
    out
}

/// Help (`?`, `F1`): the Stage keymap on the classic overlay.
pub fn help(st: &UiState, ctx: &ReduceCtx, height: f32) -> HelpView {
    help_with(st, ctx, height, vec![])
}

/// [`help`] with `first` before the Stage's sections on the keys tab (V2: the lanes put the
/// focused lane's keys there, then their global keys).
pub fn help_with(st: &UiState, ctx: &ReduceCtx, height: f32, first: Vec<HelpSection>) -> HelpView {
    let do_tab = tab_of(st.help_page) == crate::help::HelpTab::Do;
    let (sections, page, base) = if do_tab {
        (super::howto::sections(), st.help_page - DO_PAGE, DO_PAGE)
    } else {
        let mut s = first;
        s.extend(help_sections(st, ctx));
        (s, st.help_page, 0)
    };
    let mut v = crate::help::view_sections(sections, page, height);
    // The page number written back keeps the tab (`DO_PAGE`).
    v.page += base;
    v.tabs = crate::help::stage_tabs(tab_of(st.help_page));
    let mut hints = vec![];
    if v.pages > 1 {
        hints.push(hint("PgDn PgUp", "next / previous page"));
    }
    hints.push(hint("Tab", "next tab"));
    hints.push(hint(",", "menu"));
    hints.push(hint("Esc", "close"));
    v.hints = hints;
    // The notes of §13.3 are on the "What can I do" tab (383: the key page was too dense).
    v.notes = vec![];
    v
}

/// Profile… (`Shift+P`).
pub fn profile(st: &UiState) -> ProfileVm {
    let rows = (super::profile::rows(st).into_iter().enumerate())
        .map(|(i, r)| ProfileRowVm {
            items: match r.items {
                1 => "1 item".into(),
                n => format!("{n} items"),
            },
            label: r.label,
            current: r.current,
            chosen: st.stage_vm.dot_row == Some(i),
        })
        .collect();
    ProfileVm {
        rows,
        hints: vec![
            hint("Up Down", "choose"),
            hint("Enter", "filter the queue"),
            hint("Esc", "close"),
        ],
    }
}

fn sessions_words(n: usize) -> String {
    match n {
        1 => "1 session".into(),
        n => format!("{n} sessions"),
    }
}

/// The group picker (`Shift+G`, B49).
pub fn group_pick(st: &UiState) -> GroupPickVm {
    use super::own_groups::{self, Draft};
    let n = match &st.stage_vm.group {
        Some(Draft::Pick(ids)) => ids.len(),
        _ => 0,
    };
    let rows = (own_groups::rows(st).into_iter().enumerate())
        .map(|(i, r)| GroupRowVm {
            label: r.label,
            items: String::new(),
            current: r.current,
            chosen: st.stage_vm.dot_row == Some(i),
        })
        .collect();
    GroupPickVm {
        title: format!("Move {} to", sessions_words(n)),
        rows,
        hints: vec![
            hint("Up Down", "choose"),
            hint("Enter", "move"),
            hint("Esc", "close"),
        ],
    }
}

/// The title field of an own group (`Shift+N`, `F2`, "new group…"; B49).
pub fn group_name(st: &UiState) -> Option<GroupNameVm> {
    use super::own_groups::Draft;
    let Some(Draft::Name { target, edit }) = &st.stage_vm.group else {
        return None;
    };
    let title = match target {
        crate::model::GroupTarget::New(ids) => format!("New group · {}", sessions_words(ids.len())),
        crate::model::GroupTarget::Rename(_) => "Rename group".into(),
    };
    Some(GroupNameVm {
        title,
        edit: edit.clone(),
        placeholder: "group name",
        error: None,
        hints: vec![hint("Enter", "save"), hint("Esc", "cancel")],
    })
}

/// The text field over the stage ([`super::text_field`], B53).
pub fn text(st: &UiState) -> Option<TextFieldVm> {
    let t = st.stage_vm.text.as_ref()?;
    let mut hints = vec![hint("Enter", "save")];
    if t.edit.multiline {
        hints.push(hint("Shift+Enter", "new line"));
    }
    hints.push(hint("Esc", "cancel"));
    Some(TextFieldVm {
        title: super::text_field::title(st, t),
        edit: t.edit.clone(),
        placeholder: super::text_field::placeholder(t),
        error: t.error.clone(),
        hints,
    })
}

/// The repositories new session… can start in: the choices of the spawn wizard's repo
/// step.
pub fn repo_choices(cfg: &neil_core::config::Config) -> Vec<String> {
    let Some(w) = cfg.wizard.iter().find(|w| w.run == "spawn") else {
        return vec![];
    };
    let Some(pos) = w.steps.iter().position(|s| s.ask == "repo") else {
        return vec![];
    };
    let mut run = crate::wizard::WizardRun::start(w);
    run.step = pos;
    run.current(w, cfg).map(|s| s.choices).unwrap_or_default()
}

/// The words a choice is narrowed by: the first line of the draft, its first word.
fn narrowing(text: &str) -> String {
    let first = text.lines().next().unwrap_or("");
    first.split_whitespace().next().unwrap_or("").to_lowercase()
}

fn narrow(all: impl IntoIterator<Item = String>, by: &str) -> Vec<String> {
    (all.into_iter())
        .filter(|c| by.is_empty() || c.to_lowercase().contains(by))
        .take(CHOICES)
        .collect()
}

/// What `Ctrl+Enter` does in a dialog: the word of its hint and of the action row's chip
/// (385: the dialog said "start", the row "send").
pub fn verb_of(d: Dialog) -> &'static str {
    match d {
        Dialog::NewSession => "start",
        Dialog::ResumeSession => "resume",
        Dialog::RunWorkflow => "run",
        Dialog::EditConfig => "send",
        Dialog::AnuPost => "preview, then post",
    }
}

/// An open dialog.
pub fn dialog(st: &UiState, d: Dialog, ctx: &ReduceCtx) -> DialogVm {
    let edit = (st.stage_vm.drafts.iter())
        .find(|(x, _)| *x == d)
        .map(|(_, e)| e.clone())
        .unwrap_or_else(|| LineEdit::new(true));
    let text = edit.text.clone();
    let by = narrowing(&text);
    let t = text.trim();
    let (title, guide, placeholder, choices, ready, missing, verb) = match d {
        Dialog::NewSession => {
            let f = super::commit::new_session_fields(&text, ctx);
            let missing = f.is_none().then(|| {
                if t.is_empty() {
                    "Type a repository, then the task on the next line."
                } else if !t.contains('\n') {
                    "Press Enter, then type the task."
                } else {
                    "The first line names no repository Neil knows."
                }
                .to_string()
            });
            (
                "New session",
                vec![
                    "First line: the repository, then cloud or local (optional).".to_string(),
                    "Next lines: the task.".to_string(),
                ],
                "acme/api cloud",
                narrow(repo_choices(ctx.cfg), &by),
                f.map(|f| {
                    let place = f.place.map(|p| format!(" · {p}")).unwrap_or_default();
                    format!("starts a session in {}{place}", f.repo)
                }),
                missing,
                verb_of(d),
            )
        }
        Dialog::ResumeSession => {
            let hit = (st.resumable.iter())
                .filter(|(id, title)| id.as_str() == t || title == t)
                .collect::<Vec<_>>();
            let ready = match hit.as_slice() {
                [(_, title)] => Some(format!("resumes {title}")),
                _ => None,
            };
            let missing = ready.is_none().then(|| {
                if st.resumable.is_empty() {
                    "No session waits to be resumed."
                } else {
                    "Type the title of a session below."
                }
                .to_string()
            });
            (
                "Resume session",
                vec!["The session's title or id.".to_string()],
                "session title",
                narrow(st.resumable.iter().map(|(_, t)| t.clone()), &by),
                ready,
                missing,
                verb_of(d),
            )
        }
        Dialog::RunWorkflow => {
            let ready = (st.workflows.iter().any(|w| w == t)).then(|| format!("runs {t}"));
            let missing = ready.is_none().then(|| {
                if st.workflows.is_empty() {
                    "No workflow can run without inputs."
                } else {
                    "Type the name of a workflow below."
                }
                .to_string()
            });
            (
                "Run workflow",
                vec!["The workflow's name.".to_string()],
                "workflow name",
                narrow(st.workflows.iter().cloned(), &by),
                ready,
                missing,
                verb_of(d),
            )
        }
        Dialog::EditConfig => (
            "Edit config with Claude",
            vec!["Opens a session that edits your Neil config; you review the diff.".to_string()],
            "what to change (optional)",
            vec![],
            Some("opens the config session".to_string()),
            None,
            verb_of(d),
        ),

        Dialog::AnuPost => {
            let shown = super::anu::preview(st).is_some();
            let who = super::anu::active(st).unwrap_or("the active identity");
            let ready = if shown {
                Some(format!("posts it as {who}"))
            } else if t.is_empty() {
                None
            } else {
                Some("shows the preview; nothing is posted yet".to_string())
            };
            (
                "Post to anu",
                vec![format!("Posts as {who}."), {
                    let k = super::keys::send_key();
                    format!("{k} shows the preview. {k} again posts exactly that.")
                }],
                "what to post",
                vec![],
                ready,
                t.is_empty().then(|| "Write the post.".to_string()),
                if shown { "post" } else { "preview" },
            )
        }
    };
    DialogVm {
        dialog: d,
        title,
        guide,
        edit,
        placeholder,
        choices,
        ready,
        missing,
        preview: (d == Dialog::AnuPost)
            .then(|| super::anu::preview(st).map(|p| p.render.clone()))
            .flatten(),
        hints: vec![
            hint(&super::keys::send_key(), verb),
            hint("Enter", "new line"),
            hint("Esc", "close, the draft is kept"),
        ],
    }
}
