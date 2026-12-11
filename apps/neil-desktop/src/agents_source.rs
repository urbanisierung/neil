//! B1: the local sessions source, `claude agents --json` (track B).
//!
//! Lists the sessions `claude` itself knows about (outside Neil too) and feeds them to the
//! Sessions lens. Read-only; off the UI thread. Neil reads only the transcript of a listed
//! session for its last line: never `<config>/sessions/` and never a credentials file.

#![cfg_attr(not(feature = "gui"), allow(dead_code))]

use neil_core::SessionId;
use neil_storage::ResumeState;
use neil_ui::model::LocalAgent;
use serde::Deserialize;
use std::collections::HashMap;
use std::io::{Read, Seek, SeekFrom};
use std::path::Path;
use std::time::Duration;

const MAX_ROWS: usize = 200;
const LIST_TIMEOUT: Duration = Duration::from_secs(3);
const TAIL_BYTES: u64 = 64 * 1024;
const LAST_CHARS: usize = 120;

/// One element of `claude agents --json`; every field optional (the format is the CLI's).
#[derive(Clone, Debug, Default, Deserialize, PartialEq, Eq)]
#[serde(default, rename_all = "camelCase")]
pub struct Row {
    pub pid: u32,
    pub cwd: String,
    pub kind: String,
    pub started_at: i64,
    pub session_id: String,
    pub name: String,
    pub status: String,
}

#[derive(Debug, PartialEq, Eq)]
pub enum Outcome {
    Rows(Vec<Row>),
    /// This `claude` has no `agents` subcommand (or answered something else): hide the source.
    Missing,
    Failed(String),
}

fn norm(v: &str, allowed: &[&str]) -> String {
    let v = v.trim().to_ascii_lowercase().replace('-', "_");
    if allowed.contains(&v.as_str()) {
        v
    } else {
        "other".into()
    }
}

fn parse(stdout: &str) -> Option<Vec<Row>> {
    let v: serde_json::Value = serde_json::from_str(stdout.trim()).ok()?;
    let arr = v.as_array()?;
    Some(
        arr.iter()
            .filter_map(|e| serde_json::from_value::<Row>(e.clone()).ok())
            .map(|mut r| {
                r.kind = norm(&r.kind, &["interactive", "background"]);
                r.status = norm(
                    &r.status,
                    &["busy", "idle", "waiting", "requires_action", "done"],
                );
                r
            })
            .collect(),
    )
}

pub async fn list(program: &str) -> Outcome {
    let mut cmd = tokio::process::Command::new(program);
    cmd.args(["agents", "--json"])
        .stdin(std::process::Stdio::null())
        .stdout(std::process::Stdio::piped())
        .stderr(std::process::Stdio::piped())
        .kill_on_drop(true);
    let out = match tokio::time::timeout(LIST_TIMEOUT, cmd.output()).await {
        Err(_) => return Outcome::Failed("timed out".into()),
        Ok(Err(e)) => return Outcome::Failed(e.to_string()),
        Ok(Ok(o)) => o,
    };
    let stdout = String::from_utf8_lossy(&out.stdout);
    if !out.status.success() {
        let both = format!("{stdout}{}", String::from_utf8_lossy(&out.stderr));
        return if both.to_ascii_lowercase().contains("unknown") {
            Outcome::Missing
        } else {
            Outcome::Failed(format!("exit {}", out.status.code().unwrap_or(-1)))
        };
    }
    parse(&stdout).map_or(Outcome::Missing, Outcome::Rows)
}

fn title_of(r: &Row) -> String {
    let name = r.name.trim();
    if !name.is_empty() {
        return name.into();
    }
    r.cwd
        .trim_end_matches('/')
        .rsplit('/')
        .find(|p| !p.is_empty())
        .unwrap_or("local session")
        .into()
}

pub fn merge(
    rows: Vec<Row>,
    neil: &HashMap<String, SessionId>,
    last: impl Fn(&Row) -> String,
) -> Vec<LocalAgent> {
    rows.into_iter()
        .take(MAX_ROWS)
        .map(|r| LocalAgent {
            session_id: neil.get(&r.session_id).cloned(),
            title: title_of(&r),
            last: last(&r),
            kind: r.kind,
            status: r.status,
            cwd: r.cwd,
        })
        .collect()
}

fn valid_id(id: &str) -> bool {
    (8..=64).contains(&id.len()) && id.bytes().all(|b| b.is_ascii_hexdigit() || b == b'-')
}

/// First line of the last assistant text in the tail of the transcript of `row`.
pub fn last_line(config_dir: &Path, row: &Row) -> String {
    if !valid_id(&row.session_id) || row.cwd.is_empty() {
        return String::new();
    }
    let path = neil_core::ledger::paths::main_path(config_dir, &row.cwd, &row.session_id);
    read_last(&path).unwrap_or_default()
}

fn read_last(path: &Path) -> Option<String> {
    let mut f = std::fs::File::open(path).ok()?;
    let len = f.metadata().ok()?.len();
    f.seek(SeekFrom::Start(len.saturating_sub(TAIL_BYTES)))
        .ok()?;
    let mut buf = vec![];
    f.take(TAIL_BYTES).read_to_end(&mut buf).ok()?;
    let text = String::from_utf8_lossy(&buf);
    text.lines().rev().find_map(|l| {
        let v: serde_json::Value = serde_json::from_str(l).ok()?;
        if v["type"] != "assistant" {
            return None;
        }
        let t = v["message"]["content"]
            .as_array()?
            .iter()
            .filter(|b| b["type"] == "text")
            .find_map(|b| b["text"].as_str())?;
        let first = t.lines().map(str::trim).find(|l| !l.is_empty())?;
        let mut s: String = first.chars().take(LAST_CHARS).collect();
        if first.chars().count() > LAST_CHARS {
            s.push('…');
        }
        Some(s)
    })
}

fn neil_ids(db: &neil_storage::Db) -> HashMap<String, SessionId> {
    let mut m = HashMap::new();
    for st in [
        ResumeState::None,
        ResumeState::Resumable,
        ResumeState::NotResumable,
    ] {
        for r in db.list_resume(st).unwrap_or_default() {
            if !r.claude_session_id.is_empty() {
                m.insert(r.claude_session_id, r.session_id);
            }
        }
    }
    m
}

static POKE: tokio::sync::Notify = tokio::sync::Notify::const_new();

/// Asks the poller for an immediate refresh (a lens opened, a refresh key).
pub fn poke() {
    POKE.notify_waiters();
}

pub fn spawn(rt: &tokio::runtime::Handle, db: neil_storage::Db, program: String) {
    rt.spawn(neil_core::task::boxed(async move {
        loop {
            match list(&program).await {
                Outcome::Rows(rows) => {
                    let db = db.clone();
                    let agents =
                        tokio::task::spawn_blocking(neil_core::task::blocking(move || {
                            let home = std::env::var_os("HOME").map(std::path::PathBuf::from);
                            let envd =
                                std::env::var_os("CLAUDE_CONFIG_DIR").map(std::path::PathBuf::from);
                            let cfg = neil_core::ledger::paths::config_dir(
                                envd.as_deref(),
                                &home.unwrap_or_default(),
                            );
                            merge(rows, &neil_ids(&db), |r| last_line(&cfg, r))
                        }))
                        .await
                        .unwrap_or_default();
                    neil_ui::stage::sessions_head::publish_agents(agents);
                }
                Outcome::Missing => {
                    neil_ui::stage::sessions_head::publish_agents(vec![]);
                    tracing::info!(
                        "`{program} agents --json` is not available: local sessions hidden"
                    );
                    return;
                }
                Outcome::Failed(why) => tracing::debug!("claude agents --json failed: {why}"),
            }
            let wait = if neil_ui::stage::sessions_head::visible() {
                15
            } else {
                60
            };
            tokio::select! {
                _ = tokio::time::sleep(Duration::from_secs(wait)) => {}
                _ = POKE.notified() => {}
            }
        }
    }));
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_unknown_kinds_as_other() {
        let rows = parse(
            r#"[{"pid":360,"cwd":"/a/b","kind":"interactive","startedAt":1796849075745,
            "sessionId":"17ad4091-7e2f-5213-8ce7-852e21c4e450","name":"n","status":"busy"},
            {"kind":"weird","status":"sleeping"}, 5, {"pid":"x"}]"#,
        )
        .unwrap();
        assert_eq!(rows.len(), 2);
        assert_eq!(
            (rows[0].kind.as_str(), rows[0].status.as_str()),
            ("interactive", "busy")
        );
        assert_eq!(
            (rows[1].kind.as_str(), rows[1].status.as_str()),
            ("other", "other")
        );
        assert!(parse("not json").is_none());
        assert!(parse("{}").is_none());
        let m = merge(rows, &HashMap::new(), |_| String::new());
        assert_eq!(m[0].title, "n");
        assert_eq!(m[1].title, "local session");
    }

    #[cfg(unix)]
    #[tokio::test]
    async fn missing_subcommand_hides_the_source() {
        use std::os::unix::fs::PermissionsExt;
        static FORKS: std::sync::Mutex<()> = std::sync::Mutex::new(());
        let g = FORKS.lock().unwrap_or_else(|e| e.into_inner());
        let dir = tempfile::tempdir().unwrap();
        let bin = dir.path().join("claude");
        std::fs::write(
            &bin,
            "#!/bin/sh\necho \"error: unknown command 'agents'\" >&2\nexit 1\n",
        )
        .unwrap();
        std::fs::set_permissions(&bin, std::fs::Permissions::from_mode(0o755)).unwrap();
        drop(g);
        assert_eq!(list(bin.to_str().unwrap()).await, Outcome::Missing);
    }

    #[test]
    fn never_reads_sessions_dir() {
        let id = "17ad4091-7e2f-5213-8ce7-852e21c4e450";
        let cwd = "/home/demo/src/acme";
        let cfg = tempfile::tempdir().unwrap();
        let c = cfg.path();
        std::fs::create_dir_all(c.join("sessions")).unwrap();
        std::fs::write(
            c.join("sessions").join(format!("{id}.json")),
            "SECRET-SENTINEL",
        )
        .unwrap();
        std::fs::write(c.join(".credentials.json"), "SECRET-SENTINEL").unwrap();
        let t = neil_core::ledger::paths::main_path(c, cwd, id);
        assert!(t.starts_with(c.join("projects")));
        std::fs::create_dir_all(t.parent().unwrap()).unwrap();
        let line = r#"{"type":"assistant","message":{"content":[{"type":"tool_use"},{"type":"text","text":"  Done with the change.\nsecond line"}]}}"#;
        std::fs::write(
            &t,
            format!("{{\"type\":\"user\"}}\n{line}\n{{\"type\":\"sum"),
        )
        .unwrap();
        let row = Row {
            cwd: cwd.into(),
            session_id: id.into(),
            ..Default::default()
        };
        let got = last_line(c, &row);
        assert_eq!(got, "Done with the change.");
        assert!(!got.contains("SECRET"));
        let bad = Row {
            session_id: "../../.credentials".into(),
            ..row
        };
        assert_eq!(last_line(c, &bad), "");
    }
}
