//! Artifacts: background task and loader (docs/design/artifacts.md). Finds the claude.ai
//! artifacts that Neil's sessions published or linked, in local transcripts (from a stored byte
//! offset) and in cloud transcripts (a few per tick), and stores metadata only.
//!
//! Change notification: artifacts are not a view of their own, so a pass that changed rows
//! sends `ViewId::Feed` on `HubCtx::changed`; the window then calls [`Hub::load_artifacts`]
//! (off the UI thread) next to the Feed reload.
//!
//! Known gap: a local file is read from the stored offset, so an `Artifact` call and its result
//! that straddle the offset are not paired (the link is still found, as `linked`).
use super::HubCtx;
use crate::ledger_cmd::{config_dir_of, home, now_unix};
use neil_core::activity::sleep;
use neil_core::artifacts::{Found, Scanner, merge};
use neil_core::ledger::paths::transcript_files;
use neil_runner::Redactor;
use neil_storage::{ArtifactRow, Db, SessionFilter, SessionRow, SessionStatus};
use neil_ui::registry::ViewId;
use std::io::{Read, Seek, SeekFrom};
use std::path::Path;
use std::sync::Arc;
use std::time::Duration;

const TICK: Duration = Duration::from_secs(120);
/// Local sessions read at start.
const START_CAP: usize = 200;
/// Cloud sessions read per tick.
const CLOUD_PER_TICK: usize = 3;
/// Cloud transcript entries per page.
const CLOUD_PAGE: u32 = 200;
/// Bytes read from one file per pass (the rest next pass).
const MAX_READ: u64 = 8 * 1024 * 1024;
/// A longer line is skipped, not parsed.
const MAX_LINE: usize = 4 * 1024 * 1024;
/// `artifact_scan` key of the last pass time.
pub const PASS_KEY: &str = "pass:last";

/// What the window shows: the profile's rows and when the last pass finished.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct ArtifactsLoad {
    pub rows: Vec<ArtifactRow>,
    /// Unix seconds of the last pass (`None` before the first).
    pub scanned_at: Option<i64>,
}

/// Rows of `profile`, newest first (at most 1000), and the last pass time. Blocking: call off
/// the UI thread.
pub fn load(ctx: &HubCtx, profile: &str) -> ArtifactsLoad {
    let scope = (ctx.scope)();
    let hidden: std::collections::HashSet<String> = if scope.is_noop() {
        Default::default()
    } else {
        (ctx.db.list_sessions(SessionFilter {
            include_archived: true,
            parent: None,
        }))
        .unwrap_or_default()
        .into_iter()
        .filter(|s| !scope.visible_at(&s.profile, &s.location, s.repo.as_deref()))
        .map(|s| s.id.as_str().to_string())
        .collect()
    };
    let mut rows = ctx.db.artifacts(profile, 1000).unwrap_or_default();
    rows.retain(|r| r.session_id.as_ref().is_none_or(|s| !hidden.contains(s)));
    ArtifactsLoad {
        rows,
        scanned_at: ctx
            .db
            .scan_mark(PASS_KEY)
            .ok()
            .flatten()
            .and_then(|m| m.parse().ok()),
    }
}

/// The window's rows: published / linked, local / cloud as flags; anything else is dropped
/// (a row the window could not label). Titles were redacted when stored; the window redacts
/// again when it draws.
pub fn to_ui(profile: &str, l: ArtifactsLoad) -> neil_ui::artifacts::Loaded {
    neil_ui::artifacts::Loaded {
        profile: profile.to_string(),
        rows: l
            .rows
            .into_iter()
            .filter(|r| matches!(r.rel.as_str(), "published" | "linked"))
            .filter(|r| matches!(r.source.as_str(), "local" | "cloud"))
            .map(|r| neil_ui::artifacts::Artifact {
                published: r.rel == "published",
                cloud: r.source == "cloud",
                id: r.id,
                url: r.url,
                title: r.title,
                session_id: r.session_id,
                local_file: r.local_file,
                updated_at: r.updated_at,
            })
            .collect(),
        scanned_at: l.scanned_at,
    }
}

#[derive(Clone, Copy)]
enum Scope<'a> {
    Start,
    Running,
    One(&'a str),
}

/// The task: a pass at start, every [`TICK`] over running sessions, and on session end.
pub fn spawn(ctx: &Arc<HubCtx>) {
    let ctx = ctx.clone();
    let Ok(rt) = tokio::runtime::Handle::try_current() else {
        return;
    };
    rt.spawn(neil_core::task::boxed(async move {
        let mut bus = ctx.bus.subscribe();
        let mut nap = Box::pin(sleep(TICK));
        let mut next: Option<(Option<String>, bool)> = Some((None, true)); // (one session, cloud?)
        loop {
            if let Some((one, start)) = next.take() {
                let c = ctx.clone();
                let changed = tokio::task::spawn_blocking(neil_core::task::blocking(move || {
                    let scope = match (&one, start) {
                        (Some(id), _) => Scope::One(id),
                        (None, true) => Scope::Start,
                        (None, false) => Scope::Running,
                    };
                    pass(&c, scope)
                }))
                .await
                .unwrap_or(false);
                if changed {
                    let _ = ctx.changed.send(ViewId::Feed);
                }
            }
            tokio::select! {
                () = &mut nap => {
                    nap = Box::pin(sleep(TICK));
                    next = Some((None, false));
                }
                ev = bus.recv() => match ev {
                    Ok(e) if matches!(e.kind.as_str(), "session.exited" | "session.terminated" | "session.failed" | "session.lost") => {
                        next = Some((Some(e.session_id.as_str().to_string()), false));
                    }
                    Err(tokio::sync::broadcast::error::RecvError::Closed) => return,
                    _ => {}
                }
            }
        }
    }));
}

/// One pass. Returns whether rows changed. Blocking.
fn pass(ctx: &HubCtx, scope: Scope<'_>) -> bool {
    let now = now_unix();
    let Ok(mut sessions) = ctx.db.list_sessions(SessionFilter {
        include_archived: true,
        parent: None,
    }) else {
        return false;
    };
    let vis = (ctx.scope)();
    sessions.retain(|s| vis.visible_at(&s.profile, &s.location, s.repo.as_deref()));
    neil_core::sort::by_key(&mut sessions, |s| std::cmp::Reverse(s.updated_at));
    let home = home();
    let mut changed = 0;
    let mut n = 0;
    for s in &sessions {
        let want = match scope {
            Scope::Start => {
                n += 1;
                n <= START_CAP
            }
            Scope::Running => matches!(s.status, SessionStatus::Running | SessionStatus::Spawning),
            Scope::One(id) => s.id.as_str() == id,
        };
        if want {
            changed += local_session(&ctx.db, &ctx.cfg, &ctx.redactor, s, now, home.as_deref());
        }
    }
    if !matches!(scope, Scope::One(_)) {
        changed += cloud_part(ctx, &sessions, now);
    }
    let _ = ctx.db.set_scan_mark(PASS_KEY, &now.to_string());
    changed > 0
}

fn local_session(
    db: &Db,
    cfg: &neil_core::config::Config,
    red: &Redactor,
    s: &SessionRow,
    now: i64,
    home: Option<&Path>,
) -> usize {
    if s.location != "local" || s.agent != "claude" {
        return 0;
    }
    let (Some(cwd), Some(dir)) = (s.work_dir.as_deref(), config_dir_of(cfg, &s.profile, home))
    else {
        return 0;
    };
    let resume = db
        .resume_info(&s.id)
        .ok()
        .flatten()
        .map(|r| r.claude_session_id)
        .filter(|r| !r.is_empty());
    let mut changed = 0;
    for f in transcript_files(&dir, cwd, s.id.as_str(), resume.as_deref()) {
        changed += local_file(db, red, s, &f.path, now);
    }
    changed
}

/// Read the new complete lines of one transcript file and store what they hold.
fn local_file(db: &Db, red: &Redactor, s: &SessionRow, path: &Path, now: i64) -> usize {
    let key = format!("local:{}", path.display());
    let from = db
        .scan_mark(&key)
        .ok()
        .flatten()
        .and_then(|m| m.parse().ok())
        .unwrap_or(0);
    let Some((found, next)) = read_new(path, from) else {
        return 0;
    };
    let rows = rows_from(&found, &s.profile, s.id.as_str(), "local", now, red);
    let n = db.upsert_artifacts(&rows).unwrap_or_else(|e| {
        tracing::warn!(error = %e, "artifacts: not stored");
        0
    });
    if next != from {
        let _ = db.set_scan_mark(&key, &next.to_string());
    }
    n
}

/// Scan the complete lines of `path` after byte `from` (restart at 0 when the file shrank).
/// Returns what was found and the new offset (after the last newline). `None` when the file
/// cannot be read.
fn read_new(path: &Path, from: u64) -> Option<(Vec<Found>, u64)> {
    let mut f = std::fs::File::open(path).ok()?;
    if !f.metadata().ok()?.is_file() {
        return None;
    }
    let len = f.metadata().ok()?.len();
    let from = if from > len { 0 } else { from };
    if from == len {
        return Some((vec![], from));
    }
    f.seek(SeekFrom::Start(from)).ok()?;
    let mut buf = Vec::new();
    f.take(MAX_READ).read_to_end(&mut buf).ok()?;
    let end = buf.iter().rposition(|b| *b == b'\n').map_or(0, |i| i + 1);
    let mut sc = Scanner::new();
    let mut out = Vec::new();
    for line in buf[..end].split(|b| *b == b'\n') {
        if line.is_empty() || line.len() > MAX_LINE {
            continue;
        }
        if let Ok(v) = serde_json::from_slice::<serde_json::Value>(line) {
            out.extend(sc.feed(&v));
        }
    }
    Some((out, from + end as u64))
}

/// Store rows: one per artifact id (found items merged), titles redacted.
fn rows_from(
    found: &[Found],
    profile: &str,
    session: &str,
    source: &str,
    now: i64,
    red: &Redactor,
) -> Vec<ArtifactRow> {
    let mut by_id: Vec<Found> = Vec::new();
    for f in found {
        match by_id.iter_mut().find(|x| x.id == f.id) {
            Some(x) => *x = merge(x, f),
            None => by_id.push(f.clone()),
        }
    }
    by_id
        .into_iter()
        .map(|f| ArtifactRow {
            profile: profile.to_string(),
            id: f.id,
            url: f.url,
            title: f
                .title
                .map(|t| red.redact(&t))
                .filter(|t| !t.trim().is_empty()),
            rel: f.rel.as_str().to_string(),
            session_id: Some(session.to_string()),
            source: source.to_string(),
            local_file: f.local_file,
            first_seen: now,
            updated_at: f.at.unwrap_or(now),
            seen_at: now,
        })
        .collect()
}

/// At most [`CLOUD_PER_TICK`] cloud sessions whose row moved since their last scan. Stops at
/// the first error (not signed in, policy, CLI too old, ...).
fn cloud_part(ctx: &HubCtx, sessions: &[SessionRow], now: i64) -> usize {
    let logins = crate::source::cloud_api_logins(&ctx.cfg);
    if logins.is_empty() {
        return 0;
    }
    let mut changed = 0;
    let mut done = 0;
    for s in sessions {
        if done >= CLOUD_PER_TICK {
            break;
        }
        let Some(cid) = s.cloud_session_id.as_deref().filter(|c| !c.is_empty()) else {
            continue;
        };
        let Some(login) = logins
            .iter()
            .find(|l| l.profile == s.profile || l.serves.contains(&s.profile))
        else {
            continue;
        };
        let key = format!("cloud:{cid}");
        let mark = s.updated_at.to_string();
        if ctx.db.scan_mark(&key).ok().flatten().as_deref() == Some(mark.as_str()) {
            continue;
        }
        done += 1;
        match neil_backend::cloud_transcript(&login.spec, cid, CLOUD_PAGE) {
            Ok(page) => {
                let found: Vec<Found> =
                    page.entries.into_iter().flat_map(|e| e.artifacts).collect();
                let rows = rows_from(
                    &found,
                    &s.profile,
                    s.id.as_str(),
                    "cloud",
                    now,
                    &ctx.redactor,
                );
                changed += ctx.db.upsert_artifacts(&rows).unwrap_or(0);
                let _ = ctx.db.set_scan_mark(&key, &mark);
            }
            Err(e) => {
                tracing::debug!(error = %e, "artifacts: cloud transcript not read");
                break;
            }
        }
    }
    changed
}

#[cfg(test)]
mod tests {
    use super::*;
    use neil_core::artifacts::Rel;

    fn tmp(name: &str) -> std::path::PathBuf {
        let d = std::env::temp_dir().join(format!("neil-art-{}-{name}", std::process::id()));
        let _ = std::fs::remove_dir_all(&d);
        std::fs::create_dir_all(&d).unwrap();
        d
    }

    #[test]
    fn reads_from_offset_and_only_complete_lines() {
        let d = tmp("off");
        let p = d.join("t.jsonl");
        let l1 = r#"{"type":"assistant","message":{"content":"see https://claude.ai/artifact/abcdefgh12"}}"#;
        let l2 = r#"{"type":"assistant","message":{"content":"and https://claude.ai/artifact/second_id9"}}"#;
        std::fs::write(&p, format!("{l1}\n{}", &l2[..20])).unwrap();
        let (f, n) = read_new(&p, 0).unwrap();
        assert_eq!(f.len(), 1);
        assert_eq!(n as usize, l1.len() + 1);
        std::fs::write(&p, format!("{l1}\n{l2}\n")).unwrap();
        let (f, n2) = read_new(&p, n).unwrap();
        assert_eq!((f.len(), f[0].id.as_str()), (1, "second_id9"));
        assert_eq!(read_new(&p, n2).unwrap(), (vec![], n2));
        // shrunk file restarts
        std::fs::write(&p, format!("{l1}\n")).unwrap();
        assert_eq!(read_new(&p, n2).unwrap().0.len(), 1);
        assert!(read_new(&d.join("none"), 0).is_none());
        let _ = std::fs::remove_dir_all(&d);
    }

    #[test]
    fn window_rows_keep_known_kinds_only() {
        let row = |id: &str, rel: &str, source: &str| ArtifactRow {
            profile: "work".into(),
            id: id.into(),
            url: format!("https://claude.ai/artifact/{id}"),
            title: None,
            rel: rel.into(),
            session_id: Some("s1".into()),
            source: source.into(),
            local_file: None,
            first_seen: 1,
            updated_at: 2,
            seen_at: 3,
        };
        let l = to_ui(
            "work",
            ArtifactsLoad {
                rows: vec![
                    row("aaaaaaaa01", "published", "local"),
                    row("bbbbbbbb02", "linked", "cloud"),
                    row("cccccccc03", "owned", "local"),
                ],
                scanned_at: Some(9),
            },
        );
        assert_eq!(l.profile, "work");
        assert_eq!(l.scanned_at, Some(9));
        let flags: Vec<_> = l.rows.iter().map(|r| (r.published, r.cloud)).collect();
        assert_eq!(flags, [(true, false), (false, true)]);
    }

    #[test]
    fn rows_are_merged_and_redacted() {
        let mk = |rel, title: Option<&str>, at| Found {
            id: "abcdefgh12".into(),
            url: "https://claude.ai/artifact/abcdefgh12".into(),
            title: title.map(str::to_string),
            rel,
            at,
            local_file: None,
        };
        let rows = rows_from(
            &[
                mk(Rel::Linked, None, Some(5)),
                mk(
                    Rel::Published,
                    Some("Report ghp_0123456789abcdefghijABCDEFGHIJ012345"),
                    Some(3),
                ),
            ],
            "p",
            "s1",
            "local",
            100,
            &Redactor::default(),
        );
        assert_eq!(rows.len(), 1);
        assert_eq!(rows[0].rel, "published");
        assert_eq!(rows[0].updated_at, 5);
        assert!(!rows[0].title.as_deref().unwrap().contains("ghp_"));
        assert_eq!(rows[0].session_id.as_deref(), Some("s1"));
    }
}
