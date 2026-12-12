//! PR subscriptions (docs/SUBSCRIPTIONS.md, "PR subscriptions (lanes)"): polls each stored
//! subscription read-only through `gh`, files matching PRs as WatchPr activities in the
//! subscription's project and announces a PR once when it becomes ready.
use crate::wire::Wire;
use neil_storage::{PrMatch, PrSubRow};
use std::sync::Arc;
use std::time::Duration;
use tokio_util::sync::CancellationToken;

const TICK: Duration = Duration::from_secs(15);

fn now() -> i64 {
    time::OffsetDateTime::now_utc().unix_timestamp()
}

/// What a successful poll means: the PRs to announce and file now, the new `notified` set
/// (closed PRs pruned) and whether an OS notification is wanted. The first poll of a
/// subscription (`last_run` is `None`) is a baseline: it files but never announces.
pub(crate) fn plan(sub: &PrSubRow, matches: &[PrMatch]) -> (Vec<u64>, Vec<u64>, bool) {
    let newly: Vec<u64> = (matches.iter())
        .filter(|m| m.ready && !sub.notified.contains(&m.number))
        .map(|m| m.number)
        .collect();
    let mut notified: Vec<u64> = (sub.notified.iter().copied())
        .chain(newly.iter().copied())
        .filter(|n| matches.iter().any(|m| m.number == *n))
        .collect();
    notified.sort_unstable();
    notified.dedup();
    let announce = sub.notify && sub.last_run.is_some();
    (newly, notified, announce)
}

fn due(sub: &PrSubRow, at: i64) -> bool {
    !sub.paused
        && sub
            .last_run
            .is_none_or(|t| at - t >= sub.interval_secs() as i64)
}

/// The kind a subscription files: issues for "assigned to me", watched PRs otherwise.
pub(crate) fn kind_of(sub: &PrSubRow) -> neil_core::project::ActivityKind {
    use neil_core::project::ActivityKind;
    if sub.condition == "assigned" {
        ActivityKind::Issue
    } else {
        ActivityKind::WatchPr
    }
}

/// The OS notification's heading for a newly matched item of `sub`.
pub(crate) fn heading(sub: &PrSubRow) -> &'static str {
    match sub.condition.as_str() {
        "open" => "Neil: new PR",
        "review" => "Neil: review requested",
        "assigned" => "Neil: issue assigned to you",
        _ => "Neil: PR ready to merge",
    }
}

/// Files `<repo>#<n>` as a WatchPr (or Issue) activity in the subscription's project unless
/// an activity with that key exists (archived ones too: an archive sticks).
fn file_pr(db: &neil_storage::Db, sub: &PrSubRow, number: u64, title: &str, at: i64) {
    use neil_core::project::NewActivity;
    let kind = kind_of(sub);
    let key = format!("{}#{number}", sub.repo.to_ascii_lowercase());
    if db.activity_by_key(kind, &key).ok().flatten().is_some() {
        return;
    }
    let title = if kind == neil_core::project::ActivityKind::Issue && !title.is_empty() {
        format!("#{number} {title}")
    } else {
        key.clone()
    };
    let a = NewActivity {
        kind,
        key: key.clone(),
        title,
        repo: Some(sub.repo.clone()),
        account: None,
        parent: None,
    };
    if db.activities_sync(std::slice::from_ref(&a), at).is_err() {
        return;
    }
    if let Ok(Some(row)) = db.activity_by_key(kind, &key) {
        let _ = db.activity_file(row.id, Some(sub.project_id), at);
    }
}

fn title_of(matches: &[PrMatch], n: u64) -> String {
    (matches.iter().find(|m| m.number == n)).map_or_else(String::new, |m| m.title.clone())
}

/// Stores one poll's outcome and announces what is new. Blocking (storage, notification).
fn apply(w: &Wire, sub: &PrSubRow, res: Result<Vec<PrMatch>, String>, at: i64) {
    let matches = match res {
        Err(e) => {
            let _ =
                w.db.pr_sub_polled(sub.id, at, &e, &sub.matches, &sub.notified);
            neil_core::activity::data_changed();
            return;
        }
        Ok(m) => m,
    };
    let (newly, notified, announce) = plan(sub, &matches);
    for n in &newly {
        file_pr(&w.db, sub, *n, &title_of(&matches, *n), at);
    }
    let _ = w.db.pr_sub_polled(sub.id, at, "", &matches, &notified);
    if announce {
        let (head, redactor) = (heading(sub), crate::subscribe::redactor());
        for n in &newly {
            let title = title_of(&matches, *n);
            let r = neil_bridge::NotifyRequest::new(
                neil_bridge::NotifyKind::Subscription,
                head,
                format!("{}#{n} {title}", sub.repo),
            );
            let _ = neil_bridge::send_notification(&r);
            let data = serde_json::json!({
                "sub": format!("pr:{}", sub.id), "repo": sub.repo, "number": n, "title": title
            });
            if let Ok(host) = w.db.sub_host(at) {
                let e = crate::source::redacted(neil_core::NewEvent {
                    session_id: host,
                    kind: "gh.pr_ready".into(),
                    data: serde_json::from_str(&redactor.redact(&data.to_string())).unwrap_or(data),
                });
                if let Ok(ev) = w.db.append_event(&e, at) {
                    w.bus.publish(ev);
                }
            }
        }
    }
    neil_core::activity::data_changed();
}

pub fn spawn_pr_subs(w: &Arc<Wire>, stop: CancellationToken) {
    let w = w.clone();
    tokio::spawn(neil_core::task::boxed(async move {
        let mut tick = tokio::time::interval(TICK);
        loop {
            tokio::select! {
                _ = stop.cancelled() => return,
                _ = tick.tick() => {}
            }
            let w1 = w.clone();
            let Ok(Ok(subs)) =
                tokio::task::spawn_blocking(neil_core::task::blocking(move || w1.db.pr_subs()))
                    .await
            else {
                continue;
            };
            for sub in subs.into_iter().filter(|s| due(s, now())) {
                if stop.is_cancelled() {
                    return;
                }
                let res =
                    neil_github::pr_subs::poll(&w.runner, crate::subscribe::redactor(), &sub).await;
                let w2 = w.clone();
                let _ = tokio::task::spawn_blocking(neil_core::task::blocking(move || {
                    apply(&w2, &sub, res, now())
                }))
                .await;
            }
        }
    }));
}

#[cfg(test)]
mod tests {
    use super::*;

    fn m(n: u64, ready: bool) -> PrMatch {
        PrMatch {
            number: n,
            title: format!("PR {n}"),
            ready,
            reasons: String::new(),
        }
    }
    fn sub(last_run: Option<i64>, notified: &[u64]) -> PrSubRow {
        PrSubRow {
            repo: "acme/widgets".into(),
            last_run,
            notified: notified.to_vec(),
            ..Default::default()
        }
    }

    #[test]
    fn first_poll_is_a_baseline_without_notification() {
        let (newly, notified, announce) = plan(&sub(None, &[]), &[m(1, true), m(2, false)]);
        assert_eq!(newly, [1]);
        assert_eq!(notified, [1]);
        assert!(!announce);
    }

    #[test]
    fn each_pr_is_announced_once() {
        let s = sub(Some(10), &[1]);
        let (newly, notified, announce) = plan(&s, &[m(1, true), m(2, true)]);
        assert_eq!(newly, [2]);
        assert_eq!(notified, [1, 2]);
        assert!(announce);
        let (newly, ..) = plan(&sub(Some(20), &[1, 2]), &[m(1, true), m(2, true)]);
        assert!(newly.is_empty());
    }

    #[test]
    fn closed_prs_are_pruned_and_notify_off_is_silent() {
        let mut s = sub(Some(10), &[1, 5]);
        let (_, notified, _) = plan(&s, &[m(1, false)]);
        assert_eq!(notified, [1]);
        s.notify = false;
        assert!(!plan(&s, &[m(2, true)]).2);
    }

    #[test]
    fn assigned_files_issues_and_review_says_so() {
        let mut s = sub(None, &[]);
        assert_eq!(kind_of(&s), neil_core::project::ActivityKind::WatchPr);
        s.condition = "assigned".into();
        assert_eq!(kind_of(&s), neil_core::project::ActivityKind::Issue);
        assert_eq!(heading(&s), "Neil: issue assigned to you");
        s.condition = "review".into();
        assert_eq!(kind_of(&s), neil_core::project::ActivityKind::WatchPr);
        assert_eq!(heading(&s), "Neil: review requested");
    }

    #[test]
    fn a_review_request_notifies_once_and_clears_after_the_review() {
        let mut s = sub(Some(10), &[]);
        s.condition = "review".into();
        let (newly, notified, announce) = plan(&s, &[m(7, true)]);
        assert_eq!((newly.as_slice(), announce), (&[7][..], true));
        s.notified = notified;
        // Still requested: no second notification.
        assert!(plan(&s, &[m(7, true)]).0.is_empty());
        // Reviewed: the search drops it, and it is forgotten.
        let (_, notified, _) = plan(&s, &[]);
        assert!(notified.is_empty());
    }

    #[test]
    fn due_by_interval_and_pause() {
        let mut s = sub(None, &[]);
        assert!(due(&s, 0));
        s.last_run = Some(100);
        s.every_secs = 300;
        assert!(!due(&s, 399));
        assert!(due(&s, 400));
        s.paused = true;
        assert!(!due(&s, 10_000));
    }
}
