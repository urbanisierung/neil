use crate::{Db, Result};
use neil_core::SessionId;
use rusqlite::{OptionalExtension, params};

#[derive(Copy, Clone, Debug, PartialEq, Eq)]
pub enum ResumeState {
    /// Nothing decided (the session ran, or never got to run).
    None,
    Resumable,
    NotResumable,
}

impl ResumeState {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::None => "",
            Self::Resumable => "resumable",
            Self::NotResumable => "not_resumable",
        }
    }
    fn parse(s: &str) -> Self {
        match s {
            "resumable" => Self::Resumable,
            "not_resumable" => Self::NotResumable,
            _ => Self::None,
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ResumeRow {
    pub session_id: SessionId,
    /// Id passed to `claude --session-id` / `--resume` ('' = unknown).
    pub claude_session_id: String,
    /// Process of the last run and its start time (never signalled; only checked for liveness).
    pub pid: Option<u32>,
    /// Start time of the process recorded as the session's pid (`None` = unknown).
    pub pid_start: Option<u64>,
    pub state: ResumeState,
    /// Why not resumable (plain words, no secrets).
    pub reason: String,
}

const SEL: &str = "SELECT session_id,claude_session_id,pid,pid_start,state,reason FROM session_resume";

impl Db {
    pub fn resume_info(&self, id: &SessionId) -> Result<Option<ResumeRow>> {
        Ok(self
            .conn()
            .query_row(
                &format!("{SEL} WHERE session_id=?1"),
                [id.as_str()],
                to_row,
            )
            .optional()?)
    }
    pub fn list_resume(&self, state: ResumeState) -> Result<Vec<ResumeRow>> {
        let c = self.conn();
        let mut st = c.prepare(&format!("{SEL} WHERE state=?1 ORDER BY rowid"))?;
        Ok(st
            .query_map([state.as_str()], to_row)?
            .collect::<rusqlite::Result<Vec<_>>>()?)
    }
    pub fn set_resume_claude_id(&self, id: &SessionId, claude_id: &str) -> Result<()> {
        self.conn().execute(
            "INSERT INTO session_resume(session_id,claude_session_id) VALUES(?1,?2)
             ON CONFLICT(session_id) DO UPDATE SET claude_session_id=?2",
            params![id.as_str(), claude_id],
        )?;
        Ok(())
    }
    pub fn set_resume_proc(&self, id: &SessionId, pid: u32, start: Option<u64>) -> Result<()> {
        self.conn().execute(
            "INSERT INTO session_resume(session_id,pid,pid_start) VALUES(?1,?2,?3)
             ON CONFLICT(session_id) DO UPDATE SET pid=?2, pid_start=?3",
            params![id.as_str(), pid, start.map(|s| s as i64)],
        )?;
        Ok(())
    }
    pub fn set_resume_state(&self, id: &SessionId, state: ResumeState, reason: &str) -> Result<()> {
        self.conn().execute(
            "INSERT INTO session_resume(session_id,state,reason) VALUES(?1,?2,?3)
             ON CONFLICT(session_id) DO UPDATE SET state=?2, reason=?3",
            params![id.as_str(), state.as_str(), reason],
        )?;
        Ok(())
    }
}

fn to_row(r: &rusqlite::Row) -> rusqlite::Result<ResumeRow> {
    Ok(ResumeRow {
        session_id: r.get::<_, String>(0)?.parse().expect("non-empty id"),
        claude_session_id: r.get(1)?,
        pid: r.get::<_, Option<i64>>(2)?.map(|p| p as u32),
        pid_start: r.get::<_, Option<i64>>(3)?.map(|s| s as u64),
        state: ResumeState::parse(&r.get::<_, String>(4)?),
        reason: r.get(5)?,
    })
}
