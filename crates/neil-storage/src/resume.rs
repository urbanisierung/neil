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
    /// Id passed to `claude --session-id` / `--resume` ('' = unknown). For a codex or gemini
    /// session: that agent's own session id, read from its session file (`resume_id` argv).
    pub claude_session_id: String,
    /// Process of the last run and its start time (never signalled; only checked for liveness).
    pub pid: Option<u32>,
    /// Start time of the process recorded as the session's pid (`None` = unknown).
    pub pid_start: Option<u64>,
    pub state: ResumeState,
    /// Why not resumable (plain words, no secrets).
    pub reason: String,
    /// `--model` the session was spawned with (`None`: none, resume adds no flag).
    pub model: Option<String>,
    /// `--allowedTools` rules the session was spawned with (empty: none).
    pub allowed_tools: Vec<String>,
    /// `--add-dir` folders the session was spawned with (empty: none).
    pub add_dirs: Vec<String>,
    /// Session profile the session started from (`None`: none; `Some("")`: started with
    /// no profile, but loose).
    pub profile: Option<String>,
    /// `--append-system-prompt` text (`None`: none).
    pub append_prompt: Option<String>,
    /// `--permission-mode` of the session's profile (`None`: the account's).
    pub permission_mode: Option<String>,
}

const SEL: &str = "SELECT session_id,claude_session_id,pid,pid_start,state,reason,model,allowed_tools,add_dirs,profile,append_prompt,permission_mode FROM session_resume";

impl Db {
    pub fn resume_info(&self, id: &SessionId) -> Result<Option<ResumeRow>> {
        Ok(self
            .conn()
            .query_row(&format!("{SEL} WHERE session_id=?1"), [id.as_str()], to_row)
            .optional()?)
    }
    pub fn list_resume(&self, state: ResumeState) -> Result<Vec<ResumeRow>> {
        let c = self.rconn();
        let mut st = c.prepare_cached(&format!("{SEL} WHERE state=?1 ORDER BY rowid"))?;
        Ok(st
            .query_map([state.as_str()], to_row)?
            .collect::<rusqlite::Result<Vec<_>>>()?)
    }
    /// The `--model` values sessions were spawned with, newest first, distinct (at most `n`).
    pub fn recent_models(&self, n: usize) -> Result<Vec<String>> {
        let c = self.rconn();
        let mut st = c.prepare_cached(
            "SELECT model FROM session_resume WHERE model IS NOT NULL AND model<>'' \
             GROUP BY model ORDER BY MAX(rowid) DESC LIMIT ?1",
        )?;
        Ok(st
            .query_map([n as i64], |r| r.get::<_, String>(0))?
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
    /// Remember the per-spawn `--model` / `--allowedTools` so a resume repeats them.
    pub fn set_resume_launch(
        &self,
        id: &SessionId,
        model: Option<&str>,
        allowed_tools: &[String],
    ) -> Result<()> {
        let tools = (!allowed_tools.is_empty())
            .then(|| serde_json::to_string(allowed_tools).expect("strings serialize"));
        self.conn().execute(
            "INSERT INTO session_resume(session_id,model,allowed_tools) VALUES(?1,?2,?3)
             ON CONFLICT(session_id) DO UPDATE SET model=?2, allowed_tools=?3",
            params![id.as_str(), model, tools],
        )?;
        Ok(())
    }
    /// Remember the `--add-dir` folders so a resume repeats them.
    pub fn set_resume_add_dirs(&self, id: &SessionId, dirs: &[String]) -> Result<()> {
        let j = (!dirs.is_empty()).then(|| serde_json::to_string(dirs).expect("strings serialize"));
        self.conn().execute(
            "INSERT INTO session_resume(session_id,add_dirs) VALUES(?1,?2)
             ON CONFLICT(session_id) DO UPDATE SET add_dirs=?2",
            params![id.as_str(), j],
        )?;
        Ok(())
    }
    /// Remember the session profile, its instructions and permission mode so a resume
    /// repeats them (and the session is listed as loose while in no project).
    pub fn set_resume_profile(
        &self,
        id: &SessionId,
        profile: &str,
        append_prompt: Option<&str>,
        permission_mode: Option<&str>,
    ) -> Result<()> {
        self.conn().execute(
            "INSERT INTO session_resume(session_id,profile,append_prompt,permission_mode)
             VALUES(?1,?2,?3,?4)
             ON CONFLICT(session_id) DO UPDATE SET profile=?2, append_prompt=?3,
               permission_mode=?4",
            params![id.as_str(), profile, append_prompt, permission_mode],
        )?;
        Ok(())
    }
    /// Session profile names, most recently started first, each once ('' = none).
    pub fn recent_session_profiles(&self) -> Result<Vec<String>> {
        let c = self.rconn();
        let mut st = c.prepare_cached(
            "SELECT profile FROM session_resume WHERE profile IS NOT NULL
             GROUP BY profile ORDER BY MAX(rowid) DESC",
        )?;
        Ok(st
            .query_map([], |r| r.get(0))?
            .collect::<rusqlite::Result<Vec<String>>>()?)
    }
    /// Ids of the sessions started from a session profile (or as loose sessions).
    pub fn profiled_sessions(&self) -> Result<Vec<String>> {
        let c = self.rconn();
        let mut st =
            c.prepare_cached("SELECT session_id FROM session_resume WHERE profile IS NOT NULL")?;
        Ok(st
            .query_map([], |r| r.get(0))?
            .collect::<rusqlite::Result<Vec<String>>>()?)
    }
    /// Ids of the sessions that run opencode (`sessions.agent`), for the lanes' row mark.
    pub fn opencode_sessions(&self) -> Result<Vec<String>> {
        let c = self.rconn();
        let mut st = c.prepare_cached("SELECT id FROM sessions WHERE agent = 'opencode'")?;
        Ok(st
            .query_map([], |r| r.get(0))?
            .collect::<rusqlite::Result<Vec<String>>>()?)
    }
    /// `(session id, agent)` of every session that does not run Claude Code
    /// (`sessions.agent`), for the lanes' row mark, Details and the agent picker.
    pub fn agent_sessions(&self) -> Result<Vec<(String, String)>> {
        let c = self.rconn();
        let mut st = c.prepare_cached("SELECT id, agent FROM sessions WHERE agent <> 'claude'")?;
        Ok(st
            .query_map([], |r| Ok((r.get(0)?, r.get(1)?)))?
            .collect::<rusqlite::Result<Vec<(String, String)>>>()?)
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
        model: r.get(6)?,
        allowed_tools: r
            .get::<_, Option<String>>(7)?
            .and_then(|j| serde_json::from_str(&j).ok())
            .unwrap_or_default(),
        add_dirs: r
            .get::<_, Option<String>>(8)?
            .and_then(|j| serde_json::from_str(&j).ok())
            .unwrap_or_default(),
        profile: r.get(9)?,
        append_prompt: r.get(10)?,
        permission_mode: r.get(11)?,
    })
}
