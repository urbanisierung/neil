//! "Organize sessions": the list of grouping suggestions (docs/ORGANIZE.md). No logic about
//! sessions lives here: the app builds the rows (`neil-desktop` `organize.rs`), this module
//! only decides what a key does and what the overlay shows. Nothing changes without a key:
//! Enter accepts the row, `a` accepts all, `d` dismisses the row.
use crate::{KeyChord, view::Hint};

/// One suggestion as the window shows it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct OrgItem {
    /// Stable id (what accept and dismiss refer to).
    pub id: String,
    /// What accepting does: "New group …" or "Move … into …".
    pub title: String,
    pub reason: String,
    /// The session names, cut.
    pub sessions: String,
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct OrganizeUi {
    pub items: Vec<OrgItem>,
    pub cursor: usize,
    /// A background call is running: keys other than Esc wait.
    pub busy: bool,
    /// Last result or problem, one line.
    pub note: Option<String>,
    pub closed: bool,
}

pub enum OrgEvent {
    Key(KeyChord),
    /// The list, with an optional note (a day limit, say).
    Loaded(Result<(Vec<OrgItem>, Option<String>), String>),
    /// The answer to an apply or a dismiss.
    Done(Result<String, String>),
}

/// What the shell runs off the UI thread.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum OrgCmd {
    /// Read the list; `refresh` also asks the model when `organize.suggest` is on.
    Load {
        refresh: bool,
    },
    /// Accept one (`Some`) or all (`None`).
    Apply(Option<String>),
    Dismiss(String),
}

impl OrganizeUi {
    /// A new overlay waiting for its first list.
    pub fn open() -> (Self, Vec<OrgCmd>) {
        (
            Self {
                busy: true,
                note: Some("Looking at your sessions…".into()),
                ..Self::default()
            },
            vec![OrgCmd::Load { refresh: false }],
        )
    }
}

pub fn reduce(u: &mut OrganizeUi, ev: OrgEvent) -> Vec<OrgCmd> {
    match ev {
        OrgEvent::Loaded(Ok((items, note))) => {
            u.busy = false;
            u.cursor = u.cursor.min(items.len().saturating_sub(1));
            u.note = note.or_else(|| {
                items
                    .is_empty()
                    .then(|| "Nothing to suggest right now".into())
            });
            u.items = items;
            vec![]
        }
        OrgEvent::Loaded(Err(e)) => {
            u.busy = false;
            u.note = Some(e);
            vec![]
        }
        OrgEvent::Done(r) => {
            u.note = Some(r.unwrap_or_else(|e| e));
            vec![OrgCmd::Load { refresh: false }]
        }
        OrgEvent::Key(c) => key(u, &c),
    }
}

fn key(u: &mut OrganizeUi, c: &KeyChord) -> Vec<OrgCmd> {
    if c.ctrl || c.alt {
        return vec![];
    }
    let k = c.key.as_str();
    if matches!(k, "esc" | "q") {
        u.closed = true;
        return vec![];
    }
    if u.busy {
        return vec![];
    }
    let cur = u.items.get(u.cursor).map(|i| i.id.clone());
    match k {
        "j" | "down" => {
            u.cursor = (u.cursor + 1).min(u.items.len().saturating_sub(1));
            vec![]
        }
        "k" | "up" => {
            u.cursor = u.cursor.saturating_sub(1);
            vec![]
        }
        "enter" => cur.map_or(vec![], |id| busy(u, OrgCmd::Apply(Some(id)))),
        "a" if !u.items.is_empty() => busy(u, OrgCmd::Apply(None)),
        "d" => cur.map_or(vec![], |id| busy(u, OrgCmd::Dismiss(id))),
        "r" => busy(u, OrgCmd::Load { refresh: true }),
        _ => vec![],
    }
}

fn busy(u: &mut OrganizeUi, c: OrgCmd) -> Vec<OrgCmd> {
    u.busy = true;
    vec![c]
}

#[derive(Clone, PartialEq)]
pub struct RowView {
    pub item: OrgItem,
    pub cursor: bool,
}

#[derive(Clone, PartialEq)]
pub struct OrgView {
    pub rows: Vec<RowView>,
    pub count: String,
    pub note: Option<String>,
    pub hints: Vec<Hint>,
}

/// Most rows drawn at once (the window has no scroll container): paged around the cursor.
pub const PAGE: usize = 6;

pub fn view(u: &OrganizeUi) -> OrgView {
    let page = u.cursor / PAGE;
    let rows = u
        .items
        .iter()
        .enumerate()
        .skip(page * PAGE)
        .take(PAGE)
        .map(|(i, it)| RowView {
            item: it.clone(),
            cursor: i == u.cursor,
        })
        .collect();
    let h = |k: &str, l: &str| Hint {
        keys: k.into(),
        label: l.into(),
    };
    OrgView {
        rows,
        count: format!("{} suggestions", u.items.len()),
        note: u.note.clone(),
        hints: vec![
            h("↑/↓", "move"),
            h("Enter", "accept"),
            h("a", "accept all"),
            h("d", "dismiss"),
            h("r", "ask the model"),
            h("Esc", "close"),
        ],
    }
}
