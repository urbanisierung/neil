//! The leader tick of reminders, focus end and the daily digest
//! (docs/research/round-3-plan.md §2.6). Every step runs on a blocking thread; the loop
//! only sleeps. A reminder is taken with compare-and-set in the store and claimed in the
//! instance registry (`remind:<activity>:<at>`), so it fires once however many instances
//! run (H24).
use crate::wire::Wire;
use neil_bridge::{NotifyKind, NotifyRequest};
use neil_core::instance::{Slot, slot};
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

fn send(r: NotifyRequest) {
    if let Err(e) = neil_bridge::send_notification(&r) {
        tracing::debug!("reminder notification: {e}");
    }
}

/// One pass at `now` (unix s). Returns how many notifications went out.
pub fn tick(w: &Wire, profile: &str, now: i64, offset: i64) -> usize {
    let mut n = 0;
    if let Some(s) = neil_core::focus::end_if_due(now) {
        send(NotifyRequest::new(NotifyKind::Digest, s.title, s.body));
        n += 1;
    }
    let due = w.db.reminders_due(now, BATCH).unwrap_or_default();
    for d in due {
        let key = format!("remind:{}:{}", d.activity_id, d.remind_at);
        // The registry first: another instance that claimed it fires it.
        match slot(profile, &key, d.remind_at * 1000) {
            Slot::Run => {}
            Slot::Wait => continue,
            Slot::Done => {
                let _ = w.db.reminder_take(d.activity_id, d.remind_at);
                continue;
            }
        }
        if !w
            .db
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
    let _ = w.db.rows_wake(now);
    n += daily_digest(w, profile, now, offset);
    n
}

/// The digest once on the first tick of a local day that has something to say (a quiet day
/// shows nothing), claimed by day across instances.
fn daily_digest(w: &Wire, profile: &str, now: i64, offset: i64) -> usize {
    let Ok(facts) = crate::digest::facts(&w.db, now, 86_400) else {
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

pub fn spawn(w: &Arc<Wire>, profile: String, stop: CancellationToken) {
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
                let off = i64::from(crate::ledger_cmd::local_offset());
                tick(&w, &p, crate::ledger_cmd::now_unix(), off)
            }))
            .await;
        }
    }));
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn text_falls_back_to_the_title() {
        assert_eq!(
            reminder_text("acme/widgets #7", ""),
            ("Reminder: acme/widgets #7".into(), "acme/widgets #7".into())
        );
        assert_eq!(reminder_text("t", "look").1, "look");
    }
}
