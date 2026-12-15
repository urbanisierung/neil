//! "What can I do" (docs/design/discoverability.md section 1): every capability of
//! `neil_core::capabilities::ALL` as a row with its status, where its settings come from and
//! one action. Pure, like [`crate::integrations`]: the shell supplies the config, the setup
//! checklist and the counts, feeds [`CapEvent`]s into [`reduce`] and dispatches the returned
//! [`Action`]s. There is no per-feature code here; a new registry entry is a new row.
use crate::{keymap::Action, keymap::KeyChord, view::Hint, view::Tone};
use neil_core::{
    capabilities::{self as reg, Act, Capability, Category, ConfigFile, Ctx, Status},
    config::Origins,
};

/// The command line that prints the prompt for "Configure with Claude" (slice 5 starts the
/// session itself; until then the user can run this in a terminal).
pub fn prompt_command(id: Option<&str>) -> String {
    match id {
        Some(id) => format!("neil config prompt --item {id}"),
        None => "neil config prompt".to_string(),
    }
}

/// The command that prints the same prompt outside the GUI (shown by the CLI hint).
pub fn configure_toast(id: Option<&str>) -> String {
    format!("Configure with Claude: run  {}", prompt_command(id))
}

/// The action a row's primary button runs, and the button's words.
pub fn primary(c: &Capability) -> (Action, &'static str) {
    match c.primary {
        Act::OpenSetup(p) => (Action::OpenSetupPage(p), "Set up"),
        Act::OpenIntegrations => (Action::OpenIntegrations(None), "Open"),
        Act::OpenCloudGuide => (Action::OpenCloudGuide, "Try it"),
        Act::Create("tool") => (Action::AddTool, "Add a tool"),
        Act::Create(_)
        | Act::Docs
        | Act::EditFile(ConfigFile::Workflows | ConfigFile::Tools)
        | Act::EditFile(ConfigFile::Plugins | ConfigFile::Onboarding) => {
            (Action::OpenDocs(c.docs), "Docs")
        }
        Act::EditFile(ConfigFile::NeilToml) => (Action::OpenConfigFile, "Edit settings"),
        Act::Palette(_) => (Action::Palette, "Palette"),
    }
}

fn tone_of(s: &Status) -> (Tone, &'static str) {
    match s {
        Status::Ready => (Tone::Good, "●"),
        Status::Default => (Tone::Neutral, "○"),
        Status::NeedsSetup(_) => (Tone::Attention, "◆"),
        Status::Off => (Tone::Neutral, "–"),
        Status::Unavailable(_) => (Tone::Warn, "▲"),
    }
}

/// One capability as the view shows it.
#[derive(Clone, Debug, PartialEq)]
pub struct Row {
    pub id: &'static str,
    pub title: &'static str,
    pub summary: &'static str,
    pub category: Category,
    /// "ready", "built-in", "needs setup", "off", "unavailable".
    pub status: &'static str,
    /// Why or how many ("3 workflows"), when there is something to say.
    pub detail: Option<String>,
    pub tone: Tone,
    /// A shape that says the same as the word, so colour is never alone.
    pub light: &'static str,
    /// `user` / `project` / `system` / `default` ...
    pub origin: String,
    pub action: Action,
    pub action_label: &'static str,
    pub docs: &'static str,
}

impl Row {
    /// The chip text: the word, then the detail.
    pub fn status_text(&self) -> String {
        match &self.detail {
            Some(d) => format!("{} · {d}", self.status),
            None => self.status.to_string(),
        }
    }

    fn matches(&self, q: &str) -> bool {
        q.is_empty()
            || [self.title, self.summary, self.id]
                .iter()
                .any(|s| s.to_lowercase().contains(q))
    }
}

/// Every capability, in registry order (grouped by [`Category::ALL`] when drawn).
pub fn rows(ctx: &Ctx, origins: Option<&Origins>) -> Vec<Row> {
    reg::ALL
        .iter()
        .map(|c| {
            let st = reg::status(c, ctx);
            let (tone, light) = tone_of(&st);
            let detail = match &st {
                Status::NeedsSetup(w) | Status::Unavailable(w) => Some(w.clone()),
                _ => reg::note(c, ctx),
            };
            let origin = match (origins, c.sections.first()) {
                (Some(o), Some(s)) => o.of(s).layer.label().to_string(),
                _ => "default".to_string(),
            };
            let (action, action_label) = primary(c);
            Row {
                id: c.id,
                title: c.title,
                summary: c.summary,
                category: c.category,
                status: st.word(),
                detail,
                tone,
                light,
                origin,
                action,
                action_label,
                docs: c.docs,
            }
        })
        .collect()
}

/// The rows whose title, summary or id contain `filter` (case-insensitive).
pub fn filtered<'a>(rows: &'a [Row], filter: &str) -> Vec<&'a Row> {
    let q = filter.trim().to_lowercase();
    rows.iter().filter(|r| r.matches(&q)).collect()
}

#[derive(Clone, Debug, PartialEq)]
pub struct Group {
    pub title: &'static str,
    pub rows: Vec<RowView>,
}

#[derive(Clone, Debug, PartialEq)]
pub struct RowView {
    pub row: Row,
    pub cursor: bool,
}

/// The overlay's state.
#[derive(Clone, Debug, Default)]
pub struct CapUi {
    pub rows: Vec<Row>,
    pub filter: crate::lineedit::LineEdit,
    /// Typing into the filter box.
    pub filtering: bool,
    /// Index into the visible rows.
    pub cursor: usize,
    pub closed: bool,
}

#[derive(Clone, Debug)]
pub enum CapEvent {
    Key(KeyChord),
    /// Text typed (only into the filter box).
    Type(String),
    Backspace,
}

impl CapUi {
    pub fn new(rows: Vec<Row>) -> Self {
        Self {
            rows,
            ..Self::default()
        }
    }

    /// Visible rows in display order: by category, then registry order.
    pub fn visible(&self) -> Vec<&Row> {
        let hit = filtered(&self.rows, self.filter.as_str());
        Category::ALL
            .iter()
            .flat_map(|c| hit.iter().filter(move |r| r.category == *c).copied())
            .collect()
    }

    pub fn selected(&self) -> Option<&Row> {
        self.visible().get(self.cursor).copied()
    }

    fn clamp(&mut self) {
        let n = self.visible().len();
        self.cursor = self.cursor.min(n.saturating_sub(1));
    }
}

/// One event; the actions to dispatch (the overlay closes itself before a primary action).
pub fn reduce(ui: &mut CapUi, ev: CapEvent) -> Vec<Action> {
    let out = step(ui, ev);
    ui.clamp();
    out
}

fn step(ui: &mut CapUi, ev: CapEvent) -> Vec<Action> {
    match ev {
        CapEvent::Type(t) => {
            if ui.filtering && !t.chars().any(char::is_control) {
                ui.filter.insert_text(&t);
                ui.cursor = 0;
            }
            vec![]
        }
        CapEvent::Backspace => {
            if ui.filtering {
                ui.filter.handle(&KeyChord::plain("backspace"));
                ui.cursor = 0;
            }
            vec![]
        }
        // The filter box is a text field: its editing keys (caret, selection, word moves …).
        CapEvent::Key(c)
            if ui.filtering
                && !matches!(c.key.as_str(), "esc" | "enter" | "up" | "down")
                && crate::textfield::is_edit_chord(&c) =>
        {
            use crate::lineedit::Outcome;
            if ui.filter.handle(&c) == Outcome::Edited {
                ui.cursor = 0;
            }
            if let Some(y) = ui.filter.yank.take() {
                std::thread::spawn(move || {
                    let _ = crate::clip::copy(&y);
                });
            }
            vec![]
        }
        CapEvent::Key(c) => {
            let n = ui.visible().len();
            let plain = !c.ctrl && !c.alt;
            match c.key.as_str() {
                // The other tab of the help overlay.
                "tab" if plain && !ui.filtering => vec![Action::OpenHelp],
                "esc" => {
                    if ui.filtering || !ui.filter.is_empty() {
                        ui.filtering = false;
                        ui.filter = Default::default();
                        ui.cursor = 0;
                    } else {
                        ui.closed = true;
                    }
                    vec![]
                }
                "down" => {
                    ui.cursor = (ui.cursor + 1).min(n.saturating_sub(1));
                    vec![]
                }
                "up" => {
                    ui.cursor = ui.cursor.saturating_sub(1);
                    vec![]
                }
                "enter" => {
                    ui.filtering = false;
                    match ui.selected().map(|r| r.action.clone()) {
                        Some(a) => {
                            ui.closed = true;
                            vec![a]
                        }
                        None => vec![],
                    }
                }
                _ if ui.filtering => vec![],
                "/" if plain => {
                    ui.filtering = true;
                    vec![]
                }
                "j" if plain && !c.shift => {
                    ui.cursor = (ui.cursor + 1).min(n.saturating_sub(1));
                    vec![]
                }
                "k" if plain && !c.shift => {
                    ui.cursor = ui.cursor.saturating_sub(1);
                    vec![]
                }
                // The row's id when it has one; shift+c is the global ask.
                "c" if plain && c.shift => vec![Action::ConfigureWithClaude(None)],
                "c" if plain => ui
                    .selected()
                    .map(|r| vec![Action::ConfigureWithClaude(Some(r.id))])
                    .unwrap_or_default(),
                _ => vec![],
            }
        }
    }
}

/// Rows per page.
pub const PAGE: usize = 8;

/// The overlay as drawn.
#[derive(Clone, Debug, PartialEq)]
pub struct CapView {
    /// The help overlay's tab strip, "What can I do" active.
    pub tabs: Vec<crate::help::TabView>,
    pub filter: crate::lineedit::LineEdit,
    pub filtering: bool,
    pub groups: Vec<Group>,
    /// "12 of 40" while a filter narrows the list.
    pub count: String,
    /// "page 2/5", only with more than one page.
    pub marker: Option<String>,
    pub empty: Option<String>,
    pub hints: Vec<Hint>,
    /// Notes on the keys (stage-spec §13.3: macOS Option, AltGr, `[[bind]]`, …): here, not
    /// under the key table, which they made too dense (383).
    pub notes: Vec<String>,
}

pub fn view(ui: &CapUi) -> CapView {
    let vis = ui.visible();
    // No scroll containers in the window toolkit: the list is paged around the cursor.
    let pages = vis.len().div_ceil(PAGE).max(1);
    let page = (ui.cursor / PAGE).min(pages - 1);
    let mut groups: Vec<Group> = vec![];
    for (i, r) in vis.iter().enumerate().skip(page * PAGE).take(PAGE) {
        let rv = RowView {
            row: (*r).clone(),
            cursor: i == ui.cursor,
        };
        match groups.last_mut() {
            Some(g) if g.title == r.category.title() => g.rows.push(rv),
            _ => groups.push(Group {
                title: r.category.title(),
                rows: vec![rv],
            }),
        }
    }
    let h = |k: &str, l: &str| Hint {
        keys: k.into(),
        label: l.into(),
    };
    let hints = if ui.filtering {
        vec![h("type", "filter"), h("Enter", "run"), h("Esc", "clear")]
    } else {
        vec![
            h("↑/↓", "move"),
            h("Enter", "run the row's action"),
            h("Tab", "keyboard shortcuts"),
            h("c", "configure with Claude"),
            h("Shift+C", "ask Claude about everything"),
            h("/", "filter"),
            h(
                "Esc",
                if ui.filter.is_empty() {
                    "close"
                } else {
                    "clear filter"
                },
            ),
        ]
    };
    CapView {
        tabs: crate::help::tabs(crate::help::HelpTab::Capabilities),
        filter: ui.filter.clone(),
        filtering: ui.filtering,
        count: if ui.filter.as_str().trim().is_empty() {
            format!("{} things", ui.rows.len())
        } else {
            format!("{} of {}", vis.len(), ui.rows.len())
        },
        marker: (pages > 1).then(|| format!("page {}/{}", page + 1, pages)),
        empty: vis
            .is_empty()
            .then(|| format!("Nothing matches '{}'", ui.filter.as_str().trim())),
        groups,
        hints,
        notes: (crate::stage::keys::HELP_NOTES.iter())
            .map(|n| n.text.to_string())
            .collect(),
    }
}

#[cfg(test)]
mod r4_tests {
    /// 383: the notes on the keys are on this tab, not under the key table.
    #[test]
    fn the_key_notes_are_here() {
        let v = super::view(&super::CapUi::default());
        assert_eq!(v.notes.len(), crate::stage::keys::HELP_NOTES.len());
        assert!(v.notes.iter().any(|n| n.contains("[[bind]]")));
    }
}
