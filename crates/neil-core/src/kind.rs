//! Activity kinds as one table (docs/design/tui/12-activities-r2.md §3.1, lane `tui10-kind`).
//!
//! A kind is one variant of [`ActivityKind`] and one row of [`KINDS`]; the TUI adds one file
//! `views/lanes/kinds/<kind>.rs` and one arm in `view_of`. Nothing else matches on the kind
//! (a test greps for it). New kinds are appended at the end: the row index is the variant's
//! discriminant (tested), and the stored strings never change.
//!
//! [`State`] and [`ItemState`] are the last known state of a polled row (`activity_state`):
//! eight fixed states that Neil draws with its own glyphs, whatever the source.

use serde::{Deserialize, Serialize};

/// What an activity is. The string forms ([`KindSpec::stored`]) are stored; never rename one.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub enum ActivityKind {
    /// A session running on this machine (claude, opencode).
    Local,
    /// A claude.ai cloud session.
    Cloud,
    /// A plain terminal (a shell of a session, or one of its own).
    Terminal,
    /// A pull request a session opened.
    Pr,
    /// A Slack thread followed for a session (hidden: no picker entry, nothing derives it).
    Slack,
    /// A pull request watched without a session.
    WatchPr,
    /// A command run on an interval, fired on a rising edge.
    WatchCmd,
    /// A note with an optional checklist (text in `activity_spec`, local only).
    Note,
    /// A GitHub issue (`owner/name#12`), read through `gh`; sessions file under it.
    Issue,
    /// The latest workflow run of a repository (CI, nightly, deploy), read-only.
    Run,
    /// An item a plugin lists (capability `activities`: a ticket, an incident).
    Ext,
    /// A local process Neil runs and keeps up: a dev server, a watcher, a test run
    /// (docs/SERVICES.md). Its work spec (argv, folder, mode) is in `activity_spec`.
    Service,
}

/// Where rows of a kind come from.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Origin {
    /// Derived from what Neil already stores (sessions, shells, PRs of sessions).
    Derived,
    /// Added by the user (`a` then the kind's letter, or a plan step).
    Direct,
    /// Kept for stored rows only: no picker entry, no new rows.
    Hidden,
}

/// One row of the kind table.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct KindSpec {
    pub kind: ActivityKind,
    /// The stored string (`activity.kind`).
    pub stored: &'static str,
    /// Short label for lists.
    pub label: &'static str,
    /// The lead mark of its rows; unique.
    pub mark: char,
    /// The emoji icon of its rows (one codepoint, 1 or 2 cells; docs/design/tui/21-icons-handoff.md).
    /// Drawn instead of `mark` unless the terminal is plain (`NO_COLOR`, `TERM=linux|dumb`,
    /// `NEIL_ICONS=plain`); unique.
    pub icon: &'static str,
    /// The letter after `a` that adds one; unique among kinds and the picker's own entries.
    pub add: Option<char>,
    pub origin: Origin,
    /// Has a remote state that changes on its own (read by the generic poll).
    pub polled: bool,
    /// May ever set "needs you".
    pub can_need: bool,
    /// Sessions started from a row of it file under it (and its Details sum their tokens).
    pub parent_of_sessions: bool,
    /// Rows are added through the generic plan step `add_item`, with their work spec in
    /// `activity_spec`. Kinds with their own step (`watch_pr`, `watch_command`) say `false`.
    pub item: bool,
}

const fn row(
    kind: ActivityKind,
    stored: &'static str,
    label: &'static str,
    mark: char,
    icon: &'static str,
) -> KindSpec {
    KindSpec {
        kind,
        stored,
        label,
        mark,
        icon,
        add: None,
        origin: Origin::Derived,
        polled: false,
        can_need: false,
        parent_of_sessions: false,
        item: false,
    }
}

/// Every kind, in [`ActivityKind`] order (row `i` is the variant with discriminant `i`).
pub const KINDS: &[KindSpec] = &[
    KindSpec {
        add: Some('l'),
        can_need: true,
        ..row(ActivityKind::Local, "local", "local session", '●', "✳")
    },
    KindSpec {
        add: Some('c'),
        can_need: true,
        ..row(ActivityKind::Cloud, "cloud", "cloud session", '◆', "🌐")
    },
    KindSpec {
        add: Some('t'),
        ..row(ActivityKind::Terminal, "terminal", "terminal", '$', "💻")
    },
    row(ActivityKind::Pr, "pr", "pull request", '#', "🔀"),
    KindSpec {
        origin: Origin::Hidden,
        can_need: true,
        ..row(ActivityKind::Slack, "slack", "Slack thread", '@', "💬")
    },
    KindSpec {
        add: Some('p'),
        origin: Origin::Direct,
        polled: true,
        can_need: true,
        ..row(ActivityKind::WatchPr, "watch_pr", "watched PR", '◎', "👀")
    },
    KindSpec {
        add: Some('w'),
        origin: Origin::Direct,
        can_need: true,
        ..row(
            ActivityKind::WatchCmd,
            "watch_cmd",
            "command watcher",
            '⟳',
            "🔁",
        )
    },
    KindSpec {
        add: Some('n'),
        origin: Origin::Direct,
        item: true,
        ..row(ActivityKind::Note, "note", "note", '✎', "📝")
    },
    KindSpec {
        add: Some('i'),
        origin: Origin::Direct,
        polled: true,
        parent_of_sessions: true,
        item: true,
        ..row(ActivityKind::Issue, "issue", "issue", '⊙', "📌")
    },
    KindSpec {
        add: Some('r'),
        origin: Origin::Direct,
        polled: true,
        can_need: true,
        item: true,
        ..row(ActivityKind::Run, "run", "workflow run", '≫', "🚦")
    },
    KindSpec {
        add: Some('e'),
        origin: Origin::Direct,
        can_need: true,
        parent_of_sessions: true,
        item: true,
        ..row(ActivityKind::Ext, "ext", "external item", '⊞', "🧩")
    },
    KindSpec {
        add: Some('d'),
        origin: Origin::Direct,
        can_need: true,
        item: true,
        ..row(ActivityKind::Service, "service", "service", '⇄', "🔧")
    },
];

const fn all<const N: usize>() -> [ActivityKind; N] {
    let mut a = [ActivityKind::Local; N];
    let mut i = 0;
    while i < N {
        a[i] = KINDS[i].kind;
        i += 1;
    }
    a
}

impl ActivityKind {
    /// Every kind, in table order.
    pub const ALL: [ActivityKind; KINDS.len()] = all::<{ KINDS.len() }>();

    /// This kind's row of [`KINDS`].
    pub fn spec(self) -> &'static KindSpec {
        &KINDS[self as usize]
    }

    pub fn as_str(self) -> &'static str {
        self.spec().stored
    }

    pub fn parse(s: &str) -> Option<Self> {
        KINDS.iter().find(|k| k.stored == s).map(|k| k.kind)
    }

    /// Short label for lists.
    pub fn label(self) -> &'static str {
        self.spec().label
    }

    /// A local or cloud session (the rows the board drives).
    pub fn is_session(self) -> bool {
        self == Self::Local || self == Self::Cloud
    }

    /// The kind whose `a` letter is `c`.
    pub fn of_letter(c: char) -> Option<Self> {
        KINDS.iter().find(|k| k.add == Some(c)).map(|k| k.kind)
    }
}

/// Whether the plan step `add_item` may add a row of `k`: only item kinds a user adds
/// directly. Derived and hidden kinds, and kinds with a step of their own, are refused.
pub fn add_item_allowed(k: &KindSpec) -> bool {
    k.item && k.origin == Origin::Direct
}

/// The state of a polled row, shared by every item kind. Neil draws it; a source only picks.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum State {
    Open,
    Running,
    Ok,
    Failed,
    Waiting,
    Done,
    Closed,
    /// Not read yet, or the source could not say.
    #[default]
    Unknown,
}

impl State {
    pub const ALL: [State; 8] = [
        State::Open,
        State::Running,
        State::Ok,
        State::Failed,
        State::Waiting,
        State::Done,
        State::Closed,
        State::Unknown,
    ];

    /// The stored string.
    pub fn as_str(self) -> &'static str {
        [
            "open", "running", "ok", "failed", "waiting", "done", "closed", "unknown",
        ][self as usize]
    }

    /// Unknown strings read as [`State::Unknown`] (a newer Neil may store more).
    pub fn parse(s: &str) -> Self {
        Self::ALL
            .into_iter()
            .find(|x| x.as_str() == s)
            .unwrap_or_default()
    }

    /// The glyph every item kind draws for it (`NO_COLOR` keeps the meaning).
    pub fn glyph(self) -> &'static str {
        ["○", "◔", "✓", "✗", "?", "●", "⊘", "…"][self as usize]
    }

    /// The word Details use.
    pub fn word(self) -> &'static str {
        [
            "open", "running", "ok", "failed", "waiting", "done", "closed", "unknown",
        ][self as usize]
    }
}

/// Longest [`ItemState::text`], in characters.
pub const MAX_ITEM_TEXT: usize = 200;
/// Most facts an [`ItemState`] keeps.
pub const MAX_ITEM_FACTS: usize = 16;

/// The last known state of a polled row (`activity_state`). Never a secret: the text and
/// facts are capped, and a URL is kept only when it is `https`.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct ItemState {
    pub state: State,
    /// Waits for the user (only for kinds with `can_need`).
    pub needs: bool,
    /// One line for the row and Details.
    pub text: String,
    pub url: Option<String>,
    /// `label, value` lines for Details.
    pub facts: Vec<(String, String)>,
    /// Unix seconds of the read.
    pub read_at: i64,
}

fn cap(s: &str, n: usize) -> String {
    let one: String = s
        .chars()
        .map(|c| if c.is_control() { ' ' } else { c })
        .collect();
    match one.char_indices().nth(n) {
        Some((i, _)) => format!("{}…", &one[..i]),
        None => one,
    }
}

impl ItemState {
    /// The state as it may be stored and drawn: text and facts one line each and capped,
    /// at most [`MAX_ITEM_FACTS`] facts, a URL only when it is `https://`.
    pub fn clean(mut self) -> Self {
        self.text = cap(&self.text, MAX_ITEM_TEXT);
        self.facts.truncate(MAX_ITEM_FACTS);
        for (k, v) in &mut self.facts {
            *k = cap(k, 40);
            *v = cap(v, MAX_ITEM_TEXT);
        }
        // https only, no user or password, nothing that names a secret.
        self.url = self.url.filter(|u| {
            u.starts_with("https://")
                && u.len() <= 2048
                && !u.chars().any(char::is_whitespace)
                && !crate::plan::looks_secret(u)
        });
        self
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn row_index_is_the_discriminant() {
        for (i, k) in KINDS.iter().enumerate() {
            assert_eq!(k.kind as usize, i, "{}", k.stored);
        }
    }

    #[test]
    fn state_round_trips() {
        for s in State::ALL {
            assert_eq!(State::parse(s.as_str()), s);
        }
        assert_eq!(State::parse("later"), State::Unknown);
    }
}
