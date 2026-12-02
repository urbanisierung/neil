//! Followed Slack threads (Claude Tag conversations). Text columns hold redacted previews
//! only; tokens never touch this table.
use crate::{Db, Result, StorageError, db::now};
use rusqlite::{OptionalExtension, Row};

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SlackThreadRow {
    pub id: i64,
    pub profile: String,
    pub channel: String,
    pub thread_ts: String,
    pub link: String,
    pub title: String,
    /// `link` (pasted) or `auto` (discovered in a watched channel).
    pub source: String,
    pub claude_active: bool,
    /// Newest reply seen by the poller.
    pub latest_ts: String,
    /// Newest reply the user has read.
    pub read_ts: String,
    pub unread: u32,
    pub reply_count: u32,
    pub last_author: String,
    pub last_text: String,
    pub dismissed: bool,
    pub created_at: i64,
    pub updated_at: i64,
}

/// What one poll learned about a thread.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct SlackThreadUpdate {
    pub latest_ts: String,
    pub new_unread: u32,
    pub reply_count: u32,
    pub claude_active: bool,
    pub last_author: String,
    pub last_text: String,
    pub title: Option<String>,
}

const COLS: &str = "id,profile,channel,thread_ts,link,title,source,claude_active,latest_ts,read_ts,unread,reply_count,last_author,last_text,dismissed,created_at,updated_at";

fn row(r: &Row<'_>) -> rusqlite::Result<SlackThreadRow> {
    Ok(SlackThreadRow {
        id: r.get(0)?,
        profile: r.get(1)?,
        channel: r.get(2)?,
        thread_ts: r.get(3)?,
        link: r.get(4)?,
        title: r.get(5)?,
        source: r.get(6)?,
        claude_active: r.get(7)?,
        latest_ts: r.get(8)?,
        read_ts: r.get(9)?,
        unread: r.get(10)?,
        reply_count: r.get(11)?,
        last_author: r.get(12)?,
        last_text: r.get(13)?,
        dismissed: r.get(14)?,
        created_at: r.get(15)?,
        updated_at: r.get(16)?,
    })
}

impl Db {
    /// Follow a thread. Idempotent: an existing row is returned as is. A pasted link
    /// (`source = "link"`) revives a dismissed thread; auto-discovery never does.
    pub fn subscribe_slack_thread(
        &self,
        profile: &str,
        channel: &str,
        thread_ts: &str,
        link: &str,
        title: &str,
        source: &str,
    ) -> Result<SlackThreadRow> {
        let t = now();
        let c = self.conn();
        c.execute(
            "INSERT INTO slack_threads(profile,channel,thread_ts,link,title,source,created_at,updated_at)
             VALUES (?1,?2,?3,?4,?5,?6,?7,?7) ON CONFLICT(profile,channel,thread_ts) DO NOTHING",
            rusqlite::params![profile, channel, thread_ts, link, title, source, t],
        )?;
        if source == "link" {
            c.execute(
                "UPDATE slack_threads SET dismissed=0, updated_at=?4 WHERE profile=?1 AND channel=?2 AND thread_ts=?3 AND dismissed=1",
                rusqlite::params![profile, channel, thread_ts, t],
            )?;
        }
        Ok(c.query_row(
            &format!(
                "SELECT {COLS} FROM slack_threads WHERE profile=?1 AND channel=?2 AND thread_ts=?3"
            ),
            [profile, channel, thread_ts],
            row,
        )?)
    }

    pub fn slack_thread(&self, id: i64) -> Result<SlackThreadRow> {
        self.conn()
            .query_row(
                &format!("SELECT {COLS} FROM slack_threads WHERE id=?1"),
                [id],
                row,
            )
            .optional()?
            .ok_or(StorageError::NotFound)
    }

    /// Followed (not dismissed) threads: unread first, then most recently active.
    pub fn slack_threads(&self, profile: Option<&str>) -> Result<Vec<SlackThreadRow>> {
        let c = self.conn();
        let mut st = c.prepare(&format!(
            "SELECT {COLS} FROM slack_threads WHERE dismissed=0 AND (?1 IS NULL OR profile=?1)
             ORDER BY unread>0 DESC, updated_at DESC, id DESC"
        ))?;
        let v = st
            .query_map([profile], row)?
            .collect::<rusqlite::Result<Vec<_>>>()?;
        Ok(v)
    }

    pub fn slack_unread_total(&self) -> Result<u32> {
        Ok(self.conn().query_row(
            "SELECT COALESCE(SUM(unread),0) FROM slack_threads WHERE dismissed=0",
            [],
            |r| r.get(0),
        )?)
    }

    /// Apply one poll result: unread accumulates, everything else is replaced.
    pub fn record_slack_poll(&self, id: i64, u: &SlackThreadUpdate) -> Result<()> {
        let n = self.conn().execute(
            "UPDATE slack_threads SET latest_ts=?2, unread=unread+?3, reply_count=?4,
               claude_active=?5, last_author=?6, last_text=?7, title=COALESCE(?8,title), updated_at=?9
             WHERE id=?1",
            rusqlite::params![
                id,
                u.latest_ts,
                u.new_unread,
                u.reply_count,
                u.claude_active,
                u.last_author,
                u.last_text,
                u.title,
                now()
            ],
        )?;
        if n == 0 {
            return Err(StorageError::NotFound);
        }
        Ok(())
    }

    pub fn mark_slack_read(&self, id: i64) -> Result<()> {
        let n = self.conn().execute(
            "UPDATE slack_threads SET unread=0, read_ts=latest_ts WHERE id=?1",
            [id],
        )?;
        if n == 0 {
            return Err(StorageError::NotFound);
        }
        Ok(())
    }

    /// Stop following. The row stays (dismissed) so auto-discovery does not bring it back.
    pub fn dismiss_slack_thread(&self, id: i64) -> Result<()> {
        let n = self.conn().execute(
            "UPDATE slack_threads SET dismissed=1, unread=0 WHERE id=?1",
            [id],
        )?;
        if n == 0 {
            return Err(StorageError::NotFound);
        }
        Ok(())
    }
}
