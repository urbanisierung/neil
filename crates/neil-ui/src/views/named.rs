//! The Artifacts and Notices lenses (stage-spec §9.5, §12.4, §17 rows 28-29; PLAN task
//! 15.2). Both are reached by name (the menu: "artifacts", "notices"), have no chord and no
//! classic `ViewId`: the classic drawer and trace are untouched. The lens draws [`screen`]
//! through the one `ViewScreen`, like the hub lenses and the Workflows lens.
//!
//! - **Artifacts.** The claude.ai artifacts that Neil's sessions published or linked, newest
//!   first, from the rows the drawer already keeps (`UiState::artifacts`, loaded off the UI
//!   thread by `gui/artifacts.rs`): name, session, kind (`published` or `linked`), age.
//!   `Enter` is the quick look of the drawer when the source is a local text file (read off
//!   the UI thread: [`State::want_read`]), else the page in the browser; `Enter` in the quick
//!   look opens the page, `Esc` closes the look, the row keys scroll it. `v` cycles the
//!   kind filter of the drawer (all, published, linked).
//! - **Notices.** What Neil told the person, newest first: the session, why, through which
//!   channel, when. `Enter` opens the session on the stage when it is on the board. Never
//!   text from a terminal (I10).
//! - **Filter.** `/` is the filter field of the lens; its text narrows the rows ([`State::set_filter`]).
//! - Every text from outside is redacted and on one line (`artifacts::one_line`). Ages are
//!   made from `UiState::stage_clock` (I22). Nothing here writes, runs or answers anything.
use crate::actions::Cmd;
use crate::artifacts::{self, Artifact, Quick, QuickText};
use crate::keymap::{Action, Keymap};
use crate::lineedit::LineEdit;
use crate::model::UiState;
use crate::stage::age::age_short;
use crate::view::{EmptyState, Hint, clip, state_label};
use crate::views::{DetailLine, LineStyle, Screen, list};
use neil_core::SessionId;
use neil_runner::Redactor;

/// Rows a `PgUp` or `PgDn` moves.
const PAGE: i32 = 10;

/// Which of the two lenses.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Which {
    Artifacts,
    Notices,
}

/// The keys of the lens (§12.4), as the reducer reads them.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Act {
    Down,
    Up,
    Home,
    End,
    PageDown,
    PageUp,
    /// `Enter`.
    Open,
    /// `Esc`.
    Back,
    /// `v`: the kind filter of the artifacts.
    Kind,
    /// `r`.
    Reload,
}

/// What a key did.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Out {
    /// Handled inside the lens.
    Done,
    /// Open the page of this artifact in the browser (`Cmd::OpenArtifact`, [`page_cmd`]).
    Page(String),
    /// Open the session on the stage.
    Session(SessionId),
    /// `Esc` with nothing to peel here.
    Bottom,
}

/// The state of both lenses: one list each. The quick look, the kind filter and the rows are
/// the drawer's (`UiState::artifacts`).
#[derive(Clone, Debug, Default, PartialEq)]
pub struct State {
    pub art: list::ListState,
    pub note: list::ListState,
    /// The app reads this artifact's file off the UI thread, then
    /// [`artifacts::quick_loaded`]. Set by `Enter`, taken by the app on its tick.
    pub want_read: Option<Artifact>,
    /// The app loads the artifacts again (`r`, opening the lens). Taken on its tick.
    pub want_load: bool,
}

impl State {
    /// The lens was opened (§9.1): the first row, the quick look closed.
    pub fn opened(&mut self, which: Which) {
        match which {
            Which::Artifacts => {
                self.art.sel = 0;
                self.want_load = true;
            }
            Which::Notices => self.note.sel = 0,
        }
    }

    /// The text of the lens filter changed: the rows narrow, the selection restarts.
    pub fn set_filter(&mut self, which: Which, text: &str) {
        let l = self.list_mut(which);
        if l.filter.text != text {
            l.filter = LineEdit::with_text(text, false);
        }
        l.editing = false;
        l.sel = 0;
    }

    fn list(&self, which: Which) -> &list::ListState {
        match which {
            Which::Artifacts => &self.art,
            Which::Notices => &self.note,
        }
    }

    fn list_mut(&mut self, which: Which) -> &mut list::ListState {
        match which {
            Which::Artifacts => &mut self.art,
            Which::Notices => &mut self.note,
        }
    }
}

/// `Notices` was opened: the bell counts only what is newer from now on (as the classic
/// trace does).
pub fn mark_seen(st: &mut UiState) {
    st.notices_seen = st.notices.iter().map(|n| n.at).max().unwrap_or(0);
}

fn ago(t: i64, now: i64) -> String {
    if t <= 0 {
        return String::new();
    }
    age_short(t, now)
}

/// The artifacts the kind filter keeps, as rows (key: the artifact id): name, then session ·
/// kind · age. The text filter of the lens is applied by `list::visible`.
fn artifact_rows(st: &UiState) -> Vec<list::Row> {
    let red = Redactor::default();
    let now = st.stage_clock;
    artifacts::listed(st)
        .into_iter()
        .map(|a| {
            let r = artifacts::row(st, &red, a, now);
            let mut row = list::Row::new(&a.id, r.title);
            let mut parts = vec![];
            if !r.session.is_empty() {
                parts.push(r.session);
            }
            parts.push(r.rel.to_string());
            parts.push(ago(a.updated_at, now));
            row.detail = parts.join(" · ");
            row
        })
        .collect()
}

/// One notice as a row (key: its place in the trace): the session, then why · channel · age.
fn notice_rows(st: &UiState) -> Vec<list::Row> {
    let red = Redactor::default();
    let now = st.stage_clock;
    st.notices
        .iter()
        .enumerate()
        .map(|(i, n)| {
            let title = st.all.find(&n.session).map_or_else(
                || "session no longer on the board".to_string(),
                |t| clip(&t.title, 60),
            );
            let mut row = list::Row::new(i.to_string(), title);
            row.session = st.all.find(&n.session).map(|_| n.session.clone());
            row.detail = format!(
                "{} · {} · {}",
                clip(&red.redact(&state_label(&n.reason)), 40),
                channel(&red, &n.bridge),
                ago(n.at, now)
            );
            row
        })
        .collect()
}

fn channel(red: &Redactor, bridge: &str) -> String {
    match bridge {
        "os" => "desktop notification".into(),
        b => clip(&red.redact(b), 24),
    }
}

fn rows(st: &UiState, which: Which) -> Vec<list::Row> {
    match which {
        Which::Artifacts => artifact_rows(st),
        Which::Notices => notice_rows(st),
    }
}

fn selected_artifact(st: &UiState) -> Option<Artifact> {
    let row = list::selected(&artifact_rows(st), &st.hub.named.art)?;
    artifacts::rows_of(st)
        .iter()
        .find(|a| a.id == row.key)
        .cloned()
}

fn quick_total(st: &UiState) -> usize {
    match &st.artifacts.quick {
        Some(Quick {
            text: QuickText::Text(t),
            ..
        }) => t.lines().count(),
        _ => 0,
    }
}

/// One key of the lens. The selection is clamped to the rows.
pub fn reduce(st: &mut UiState, which: Which, a: Act) -> Out {
    // The quick look of an artifact has the keys while it is open.
    if which == Which::Artifacts && st.artifacts.quick.is_some() {
        return quick_key(st, a);
    }
    match a {
        Act::Back => return Out::Bottom,
        Act::Reload => {
            if which == Which::Artifacts {
                st.hub.named.want_load = true;
            }
            return Out::Done;
        }
        Act::Kind => {
            if which == Which::Artifacts {
                st.artifacts.filter = st.artifacts.filter.next();
                st.hub.named.art.sel = 0;
            }
            return Out::Done;
        }
        Act::Open => return open(st, which),
        _ => {}
    }
    let action = match a {
        Act::Down => Action::SelectDown,
        Act::Up => Action::SelectUp,
        Act::Home => Action::SelectBy(i32::MIN / 2),
        Act::End => Action::SelectBy(i32::MAX / 2),
        Act::PageDown => Action::SelectBy(PAGE),
        _ => Action::SelectBy(-PAGE),
    };
    let r = rows(st, which);
    list::reduce(st.hub.named.list_mut(which), &r, &action, 1);
    Out::Done
}

fn quick_key(st: &mut UiState, a: Act) -> Out {
    let total = quick_total(st);
    let Some(q) = st.artifacts.quick.as_mut() else {
        return Out::Done;
    };
    let last = total.saturating_sub(1);
    match a {
        Act::Down => q.top = (q.top + 1).min(last),
        Act::Up => q.top = q.top.saturating_sub(1),
        Act::PageDown => q.top = (q.top + artifacts::QUICK_LINES).min(last),
        Act::PageUp => q.top = q.top.saturating_sub(artifacts::QUICK_LINES),
        Act::Home => q.top = 0,
        Act::End => q.top = last,
        Act::Back => st.artifacts.quick = None,
        Act::Open => {
            let id = q.id.clone();
            return page(st, &id);
        }
        Act::Kind | Act::Reload => {}
    }
    Out::Done
}

/// The page in the browser, for an artifact the drawer loaded.
fn page(st: &UiState, id: &str) -> Out {
    if artifacts::link_for(st, id).is_some() {
        Out::Page(id.into())
    } else {
        Out::Done
    }
}

/// The command of [`Out::Page`]: the link is rebuilt from the id, never taken from text.
pub fn page_cmd(st: &UiState, id: &str) -> Option<Cmd> {
    let (link, profile) = artifacts::link_for(st, id)?;
    Some(Cmd::OpenArtifact { link, profile })
}

fn open(st: &mut UiState, which: Which) -> Out {
    match which {
        Which::Artifacts => {
            let Some(a) = selected_artifact(st) else {
                return Out::Done;
            };
            if artifacts::quick_ok(&a) {
                st.artifacts.quick = Some(Quick {
                    id: a.id.clone(),
                    text: QuickText::Loading,
                    top: 0,
                });
                st.hub.named.want_read = Some(a);
                return Out::Done;
            }
            page(st, &a.id)
        }
        Which::Notices => {
            let row = list::selected(&notice_rows(st), &st.hub.named.note);
            match row.and_then(|r| r.session) {
                Some(id) => Out::Session(id),
                None => {
                    if !st.notices.is_empty() {
                        st.toast = Some(crate::Toast::warn(
                            "The session of this notice is not on the board",
                        ));
                    }
                    Out::Done
                }
            }
        }
    }
}

/// §17 rows 28 and 29.
pub fn empty(st: &UiState, which: Which) -> EmptyState {
    let (name, total, fills) = match which {
        Which::Artifacts => (
            "Artifacts",
            artifacts::rows_of(st).len(),
            "The claude.ai pages your sessions publish or link are listed here, newest first.",
        ),
        Which::Notices => (
            "Notices",
            st.notices.len(),
            "When a session needs you, Neil notifies you through the channels of its attention rule; each one is listed here.",
        ),
    };
    let text = st.hub.named.list(which).filter.text.trim().to_string();
    if total > 0 && !text.is_empty() {
        return EmptyState {
            title: "No match".into(),
            body: format!("No match for “{text}” in {total} {}.", name.to_lowercase()),
            hints: vec![Hint {
                keys: "Esc".into(),
                label: "clear filter".into(),
            }],
        };
    }
    if which == Which::Artifacts && total > 0 {
        return EmptyState {
            title: "No match".into(),
            body: format!("No {} artifacts in {total}.", st.artifacts.filter.label()),
            hints: vec![Hint {
                keys: "v".into(),
                label: "all".into(),
            }],
        };
    }
    EmptyState {
        title: format!("{name} is empty."),
        body: fills.into(),
        hints: if which == Which::Artifacts {
            vec![Hint {
                keys: "r".into(),
                label: "read again".into(),
            }]
        } else {
            vec![]
        },
    }
}

fn artifact_lines(st: &UiState, a: &Artifact) -> (String, Vec<DetailLine>) {
    let red = Redactor::default();
    let now = st.stage_clock;
    let r = artifacts::row(st, &red, a, now);
    if let Some(q) = st.artifacts.quick.as_ref().filter(|q| q.id == a.id) {
        let mut lines = vec![];
        let mut title = r.title.clone();
        match &q.text {
            QuickText::Loading => lines.push(DetailLine::new(LineStyle::Note, "Reading…")),
            QuickText::Error(e) => lines.push(DetailLine::new(
                LineStyle::Note,
                artifacts::one_line(&red, e, 200),
            )),
            QuickText::Text(t) => {
                let all: Vec<&str> = t.lines().collect();
                let top = q.top.min(all.len().saturating_sub(1));
                let shown: Vec<&str> = all
                    .iter()
                    .skip(top)
                    .take(artifacts::QUICK_LINES)
                    .copied()
                    .collect();
                title = format!(
                    "{title} · lines {}–{} of {}",
                    top + 1,
                    top + shown.len(),
                    all.len()
                );
                lines.extend(
                    shown
                        .into_iter()
                        .map(|l| DetailLine::new(LineStyle::Plain, clip(l, 400))),
                );
            }
        }
        return (title, lines);
    }
    let field = |k: &str, v: String| DetailLine::field(k, v);
    let mut lines = vec![
        field("Kind", r.rel.to_string()),
        field("Source", r.source.to_string()),
    ];
    if !r.session.is_empty() {
        lines.push(field("Session", r.session));
    }
    lines.push(field("Updated", format!("{} ago", ago(a.updated_at, now))));
    lines.push(DetailLine::new(
        LineStyle::Note,
        if r.quick {
            "Enter shows the text. Enter again opens the page in the browser."
        } else {
            "Enter opens the page in the browser."
        },
    ));
    lines.push(DetailLine::new(LineStyle::Note, artifacts::NOTE));
    (r.title, lines)
}

fn notice_lines(st: &UiState) -> (String, Vec<DetailLine>) {
    let red = Redactor::default();
    let now = st.stage_clock;
    let Some(row) = list::selected(&notice_rows(st), &st.hub.named.note) else {
        return ("Notices".into(), vec![]);
    };
    let Some(n) = row
        .key
        .parse::<usize>()
        .ok()
        .and_then(|i| st.notices.get(i))
    else {
        return (row.text, vec![]);
    };
    let field = |k: &str, v: String| DetailLine::field(k, v);
    let lines = vec![
        field("Why", clip(&red.redact(&state_label(&n.reason)), 40)),
        field("Channel", channel(&red, &n.bridge)),
        field("When", format!("{} ago", ago(n.at, now))),
        DetailLine::new(
            LineStyle::Note,
            if row.session.is_some() {
                "Enter opens the session on the stage."
            } else {
                "The session is no longer on the board."
            },
        ),
    ];
    (row.text, lines)
}

fn inspector(st: &UiState, which: Which) -> Vec<(String, String)> {
    match which {
        Which::Artifacts => {
            let all = artifacts::rows_of(st);
            let published = all.iter().filter(|a| a.published).count();
            vec![
                ("Artifacts".into(), all.len().to_string()),
                ("Published".into(), published.to_string()),
                ("Linked".into(), (all.len() - published).to_string()),
                ("Showing".into(), st.artifacts.filter.label().into()),
                (
                    "Scanned".into(),
                    artifacts::as_of(st.artifacts.data.scanned_at, st.stage_clock),
                ),
            ]
        }
        Which::Notices => vec![("Sent".into(), st.notices.len().to_string())],
    }
}

fn footer(st: &UiState, which: Which, km: &Keymap) -> Vec<Hint> {
    let mut h = crate::views::list_hints(
        km,
        match which {
            Which::Artifacts => "quick look",
            Which::Notices => "open the session",
        },
    );
    if which == Which::Artifacts {
        h.push(Hint {
            keys: "v".into(),
            label: format!("kind: {}", st.artifacts.filter.label()),
        });
        if st.artifacts.quick.is_some() {
            h.push(Hint {
                keys: "Esc".into(),
                label: "back to the list".into(),
            });
        }
    }
    h
}

/// Everything the lens draws: the one [`Screen`] of the shared `ViewScreen`.
pub fn screen(ui: &UiState, which: Which, km: &Keymap) -> Screen {
    let all = rows(ui, which);
    let l = ui.hub.named.list(which);
    let shown = list::view(&all, l);
    let empty = shown.is_empty().then(|| empty(ui, which));
    let (title, lines) = match which {
        Which::Artifacts => match selected_artifact(ui) {
            Some(a) => artifact_lines(ui, &a),
            None => ("Artifacts".into(), vec![]),
        },
        Which::Notices => notice_lines(ui),
    };
    Screen {
        view: None,
        name: match which {
            Which::Artifacts => "artifacts",
            Which::Notices => "notices",
        },
        label: match which {
            Which::Artifacts => "Artifacts",
            Which::Notices => "Notices",
        },
        rows: shown,
        filter: (!l.filter.text.is_empty()).then(|| l.filter.clone()),
        editing: false,
        title,
        detail: lines.iter().map(DetailLine::plain).collect(),
        lines,
        inspector: inspector(ui, which),
        empty,
        error: None,
        footer: footer(ui, which, km),
        prompt: None,
        charts: vec![],
    }
}

#[cfg(test)]
mod tests;
