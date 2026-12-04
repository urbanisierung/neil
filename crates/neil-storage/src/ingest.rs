//! Read a session's transcripts into `usage_day` / `usage_file` (plan §4.2).
use crate::{Db, Result, UsageDayRow, UsageFileRow, UsageHourRow};
use neil_core::ledger::{parse::Accumulator, paths::TranscriptFile};
use std::io::BufReader;
use std::time::UNIX_EPOCH;

/// What [`Db::ingest_session_usage`] did.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Ingest {
    /// No file changed since the last read.
    Unchanged,
    /// Rows replaced; `files` were read, `skipped` lines did not parse.
    Updated { files: usize, skipped: u64 },
    /// No transcript file exists.
    NoFiles,
}

impl Db {
    /// Re-read all `files` of a session when any `(size, mtime)` differs from `usage_file`,
    /// and replace the session's rows in one transaction. Idempotent. Missing files are
    /// ignored; coverage is `full` when the first (main) file was read, else `partial`.
    pub fn ingest_session_usage(
        &self,
        session_id: &str,
        files: &[TranscriptFile],
        offset_secs: i32,
        now: i64,
    ) -> Result<Ingest> {
        self.ingest_session_usage_for(None, session_id, files, offset_secs, now)
    }

    /// As [`Db::ingest_session_usage`]; with a `profile` the session's hourly tokens also
    /// refresh `usage_hour` (the input of the limit forecasts).
    pub fn ingest_session_usage_for(
        &self,
        profile: Option<&str>,
        session_id: &str,
        files: &[TranscriptFile],
        offset_secs: i32,
        now: i64,
    ) -> Result<Ingest> {
        let mut present = vec![];
        for f in files {
            let Ok(m) = std::fs::metadata(&f.path) else {
                continue;
            };
            let mtime = m
                .modified()
                .ok()
                .and_then(|t| t.duration_since(UNIX_EPOCH).ok())
                .map_or(0, |d| d.as_secs() as i64);
            present.push((f, m.len(), mtime));
        }
        if present.is_empty() {
            return Ok(Ingest::NoFiles);
        }
        let mut same = true;
        for (f, size, mtime) in &present {
            let key = f.path.to_string_lossy();
            same &= self
                .usage_file(&key)?
                .is_some_and(|r| r.size == *size && r.mtime == *mtime);
        }
        if same {
            return Ok(Ingest::Unchanged);
        }
        let mut acc = Accumulator::new(offset_secs);
        let mut rows = vec![];
        let mut skipped = 0;
        let main_read = present.iter().any(|(f, ..)| f.path == files[0].path);
        for (f, size, mtime) in &present {
            let Ok(fh) = std::fs::File::open(&f.path) else {
                continue;
            };
            let st = acc.read(BufReader::new(fh), f.sidechain);
            skipped += st.skipped;
            rows.push(UsageFileRow {
                path: f.path.to_string_lossy().into_owned(),
                session_id: session_id.into(),
                size: *size,
                mtime: *mtime,
                skipped: st.skipped,
                cli_version: st.cli_version,
                coverage: if main_read { "full" } else { "partial" }.into(),
                parsed_at: now,
            });
        }
        let (days, hours) = acc.finish_with_hours();
        let day_rows: Vec<UsageDayRow> = days
            .into_iter()
            .map(|s| UsageDayRow {
                owner_kind: "session".into(),
                owner_id: session_id.into(),
                day: s.day,
                model: s.model,
                sidechain: s.sidechain,
                input: s.tokens.input,
                output: s.tokens.output,
                cache_read: s.tokens.cache_read,
                cache_write_5m: s.tokens.cache_write_5m,
                cache_write_1h: s.tokens.cache_write_1h,
                messages: s.messages,
                usd_actual: None,
            })
            .collect();
        self.replace_usage_files("session", session_id, &day_rows, &rows)?;
        if let Some(p) = profile {
            let hour_rows: Vec<UsageHourRow> = hours
                .into_iter()
                .map(|h| UsageHourRow {
                    profile: p.into(),
                    hour: h.hour,
                    model: h.model,
                    input: h.tokens.input,
                    output: h.tokens.output,
                    cache_read: h.tokens.cache_read,
                    cache_write_5m: h.tokens.cache_write_5m,
                    cache_write_1h: h.tokens.cache_write_1h,
                    messages: h.messages,
                })
                .collect();
            self.replace_session_hours(session_id, p, &hour_rows)?;
        }
        Ok(Ingest::Updated {
            files: rows.len(),
            skipped,
        })
    }
}
