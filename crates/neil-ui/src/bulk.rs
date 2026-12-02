//! Bulk actions on marked sessions (pin / mute / snooze / archive) and the undo of an
//! archive. Nothing new is written: every session goes through the same orchestrator verb
//! a single-session key uses (`set_overlay`, `archive_by`, `unarchive_by`), each gated and
//! checked on its own; this module only counts and words the outcome.
use crate::model::Toast;
use neil_board::Surface;
use neil_core::SessionId;
use neil_orchestrator::{Orchestrator, OverlayEdit};

/// How long the "Archived N · undo" toast (and with it the undo) stays alive.
pub const UNDO_TTL_MS: u32 = 8000;

/// A group of per-session verbs started by one keypress.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Batch {
    /// `archive_by` for each (the ended ones the question listed).
    Archive(Vec<SessionId>),
    /// `unarchive_by` for each; exactly the sessions an archive batch archived.
    Unarchive(Vec<SessionId>),
    /// `unarchive_subtree_by`: the session and every archived session below it.
    UnarchiveSubtree(SessionId),
    /// The same overlay edit for each session.
    Overlay {
        ids: Vec<SessionId>,
        edit: OverlayEdit,
    },
}

impl Batch {
    pub fn ids(&self) -> &[SessionId] {
        match self {
            Batch::Archive(v) | Batch::Unarchive(v) => v,
            Batch::Overlay { ids, .. } => ids,
            Batch::UnarchiveSubtree(id) => std::slice::from_ref(id),
        }
    }
}

/// What a batch did: sessions that took the verb, and one reason per refusal.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Report {
    /// Sessions the verb succeeded for, in the order tried.
    pub done: Vec<SessionId>,
    pub refused: Vec<String>,
}

/// Run a batch through the orchestrator, one session at a time.
pub async fn run(o: &Orchestrator, b: Batch) -> Report {
    let mut r = Report::default();
    if let Batch::UnarchiveSubtree(id) = &b {
        match o.unarchive_subtree_by(id, Surface::Local).await {
            Ok(done) => r.done = done,
            Err(e) => r.refused.push(e.to_string()),
        }
        return r;
    }
    for id in b.ids() {
        let res = match &b {
            Batch::UnarchiveSubtree(_) => continue,
            Batch::Archive(_) => o.archive_by(id, Surface::Local).await,
            Batch::Unarchive(_) => o.unarchive_by(id, Surface::Local).await,
            Batch::Overlay { edit, .. } => o.set_overlay(id, edit.clone(), Surface::Local).await,
        };
        match res {
            Ok(()) => r.done.push(id.clone()),
            Err(e) => r.refused.push(e.to_string()),
        }
    }
    r
}

/// Past-tense verb for the toast ("Pinned 3 · 1 refused").
pub fn verb(b: &Batch) -> &'static str {
    match b {
        Batch::Archive(_) => "Archived",
        Batch::Unarchive(_) | Batch::UnarchiveSubtree(_) => "Restored",
        Batch::Overlay { edit, .. } => match edit {
            OverlayEdit::Pin(true) => "Pinned",
            OverlayEdit::Pin(false) => "Unpinned",
            OverlayEdit::Mute(true) => "Muted",
            OverlayEdit::Mute(false) => "Unmuted",
            OverlayEdit::Snooze(Some(_)) => "Snoozed",
            OverlayEdit::Snooze(None) => "Woke",
            OverlayEdit::Note(_) => "Noted",
        },
    }
}

/// With marks present, these actions apply to the marked sessions, not the selected one:
/// whatever offers them (palette rows, inspector chips) must say so.
pub fn targets_marks(a: &crate::keymap::Action) -> bool {
    use crate::keymap::Action::*;
    matches!(a, TogglePin | ToggleMute | Snooze | SnoozeCustom | Archive)
}

/// `label` reworded to name its real target: `"Pin session"` -> `"Pin 3 marked sessions"`.
pub fn marked_label(label: &str, n: usize) -> String {
    let what = if n == 1 {
        "1 marked session".to_string()
    } else {
        format!("{n} marked sessions")
    };
    let l = label.replace("session", &what);
    if l == label {
        format!("{label} ({what})")
    } else {
        l
    }
}

fn clip(s: &str, max: usize) -> String {
    if s.chars().count() <= max {
        return s.to_string();
    }
    let mut t: String = s.chars().take(max.saturating_sub(1)).collect();
    t.push('…');
    t
}

/// Toast for a finished batch. An archive that archived something carries the undo offer:
/// exactly the sessions it archived, alive as long as the toast is.
pub fn toast(verb: &str, archive: bool, undo_key: Option<&str>, r: &Report) -> Toast {
    let n = r.done.len();
    let refused = if r.refused.is_empty() {
        String::new()
    } else {
        format!(" · {} refused", r.refused.len())
    };
    if n == 0 {
        let why = r
            .refused
            .first()
            .map(|e| clip(&neil_runner::Redactor::default().redact(e), 100))
            .unwrap_or_default();
        return Toast::error(format!("Not done — {why}{refused}"));
    }
    let undo = match (archive, undo_key) {
        (true, Some(k)) => format!(" · {k} to undo"),
        (true, None) => " · click to undo".to_string(),
        _ => String::new(),
    };
    let mut t = if r.refused.is_empty() {
        Toast::ok(format!("{verb} {n}{undo}"))
    } else {
        Toast::warn(format!("{verb} {n}{refused}{undo}"))
    };
    if archive {
        t.ttl_ms = UNDO_TTL_MS;
        t.undo = r.done.clone();
    }
    t
}

#[cfg(test)]
mod tests {
    use super::*;

    fn id(s: &str) -> SessionId {
        s.parse().unwrap()
    }

    #[test]
    fn counts_and_refusals_are_in_words() {
        let r = Report {
            done: vec![id("a"), id("b"), id("c")],
            refused: vec!["denied: overlay kind not allowed by config".into()],
        };
        let t = toast("Pinned", false, None, &r);
        assert_eq!(t.text, "Pinned 3 · 1 refused");
        assert!(t.undo.is_empty());
    }

    #[test]
    fn archive_toast_offers_undo_for_exactly_what_was_archived() {
        let r = Report {
            done: vec![id("a"), id("b")],
            refused: vec![],
        };
        let t = toast("Archived", true, Some("Ctrl+Z"), &r);
        assert_eq!(t.text, "Archived 2 · Ctrl+Z to undo");
        assert_eq!(t.undo, vec![id("a"), id("b")]);
        assert_eq!(t.ttl_ms, UNDO_TTL_MS);
    }

    #[test]
    fn nothing_done_is_an_error_without_undo() {
        let r = Report {
            done: vec![],
            refused: vec!["denied: archive".into()],
        };
        let t = toast("Archived", true, Some("Ctrl+Z"), &r);
        assert!(t.undo.is_empty());
        assert!(t.text.starts_with("Not done"), "{}", t.text);
    }
}
