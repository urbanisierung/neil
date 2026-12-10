//! The shell command history of session terminals (docs/design/session-terminals-eval.md):
//! every command line is redacted (known secrets, secret patterns, command-line forms)
//! before it is stored; the rows live in the local database only (never on the web surface).
use neil_runner::Redactor;
use neil_storage::{Db, NewShellCommand};
use neil_ui::shells::{HISTORY_LIMIT, HistoryRow, ShellDb};
use std::sync::Arc;

/// The window's history hook. Blocking: the GUI calls it off the UI thread.
pub fn hook(db: Db, red: Arc<Redactor>) -> Arc<neil_ui::handle::ShellHistoryFn> {
    Arc::new(move |op| apply(&db, &red, op))
}

/// One history access. Errors name no command text.
pub fn apply(db: &Db, red: &Redactor, op: ShellDb) -> Result<Vec<HistoryRow>, String> {
    let err = |e: neil_storage::StorageError| {
        tracing::warn!(error = %e, "shell history: database error");
        "The shell history could not be read or written".to_string()
    };
    match op {
        ShellDb::List { session, query } => Ok(db
            .shell_list(&session, Some(query.as_str()), HISTORY_LIMIT)
            .map_err(err)?
            .into_iter()
            .map(|r| HistoryRow {
                id: r.id,
                term: r.term,
                ts_start: r.ts_start,
                ts_end: r.ts_end,
                cwd: r.cwd,
                cmd: r.cmd,
                exit: r.exit,
                redacted: r.redacted,
            })
            .collect()),
        ShellDb::Delete { session, id } => {
            db.shell_delete(&session, id).map(|_| vec![]).map_err(err)
        }
        ShellDb::Clear(session) => db.shell_clear(&session).map(|_| vec![]).map_err(err),
        ShellDb::Record { session, term, rec } => {
            let (cmd, masked) = neil_runner::redact_command(red, &rec.cmd);
            let cwd = rec.cwd.map(|c| red.redact(&c));
            db.shell_insert(&NewShellCommand {
                session_id: session,
                term,
                ts_start: rec.ts_start_ms,
                ts_end: rec.ts_end_ms,
                cwd,
                cmd,
                exit: rec.exit,
                redacted: masked,
            })
            .map(|_| vec![])
            .map_err(err)
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use neil_vt::shellmarks::Record;

    fn rec(cmd: &str) -> ShellDb {
        ShellDb::Record {
            session: "s1".into(),
            term: 1,
            rec: Record {
                cmd: cmd.into(),
                cwd: Some("/home/u/src/app".into()),
                ts_start_ms: 1_000,
                ts_end_ms: 2_500,
                exit: Some(0),
            },
        }
    }

    #[test]
    fn secrets_never_reach_the_database_and_rows_come_back_newest_first() {
        let db = Db::open_in_memory().unwrap();
        let red = Redactor::default();
        apply(&db, &red, rec("cargo test")).unwrap();
        apply(
            &db,
            &red,
            rec("export GITHUB_TOKEN=ghp_0123456789abcdefghijklmnopqrstuvwxyzAB"),
        )
        .unwrap();
        apply(
            &db,
            &red,
            rec("curl -H 'Authorization: Bearer abcdefgh12345678' x"),
        )
        .unwrap();
        let raw = db.shell_list("s1", None, 10).unwrap();
        for r in &raw {
            assert!(!r.cmd.contains("ghp_0123"), "{}", r.cmd);
            assert!(!r.cmd.contains("abcdefgh12345678"), "{}", r.cmd);
        }
        let rows = apply(
            &db,
            &red,
            ShellDb::List {
                session: "s1".into(),
                query: String::new(),
            },
        )
        .unwrap();
        assert_eq!(rows.len(), 3);
        assert!(rows[0].redacted && rows[0].cmd.starts_with("curl"));
        assert!(!rows[2].redacted && rows[2].cmd == "cargo test");
        let hits = apply(
            &db,
            &red,
            ShellDb::List {
                session: "s1".into(),
                query: "CARGO".into(),
            },
        )
        .unwrap();
        assert_eq!(hits.len(), 1);
        let del = |session: &str| ShellDb::Delete {
            session: session.into(),
            id: hits[0].id,
        };
        apply(&db, &red, del("s2")).unwrap();
        assert_eq!(
            db.shell_list("s1", None, 10).unwrap().len(),
            3,
            "another session cannot delete s1's row"
        );
        apply(&db, &red, del("s1")).unwrap();
        assert_eq!(db.shell_list("s1", None, 10).unwrap().len(), 2);
        apply(&db, &red, ShellDb::Clear("s1".into())).unwrap();
        assert!(db.shell_list("s1", None, 10).unwrap().is_empty());
    }
}
