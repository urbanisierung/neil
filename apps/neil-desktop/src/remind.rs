//! The leader tick of reminders, focus end and the daily digest
//! (docs/research/round-3-plan.md §2.6). Every step runs on a blocking thread; the loop
//! only sleeps. A reminder is taken with compare-and-set in the store and claimed in the
//! instance registry (`remind:<activity>:<at>`), so it fires once however many instances
//! run (H24).
use crate::wire::Wire;
use neil_bridge::{NotifyKind, NotifyRequest};
use neil_core::instance::{Slot, slot};
use neil_storage::Db;
use std::{sync::Arc, time::Duration};
use tokio_util::sync::CancellationToken;

const FIRST_AFTER: Duration = Duration::from_secs(20);
const EVERY: Duration = Duration::from_secs(30);
const BATCH: u32 = 20;

/// Title and body of a due reminder.
pub fn reminder_text(title: &str, text: &str) -> (String, String) {
    let body = if text.is_empty() { title } else { text };
    (format!("Reminder: {title}"), body.to_string())
}

/// The process notifier (`neil_bridge::send_notification`), the path every feature takes:
/// `[notify]`, its kinds, quiet hours and focus apply there.
fn send(r: NotifyRequest) {
    if let Err(e) = neil_bridge::send_notification(&r) {
        tracing::debug!("reminder notification: {e}");
    }
}

/// One pass at `now` (unix s). Returns how many notifications went out.
pub fn tick(w: &Wire, profile: &str, now: i64, offset: i64) -> usize {
    reminders(&w.db, profile, now, &send) + daily_digest(&w.db, profile, now, offset, &send)
}

/// Focus end, due reminders and woken rows of [`tick`], with the store and the sender
/// given (the demo and tests: no digest).
pub fn reminders(db: &Db, profile: &str, now: i64, send: &dyn Fn(NotifyRequest)) -> usize {
    let mut n = 0;
    if let Some(s) = neil_core::focus::end_if_due(now) {
        send(NotifyRequest::new(NotifyKind::Digest, s.title, s.body));
        n += 1;
    }
    let due = db.reminders_due(now, BATCH).unwrap_or_default();
    for d in due {
        let key = format!("remind:{}:{}", d.activity_id, d.remind_at);
        // The registry first: another instance that claimed it fires it.
        match slot(profile, &key, d.remind_at * 1000) {
            Slot::Run => {}
            Slot::Wait => continue,
            Slot::Done => {
                let _ = db.reminder_take(d.activity_id, d.remind_at);
                continue;
            }
        }
        if !db
            .reminder_take(d.activity_id, d.remind_at)
            .unwrap_or(false)
        {
            continue;
        }
        let (t, b) = reminder_text(&d.title, &d.text);
        let mut r = NotifyRequest::new(NotifyKind::Reminder, t, b);
        if let Some(repo) = d.repo {
            r = r.repo(repo);
        }
        send(r);
        n += 1;
    }
    let _ = db.rows_wake(now);
    n
}

/// The digest once on the first tick of a local day that has something to say (a quiet day
/// shows nothing), claimed by day across instances.
fn daily_digest(
    db: &Db,
    profile: &str,
    now: i64,
    offset: i64,
    send: &dyn Fn(NotifyRequest),
) -> usize {
    let Ok(facts) = crate::digest::facts(db, now, 86_400) else {
        return 0;
    };
    if facts.quiet() {
        return 0;
    }
    let key = format!("digest:{}", neil_core::digest::day(now, offset));
    if slot(profile, &key, now * 1000) != Slot::Run {
        return 0;
    }
    let (t, b) = neil_core::digest::text(&facts);
    send(NotifyRequest::new(NotifyKind::Digest, t, b));
    1
}

/// The tick every [`EVERY`]; `digest: false` (the demo, whose store is throwaway) runs only
/// [`reminders`].
pub fn spawn(w: &Arc<Wire>, profile: String, stop: CancellationToken, digest: bool) {
    let w = w.clone();
    tokio::spawn(neil_core::task::boxed(async move {
        let mut wait = FIRST_AFTER;
        loop {
            tokio::select! {
                _ = stop.cancelled() => return,
                _ = tokio::time::sleep(wait) => {}
            }
            wait = EVERY;
            let (w, p) = (w.clone(), profile.clone());
            let _ = tokio::task::spawn_blocking(neil_core::task::blocking(move || {
                let now = crate::ledger_cmd::now_unix();
                if !digest {
                    return reminders(&w.db, &p, now, &send);
                }
                tick(&w, &p, now, i64::from(crate::ledger_cmd::local_offset()))
            }))
            .await;
        }
    }));
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_due_reminder_sends_one_reminder_request() {
        use neil_core::project::{ActivityKind, NewActivity};
        let db = Db::open_in_memory().unwrap();
        let now = 1_797_156_000;
        let row = NewActivity {
            kind: ActivityKind::WatchPr,
            key: "acme/widgets#42".into(),
            title: "Review of acme/widgets#42".into(),
            repo: Some("acme/widgets".into()),
            account: None,
            parent: None,
        };
        db.activities_sync(&[row], now).unwrap();
        let a = db.activities(neil_storage::ActivityScope::All).unwrap()[0].id;
        db.row_remind(a, Some(now + 60), "check CI").unwrap();
        let sent = std::sync::Mutex::new(Vec::<NotifyRequest>::new());
        let rec = |r: NotifyRequest| sent.lock().unwrap().push(r);
        assert_eq!(reminders(&db, "work", now, &rec), 0, "not due yet");
        for t in [now + 60, now + 90] {
            reminders(&db, "work", t, &rec);
        }
        let v = sent.into_inner().unwrap();
        let due: Vec<_> = v
            .iter()
            .filter(|r| r.kind == NotifyKind::Reminder)
            .collect();
        assert_eq!(due.len(), 1, "{v:?}");
        assert_eq!(
            (due[0].title.as_str(), due[0].body.as_str()),
            ("Reminder: Review of acme/widgets#42", "check CI")
        );
        assert_eq!(due[0].repo.as_deref(), Some("acme/widgets"));
    }

    #[test]
    fn text_falls_back_to_the_title() {
        assert_eq!(
            reminder_text("acme/widgets #7", ""),
            ("Reminder: acme/widgets #7".into(), "acme/widgets #7".into())
        );
        assert_eq!(reminder_text("t", "look").1, "look");
    }
}
