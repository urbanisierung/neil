//! `shell_commands`: finished commands of a session's embedded terminals, capped per session
//! and globally (docs/design/session-terminals-eval.md, "Storage and retention").
use crate::{Db, Result};
use rusqlite::{Row, Transaction, params};

/// Rows kept per session; the oldest go first.
pub const MAX_PER_SESSION: i64 = 2000;
/// Rows kept overall; the oldest go first.
pub const MAX_TOTAL: i64 = 50_000;
/// Bytes kept of a command line or folder; the rest is cut (at a character boundary).
pub const MAX_FIELD: usize = 4096;

fn clip(s: &str) -> &str {
    if s.len() <= MAX_FIELD {
        return s;
    }
    let mut end = MAX_FIELD;
    while !s.is_char_boundary(end) {
        end -= 1;
    }
    &s[..end]
}

#[derive(Clone, Debug, PartialEq)]
pub struct NewShellCommand {
    pub session_id: String,
    pub term: u8,
    /// Unix milliseconds.
    pub ts_start: i64,
    pub ts_end: i64,
    pub cwd: Option<String>,
    pub cmd: String,
    pub exit: Option<i32>,
    pub redacted: bool,
}

#[derive(Clone, Debug, PartialEq)]
pub struct ShellCommandRow {
    pub id: i64,
    pub session_id: String,
    pub term: u8,
    pub ts_start: i64,
    pub ts_end: i64,
    pub cwd: Option<String>,
    pub cmd: String,
    pub exit: Option<i32>,
    pub redacted: bool,
}

const COLS: &str = "id,session_id,term,ts_start,ts_end,cwd,cmd,exit,redacted";

fn row(r: &Row) -> rusqlite::Result<ShellCommandRow> {
    Ok(ShellCommandRow {
        id: r.get(0)?,
        session_id: r.get(1)?,
        term: r.get(2)?,
        ts_start: r.get(3)?,
        ts_end: r.get(4)?,
        cwd: r.get(5)?,
        cmd: r.get(6)?,
        exit: r.get(7)?,
        redacted: r.get::<_, i64>(8)? != 0,
    })
}

/// Escape `%`, `_` and `\` for `LIKE ... ESCAPE '\'`.
fn like_escape(q: &str) -> String {
    let mut s = String::with_capacity(q.len() + 2);
    s.push('%');
    for ch in q.chars() {
        if matches!(ch, '%' | '_' | '\\') {
            s.push('\\');
        }
        s.push(ch);
    }
    s.push('%');
    s
}

/// Delete every row of `session_id` (or of all sessions) older than the `cap` newest ones.
/// The threshold is found with an index walk of `cap` entries; the delete is a range delete.
fn prune(tx: &Transaction, session_id: Option<&str>, cap: i64) -> rusqlite::Result<()> {
    let cap = cap.max(0);
    let threshold: Option<i64> = match session_id {
        Some(s) => tx.query_row(
            "SELECT (SELECT id FROM shell_commands WHERE session_id=?1 ORDER BY id DESC LIMIT 1 OFFSET ?2)",
            params![s, cap],
            |r| r.get(0),
        )?,
        None => tx.query_row(
            "SELECT (SELECT id FROM shell_commands ORDER BY id DESC LIMIT 1 OFFSET ?1)",
            [cap],
            |r| r.get(0),
        )?,
    };
    if let Some(t) = threshold {
        match session_id {
            Some(s) => tx.execute(
                "DELETE FROM shell_commands WHERE session_id=?1 AND id<=?2",
                params![s, t],
            )?,
            None => tx.execute("DELETE FROM shell_commands WHERE id<=?1", [t])?,
        };
    }
    Ok(())
}

impl Db {
    /// Record a finished command and prune to [`MAX_PER_SESSION`] / [`MAX_TOTAL`] (one
    /// transaction). Returns the new row id.
    pub fn shell_insert(&self, c: &NewShellCommand) -> Result<i64> {
        self.shell_insert_capped(c, MAX_PER_SESSION, MAX_TOTAL)
    }

    pub(crate) fn shell_insert_capped(
        &self,
        c: &NewShellCommand,
        per_session: i64,
        total: i64,
    ) -> Result<i64> {
        let mut conn = self.conn();
        let tx = conn.transaction()?;
        tx.execute(
            "INSERT INTO shell_commands(session_id,term,ts_start,ts_end,cwd,cmd,exit,redacted)
             VALUES (?1,?2,?3,?4,?5,?6,?7,?8)",
            params![
                c.session_id,
                c.term,
                c.ts_start,
                c.ts_end,
                c.cwd.as_deref().map(clip),
                clip(&c.cmd),
                c.exit,
                i64::from(c.redacted)
            ],
        )?;
        let id = tx.last_insert_rowid();
        prune(&tx, Some(&c.session_id), per_session)?;
        prune(&tx, None, total)?;
        tx.commit()?;
        Ok(id)
    }

    /// The session's commands, newest first; `query` is a case-insensitive substring of `cmd`.
    pub fn shell_list(
        &self,
        session_id: &str,
        query: Option<&str>,
        limit: usize,
    ) -> Result<Vec<ShellCommandRow>> {
        let c = self.rconn();
        let lim = i64::try_from(limit).unwrap_or(i64::MAX);
        let rows = match query.filter(|q| !q.is_empty()) {
            Some(q) => {
                let mut st = c.prepare_cached(&format!(
                    "SELECT {COLS} FROM shell_commands WHERE session_id=?1 AND cmd LIKE ?2 ESCAPE '\\'
                     ORDER BY id DESC LIMIT ?3"
                ))?;
                st.query_map(params![session_id, like_escape(q), lim], row)?
                    .collect::<rusqlite::Result<_>>()?
            }
            None => {
                let mut st = c.prepare_cached(&format!(
                    "SELECT {COLS} FROM shell_commands WHERE session_id=?1 ORDER BY id DESC LIMIT ?2"
                ))?;
                st.query_map(params![session_id, lim], row)?
                    .collect::<rusqlite::Result<_>>()?
            }
        };
        Ok(rows)
    }

    /// Deletes row `id` of `session_id`; a row of another session is left alone.
    pub fn shell_delete(&self, session_id: &str, id: i64) -> Result<bool> {
        Ok(self.conn().execute(
            "DELETE FROM shell_commands WHERE id=?1 AND session_id=?2",
            params![id, session_id],
        )? > 0)
    }

    pub fn shell_clear(&self, session_id: &str) -> Result<usize> {
        Ok(self.conn().execute(
            "DELETE FROM shell_commands WHERE session_id=?1",
            [session_id],
        )?)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn n(s: &str, cmd: &str) -> NewShellCommand {
        NewShellCommand {
            session_id: s.into(),
            term: 1,
            ts_start: 1000,
            ts_end: 1500,
            cwd: Some("/w".into()),
            cmd: cmd.into(),
            exit: Some(0),
            redacted: false,
        }
    }

    #[test]
    fn insert_list_roundtrip_newest_first() {
        let db = Db::open_in_memory().unwrap();
        let mut a = n("s", "ls");
        a.exit = None;
        a.redacted = true;
        let ia = db.shell_insert(&a).unwrap();
        let ib = db.shell_insert(&n("s", "pwd")).unwrap();
        let v = db.shell_list("s", None, 10).unwrap();
        assert_eq!(v.iter().map(|r| r.id).collect::<Vec<_>>(), [ib, ia]);
        assert_eq!(v[1].exit, None);
        assert!(v[1].redacted && !v[0].redacted);
        assert_eq!(v[1].cwd.as_deref(), Some("/w"));
        assert_eq!(db.shell_list("s", None, 1).unwrap().len(), 1);
        assert!(db.shell_list("other", None, 10).unwrap().is_empty());
    }

    #[test]
    fn query_is_case_insensitive_and_escaped() {
        let db = Db::open_in_memory().unwrap();
        for c in ["Git Status", "100%", "a_b", "axb", "back\\slash"] {
            db.shell_insert(&n("s", c)).unwrap();
        }
        let q = |s: &str| {
            db.shell_list("s", Some(s), 10)
                .unwrap()
                .into_iter()
                .map(|r| r.cmd)
                .collect::<Vec<_>>()
        };
        assert_eq!(q("git"), ["Git Status"]);
        assert_eq!(q("%"), ["100%"]);
        assert_eq!(q("a_b"), ["a_b"]);
        assert_eq!(q("\\"), ["back\\slash"]);
        assert_eq!(q("").len(), 5);
    }

    #[test]
    fn per_session_cap_prunes_oldest_of_that_session_only() {
        let db = Db::open_in_memory().unwrap();
        db.shell_insert_capped(&n("o", "other"), 3, 100).unwrap();
        for i in 0..5 {
            db.shell_insert_capped(&n("s", &format!("c{i}")), 3, 100)
                .unwrap();
        }
        let cmds: Vec<_> = db
            .shell_list("s", None, 10)
            .unwrap()
            .into_iter()
            .map(|r| r.cmd)
            .collect();
        assert_eq!(cmds, ["c4", "c3", "c2"]);
        assert_eq!(db.shell_list("o", None, 10).unwrap().len(), 1);
    }

    #[test]
    fn total_cap_prunes_oldest_globally() {
        let db = Db::open_in_memory().unwrap();
        for i in 0..6 {
            let s = if i % 2 == 0 { "a" } else { "b" };
            db.shell_insert_capped(&n(s, &format!("c{i}")), 100, 4)
                .unwrap();
        }
        let all: i64 = db.with_conn(|c| {
            c.query_row("SELECT COUNT(*) FROM shell_commands", [], |r| r.get(0))
                .unwrap()
        });
        assert_eq!(all, 4);
        assert_eq!(db.shell_list("a", None, 10).unwrap()[0].cmd, "c4");
        assert_eq!(db.shell_list("a", None, 10).unwrap().len(), 2);
    }

    #[test]
    fn long_fields_are_clipped_at_a_char_boundary() {
        let db = Db::open_in_memory().unwrap();
        let mut c = n("s", &"é".repeat(MAX_FIELD));
        c.cwd = Some("x".repeat(MAX_FIELD * 3));
        db.shell_insert(&c).unwrap();
        let r = &db.shell_list("s", None, 1).unwrap()[0];
        assert!(r.cmd.len() <= MAX_FIELD && r.cmd.len() > MAX_FIELD - 2);
        assert_eq!(r.cwd.as_ref().unwrap().len(), MAX_FIELD);
    }

    #[test]
    fn delete_and_clear() {
        let db = Db::open_in_memory().unwrap();
        let id = db.shell_insert(&n("s", "x")).unwrap();
        db.shell_insert(&n("s", "y")).unwrap();
        db.shell_insert(&n("t", "z")).unwrap();
        assert!(!db.shell_delete("t", id).unwrap(), "scoped to the session");
        assert!(db.shell_delete("s", id).unwrap());
        assert!(!db.shell_delete("s", id).unwrap());
        assert_eq!(db.shell_clear("s").unwrap(), 1);
        assert_eq!(db.shell_clear("s").unwrap(), 0);
        assert_eq!(db.shell_list("t", None, 10).unwrap().len(), 1);
    }
}
