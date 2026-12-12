//! Note sync (`notes.sync_dir`, off when unset): a slow background poll that mirrors each note
//! as a markdown file and picks up edits made there. The file rules are in
//! [`neil_core::note_sync`]; this file reads and writes the database and tells the UI to reload.
//! Everything runs on a blocking thread; the UI loop and the board never wait for it.
use crate::wire::Wire;
use neil_core::note_sync::{self, Import, Local, State};
use neil_core::project::{ActivityKind, NewActivity};
use neil_storage::{ActivityScope, Db};
use std::{path::PathBuf, sync::Arc, time::Duration};
use tokio_util::sync::CancellationToken;

const EVERY: Duration = Duration::from_secs(3);

/// The notes of the database.
fn locals(db: &Db) -> Result<Vec<Local>, neil_storage::StorageError> {
    let mut v = vec![];
    for a in db.activities(ActivityScope::All)? {
        if a.kind != ActivityKind::Note {
            continue;
        }
        let text = db
            .activity_spec(a.id)?
            .map(|s| spec_text(&s))
            .unwrap_or_default();
        v.push(Local {
            key: a.key,
            title: a.title,
            text,
        });
    }
    Ok(v)
}

fn spec_text(spec: &str) -> String {
    serde_json::from_str::<serde_json::Value>(spec)
        .ok()
        .and_then(|v| v.get("text")?.as_str().map(String::from))
        .unwrap_or_default()
}

/// Stores the texts read from files (a new key adds an Unsorted note; `activity_spec_put`
/// checks size and secrets again).
fn apply(db: &Db, imports: &[Import], now: i64) -> Result<usize, neil_storage::StorageError> {
    let mut n = 0;
    for i in imports {
        let mut title = neil_ui::checklist::title_of(&i.text);
        if title.is_empty() {
            title = "Note".into();
        }
        db.activities_sync(
            &[NewActivity {
                kind: ActivityKind::Note,
                key: i.key.clone(),
                title,
                repo: None,
                account: None,
                parent: None,
            }],
            now,
        )?;
        if let Some(row) = db.activity_by_key(ActivityKind::Note, &i.key)? {
            let spec = serde_json::json!({ "text": i.text });
            db.activity_spec_put(row.id, &spec.to_string())?;
            n += 1;
        }
    }
    Ok(n)
}

/// One pass; returns whether the database changed.
fn pass(
    db: &Db,
    dir: &std::path::Path,
    state_path: &std::path::Path,
    now: i64,
) -> anyhow::Result<(bool, Vec<(String, String)>)> {
    let mut state = State::load(state_path);
    let rep = note_sync::sync(dir, &locals(db)?, &mut state, now)?;
    let changed = apply(db, &rep.to_db, now)? > 0;
    if rep.wrote > 0 || rep.conflicts > 0 || !rep.to_db.is_empty() {
        state.save(state_path)?;
    }
    Ok((changed, rep.refused))
}

pub fn spawn(w: &Arc<Wire>, stop: CancellationToken) {
    let Some(dir) = w.cfg.notes.sync_dir.as_deref() else {
        return;
    };
    let home = std::env::var_os("HOME").map(PathBuf::from);
    let dir = neil_core::config::expand_home(dir, home.as_deref());
    let state_path = crate::wire::data_dir(&w.cfg).join("note-sync.json");
    let (db, bus) = (w.db.clone(), w.bus.clone());
    tokio::spawn(neil_core::task::boxed(async move {
        let mut tick = tokio::time::interval(EVERY);
        let mut told: Vec<(String, String)> = vec![];
        loop {
            tokio::select! {
                _ = stop.cancelled() => return,
                _ = tick.tick() => {}
            }
            let (db, dir, sp) = (db.clone(), dir.clone(), state_path.clone());
            let r = tokio::task::spawn_blocking(neil_core::task::blocking(move || {
                let now = time::OffsetDateTime::now_utc().unix_timestamp();
                pass(&db, &dir, &sp, now)
            }))
            .await;
            match r {
                Ok(Ok((changed, refused))) => {
                    // Tell the user once about a file that cannot be a note.
                    for (f, why) in refused.iter().filter(|x| !told.contains(x)) {
                        tracing::warn!("note sync: {f} not imported: {why}");
                    }
                    told = refused;
                    if changed {
                        bus.publish(neil_core::Event {
                            id: 0,
                            session_id: Default::default(),
                            ts: time::OffsetDateTime::now_utc(),
                            kind: "notes.synced".into(),
                            data: serde_json::json!({}),
                        });
                    }
                }
                Ok(Err(e)) => tracing::warn!("note sync failed: {e}"),
                Err(e) => tracing::warn!("note sync task failed: {e}"),
            }
        }
    }));
}

#[cfg(test)]
mod tests {
    use super::*;

    fn db() -> (tempfile::TempDir, Db) {
        let d = tempfile::tempdir().unwrap();
        let db = Db::open(&d.path().join("neil.db")).unwrap();
        (d, db)
    }

    fn add(db: &Db, key: &str, text: &str) {
        apply(
            db,
            &[Import {
                key: key.into(),
                text: text.into(),
            }],
            10,
        )
        .unwrap();
    }

    #[test]
    fn round_trip_database_to_file_and_back() {
        let (d, db) = db();
        let dir = d.path().join("notes");
        let sp = d.path().join("state.json");
        add(
            &db,
            "note-1",
            "Release checklist\n- [ ] tag widgets\n- [ ] notes",
        );
        let (changed, _) = pass(&db, &dir, &sp, 100).unwrap();
        assert!(!changed);
        let f = dir.join("note-1.md");
        let s = std::fs::read_to_string(&f).unwrap();
        assert!(s.contains("title: \"Release checklist\"") && s.contains("- [ ] tag widgets"));
        // Tick a box in the file, as an editor would.
        std::fs::write(&f, s.replace("- [ ] tag widgets", "- [x] tag widgets")).unwrap();
        let (changed, refused) = pass(&db, &dir, &sp, 200).unwrap();
        assert!(changed && refused.is_empty());
        let row = db
            .activity_by_key(ActivityKind::Note, "note-1")
            .unwrap()
            .unwrap();
        let t = spec_text(&db.activity_spec(row.id).unwrap().unwrap());
        assert!(t.contains("- [x] tag widgets") && t.contains("- [ ] notes"));
        // A new file from outside becomes a note in the database.
        std::fs::write(dir.join("ideas.md"), "Ideas\n- [ ] demo acme/widgets\n").unwrap();
        let (changed, _) = pass(&db, &dir, &sp, 300).unwrap();
        assert!(changed);
        let n = locals(&db).unwrap();
        assert_eq!(n.len(), 2);
        assert!(n.iter().any(|l| l.title == "Ideas"));
        // Quiet afterwards.
        let (changed, _) = pass(&db, &dir, &sp, 400).unwrap();
        assert!(!changed);
        assert_eq!(locals(&db).unwrap().len(), 2);
    }
}
