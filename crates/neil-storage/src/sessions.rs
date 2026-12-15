use crate::{Db, Result, StorageError, db::now};
use neil_core::{Light, SessionId};
use rusqlite::{OptionalExtension, Row, params};
use std::str::FromStr;

macro_rules! status_enum {
    ($($v:ident = $s:literal),*) => {
        #[derive(Copy, Clone, Debug, PartialEq, Eq)]
        pub enum SessionStatus { $($v),* }
        impl SessionStatus {
            pub fn as_str(self) -> &'static str { match self { $(Self::$v => $s),* } }
        }
        impl FromStr for SessionStatus {
            type Err = StorageError;
            fn from_str(s: &str) -> Result<Self> {
                match s { $($s => Ok(Self::$v),)* _ => Err(StorageError::Migration { from: 0, to: 0, msg: format!("bad status {s}") }) }
            }
        }
    };
}
status_enum!(
    Queued = "queued",
    Spawning = "spawning",
    Running = "running",
    Exited = "exited",
    Failed = "failed",
    Terminated = "terminated",
    Archived = "archived"
);

#[derive(Clone, Debug, PartialEq)]
pub struct SessionRow {
    pub id: SessionId,
    pub parent_id: Option<SessionId>,
    pub env_id: String,
    pub repo: Option<String>,
    pub title: String,
    pub status: SessionStatus,
    pub state: String,
    pub light: Light,
    pub pid: Option<u32>,
    pub cloud_session_id: Option<String>,
    pub prompt_sha: String,
    pub created_at: i64,
    pub updated_at: i64,
    pub archived_at: Option<i64>,
    /// Profile (Claude login) the session runs under; fixed at spawn.
    pub profile: String,
    /// `cloud` | `local` (`neil_core::Location`); fixed at spawn.
    pub location: String,
    /// Canonical working directory of a local session.
    pub work_dir: Option<String>,
    /// `claude` | `opencode` (`neil_core::Agent`); fixed at spawn.
    pub agent: String,
}

#[derive(Clone, Debug, Default)]
pub struct SessionFilter {
    pub include_archived: bool,
    pub parent: Option<SessionId>,
}

/// One row of [`Db::archive_candidates`].
#[derive(Clone, Debug)]
pub struct ArchiveCandidate {
    pub row: SessionRow,
    /// Unix time of the last `session.exited` event.
    pub exited_at: Option<i64>,
    /// A person brought the session back from the archive at some point.
    pub unarchived: bool,
}

fn sid(s: String) -> SessionId {
    s.parse().expect("non-empty id column")
}

fn row(r: &Row) -> rusqlite::Result<SessionRow> {
    let bad = |m: &str| rusqlite::Error::InvalidParameterName(m.into());
    Ok(SessionRow {
        id: sid(r.get(0)?),
        parent_id: r.get::<_, Option<String>>(1)?.map(sid),
        env_id: r.get(2)?,
        repo: r.get(3)?,
        title: r.get(4)?,
        status: r.get::<_, String>(5)?.parse().map_err(|_| bad("status"))?,
        state: r.get(6)?,
        light: r.get::<_, String>(7)?.parse().map_err(|_| bad("light"))?,
        pid: r.get::<_, Option<i64>>(8)?.map(|p| p as u32),
        cloud_session_id: r.get(9)?,
        prompt_sha: r.get(10)?,
        created_at: r.get(11)?,
        updated_at: r.get(12)?,
        archived_at: r.get(13)?,
        profile: r.get(14)?,
        location: r.get(15)?,
        work_dir: r.get(16)?,
        agent: r.get(17)?,
    })
}

/// Why a conditional update touched no row.
fn conflict_or_missing(c: &rusqlite::Connection, id: &SessionId) -> Result<StorageError> {
    let exists: bool = c.query_row(
        "SELECT COUNT(*) FROM sessions WHERE id=?1",
        [id.as_str()],
        |r| r.get::<_, i64>(0),
    )? > 0;
    Ok(if exists {
        StorageError::Conflict
    } else {
        StorageError::NotFound
    })
}

const COLS: &str = "id,parent_id,env_id,repo,title,status,state,light,pid,cloud_session_id,prompt_sha,created_at,updated_at,archived_at,profile,location,work_dir,agent";

impl Db {
    pub fn insert_session(&self, s: &SessionRow) -> Result<()> {
        self.conn().execute(
            &format!("INSERT INTO sessions({COLS}) VALUES (?1,?2,?3,?4,?5,?6,?7,?8,?9,?10,?11,?12,?13,?14,?15,?16,?17,?18)"),
            params![
                s.id.as_str(), s.parent_id.as_ref().map(|p| p.as_str()), s.env_id, s.repo, s.title,
                s.status.as_str(), s.state, s.light.as_str(), s.pid, s.cloud_session_id, s.prompt_sha,
                s.created_at, s.updated_at, s.archived_at, s.profile, s.location, s.work_dir, s.agent
            ],
        )?;
        Ok(())
    }
    pub fn get_session(&self, id: &SessionId) -> Result<SessionRow> {
        self.rconn()
            .query_row(
                &format!("SELECT {COLS} FROM sessions WHERE id=?1"),
                [id.as_str()],
                row,
            )
            .optional()?
            .ok_or(StorageError::NotFound)
    }
    /// The session (archived ones too) of a claude.ai cloud session id, under either
    /// spelling (`session_X` / `cse_X` name the same session).
    pub fn find_by_cloud_session_id(&self, csid: &str) -> Result<Option<SessionRow>> {
        let alt = if let Some(x) = csid.strip_prefix("session_") {
            format!("cse_{x}")
        } else if let Some(x) = csid.strip_prefix("cse_") {
            format!("session_{x}")
        } else {
            csid.to_string()
        };
        Ok(self
            .conn()
            .query_row(
                &format!(
                    "SELECT {COLS} FROM sessions WHERE cloud_session_id IN (?1, ?2) ORDER BY created_at, id LIMIT 1"
                ),
                params![csid, alt],
                row,
            )
            .optional()?)
    }
    /// The session (archived ones too) Neil adopted for a branch without a session trailer:
    /// its key (`branch:<repo>#<branch>`) is kept in `prompt_sha`, which a discovered
    /// session has no other use for.
    pub fn find_by_discovery_key(&self, key: &str) -> Result<Option<SessionRow>> {
        Ok(self
            .conn()
            .query_row(
                &format!(
                    "SELECT {COLS} FROM sessions WHERE prompt_sha=?1 AND prompt_sha LIKE 'branch:%' ORDER BY created_at, id LIMIT 1"
                ),
                params![key],
                row,
            )
            .optional()?)
    }
    /// Children that ended (exited or terminated), are not archived and not red, whose parent
    /// row exists, with what the auto-archive decision reads from their log: the time of the
    /// last `session.exited` and whether a person ever un-archived them. One statement.
    pub fn archive_candidates(&self) -> Result<Vec<ArchiveCandidate>> {
        let c = self.rconn();
        let cols = COLS
            .split(',')
            .map(|x| format!("c.{x}"))
            .collect::<Vec<_>>()
            .join(",");
        let mut st = c.prepare_cached(&format!(
            "SELECT {cols},
               (SELECT ts FROM session_events WHERE session_id=c.id AND kind='session.exited' ORDER BY id DESC LIMIT 1),
               EXISTS(SELECT 1 FROM session_events WHERE session_id=c.id AND kind='session.unarchived')
             FROM sessions c JOIN sessions p ON p.id=c.parent_id
             WHERE c.archived_at IS NULL AND c.status IN ('exited','terminated') AND c.light<>'red'
               AND c.location <> '{}'",
            crate::subs::SUB_HOST_LOCATION
        ))?;
        let v = st
            .query_map([], |r| {
                Ok(ArchiveCandidate {
                    row: row(r)?,
                    exited_at: r.get(18)?,
                    unarchived: r.get(19)?,
                })
            })?
            .collect::<rusqlite::Result<Vec<_>>>()?;
        Ok(v)
    }
    /// Every listing (fleet, archive drawer, subtree, CLI) leaves out the hidden session
    /// that holds subscription events ([`crate::subs::SUB_HOST_LOCATION`]).
    pub fn list_sessions(&self, f: SessionFilter) -> Result<Vec<SessionRow>> {
        let c = self.rconn();
        let mut st = c.prepare_cached(&format!(
            "SELECT {COLS} FROM sessions WHERE (?1 OR archived_at IS NULL) AND (?2 IS NULL OR parent_id=?2) AND location <> '{}' ORDER BY created_at, id",
            crate::subs::SUB_HOST_LOCATION
        ))?;
        let v = st
            .query_map(
                params![f.include_archived, f.parent.as_ref().map(|p| p.as_str())],
                row,
            )?
            .collect::<rusqlite::Result<Vec<_>>>()?;
        Ok(v)
    }
    /// Not-archived rows in a live status (queued, spawning, running): what start-up
    /// recovery looks at, without reading the whole table into rows.
    pub fn live_status_sessions(&self) -> Result<Vec<SessionRow>> {
        let c = self.rconn();
        let mut st = c.prepare_cached(&format!(
            "SELECT {COLS} FROM sessions WHERE status IN ('{}','{}','{}') AND archived_at IS NULL AND location <> '{}' ORDER BY created_at, id",
            SessionStatus::Queued.as_str(),
            SessionStatus::Spawning.as_str(),
            SessionStatus::Running.as_str(),
            crate::subs::SUB_HOST_LOCATION
        ))?;
        let v = st
            .query_map([], row)?
            .collect::<rusqlite::Result<Vec<_>>>()?;
        Ok(v)
    }
    /// Compare-and-swap status.
    pub fn update_status(
        &self,
        id: &SessionId,
        expect: SessionStatus,
        new: SessionStatus,
    ) -> Result<()> {
        let c = self.conn();
        let n = c.execute(
            "UPDATE sessions SET status=?1, updated_at=?2 WHERE id=?3 AND status=?4",
            params![new.as_str(), now(), id.as_str(), expect.as_str()],
        )?;
        if n == 1 {
            return Ok(());
        }
        Err(conflict_or_missing(&c, id)?)
    }
    pub fn set_rule_state(&self, id: &SessionId, state: &str, light: Light) -> Result<()> {
        self.touch(id, "state=?1, light=?2", &[&state, &light.as_str()])
    }
    /// Record the claude.ai session id once (never overwritten: the first one seen wins, so
    /// later screen text cannot repoint a session's jump link).
    pub fn set_cloud_session_id(&self, id: &SessionId, csid: &str) -> Result<bool> {
        let n = self.conn().execute(
            "UPDATE sessions SET cloud_session_id=?1 WHERE id=?2 AND cloud_session_id IS NULL",
            params![csid, id.as_str()],
        )?;
        Ok(n == 1)
    }
    /// Set (or clear) the parent of a session. The caller keeps the tree free of cycles.
    pub fn set_parent(&self, id: &SessionId, parent: Option<&SessionId>) -> Result<()> {
        let p = parent.map(SessionId::as_str);
        self.touch(id, "parent_id=?1", &[&p])
    }
    /// Where the session now runs (a cloud session teleported here becomes `local`).
    pub fn set_location(&self, id: &SessionId, location: &str) -> Result<()> {
        self.touch(id, "location=?1", &[&location])
    }
    /// Move a session to another profile (discovery re-routing). `updated_at` stays.
    pub fn set_profile(&self, id: &SessionId, profile: &str) -> Result<()> {
        let n = self.conn().execute(
            "UPDATE sessions SET profile=?1 WHERE id=?2",
            rusqlite::params![profile, id.as_str()],
        )?;
        if n == 0 {
            return Err(StorageError::NotFound);
        }
        Ok(())
    }
    pub fn set_pid(&self, id: &SessionId, pid: Option<u32>) -> Result<()> {
        self.touch(id, "pid=?1", &[&pid])
    }
    pub fn archive(&self, id: &SessionId, now: i64) -> Result<()> {
        self.touch(id, "status='archived', archived_at=?1", &[&now])
    }
    /// Undo [`Self::archive`]: back to `restore`, which must be an ended status. Only an
    /// archived row changes (`Conflict` otherwise).
    pub fn unarchive(&self, id: &SessionId, restore: SessionStatus) -> Result<()> {
        use SessionStatus::*;
        if !matches!(restore, Exited | Failed | Terminated) {
            return Err(StorageError::Conflict);
        }
        let c = self.conn();
        let n = c.execute(
            "UPDATE sessions SET status=?1, archived_at=NULL, updated_at=?2 WHERE id=?3 AND archived_at IS NOT NULL",
            params![restore.as_str(), now(), id.as_str()],
        )?;
        if n == 1 {
            return Ok(());
        }
        Err(conflict_or_missing(&c, id)?)
    }
    /// `set` uses params ?1..?n; the id is bound last.
    fn touch(&self, id: &SessionId, set: &str, p: &[&dyn rusqlite::ToSql]) -> Result<()> {
        let idx = p.len() + 1;
        let mut all: Vec<&dyn rusqlite::ToSql> = p.to_vec();
        let id = id.as_str();
        all.push(&id);
        let n = self.conn().execute(
            &format!("UPDATE sessions SET {set}, updated_at=strftime('%s','now') WHERE id=?{idx}"),
            all.as_slice(),
        )?;
        if n == 0 {
            Err(StorageError::NotFound)
        } else {
            Ok(())
        }
    }
}
