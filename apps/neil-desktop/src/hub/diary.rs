//! Diary view: data and writes (plan 3 §3.6). The loader reads sessions, topics, summaries,
//! notes, PR titles, learnings and the ledger's per-session estimate into
//! `neil_core::diary::Data`; [`apply`] stores one write of the window. Text from the user
//! (topic titles, learnings) passes `Redactor` before it is stored.
//!
//! Seam for the end-of-session summariser (stream S8b): it stores a
//! `session_summary(origin = 'proposed')` row, a `session_topic(origin = 'proposed')` row and
//! `learnings(origin = 'summariser', status = 'proposed')` rows through `Db`, then publishes
//! `ViewId::Diary` on `HubCtx::changed`. The view already shows them marked `?` and `y` / `n`
//! decide them ([`apply`]); nothing else needs to change.
use super::HubCtx;
use crate::ledger_cmd::{collect_scoped, local_offset, now_unix};
use neil_core::diary::{self, Data, Entry, Learning, Topic};
use neil_core::ledger::parse::day_string;
use neil_core::sort::Gather;
use neil_runner::Redactor;
use neil_storage::{Db, SessionFilter, SessionRow, SessionStatus};
use neil_ui::views::diary::DiaryCmd;
use neil_ui::views::ledger::model::{By, report, show_usd};
use std::collections::BTreeMap;
use std::sync::Arc;

/// The view's background task: none; the loader reads the database each time.
pub fn spawn(_ctx: &Arc<HubCtx>) {}

/// Children without a topic of their own take the parent's, as `inherited` (never over a
/// `user` row). Idempotent; run before each load.
pub fn inherit(db: &Db, sessions: &[SessionRow]) {
    for s in sessions {
        let Some(p) = &s.parent_id else { continue };
        if db.session_topic(s.id.as_str()).ok().flatten().is_some() {
            continue;
        }
        if let Ok(Some((t, _))) = db.session_topic(p.as_str()) {
            let _ = db.set_session_topic(s.id.as_str(), t, "inherited");
        }
    }
}

fn outcome(db: &Db, s: &SessionRow) -> (String, Vec<String>) {
    let prs = db.prs_for(&s.id).unwrap_or_default();
    let titles = prs
        .iter()
        .filter_map(|p| p.snapshot.get("title").and_then(|t| t.as_str()))
        .filter(|t| !t.is_empty())
        .map(String::from)
        .collect();
    let o = if let Some(p) = prs.iter().find(|p| p.stage == "merged") {
        format!("merged #{}", p.number)
    } else if prs.iter().any(|p| p.stage != "closed") {
        "PR open".into()
    } else if !prs.is_empty() {
        "PR closed".into()
    } else if matches!(
        s.status,
        SessionStatus::Exited
            | SessionStatus::Failed
            | SessionStatus::Terminated
            | SessionStatus::Archived
    ) {
        "no PR".into()
    } else {
        String::new()
    };
    (o, titles)
}

/// The diary now. Called on a blocking thread.
pub fn load(ctx: &HubCtx) -> Data {
    let (offset, now) = (local_offset(), now_unix());
    build(&ctx.db, &ctx.cfg, &ctx.scope, offset, now)
}

pub(crate) fn build(
    db: &Db,
    cfg: &neil_core::config::Config,
    scope: &neil_core::scope_filter::ScopeFn,
    offset: i32,
    now: i64,
) -> Data {
    let scope = scope();
    let mut sessions = db
        .list_sessions(SessionFilter {
            include_archived: true,
            parent: None,
        })
        .unwrap_or_default();
    let hidden: std::collections::HashSet<String> = sessions
        .iter()
        .filter(|s| !scope.visible_at(&s.profile, &s.location, s.repo.as_deref()))
        .map(|s| s.id.as_str().to_string())
        .collect();
    sessions.retain(|s| !hidden.contains(s.id.as_str()));
    inherit(db, &sessions);
    let topics: Vec<Topic> = db
        .list_topics()
        .unwrap_or_default()
        .into_iter()
        .map(|t| Topic {
            id: t.id,
            parent: t.parent_id,
            title: t.title,
            archived: t.archived_at.is_some(),
        })
        .collect();
    let st: BTreeMap<String, (i64, String)> = db
        .list_session_topics()
        .unwrap_or_default()
        .into_iter()
        .map(|(s, t, o)| (s, (t, o)))
        .gather();
    let sums: BTreeMap<String, _> = db
        .list_session_summaries()
        .unwrap_or_default()
        .into_iter()
        .map(|s| (s.session_id.clone(), s))
        .gather();
    let led = collect_scoped(db, cfg, offset, now, Some(&*scope));
    let rep = report(
        &led,
        &("0000-00-00".into(), "9999-99-99".into()),
        By::Session,
    );
    let cost: BTreeMap<String, (String, f64)> = rep
        .lines
        .iter()
        .filter_map(|l| {
            let id = l.session.as_ref()?.as_str().to_string();
            let u = show_usd(l.usd);
            (!u.is_empty()).then(|| (id, (u, l.usd.value())))
        })
        .collect();
    let entries = sessions
        .iter()
        .map(|s| {
            let id = s.id.as_str().to_string();
            let (outcome, pr_titles) = outcome(db, s);
            let note = db.get_overlay(&s.id).ok().and_then(|o| o.note);
            let t = st.get(&id);
            let sm = sums.get(&id);
            Entry {
                parent_id: s.parent_id.as_ref().map(|p| p.as_str().to_string()),
                title: s.title.clone(),
                repo: s.repo.clone(),
                work_dir: s.work_dir.clone(),
                profile: s.profile.clone(),
                location: s.location.clone(),
                created_at: s.created_at,
                updated_at: s.updated_at,
                archived: s.archived_at.is_some(),
                topic: t.map(|t| t.0),
                topic_origin: t.map(|t| t.1.clone()),
                note: note.filter(|n| !n.trim().is_empty()),
                summary: sm.map(|s| s.text.clone()),
                summary_origin: sm.map(|s| s.origin.clone()),
                pr_titles,
                outcome,
                cost: cost.get(&id).map(|c| c.0.clone()).unwrap_or_default(),
                cost_usd: cost.get(&id).map(|c| c.1),
                id,
            }
        })
        .collect();
    let learnings = db
        .list_learnings(None)
        .unwrap_or_default()
        .into_iter()
        .filter(|l| l.session_id.as_ref().is_none_or(|s| !hidden.contains(s)))
        .map(|l| Learning {
            id: l.id,
            session_id: l.session_id,
            topic_id: l.topic_id,
            kind: l.kind,
            text: l.text,
            status: l.status,
            origin: l.origin,
            created_at: l.created_at,
            decided_at: l.decided_at,
        })
        .collect();
    Data {
        entries,
        topics,
        learnings,
        offset,
        today: day_string(now, offset).unwrap_or_default(),
    }
}

/// Find the topic `title` under `parent`, or create it (compared without case).
pub(crate) fn ensure_topic(
    db: &Db,
    parent: Option<i64>,
    title: &str,
    now: i64,
) -> Result<i64, String> {
    let existing = db
        .list_topics()
        .map_err(|e| e.to_string())?
        .into_iter()
        .find(|t| {
            t.parent_id == parent
                && t.archived_at.is_none()
                && t.title.to_lowercase() == title.to_lowercase()
        });
    match existing {
        Some(t) => Ok(t.id),
        None => db
            .create_topic(parent, title, now)
            .map_err(|e| e.to_string()),
    }
}

/// Store one diary write. Returns the toast text.
pub fn apply(db: &Db, red: &Redactor, cmd: DiaryCmd, now: i64) -> Result<String, String> {
    let err = |e: neil_storage::StorageError| e.to_string();
    match cmd {
        DiaryCmd::AssignTopic { id, path } => {
            let (area, topic) = diary::parse_topic_path(&red.redact(&path))
                .map_err(|e| format!("Topic not set: {e:?}"))?;
            let a = ensure_topic(db, None, &area, now)?;
            let leaf = match &topic {
                Some(t) => ensure_topic(db, Some(a), t, now)?,
                None => a,
            };
            db.set_session_topic(id.as_str(), leaf, "user")
                .map_err(err)?;
            Ok(format!(
                "Topic: {}",
                topic.map_or(area.clone(), |t| format!("{area} / {t}"))
            ))
        }
        DiaryCmd::AcceptTopic(id) => {
            let (t, _) = db
                .session_topic(id.as_str())
                .map_err(err)?
                .ok_or("No topic to accept")?;
            db.set_session_topic(id.as_str(), t, "user").map_err(err)?;
            Ok("Topic accepted".into())
        }
        DiaryCmd::RejectTopic(id) => {
            db.clear_session_topic(id.as_str()).map_err(err)?;
            Ok("Topic rejected".into())
        }
        DiaryCmd::AcceptSummary(id) => {
            let mut s = db
                .session_summary(id.as_str())
                .map_err(err)?
                .ok_or("No summary to accept")?;
            s.origin = "accepted".into();
            db.put_session_summary(&s).map_err(err)?;
            Ok("Summary accepted".into())
        }
        DiaryCmd::RejectSummary(id) => {
            db.delete_session_summary(id.as_str()).map_err(err)?;
            Ok("Summary rejected".into())
        }
        DiaryCmd::AddLearning { id, text } => {
            let (kind, text) = diary::parse_learning(&text);
            let text = red.redact(&text);
            if text.trim().is_empty() {
                return Err("Nothing to save".into());
            }
            let topic = match &id {
                Some(i) => db.session_topic(i.as_str()).map_err(err)?.map(|t| t.0),
                None => None,
            };
            db.add_learning(
                id.as_ref().map(|i| i.as_str()),
                topic,
                &kind,
                &text,
                "accepted",
                "user",
                now,
            )
            .map_err(err)?;
            Ok(format!("Saved {kind}"))
        }
        DiaryCmd::DecideLearning { id, status } => {
            db.set_learning_status(id, status, now).map_err(err)?;
            Ok(format!("Learning {status}"))
        }
        // Queued by `Hub::diary` before it reaches here; no write.
        DiaryCmd::Summarise(_) => Err("Summariser not available here".into()),
        DiaryCmd::EditLearning { id, text } => {
            let (_, text) = diary::parse_learning(&text);
            db.set_learning_text(id, &red.redact(&text)).map_err(err)?;
            Ok("Learning updated".into())
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use neil_core::Light;

    fn session(id: &str, parent: Option<&str>) -> SessionRow {
        SessionRow {
            id: id.parse().unwrap(),
            parent_id: parent.map(|p| p.parse().unwrap()),
            env_id: "default".into(),
            repo: Some("acme/api".into()),
            title: format!("title {id}"),
            status: SessionStatus::Running,
            state: String::new(),
            light: Light::Green,
            pid: None,
            cloud_session_id: None,
            prompt_sha: String::new(),
            created_at: 1_796_256_000,
            updated_at: 1_796_259_600,
            archived_at: None,
            profile: "default".into(),
            location: "local".into(),
            work_dir: Some("/work/api".into()),
            agent: "claude".into(),
        }
    }

    fn id(s: &str) -> neil_core::SessionId {
        s.parse().unwrap()
    }

    fn setup() -> Db {
        let db = Db::open_in_memory().unwrap();
        db.insert_session(&session("p1", None)).unwrap();
        db.insert_session(&session("c1", Some("p1"))).unwrap();
        db
    }

    #[test]
    fn typing_a_path_creates_area_and_topic_once() {
        let db = setup();
        let red = Redactor::default();
        let path = || DiaryCmd::AssignTopic {
            id: id("p1"),
            path: "payments / retries".into(),
        };
        apply(&db, &red, path(), 5).unwrap();
        apply(&db, &red, path(), 6).unwrap();
        let t = db.list_topics().unwrap();
        assert_eq!(t.len(), 2, "{t:?}");
        assert_eq!(t[1].parent_id, Some(t[0].id));
        // A different case reuses it too.
        apply(
            &db,
            &red,
            DiaryCmd::AssignTopic {
                id: id("c1"),
                path: "Payments / Retries".into(),
            },
            7,
        )
        .unwrap();
        assert_eq!(db.list_topics().unwrap().len(), 2);
    }

    #[test]
    fn a_child_of_a_child_is_refused() {
        let db = setup();
        let r = apply(
            &db,
            &Redactor::default(),
            DiaryCmd::AssignTopic {
                id: id("p1"),
                path: "a / b / c".into(),
            },
            1,
        );
        assert!(r.is_err());
        assert!(db.list_topics().unwrap().is_empty());
    }

    #[test]
    fn a_child_inherits_and_user_wins() {
        let db = setup();
        let red = Redactor::default();
        apply(
            &db,
            &red,
            DiaryCmd::AssignTopic {
                id: id("p1"),
                path: "payments".into(),
            },
            1,
        )
        .unwrap();
        let sessions = db
            .list_sessions(SessionFilter {
                include_archived: true,
                parent: None,
            })
            .unwrap();
        inherit(&db, &sessions);
        let (t, o) = db.session_topic("c1").unwrap().unwrap();
        assert_eq!(o, "inherited");
        // A user assignment replaces it; a later inherited write does not replace the user.
        apply(
            &db,
            &red,
            DiaryCmd::AssignTopic {
                id: id("c1"),
                path: "docs".into(),
            },
            2,
        )
        .unwrap();
        assert!(!db.set_session_topic("c1", t, "inherited").unwrap());
        assert_eq!(db.session_topic("c1").unwrap().unwrap().1, "user");
        inherit(&db, &sessions);
        assert_eq!(db.session_topic("c1").unwrap().unwrap().1, "user");
    }

    #[test]
    fn learnings_are_parsed_masked_decided_and_visible_in_both_places() {
        let db = setup();
        let red = Redactor::default();
        apply(
            &db,
            &red,
            DiaryCmd::AssignTopic {
                id: id("p1"),
                path: "payments / retries".into(),
            },
            1,
        )
        .unwrap();
        apply(
            &db,
            &red,
            DiaryCmd::AddLearning {
                id: Some(id("p1")),
                text: "rule: use ghp_abcdefghijklmnopqrstuvwxyz0123456789 never".into(),
            },
            10,
        )
        .unwrap();
        let l = db.list_learnings(None).unwrap();
        assert_eq!(l[0].kind, "rule");
        assert!(
            !l[0]
                .text
                .contains("ghp_abcdefghijklmnopqrstuvwxyz0123456789"),
            "{}",
            l[0].text
        );
        assert!(l[0].topic_id.is_some());
        apply(
            &db,
            &red,
            DiaryCmd::DecideLearning {
                id: l[0].id,
                status: "rejected",
            },
            20,
        )
        .unwrap();
        let l = db.list_learnings(None).unwrap();
        assert_eq!(
            (l[0].status.as_str(), l[0].decided_at),
            ("rejected", Some(20))
        );
        // The one row feeds the Ledger mode and the Diary inspector alike (one `Data`).
        let d = build(
            &db,
            &neil_core::config::Config::default(),
            &neil_core::scope_filter::ScopeFilter::noop_fn(),
            0,
            1_796_300_000,
        );
        assert_eq!(d.learnings.len(), 1);
        let topic = d.learnings[0].topic_id.unwrap();
        assert_eq!(neil_ui::views::diary::learnings_of(&d, topic).len(), 1);
        // Editing keeps redaction.
        apply(
            &db,
            &red,
            DiaryCmd::EditLearning {
                id: l[0].id,
                text: "plain".into(),
            },
            30,
        )
        .unwrap();
        assert_eq!(db.list_learnings(None).unwrap()[0].text, "plain");
    }

    #[test]
    fn archived_sessions_are_in_the_data_and_notes_and_prs_found() {
        let db = setup();
        let mut a = session("a1", None);
        a.archived_at = Some(1_796_270_000);
        a.status = SessionStatus::Archived;
        db.insert_session(&a).unwrap();
        db.set_overlay(&neil_storage::OverlayRow {
            session_id: id("a1"),
            pinned: false,
            muted: false,
            note: Some("check dead-letter queue".into()),
            snooze_until: None,
        })
        .unwrap();
        db.upsert_pr(&neil_storage::PrTrackerRow {
            session_id: id("a1"),
            repo: "acme/api".into(),
            number: 482,
            stage: "merged".into(),
            problems: serde_json::json!([]),
            snapshot: serde_json::json!({"title": "Cap backoff"}),
            updated_at: 1,
        })
        .unwrap();
        let d = build(
            &db,
            &neil_core::config::Config::default(),
            &neil_core::scope_filter::ScopeFilter::noop_fn(),
            0,
            1_796_300_000,
        );
        let e = d.entries.iter().find(|e| e.id == "a1").unwrap();
        assert!(e.archived);
        assert_eq!(e.note.as_deref(), Some("check dead-letter queue"));
        assert_eq!(e.pr_titles, ["Cap backoff"]);
        assert_eq!(e.outcome, "merged #482");
        assert!(diary::matches_entry(e, &d.topics, "dead-letter"));
        assert!(diary::matches_entry(e, &d.topics, "cap backoff"));
    }

    #[test]
    fn proposed_topic_and_summary_are_decided() {
        let db = setup();
        let red = Redactor::default();
        let t = db.create_topic(None, "docs", 1).unwrap();
        db.set_session_topic("p1", t, "proposed").unwrap();
        db.put_session_summary(&neil_storage::SessionSummaryRow {
            session_id: "p1".into(),
            text: "did x".into(),
            origin: "proposed".into(),
            model: "m".into(),
            created_at: 1,
        })
        .unwrap();
        apply(&db, &red, DiaryCmd::AcceptTopic(id("p1")), 2).unwrap();
        assert_eq!(db.session_topic("p1").unwrap().unwrap().1, "user");
        apply(&db, &red, DiaryCmd::AcceptSummary(id("p1")), 2).unwrap();
        assert_eq!(
            db.session_summary("p1").unwrap().unwrap().origin,
            "accepted"
        );
        apply(&db, &red, DiaryCmd::RejectSummary(id("p1")), 3).unwrap();
        assert!(db.session_summary("p1").unwrap().is_none());
        apply(&db, &red, DiaryCmd::RejectTopic(id("p1")), 3).unwrap();
        assert!(db.session_topic("p1").unwrap().is_none());
    }
}
