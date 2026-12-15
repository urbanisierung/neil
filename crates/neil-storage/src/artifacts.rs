//! `artifacts` / `artifact_scan`: the claude.ai artifacts Neil's sessions published or linked
//! (metadata only, docs/design/artifacts.md).
use crate::{Db, Result};
use rusqlite::{OptionalExtension, Row, params};

/// Rows kept per profile; the oldest `updated_at` go first.
pub const MAX_PER_PROFILE: i64 = 1000;

#[derive(Clone, Debug, PartialEq)]
pub struct ArtifactRow {
    pub profile: String,
    pub id: String,
    pub url: String,
    pub title: Option<String>,
    /// `published` | `linked`.
    pub rel: String,
    pub session_id: Option<String>,
    /// `local` | `cloud`.
    pub source: String,
    pub local_file: Option<String>,
    pub first_seen: i64,
    /// Unix seconds.
    pub updated_at: i64,
    pub seen_at: i64,
}

const COLS: &str =
    "profile,id,url,title,rel,session_id,source,local_file,first_seen,updated_at,seen_at";

fn row(r: &Row) -> rusqlite::Result<ArtifactRow> {
    Ok(ArtifactRow {
        profile: r.get(0)?,
        id: r.get(1)?,
        url: r.get(2)?,
        title: r.get(3)?,
        rel: r.get(4)?,
        session_id: r.get(5)?,
        source: r.get(6)?,
        local_file: r.get(7)?,
        first_seen: r.get(8)?,
        updated_at: r.get(9)?,
        seen_at: r.get(10)?,
    })
}

/// `old` (stored) with `new` applied: published beats linked, newest `updated_at`; a published
/// side's title / file / session wins, then the stored one, then the new one.
fn merged(old: &ArtifactRow, new: &ArtifactRow) -> ArtifactRow {
    let pub_old = old.rel == "published";
    let pub_new = new.rel == "published";
    let pick = |o: &Option<String>, n: &Option<String>| -> Option<String> {
        match (pub_new && !pub_old, pub_old && !pub_new) {
            (true, _) => n.clone().or_else(|| o.clone()),
            _ => o.clone().or_else(|| n.clone()),
        }
    };
    let newer = new.updated_at >= old.updated_at;
    ArtifactRow {
        profile: old.profile.clone(),
        id: old.id.clone(),
        url: if newer { &new.url } else { &old.url }.clone(),
        title: if newer && pub_new == pub_old {
            new.title.clone().or_else(|| old.title.clone())
        } else {
            pick(&old.title, &new.title)
        },
        rel: if pub_old || pub_new {
            "published"
        } else {
            "linked"
        }
        .into(),
        session_id: pick(&old.session_id, &new.session_id),
        source: if pub_new && !pub_old {
            &new.source
        } else {
            &old.source
        }
        .clone(),
        local_file: pick(&old.local_file, &new.local_file),
        first_seen: old.first_seen.min(new.first_seen),
        updated_at: old.updated_at.max(new.updated_at),
        seen_at: old.seen_at.max(new.seen_at),
    }
}

fn same_but_seen(a: &ArtifactRow, b: &ArtifactRow) -> bool {
    ArtifactRow {
        seen_at: 0,
        ..a.clone()
    } == ArtifactRow {
        seen_at: 0,
        ..b.clone()
    }
}

impl Db {
    /// Insert or merge `rows` (one transaction), then prune each touched profile to
    /// [`MAX_PER_PROFILE`]. Returns how many rows were new or changed (not counting `seen_at`).
    pub fn upsert_artifacts(&self, rows: &[ArtifactRow]) -> Result<usize> {
        if rows.is_empty() {
            return Ok(0);
        }
        let mut c = self.conn();
        let tx = c.transaction()?;
        let mut changed = 0;
        let mut profiles: Vec<&str> = Vec::new();
        for n in rows {
            let old = tx
                .query_row(
                    &format!("SELECT {COLS} FROM artifacts WHERE profile=?1 AND id=?2"),
                    params![n.profile, n.id],
                    row,
                )
                .optional()?;
            let m = match &old {
                Some(o) => merged(o, n),
                None => n.clone(),
            };
            if old.as_ref().is_some_and(|o| *o == m) {
                continue;
            }
            if old.as_ref().is_none_or(|o| !same_but_seen(o, &m)) {
                changed += 1;
            }
            tx.execute(
                &format!(
                    "INSERT OR REPLACE INTO artifacts({COLS}) VALUES (?1,?2,?3,?4,?5,?6,?7,?8,?9,?10,?11)"
                ),
                params![
                    m.profile, m.id, m.url, m.title, m.rel, m.session_id, m.source, m.local_file,
                    m.first_seen, m.updated_at, m.seen_at
                ],
            )?;
            if !profiles.contains(&n.profile.as_str()) {
                profiles.push(&n.profile);
            }
        }
        for p in profiles {
            tx.execute(
                "DELETE FROM artifacts WHERE profile=?1 AND rowid NOT IN
                 (SELECT rowid FROM artifacts WHERE profile=?1 ORDER BY updated_at DESC, rowid DESC LIMIT ?2)",
                params![p, MAX_PER_PROFILE],
            )?;
        }
        tx.commit()?;
        Ok(changed)
    }

    /// The profile's artifacts, newest `updated_at` first.
    pub fn artifacts(&self, profile: &str, limit: usize) -> Result<Vec<ArtifactRow>> {
        let c = self.rconn();
        let mut st = c.prepare_cached(&format!(
            "SELECT {COLS} FROM artifacts WHERE profile=?1 ORDER BY updated_at DESC, id LIMIT ?2"
        ))?;
        Ok(st
            .query_map(
                params![profile, i64::try_from(limit).unwrap_or(i64::MAX)],
                row,
            )?
            .collect::<rusqlite::Result<_>>()?)
    }

    /// The artifacts of one Neil session, newest first.
    pub fn artifacts_for_session(
        &self,
        session_id: &str,
        limit: usize,
    ) -> Result<Vec<ArtifactRow>> {
        let c = self.rconn();
        let mut st = c.prepare_cached(&format!(
            "SELECT {COLS} FROM artifacts WHERE session_id=?1 ORDER BY updated_at DESC, id LIMIT ?2"
        ))?;
        Ok(st
            .query_map(
                params![session_id, i64::try_from(limit).unwrap_or(i64::MAX)],
                row,
            )?
            .collect::<rusqlite::Result<_>>()?)
    }

    pub fn scan_mark(&self, key: &str) -> Result<Option<String>> {
        Ok(self
            .rconn()
            .query_row("SELECT mark FROM artifact_scan WHERE key=?1", [key], |r| {
                r.get(0)
            })
            .optional()?)
    }

    pub fn set_scan_mark(&self, key: &str, mark: &str) -> Result<()> {
        self.conn().execute(
            "INSERT INTO artifact_scan(key,mark) VALUES (?1,?2) ON CONFLICT(key) DO UPDATE SET mark=excluded.mark",
            params![key, mark],
        )?;
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn r(id: &str, rel: &str, upd: i64) -> ArtifactRow {
        ArtifactRow {
            profile: "p".into(),
            id: id.into(),
            url: format!("https://claude.ai/artifact/{id}"),
            title: None,
            rel: rel.into(),
            session_id: None,
            source: "local".into(),
            local_file: None,
            first_seen: upd,
            updated_at: upd,
            seen_at: upd,
        }
    }

    #[test]
    fn merge_semantics() {
        let db = Db::open_in_memory().unwrap();
        let mut a = r("aaaaaaaa", "published", 10);
        a.title = Some("Report".into());
        a.local_file = Some("/x.md".into());
        a.session_id = Some("s1".into());
        assert_eq!(db.upsert_artifacts(&[a.clone()]).unwrap(), 1);
        // a later link does not demote nor erase
        let mut l = r("aaaaaaaa", "linked", 20);
        l.session_id = Some("s2".into());
        l.title = Some("other".into());
        assert_eq!(db.upsert_artifacts(&[l]).unwrap(), 1);
        let g = &db.artifacts("p", 10).unwrap()[0];
        assert_eq!(g.rel, "published");
        assert_eq!(g.updated_at, 20);
        assert_eq!(g.title.as_deref(), Some("Report"));
        assert_eq!(g.local_file.as_deref(), Some("/x.md"));
        assert_eq!(g.session_id.as_deref(), Some("s1"));
        assert_eq!(g.first_seen, 10);
        // identical again: no change
        assert_eq!(db.upsert_artifacts(&[a]).unwrap(), 0);
        // linked then published promotes
        db.upsert_artifacts(&[r("bbbbbbbb", "linked", 5)]).unwrap();
        let mut p = r("bbbbbbbb", "published", 6);
        p.title = Some("T".into());
        db.upsert_artifacts(&[p]).unwrap();
        let rows = db.artifacts("p", 10).unwrap();
        let b = rows.iter().find(|x| x.id == "bbbbbbbb").unwrap();
        assert_eq!(
            (b.rel.as_str(), b.title.as_deref()),
            ("published", Some("T"))
        );
        assert_eq!(rows[0].id, "aaaaaaaa");
    }

    #[test]
    fn session_marks_and_prune() {
        let db = Db::open_in_memory().unwrap();
        let rows: Vec<_> = (0..1010)
            .map(|i| {
                let mut x = r(&format!("id{i:08}"), "linked", i);
                x.session_id = Some("s".into());
                x
            })
            .collect();
        db.upsert_artifacts(&rows).unwrap();
        db.upsert_artifacts(&[ArtifactRow {
            profile: "q".into(),
            ..r("zzzzzzzz", "linked", 1)
        }])
        .unwrap();
        let all = db.artifacts("p", 5000).unwrap();
        assert_eq!(all.len(), 1000);
        assert_eq!(all[0].updated_at, 1009);
        assert_eq!(all.last().unwrap().updated_at, 10);
        assert_eq!(db.artifacts("q", 5).unwrap().len(), 1);
        assert_eq!(db.artifacts_for_session("s", 3).unwrap().len(), 3);
        assert_eq!(db.scan_mark("k").unwrap(), None);
        db.set_scan_mark("k", "5").unwrap();
        db.set_scan_mark("k", "9").unwrap();
        assert_eq!(db.scan_mark("k").unwrap().as_deref(), Some("9"));
    }
}
