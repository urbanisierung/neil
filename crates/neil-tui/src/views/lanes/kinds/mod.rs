//! Activity kinds in the lanes (docs/design/tui/12-activities-r2.md §3.3, lane `tui10-kind`).
//!
//! A kind is one row of `neil_core::kind::KINDS` and one file here implementing [`KindView`];
//! [`view_of`] is the only `match` on `ActivityKind` in the TUI (a test greps for others).
//! What every kind shares lives outside: rows, Find, the menu, the picker and the poll ask
//! the kind's view or its `KindSpec`. Steps to add a kind: `docs/design/tui/12-kind-handoff.md`.

pub mod brief;
pub mod ext;
pub mod issue;
pub mod note;
pub mod poll;
pub mod pr;
pub mod run;
pub mod service;
pub mod session;
pub mod terminal;
pub mod watch_cmd;
pub mod watch_pr;

#[cfg(test)]
mod stub;

use super::Op;
use super::open::Target;
use crate::rt::Fx;
use crate::ui::{Node, Role};
use crate::views::status::{self, Badge};
use crate::{App, Msg as Root};
use neil_core::kind::{ActivityKind, ItemState};
use neil_core::project::ProjectId;
use neil_storage::ActivityRow;
use ratatui::crossterm::event::KeyEvent;

/// What `Enter` on a picker row of a kind does.
#[derive(Clone, Copy)]
pub enum Flow {
    /// A text field (its label); `Enter` turns the text into an op ([`KindView::add_op`]).
    /// `preflight`: the usage line shows under it (the field starts a session).
    Field {
        label: &'static str,
        preflight: bool,
    },
    /// The op at once ([`KindView::add_op`] with no text).
    Now,
    /// A flow of its own (another modal).
    Open(fn(&mut App, ProjectId, &mut Fx)),
}

impl std::fmt::Debug for Flow {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Flow::Field { label, .. } => write!(f, "Field({label})"),
            Flow::Now => f.write_str("Now"),
            Flow::Open(_) => f.write_str("Open"),
        }
    }
}

/// One row of the add-activity picker that a kind offers (`a` then `letter`). The first
/// row's letter is the kind's `KindSpec::add` (tested).
#[derive(Clone, Copy, Debug)]
pub struct AddRow {
    pub letter: char,
    pub label: &'static str,
    pub mark: (&'static str, Role),
    pub flow: Flow,
}

/// What a kind does in the lanes. Every method has a default, so a new kind implements
/// only what differs; a kind with `polled` implements [`KindView::poll`].
pub trait KindView: Sync {
    /// The colour of the row's lead mark (the mark itself is `KindSpec::mark`).
    fn role(&self) -> Role {
        Role::Muted
    }

    /// The row's status. Default: the item state ([`state`]) when there is one, else none.
    fn badge(&self, app: &App, x: &ActivityRow) -> Badge {
        item_badge(app, x)
    }

    /// A Details pane of its own, instead of the common facts (a command watch's log).
    fn pane(&self, _app: &App, _x: &ActivityRow) -> Option<Vec<Node<Root>>> {
        None
    }

    /// Lines after the common facts of Details (title, kind, status, repository, …).
    fn details(&self, _app: &App, _x: &ActivityRow, _out: &mut Vec<Node<Root>>) {}

    /// What "open" (`o`, Enter, the menu) does. Default: nothing opens.
    fn target(&self, _app: &App, _x: &ActivityRow) -> Result<Target, &'static str> {
        Ok(Target::Nothing(
            "This activity has no link here: Enter shows it in Details",
        ))
    }

    /// The menu's word for "open" when [`KindView::target`] is a pane.
    fn open_label(&self) -> &'static str {
        "Open terminal"
    }

    /// The kind's own keys, shown by `.` and `?` (lower-case, free in the Activities lane).
    fn keys(&self) -> &'static [(&'static str, &'static str)] {
        &[]
    }

    /// A key in the Activities lane that no global arm took, on a selected row of this kind.
    fn key(&self, _app: &App, _x: &ActivityRow, _k: &KeyEvent) -> Option<Root> {
        None
    }

    /// A key in the Details lane, before the lane's own keys (a log scrolls).
    fn details_key(&self, _app: &App, _x: &ActivityRow, _k: &KeyEvent) -> Option<Root> {
        None
    }

    /// The picker rows that add one (empty: not added from the picker).
    fn adds(&self) -> &'static [AddRow] {
        &[]
    }

    /// The op a filled field (or a [`Flow::Now`] row) stands for, or why not. `repo`: the
    /// project's first exact repository.
    fn add_op(
        &self,
        _project: ProjectId,
        _letter: char,
        _text: &str,
        _repo: Option<String>,
    ) -> Result<Op, String> {
        Err("This start has its own flow".into())
    }

    /// Suggestions under the field, best first.
    fn suggest(&self, _app: &App, _text: &str) -> Vec<String> {
        Vec::new()
    }

    /// The read the poll queue runs for this row (kinds with `polled`), or `None`.
    fn poll(&self, _app: &App, _x: &ActivityRow) -> Option<poll::PollReq> {
        None
    }
}

/// A kind with nothing of its own: a stored row, its title and facts.
pub struct Plain {
    /// What "open" says.
    pub nothing: &'static str,
}

impl KindView for Plain {
    fn target(&self, _app: &App, _x: &ActivityRow) -> Result<Target, &'static str> {
        Ok(Target::Nothing(self.nothing))
    }
}

static SLACK: Plain = Plain {
    nothing: "Slack threads have no link here: Enter shows them in Details",
};

/// The view of `kind`: the one `match` on the kind in the TUI. A new kind adds one arm.
pub fn view_of(kind: ActivityKind) -> &'static dyn KindView {
    match kind {
        ActivityKind::Local => &session::LOCAL,
        ActivityKind::Cloud => &session::CLOUD,
        ActivityKind::Terminal => &terminal::VIEW,
        ActivityKind::Pr => &pr::VIEW,
        ActivityKind::Slack => &SLACK,
        ActivityKind::WatchPr => &watch_pr::VIEW,
        ActivityKind::WatchCmd => &watch_cmd::VIEW,
        ActivityKind::Note => &note::VIEW,
        ActivityKind::Issue => &issue::VIEW,
        ActivityKind::Run => &run::VIEW,
        ActivityKind::Service => &service::VIEW,
        ActivityKind::Ext => &ext::VIEW,
    }
}

/// The lead mark of a kind's rows.
pub fn mark(k: ActivityKind) -> (&'static str, Role) {
    (mark_str(k), view_of(k).role())
}

/// `KindSpec::mark` as a `&'static str` (the row painter draws strings). The table is built
/// once from `KINDS`.
fn mark_str(k: ActivityKind) -> &'static str {
    static MARKS: std::sync::OnceLock<Vec<String>> = std::sync::OnceLock::new();
    let v = MARKS.get_or_init(|| {
        (neil_core::kind::KINDS.iter())
            .map(|s| s.mark.to_string())
            .collect()
    });
    v[k as usize].as_str()
}

/// The last known item state of row `x`: this run's read, else the stored one the snapshot
/// carries (another instance polled it, or an earlier run did).
pub fn state<'a>(app: &'a App, x: &ActivityRow) -> Option<&'a ItemState> {
    (app.lanes.poll.items.get(&x.id)).or_else(|| {
        (app.home.snap.states.iter())
            .find(|(a, _)| *a == x.id)
            .map(|(_, s)| s)
    })
}

/// The generic badge of an item row: its state, "needs you" only for kinds that can need.
pub fn item_badge(app: &App, x: &ActivityRow) -> Badge {
    match state(app, x) {
        Some(s) => status::item(s, s.needs && x.kind.spec().can_need && !seen(app, x, s)),
        None => Badge::default(),
    }
}

/// Whether the user has seen what the row shows: a source that marks its state with a
/// `rev` fact (a run's id) is seen once the row was selected while it showed that `rev`.
/// "Needs you" ends then, until the `rev` changes. Rows without a `rev` are never seen.
pub fn seen(app: &App, x: &ActivityRow, s: &ItemState) -> bool {
    let rev = s.facts.iter().find(|(k, _)| k == "rev").map(|(_, v)| v);
    rev.is_some_and(|r| app.lanes.status_cache.seen.get(&x.key) == Some(r))
}

/// Every picker row the kinds offer, in table order, with its kind.
pub fn add_rows() -> Vec<(ActivityKind, AddRow)> {
    (ActivityKind::ALL.into_iter())
        .flat_map(|k| view_of(k).adds().iter().map(move |r| (k, *r)))
        .collect()
}

/// Whether a session row may file under `parent` (its kind has `parent_of_sessions`). The
/// lane that starts a session from a row calls `Store::nest` when this holds.
pub fn can_nest(parent: &ActivityRow, child: &ActivityRow) -> bool {
    parent.kind.spec().parent_of_sessions
        && child.kind.is_session()
        && child.parent_id.is_none()
        && parent.id != child.id
}

/// The `Tokens 48.1k (2 sessions)` fact of a row whose sessions file under it (from the
/// ledger's per-session sums the snapshot carries); `None` without sessions.
pub fn tokens_line(app: &App, x: &ActivityRow) -> Option<String> {
    if !x.kind.spec().parent_of_sessions {
        return None;
    }
    let (_, t, n) = app.home.snap.tokens.iter().find(|(a, _, _)| *a == x.id)?;
    (*n > 0).then(|| {
        let s = if *n == 1 { "session" } else { "sessions" };
        format!("{} ({n} {s})", super::usage::tokens(*t))
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use neil_core::kind::{KINDS, Origin};

    #[test]
    fn the_first_add_row_carries_the_kind_letter() {
        for k in KINDS {
            let rows = view_of(k.kind).adds();
            assert_eq!(rows.first().map(|r| r.letter), k.add, "{}", k.stored);
            if k.origin == Origin::Hidden {
                assert!(rows.is_empty(), "{}", k.stored);
            }
        }
    }

    #[test]
    fn picker_letters_are_unique_and_keep_the_order() {
        let rows = add_rows();
        let letters: String = rows.iter().map(|(_, r)| r.letter).collect();
        assert_eq!(letters, "loctpwnired");
        let mut all: Vec<char> = letters.chars().collect();
        all.extend(super::super::picker::Start::OWN.iter().map(|s| s.letter()));
        let set: std::collections::BTreeSet<char> = all.iter().copied().collect();
        assert_eq!(set.len(), all.len());
    }

    #[test]
    fn marks_are_the_table_marks() {
        for k in KINDS {
            assert_eq!(mark(k.kind).0, k.mark.to_string());
        }
    }
}
