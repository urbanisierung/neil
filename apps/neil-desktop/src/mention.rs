//! Mention inbox poller (docs/research/round-3-plan.md §2.4): on the leader instance, one
//! `claude -p` search run per `[mentions] every_secs`, only with `[mentions] enabled = true`.
//! Every found message is stored (`mention_upsert`); only a NEW, locally VERIFIED one sends
//! an OS notification (kind `mention`). Verified threads are filed as Slack activities.
//! The poll cursor (incl. the daily run budget) lives in `ui_kv` under [`KEY`].
use crate::wire::Wire;
use neil_core::config::mentions::{MIN_EVERY_SECS, MentionsCfg};
use neil_storage::{Db, MentionIn};
use neil_subscribe::connector::ClaudeRun;
use neil_subscribe::mention::{Found, MentionCursor, poll};
use serde::{Deserialize, Serialize};
use std::sync::Arc;
use std::time::Duration;
use tokio_util::sync::CancellationToken;

const TICK: Duration = Duration::from_secs(15);
/// `ui_kv` key of the persisted [`State`].
const KEY: &str = "mention.state";

fn now() -> i64 {
    time::OffsetDateTime::now_utc().unix_timestamp()
}

/// What survives a restart: the poll cursor (with its budget) and the last run time.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
struct State {
    last_run: Option<i64>,
    #[serde(flatten)]
    cursor: MentionCursor,
}

/// Due when enabled and `every_secs` (at least the config minimum) passed since the last run.
pub(crate) fn due(cfg: &MentionsCfg, last_run: Option<i64>, at: i64) -> bool {
    cfg.enabled && last_run.is_none_or(|t| at - t >= cfg.every_secs.max(MIN_EVERY_SECS) as i64)
}

/// One row per thread: `<channel>:<thread_ts or ts>`.
pub(crate) fn thread_key(f: &Found) -> String {
    format!("{}:{}", f.channel, f.thread_ts.as_deref().unwrap_or(&f.ts))
}

fn flat(s: &str, max: usize) -> String {
    s.split_whitespace()
        .collect::<Vec<_>>()
        .join(" ")
        .chars()
        .take(max)
        .collect()
}

/// `@ <author>: <first 60 characters of the excerpt>`.
pub(crate) fn activity_title(f: &Found) -> String {
    format!("@ {}: {}", flat(&f.author, 40), flat(&f.excerpt, 60))
}

/// OS notification heading and body for a new verified mention (redacted excerpt only).
pub(crate) fn notification(f: &Found) -> (String, String) {
    let ch = f.channel.trim_start_matches('#');
    (format!("Neil: mention in #{ch}"), flat(&f.excerpt, 200))
}

/// Files the thread as a Slack activity, Unsorted, unless one with that key exists
/// (archived ones too: an archive sticks).
fn file_thread(db: &Db, f: &Found, at: i64) {
    use neil_core::project::{ActivityKind, NewActivity};
    let key = thread_key(f);
    if db
        .activity_by_key(ActivityKind::Slack, &key)
        .ok()
        .flatten()
        .is_some()
    {
        return;
    }
    let a = NewActivity {
        kind: ActivityKind::Slack,
        key,
        title: activity_title(f),
        repo: None,
        account: None,
        parent: None,
    };
    let _ = db.activities_sync(std::slice::from_ref(&a), at);
}

type Notifier = Arc<dyn Fn(neil_bridge::NotifyRequest) + Send + Sync>;

/// Stores what was found and notifies for new verified rows. Blocking (storage).
fn apply(db: &Db, found: &[Found], notify: &Notifier, at: i64) {
    for f in found {
        let m = MentionIn {
            channel: f.channel.clone(),
            ts: f.ts.clone(),
            thread_ts: f.thread_ts.clone(),
            author: f.author.clone(),
            excerpt: f.excerpt.clone(),
            verified: f.verified,
        };
        let Ok(up) = db.mention_upsert(&m, at) else {
            continue;
        };
        // Unverified threads are filed too: the row shows `unverified`, never notifies.
        file_thread(db, f, at);
        if up.notify {
            let (title, body) = notification(f);
            notify(neil_bridge::NotifyRequest::new(
                neil_bridge::NotifyKind::Mention,
                title,
                body,
            ));
        }
    }
    neil_core::activity::data_changed();
}

async fn blocking<T: Send + 'static>(f: impl FnOnce() -> T + Send + 'static) -> Option<T> {
    tokio::task::spawn_blocking(neil_core::task::blocking(f))
        .await
        .ok()
}

/// One tick (leader check is the caller's). Disabled or not due: nothing happens at all.
pub(crate) async fn tick(
    db: &Db,
    cfg: &MentionsCfg,
    run: &dyn ClaudeRun,
    claude_bin: &str,
    notify: &Notifier,
    at: i64,
) {
    if !cfg.enabled {
        return;
    }
    let d = db.clone();
    let Some(Ok(raw)) = blocking(move || d.ui_kv_get(KEY)).await else {
        return;
    };
    let mut st: State = raw
        .and_then(|s| serde_json::from_str(&s).ok())
        .unwrap_or_default();
    if !due(cfg, st.last_run, at) {
        return;
    }
    let res = poll(run, claude_bin, cfg, &mut st.cursor, at).await;
    st.last_run = Some(at);
    let found = match res {
        Ok(f) => f,
        Err(e) => {
            // Errors can quote model output: masked, and never the message text itself.
            tracing::warn!("mentions: {}", crate::subscribe::redactor().redact(&e));
            vec![]
        }
    };
    let (d, notify) = (db.clone(), notify.clone());
    let _ = blocking(move || {
        if let Ok(s) = serde_json::to_string(&st) {
            let _ = d.ui_kv_set(KEY, &s);
        }
        apply(&d, &found, &notify, at);
    })
    .await;
}

pub fn spawn_mentions(w: &Arc<Wire>, stop: CancellationToken) {
    let w = w.clone();
    tokio::spawn(neil_core::task::boxed(async move {
        let notify: Notifier = Arc::new(|r| {
            let _ = neil_bridge::send_notification(&r);
        });
        let mut tick_iv = tokio::time::interval(TICK);
        loop {
            tokio::select! {
                _ = stop.cancelled() => return,
                _ = tick_iv.tick() => {}
            }
            let cfg = w.orchestrator.cfg().mentions.clone();
            // Cheap exits first: no runner, no storage while off or on a follower.
            if !cfg.enabled || !neil_core::instance::is_leader(None) {
                continue;
            }
            let live = crate::subscribe::live(&w);
            tick(
                &w.db,
                &cfg,
                live.claude.as_ref(),
                &live.claude_bin,
                &notify,
                now(),
            )
            .await;
        }
    }));
}

#[cfg(test)]
mod tests {
    use super::*;
    use async_trait::async_trait;
    use std::sync::Mutex;
    use std::sync::atomic::{AtomicUsize, Ordering};

    struct Fake {
        runs: AtomicUsize,
        reply: String,
    }
    #[async_trait]
    impl ClaudeRun for Fake {
        async fn run(&self, _: &str, _: &[String], _: Duration) -> Result<String, String> {
            self.runs.fetch_add(1, Ordering::SeqCst);
            Ok(self.reply.clone())
        }
    }

    fn envelope(msgs: &str) -> String {
        serde_json::json!({"is_error": false, "subtype": "success",
            "result": format!("{{\"messages\":{msgs}}}")})
        .to_string()
    }
    fn fake(msgs: &str) -> Fake {
        Fake {
            runs: AtomicUsize::new(0),
            reply: envelope(msgs),
        }
    }
    fn cfg() -> MentionsCfg {
        MentionsCfg {
            enabled: true,
            user_id: "U0DEMO".into(),
            handle: "@alex".into(),
            ..Default::default()
        }
    }
    fn sink() -> (Notifier, Arc<Mutex<Vec<String>>>) {
        let seen = Arc::new(Mutex::new(vec![]));
        let s = seen.clone();
        let n: Notifier = Arc::new(move |r| s.lock().unwrap().push(r.title.clone()));
        (n, seen)
    }
    fn found(ch: &str, ts: &str, th: Option<&str>) -> Found {
        Found {
            channel: ch.into(),
            ts: ts.into(),
            thread_ts: th.map(Into::into),
            author: "sam".into(),
            excerpt: "hi <@U0DEMO>\nplease look".into(),
            verified: true,
        }
    }
    const T0: i64 = 1_700_000_000;

    #[test]
    fn due_rules() {
        let mut c = cfg();
        assert!(due(&c, None, 0));
        c.every_secs = 300;
        assert!(!due(&c, Some(100), 399));
        assert!(due(&c, Some(100), 400));
        c.every_secs = 1;
        assert!(!due(&c, Some(100), 150), "clamped to the minimum");
        c.enabled = false;
        assert!(!due(&c, None, 0));
    }

    #[test]
    fn keys_titles_and_text() {
        let f = found("C1", "10.1", Some("9.0"));
        assert_eq!(thread_key(&f), "C1:9.0");
        assert_eq!(thread_key(&found("C1", "10.1", None)), "C1:10.1");
        assert_eq!(activity_title(&f), "@ sam: hi <@U0DEMO> please look");
        let mut long = f.clone();
        long.excerpt = "x".repeat(200);
        assert_eq!(activity_title(&long).chars().count(), "@ sam: ".len() + 60);
        let (t, b) = notification(&f);
        assert_eq!(t, "Neil: mention in #C1");
        assert_eq!(b, "hi <@U0DEMO> please look");
    }

    #[tokio::test]
    async fn disabled_runs_nothing_and_writes_nothing() {
        let db = Db::open_in_memory().unwrap();
        let (n, seen) = sink();
        let mut c = cfg();
        c.enabled = false;
        let r = fake("[]");
        tick(&db, &c, &r, "claude", &n, T0).await;
        assert_eq!(r.runs.load(Ordering::SeqCst), 0);
        assert_eq!(db.ui_kv_get(KEY).unwrap(), None);
        assert!(seen.lock().unwrap().is_empty());
    }

    #[tokio::test]
    async fn invented_mention_is_stored_unverified_and_silent() {
        let db = Db::open_in_memory().unwrap();
        let (n, seen) = sink();
        let c = cfg();
        // First poll sets the cursor; the second one runs.
        let r = fake(
            r#"[{"channel":"C1","ts":"1700000100.000100","thread_ts":"","author":"sam","text":"no mention here"}]"#,
        );
        tick(&db, &c, &r, "claude", &n, T0).await;
        assert_eq!(r.runs.load(Ordering::SeqCst), 0);
        tick(&db, &c, &r, "claude", &n, T0 + 600).await;
        assert_eq!(r.runs.load(Ordering::SeqCst), 1);
        let rows = db.mentions_list(10).unwrap();
        assert_eq!(rows.len(), 1);
        assert!(!rows[0].verified);
        assert!(seen.lock().unwrap().is_empty());
        assert!(
            db.activity_by_key(
                neil_core::project::ActivityKind::Slack,
                "C1:1700000100.000100"
            )
            .unwrap()
            .is_some()
        );
    }

    #[tokio::test]
    async fn duplicate_is_one_row_one_notification() {
        let db = Db::open_in_memory().unwrap();
        let (n, seen) = sink();
        let c = cfg();
        let msg = r#"[{"channel":"C1","ts":"1700000100.000100","thread_ts":"","author":"sam","text":"hey <@U0DEMO> look"}]"#;
        let r = fake(msg);
        tick(&db, &c, &r, "claude", &n, T0).await;
        tick(&db, &c, &r, "claude", &n, T0 + 600).await;
        // Same message again, after the next interval (the cursor is persisted in the db).
        tick(&db, &c, &r, "claude", &n, T0 + 1200).await;
        assert_eq!(r.runs.load(Ordering::SeqCst), 2);
        assert_eq!(db.mentions_list(10).unwrap().len(), 1);
        assert_eq!(seen.lock().unwrap().as_slice(), ["Neil: mention in #C1"]);
        let a = db
            .activity_by_key(
                neil_core::project::ActivityKind::Slack,
                "C1:1700000100.000100",
            )
            .unwrap()
            .unwrap();
        assert_eq!(a.title, "@ sam: hey <@U0DEMO> look");
        assert_eq!(a.project_id, None);
        // Not due again inside the interval.
        tick(&db, &c, &r, "claude", &n, T0 + 1300).await;
        assert_eq!(r.runs.load(Ordering::SeqCst), 2);
    }
}
