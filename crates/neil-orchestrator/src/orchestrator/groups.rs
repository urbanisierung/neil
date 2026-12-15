//! User groups of sessions (left rail). Local window only; titles are validated and stored
//! redacted. See `docs/design/sidebar.md` for the API contract.
use super::{OrchError, Orchestrator};
use neil_board::Surface;
use neil_core::SessionId;
use neil_runner::GuardError;
use neil_storage::{GroupId, GroupRow, GroupSource};

/// One edit of the user groups. Closed set.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum GroupEdit {
    /// New group at the end; with `sessions`, they move into it (in this order).
    Create {
        title: String,
        sessions: Vec<SessionId>,
        auto: bool,
    },
    Rename {
        id: GroupId,
        title: String,
    },
    Collapse {
        id: GroupId,
        on: bool,
    },
    /// Move the group to position `to` among the groups (clamped).
    Move {
        id: GroupId,
        to: usize,
    },
    /// Delete the group; its sessions become ungrouped.
    Delete {
        id: GroupId,
    },
    /// Move sessions into `group` at position `at` (`None` = end), or out of any group
    /// (`group = None`). Also reorders inside a group.
    Assign {
        sessions: Vec<SessionId>,
        group: Option<GroupId>,
        at: Option<usize>,
    },
}

impl GroupEdit {
    pub const MAX_TITLE_CHARS: usize = 80;
    pub fn kind(&self) -> &'static str {
        match self {
            Self::Create { .. } => "create",
            Self::Rename { .. } => "rename",
            Self::Collapse { .. } => "collapse",
            Self::Move { .. } => "move",
            Self::Delete { .. } => "delete",
            Self::Assign { .. } => "assign",
        }
    }
}

impl Orchestrator {
    fn group_title(&self, t: &str) -> Result<String, OrchError> {
        let t = t.trim();
        if t.is_empty() {
            return Err(GuardError::Invalid("group title is empty".into()).into());
        }
        if t.chars()
            .any(|c| c.is_control() || matches!(c, '\u{2028}' | '\u{2029}'))
        {
            return Err(GuardError::Invalid("control character".into()).into());
        }
        if t.chars().count() > GroupEdit::MAX_TITLE_CHARS {
            return Err(GuardError::Invalid("group title too long".into()).into());
        }
        Ok(self.d.redactor.redact(t))
    }

    /// Apply one group edit. Returns the group id it touched (the new id for `Create`).
    /// Unknown sessions or groups are refused and nothing is written.
    pub fn edit_group(&self, edit: GroupEdit, via: Surface) -> Result<Option<GroupId>, OrchError> {
        if via != Surface::Local {
            return Err(OrchError::Denied("group edits are local only"));
        }
        let db = &self.d.db;
        let missing = || OrchError::Denied("no such group");
        let known = |ss: &[SessionId]| -> Result<(), OrchError> {
            ss.iter().try_for_each(|s| db.get_session(s).map(|_| ()))?;
            Ok(())
        };
        match edit {
            GroupEdit::Create {
                title,
                sessions,
                auto,
            } => {
                let title = self.group_title(&title)?;
                known(&sessions)?;
                let src = if auto {
                    GroupSource::Auto
                } else {
                    GroupSource::User
                };
                let id = db.create_group(&title, src, self.d.clock.now())?;
                if !sessions.is_empty() {
                    db.assign_sessions(&sessions, Some(id), None)?;
                }
                Ok(Some(id))
            }
            GroupEdit::Rename { id, title } => {
                let title = self.group_title(&title)?;
                db.rename_group(id, &title)?
                    .then_some(Some(id))
                    .ok_or_else(missing)
            }
            GroupEdit::Collapse { id, on } => db
                .set_group_collapsed(id, on)?
                .then_some(Some(id))
                .ok_or_else(missing),
            GroupEdit::Move { id, to } => db
                .move_group(id, to)?
                .then_some(Some(id))
                .ok_or_else(missing),
            GroupEdit::Delete { id } => {
                db.delete_group(id)?.then_some(Some(id)).ok_or_else(missing)
            }
            GroupEdit::Assign {
                sessions,
                group,
                at,
            } => {
                known(&sessions)?;
                db.assign_sessions(&sessions, group, at)?
                    .then_some(group)
                    .ok_or_else(missing)
            }
        }
    }

    /// Every user group in rail order, members included.
    pub fn groups(&self) -> Vec<GroupRow> {
        self.d.db.groups_all().unwrap_or_default()
    }

    /// LLM usage counts per session and hour since `from` (unix seconds), read from local
    /// transcripts. Not auth tokens; Neil never reads those. Blocks on the DB.
    pub fn session_tokens_since(
        &self,
        from: i64,
    ) -> std::collections::HashMap<SessionId, Vec<(i64, u64)>> {
        self.d.db.session_tokens_since(from).unwrap_or_default()
    }

    /// Store the GUI's "seen" times (round 3, D18), flushed with the board sync. Blocks on
    /// the DB: only on a blocking thread, never from a key handler.
    pub fn set_last_seen(&self, seen: &[(SessionId, i64)]) {
        if let Err(e) = self.d.db.set_last_seen(seen) {
            tracing::warn!("last_seen not stored: {e}");
        }
    }
}
