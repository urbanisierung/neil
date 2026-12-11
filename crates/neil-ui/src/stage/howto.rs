//! A1: the Do tab of the quick sheet (F1): task rows resolved from the keymap (track A).
//!
//! One row says what a person wants to do, in their words, and which action does it. The key
//! text is never typed here: it comes from the scope's bindings ([`Scope::bindings`]) written
//! by [`key_words`]; an action with no chord is found by name (", then <label>"); a row that
//! resolves to neither is dropped, so the sheet never shows a key that does not exist.
use super::keys::{BY_NAME, FieldKind, LensKind, ObjectKind, Scope, StageAction, act, key_words};
use crate::view::{HelpSection, Hint};

/// One task: `group` is the section, `scope` where the key is read, `action` what it does.
#[derive(Clone, Copy)]
pub struct HowTo {
    pub group: &'static str,
    pub task: &'static str,
    pub scope: Scope,
    pub action: &'static StageAction,
}

const fn r(
    group: &'static str,
    task: &'static str,
    scope: Scope,
    action: &'static StageAction,
) -> HowTo {
    HowTo {
        group,
        task,
        scope,
        action,
    }
}

const NORMAL: Scope = Scope::Normal;
const SESSIONS: Scope = Scope::Lens {
    kind: LensKind::Sessions,
    marks: false,
};
const PRS: Scope = Scope::Lens {
    kind: LensKind::PullRequests,
    marks: false,
};
const OTHER: Scope = Scope::Lens {
    kind: LensKind::Other,
    marks: false,
};
const PR: Scope = Scope::Object(ObjectKind::PullRequest);
const WATCHED: Scope = Scope::Object(ObjectKind::WatchedSession);
const HOSTED: Scope = Scope::Object(ObjectKind::HostedSession);
const FIELD: Scope = Scope::Field(FieldKind::Reply);
const NOTE: Scope = Scope::Field(FieldKind::Note);

const VIEWS: &str = "Views";
const SESS: &str = "Sessions";
const LOCAL: &str = "Work locally";
const PULLS: &str = "Pull requests";
const ROUT: &str = "Routines & workflows";
const TERM: &str = "Terminal";
const TEXT: &str = "Text fields";

/// The tasks, in the order of the sheet.
pub const HOWTO: &[HowTo] = &[
    r(VIEWS, "see what needs me", NORMAL, &act::LENS_QUEUE),
    r(VIEWS, "see all sessions", NORMAL, &act::LENS_SESSIONS),
    r(VIEWS, "see pull requests", NORMAL, &act::LENS_PRS),
    r(VIEWS, "see workflows", NORMAL, &act::LENS_WORKFLOWS),
    r(VIEWS, "see the feed", NORMAL, &act::LENS_FEED),
    r(VIEWS, "see the ledger", NORMAL, &act::LENS_LEDGER),
    r(VIEWS, "see the diary", NORMAL, &act::LENS_DIARY),
    r(VIEWS, "open settings", NORMAL, &act::SETTINGS),
    r(VIEWS, "find a command by name", NORMAL, &act::MENU),
    r(VIEWS, "see every action here", NORMAL, &act::ALL_ACTIONS),
    r(VIEWS, "split the stage", NORMAL, &act::SPLIT_RIGHT),
    r(VIEWS, "close a pane", NORMAL, &act::CLOSE_PANE),
    r(VIEWS, "move to the next pane", NORMAL, &act::NEXT_PANE),
    r(VIEWS, "go back", NORMAL, &act::BACK),
    r(VIEWS, "switch the theme", NORMAL, &act::THEME),
    r(SESS, "start a session", NORMAL, &act::NEW_SESSION),
    r(SESS, "resume a session", NORMAL, &act::RESUME_SESSION),
    r(SESS, "add a second Claude login", NORMAL, &act::SETUP),
    r(SESS, "open the chosen row", SESSIONS, &act::ROW_OPEN),
    r(SESS, "mark rows", SESSIONS, &act::MARK),
    r(SESS, "filter the rows", SESSIONS, &act::FILTER),
    r(SESS, "check for news now", SESSIONS, &act::REFRESH),
    r(SESS, "archive a session", SESSIONS, &act::ARCHIVE),
    r(SESS, "pin a row", SESSIONS, &act::PIN),
    r(SESS, "snooze a row", SESSIONS, &act::SNOOZE),
    r(SESS, "see why Neil shows it", HOSTED, &act::WHY),
    r(SESS, "take back my last act", NORMAL, &act::UNDO),
    r(LOCAL, "type in it", SESSIONS, &act::GO_TYPE),
    r(LOCAL, "work on it here", WATCHED, &act::TELEPORT),
    r(LOCAL, "work on this PR here", PR, &act::FROM_PR),
    r(
        LOCAL,
        "work locally next to a cloud session",
        WATCHED,
        &act::ALONGSIDE,
    ),
    r(
        LOCAL,
        "add a cloud session's checkout, or clone it",
        WATCHED,
        &act::ADD_CHECKOUT,
    ),
    r(
        LOCAL,
        "start a session on a pull request",
        PRS,
        &act::START_SESSION_ON,
    ),
    r(
        LOCAL,
        "open a shell in the checkout",
        HOSTED,
        &act::SHELL_NEW,
    ),
    r(LOCAL, "claude.ai if cloud", WATCHED, &act::OPEN_CLAUDE),
    r(LOCAL, "open claude.ai", NORMAL, &act::CLAUDE_HOME),
    r(
        LOCAL,
        "start a session with my own instructions",
        NORMAL,
        &act::LANES_QUICK,
    ),
    r(PULLS, "read the diff", PR, &act::DIFF),
    r(PULLS, "approve", PR, &act::APPROVE),
    r(PULLS, "merge when checks pass", PR, &act::AUTO_MERGE),
    r(
        PULLS,
        "rerun a workflow run",
        Scope::Object(ObjectKind::WorkflowRun),
        &act::RERUN,
    ),
    r(PULLS, "approve all marked", PRS, &act::APPROVE_ALL),
    r(
        PULLS,
        "change which pull requests show",
        PRS,
        &act::PR_SCOPE,
    ),
    r(PULLS, "search inside the diff", PR, &act::FIND_IN_PANE),
    r(
        PULLS,
        "get told when PRs are ready to merge",
        NORMAL,
        &act::LANES_SUBS,
    ),
    r(ROUT, "run a workflow", NORMAL, &act::RUN_WORKFLOW),
    r(ROUT, "see scheduled workflows", NORMAL, &act::SCHEDULED),
    r(ROUT, "see allow rules", NORMAL, &act::ALLOW_RULES),
    r(ROUT, "look back a period", OTHER, &act::PERIOD_PREV),
    r(
        ROUT,
        "edit my config with Claude",
        NORMAL,
        &act::EDIT_CONFIG,
    ),
    r(
        TERM,
        "leave the terminal",
        Scope::Terminal,
        &act::LEAVE_TERMINAL,
    ),
    r(TERM, "open this sheet", Scope::Terminal, &act::HELP_DO),
    r(
        TERM,
        "send F1 to the program",
        Scope::Terminal,
        &act::SEND_F1,
    ),
    r(TERM, "copy", Scope::Terminal, &act::COPY),
    r(TERM, "paste", Scope::Terminal, &act::PASTE),
    r(TEXT, "send what I wrote", FIELD, &act::FIELD_SEND),
    r(TEXT, "start a new line", FIELD, &act::FIELD_NEWLINE),
    r(TEXT, "undo in the field", FIELD, &act::FIELD_UNDO),
    r(TEXT, "save a note", NOTE, &act::NOTE_SAVE),
    r(TEXT, "leave without sending", FIELD, &act::BACK),
];

impl HowTo {
    /// The row as drawn: the task in the person's words, with its key; a by-name row has
    /// the chip ", then" (the command is found by the task's words in the menu).
    pub fn hint(&self) -> Option<Hint> {
        let keys = self.keys()?;
        let keys = match keys.starts_with(", then ") {
            true => ", then".into(),
            false => keys,
        };
        Some(Hint {
            keys,
            label: self.task.into(),
        })
    }

    /// The key as the screen writes it: the scope's first chord for the action, else
    /// ", then <label>" for a command found by name, else `None` (the row is dropped).
    pub fn keys(&self) -> Option<String> {
        let chord = (self.scope.bindings().iter())
            .find(|b| b.action == Some(self.action))
            .map(|b| key_words(&b.chord));
        chord.or_else(|| {
            BY_NAME
                .contains(&self.action)
                .then(|| format!(", then {}", self.action.label))
        })
    }
}

/// The sheet: one section per group, in order, rows that resolve only. One row per key
/// in a section: a chord that does two things by context is one row that says both
/// (`type in it · claude.ai if cloud`: the sheet column has room for 35 letters).
pub fn sections() -> Vec<HelpSection> {
    let mut out: Vec<HelpSection> = vec![];
    for h in HOWTO {
        let Some(hint) = h.hint() else { continue };
        match out.last_mut() {
            Some(s) if s.title == h.group => {
                let same = (s.hints.iter_mut()).find(|x| x.keys == hint.keys && x.keys != ", then");
                match same {
                    Some(x) => x.label = format!("{} · {}", x.label, hint.label),
                    None => s.hints.push(hint),
                }
            }
            _ => out.push(HelpSection {
                title: h.group.into(),
                hints: vec![hint],
            }),
        }
    }
    out.push(lanes_section());
    out
}

/// The keys of the three lanes (`keys::lanes`), one row per key.
fn lanes_section() -> HelpSection {
    use super::keys::lanes as l;
    let mut hints: Vec<crate::view::Hint> = vec![];
    for (k, v) in [
        l::PROJECTS,
        l::ACTIVITIES,
        l::LOCAL,
        l::DETAILS,
        l::TERMINAL,
        l::MOVE,
        l::ALWAYS,
    ]
    .iter()
    .flat_map(|x| x.iter())
    {
        match hints.iter_mut().find(|h| h.keys == *k) {
            Some(h) if !h.label.contains(v) => h.label = format!("{} · {v}", h.label),
            Some(_) => {}
            None => hints.push(crate::view::Hint {
                keys: (*k).into(),
                label: (*v).into(),
            }),
        }
    }
    HelpSection {
        title: "Lanes: projects, activities, details".into(),
        hints,
    }
}

/// The sheet as text, one line per row; the golden `howto.txt` snapshots it.
pub fn snapshot() -> String {
    let mut s = String::new();
    for sec in sections() {
        s += &format!("## {}\n", sec.title);
        for h in sec.hints {
            s += &format!("{} | {}\n", h.keys, h.label);
        }
    }
    s
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_howto_resolves() {
        for h in HOWTO {
            assert!(
                h.keys().is_some(),
                "{} ({}): no chord in {:?} and not found by name",
                h.task,
                h.action.name,
                h.scope
            );
        }
    }

    #[test]
    fn every_howto_action_exists() {
        for h in HOWTO {
            let known = Scope::all()
                .iter()
                .any(|s| s.bindings().iter().any(|b| b.action == Some(h.action)))
                || BY_NAME.contains(&h.action);
            assert!(
                known,
                "{}: {} is no action of the registry",
                h.task, h.action.name
            );
        }
        let groups: Vec<_> = sections().iter().map(|s| s.title.clone()).collect();
        assert_eq!(groups.len(), 8, "{groups:?}");
    }

    #[test]
    fn howto_has_no_literal_keys() {
        let src = include_str!("howto.rs");
        let code = src.split("#[cfg(test)]").next().unwrap_or(src);
        for pat in ["\"Alt+", "\"Ctrl+", "\"Shift+"] {
            assert!(!code.contains(pat), "howto.rs types a key: {pat}");
        }
    }

    /// Z: one row per key in a section; a by-name row says the task, not the command label.
    #[test]
    fn one_row_per_key_and_task_words() {
        for sec in sections() {
            let mut seen = std::collections::BTreeSet::new();
            for h in &sec.hints {
                assert!(
                    h.keys == ", then" || seen.insert(h.keys.clone()),
                    "{}: {} twice",
                    sec.title,
                    h.keys
                );
                assert!(!h.label.ends_with('…'), "a command label: {}", h.label);
            }
        }
        let all = snapshot();
        assert!(all.contains("type in it · claude.ai if cloud"), "{all}");
        for task in [
            "run a workflow",
            "resume a session",
            "edit my config with Claude",
        ] {
            assert!(all.contains(&format!(", then | {task}\n")), "{task}: {all}");
        }
    }

    #[test]
    fn sheet_is_generated() {
        // `cargo test -p neil-ui --lib print_sheet -- --ignored --nocapture` prints the text
        // to put in `tests/golden/howto.txt` after a binding or a row changed.
        assert_eq!(
            snapshot(),
            include_str!("../../tests/golden/howto.txt"),
            "the sheet changed: update tests/golden/howto.txt"
        );
    }

    #[test]
    #[ignore = "prints the golden"]
    fn print_sheet() {
        print!("{}", snapshot());
    }
}
