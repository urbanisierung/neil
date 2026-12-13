//! `ThreadPort` over Claude's Slack connector, and the keyed Slack steps of the review loop
//! (docs/research/round-3-plan.md §2.3; H24, H26, H27, H28). Every method is slow (one model
//! run): call from a job thread, never the UI thread. Wired by `tui17-eval`.
#![allow(dead_code)] // no caller until the eval lane wires the loop

use neil_bridge::thread::{
    ClaudeLook, guard_text, is_ambiguous, map_post_err, reply_text, root_text, to_ref,
};
use neil_bridge::{ClaudeSlack, SlackPoster, SlackRun};
use neil_core::review_loop::{Looked, PortError, Step, ThreadPort, ThreadRef};
use neil_runner::Redactor;
use neil_storage::{Db, ThreadWatchRow, step_key};
use neil_subscribe::thread_watch::{DEFAULT_DAILY_CAP, Decision, Watch};
use std::sync::Arc;

const MODEL: &str = "haiku";
const BUDGET_USD: f64 = 0.10;

/// The real port. `owners`: Slack user ids and names of the owner (`[mentions] user_id`,
/// `handle`); their messages are never findings.
pub struct SlackThreadPort {
    poster: ClaudeSlack,
    reader: ClaudeLook,
    owners: Vec<String>,
    rt: tokio::runtime::Handle,
}

impl SlackThreadPort {
    pub fn new(
        run: Arc<dyn SlackRun>,
        server: &str,
        owners: Vec<String>,
        rt: tokio::runtime::Handle,
    ) -> Self {
        Self {
            poster: ClaudeSlack::new(run.clone(), server, MODEL, BUDGET_USD),
            reader: ClaudeLook::new(run, server, MODEL, BUDGET_USD),
            owners,
            rt,
        }
    }

    #[cfg(feature = "app-handle")]
    pub fn from_wire(w: &crate::wire::Wire, owners: Vec<String>) -> Result<Self, PortError> {
        let (run, server) = crate::slack_post::parts(w).map_err(PortError::Failed)?;
        Ok(Self::new(
            run,
            &server,
            owners,
            tokio::runtime::Handle::current(),
        ))
    }
}

impl ThreadPort for SlackThreadPort {
    // `block_on` on a handle: the caller is a job thread outside the runtime.
    fn post_root(&self, channel: &str, text: &str) -> Result<ThreadRef, PortError> {
        if !neil_bridge::valid_slack_channel(channel) {
            return Err(PortError::Failed("bad channel".into()));
        }
        let t = guard_text(&Redactor::default(), text)?;
        self.rt
            .block_on(self.poster.post_message(channel, &t, None))
            .map(to_ref)
            .map_err(map_post_err)
    }

    fn reply(&self, thread: &ThreadRef, text: &str) -> Result<(), PortError> {
        let t = guard_text(&Redactor::default(), text)?;
        self.rt
            .block_on(
                self.poster
                    .post_message(&thread.channel, &t, Some(&thread.ts)),
            )
            .map(|_| ())
            .map_err(map_post_err)
    }

    fn look(&self, thread: &ThreadRef, cursor: &str) -> Result<Looked, PortError> {
        self.rt.block_on(
            self.reader
                .look(thread, cursor, &self.owners, &Redactor::default()),
        )
    }
}

/// The key of an outward step: `(repo, pr, head_sha)` (H24).
#[derive(Clone, Copy)]
pub struct Key<'a> {
    pub repo: &'a str,
    pub pr: i64,
    pub sha: &'a str,
}

/// Posts the root once per `(repo, pr, head_sha)` (H24) and starts watching the thread. A
/// second call returns the same thread and posts nothing.
pub fn post_root_once(
    db: &Db,
    port: &dyn ThreadPort,
    k: Key<'_>,
    channel: &str,
    pr_url: &str,
    now: i64,
) -> Result<ThreadRef, PortError> {
    let Key { repo, pr, sha } = k;
    let key = step_key(repo, pr, sha);
    let store = |e: neil_storage::StorageError| PortError::Failed(e.to_string());
    if let Some(w) = db.thread_watch_by_key(&key).map_err(store)? {
        return Ok(ThreadRef::new(w.channel, w.ts));
    }
    let text = root_text(pr_url)?;
    let step = Step::SlackRoot.as_str();
    if !db
        .thread_claim_step(repo, pr, sha, step, now)
        .map_err(store)?
    {
        return Err(PortError::Failed(
            "root step already taken, but no thread known; check the channel".into(),
        ));
    }
    match port.post_root(channel, &text) {
        Ok(t) => {
            db.thread_watch_add(&ThreadWatchRow::new(&t.channel, &t.ts, &key, now))
                .map_err(store)?;
            Ok(t)
        }
        Err(e) => {
            if !is_ambiguous(&e) {
                db.thread_release_step(repo, pr, sha, step).map_err(store)?;
            }
            Err(e)
        }
    }
}

/// Posts the "fixed" reply once per `(repo, pr, head_sha)`. A failed reply gives the step
/// back, so a retry posts only the reply, never a second root. `Ok(false)`: already posted.
pub fn reply_once(
    db: &Db,
    port: &dyn ThreadPort,
    thread: &ThreadRef,
    k: Key<'_>,
    findings: usize,
    now: i64,
) -> Result<bool, PortError> {
    let Key { repo, pr, sha } = k;
    let store = |e: neil_storage::StorageError| PortError::Failed(e.to_string());
    let text = reply_text(sha, findings)?;
    let step = Step::SlackReply.as_str();
    if !db
        .thread_claim_step(repo, pr, sha, step, now)
        .map_err(store)?
    {
        return Ok(false);
    }
    match port.reply(thread, &text) {
        Ok(()) => Ok(true),
        Err(e) => {
            if !is_ambiguous(&e) {
                db.thread_release_step(repo, pr, sha, step).map_err(store)?;
            }
            Err(e)
        }
    }
}

/// What one pass over a watch did.
#[derive(Debug, PartialEq, Eq)]
pub enum LookOutcome {
    /// Not due yet.
    Waiting(i64),
    /// Looked; the findings (maybe none).
    Looked(Looked),
    /// The day's cap is spent; the state now reads `capped`.
    Capped,
    /// 24 h passed; the watch is over.
    Expired,
}

fn watch_of(w: &ThreadWatchRow) -> Watch {
    Watch {
        started: w.started,
        attempt: w.attempt,
        next_look: w.next_look,
        looks_today: w.looks_today,
        day: w.day,
    }
}

/// One look at a watched thread when it is due (or `force`: "look now", which never lifts
/// the cap or the 24 h stop). Saves the new poll state. A failed look still counts, so a
/// broken connector cannot loop past the cap (H28).
pub fn look_once(
    db: &Db,
    port: &dyn ThreadPort,
    w: &mut ThreadWatchRow,
    cap: u32,
    force: bool,
    now: i64,
) -> Result<LookOutcome, PortError> {
    let store = |e: neil_storage::StorageError| PortError::Failed(e.to_string());
    if w.state != "watching" {
        return Ok(match w.state.as_str() {
            "capped" => LookOutcome::Capped,
            _ => LookOutcome::Expired,
        });
    }
    let mut c = watch_of(w);
    if force {
        c.look_now(now);
    }
    match c.decide(now, cap) {
        Decision::Wait(t) => return Ok(LookOutcome::Waiting(t)),
        Decision::Capped => {
            w.state = "capped".into();
            db.thread_watch_save(w).map_err(store)?;
            return Ok(LookOutcome::Capped);
        }
        Decision::Expired => {
            w.state = "expired".into();
            db.thread_watch_save(w).map_err(store)?;
            return Ok(LookOutcome::Expired);
        }
        Decision::Look => {}
    }
    let res = port.look(&ThreadRef::new(&w.channel, &w.ts), &w.cursor);
    let found = res.as_ref().is_ok_and(|l| !l.findings.is_empty());
    c.after_look(now, found);
    w.attempt = c.attempt;
    w.next_look = c.next_look;
    w.looks_today = c.looks_today;
    w.day = c.day;
    match &res {
        Ok(l) => {
            w.cursor = l.cursor.clone();
            w.last_error.clear();
        }
        Err(e) => w.last_error = e.to_string().chars().take(200).collect(),
    }
    db.thread_watch_save(w).map_err(store)?;
    res.map(LookOutcome::Looked)
}

/// The daily cap from config is not a key yet: the plan default (24 per thread per day).
pub const fn daily_cap() -> u32 {
    DEFAULT_DAILY_CAP
}

#[cfg(test)]
mod tests {
    use super::*;
    use neil_core::review_loop::{Finding, FindingSource, MockCall, MockThread};

    const URL: &str = "https://github.com/acme/widgets/pull/7";
    const SHA: &str = "abc1234def";
    const T0: i64 = 1_700_000_000;

    fn key(pr: i64) -> Key<'static> {
        Key {
            repo: "acme/widgets",
            pr,
            sha: SHA,
        }
    }
    fn roots(m: &MockThread) -> usize {
        m.calls()
            .iter()
            .filter(|c| matches!(c, MockCall::PostRoot { .. }))
            .count()
    }
    fn replies(m: &MockThread) -> usize {
        m.calls()
            .iter()
            .filter(|c| matches!(c, MockCall::Reply { .. }))
            .count()
    }
    fn finding() -> Finding {
        Finding {
            source: FindingSource::Slack,
            author: "Dana".into(),
            path: String::new(),
            line: 0,
            text: "x".into(),
        }
    }

    #[test]
    fn one_root_and_one_reply_per_pr_and_sha() {
        let db = Db::open_in_memory().unwrap();
        let m = MockThread::new();
        let a = post_root_once(&db, &m, key(7), "C0DEMO", URL, T0).unwrap();
        let b = post_root_once(&db, &m, key(7), "C0DEMO", URL, T0 + 1).unwrap();
        assert_eq!(a, b);
        assert_eq!(roots(&m), 1);
        assert!(reply_once(&db, &m, &a, key(7), 2, T0 + 2).unwrap());
        assert!(!reply_once(&db, &m, &a, key(7), 2, T0 + 3).unwrap());
        assert_eq!(replies(&m), 1);
        // text is the template
        assert!(
            matches!(&m.calls()[0], MockCall::PostRoot { text, .. } if text.starts_with("@Claude please review https://"))
        );
        assert!(
            matches!(&m.calls()[1], MockCall::Reply { text, .. } if text == "Fixed in abc1234: 2 findings addressed.")
        );
    }

    #[test]
    fn failed_reply_retries_without_a_second_root() {
        let db = Db::open_in_memory().unwrap();
        let m = MockThread::new();
        let t = post_root_once(&db, &m, key(7), "C0DEMO", URL, T0).unwrap();
        m.fail_next(PortError::Failed("timeout".into()));
        assert!(reply_once(&db, &m, &t, key(7), 1, T0 + 1).is_err());
        assert!(reply_once(&db, &m, &t, key(7), 1, T0 + 2).unwrap());
        post_root_once(&db, &m, key(7), "C0DEMO", URL, T0 + 3).unwrap();
        assert_eq!(roots(&m), 1);
        assert_eq!(replies(&m), 2); // two attempts, one landed
    }

    #[test]
    fn failed_root_is_retried_but_an_unknown_one_is_not() {
        let db = Db::open_in_memory().unwrap();
        let m = MockThread::new();
        m.fail_next(PortError::Failed("channel_not_found".into()));
        assert!(post_root_once(&db, &m, key(7), "C0DEMO", URL, T0).is_err());
        post_root_once(&db, &m, key(7), "C0DEMO", URL, T0 + 1).unwrap();
        // ambiguous: step stays taken, no second root
        m.fail_next(PortError::Failed(
            "x; unknown whether the root was posted".into(),
        ));
        assert!(post_root_once(&db, &m, key(8), "C0DEMO", URL, T0).is_err());
        assert!(post_root_once(&db, &m, key(8), "C0DEMO", URL, T0 + 1).is_err());
        assert_eq!(roots(&m), 3);
    }

    #[test]
    fn looks_stop_at_the_cap_and_state_reads_capped() {
        let db = Db::open_in_memory().unwrap();
        let m = MockThread::new();
        let t = post_root_once(&db, &m, key(7), "C0DEMO", URL, T0).unwrap();
        let mut w = db.thread_watch_get(&t.channel, &t.ts).unwrap().unwrap();
        let mut now = T0;
        for _ in 0..3 {
            now += 10;
            assert!(matches!(
                look_once(&db, &m, &mut w, 3, true, now).unwrap(),
                LookOutcome::Looked(_)
            ));
        }
        assert_eq!(
            look_once(&db, &m, &mut w, 3, true, now + 10).unwrap(),
            LookOutcome::Capped
        );
        assert_eq!(
            look_once(&db, &m, &mut w, 3, true, now + 20).unwrap(),
            LookOutcome::Capped
        );
        let looks = m
            .calls()
            .iter()
            .filter(|c| matches!(c, MockCall::Look { .. }))
            .count();
        assert_eq!(looks, 3);
        assert_eq!(
            db.thread_watch_get(&t.channel, &t.ts)
                .unwrap()
                .unwrap()
                .state,
            "capped"
        );
        assert!(db.thread_watch_due(now + 100_000).unwrap().is_empty());
    }

    #[test]
    fn look_waits_then_moves_cursor_and_backs_off() {
        let db = Db::open_in_memory().unwrap();
        let m = MockThread::new();
        let t = post_root_once(&db, &m, key(7), "C0DEMO", URL, T0).unwrap();
        let mut w = db.thread_watch_get(&t.channel, &t.ts).unwrap().unwrap();
        assert_eq!(
            look_once(&db, &m, &mut w, 24, false, T0 + 100).unwrap(),
            LookOutcome::Waiting(T0 + 300)
        );
        m.push_look(Ok(Looked {
            findings: vec![finding()],
            cursor: "1700000009.000002".into(),
        }));
        let LookOutcome::Looked(l) = look_once(&db, &m, &mut w, 24, false, T0 + 300).unwrap()
        else {
            panic!()
        };
        assert_eq!(l.findings.len(), 1);
        let saved = db.thread_watch_get(&t.channel, &t.ts).unwrap().unwrap();
        assert_eq!(saved.cursor, "1700000009.000002");
        assert_eq!(saved.next_look, T0 + 300 + 300); // finding restarts backoff
        // empty look steps up
        look_once(&db, &m, &mut w, 24, false, T0 + 600).unwrap();
        assert_eq!(w.next_look, T0 + 600 + 900);
        assert!(
            matches!(m.calls().last(), Some(MockCall::Look { cursor, .. }) if cursor == "1700000009.000002")
        );
    }

    #[test]
    fn expires_after_24h_and_failed_looks_count() {
        let db = Db::open_in_memory().unwrap();
        let m = MockThread::new();
        let t = post_root_once(&db, &m, key(7), "C0DEMO", URL, T0).unwrap();
        let mut w = db.thread_watch_get(&t.channel, &t.ts).unwrap().unwrap();
        m.push_look(Err(PortError::Failed("down".into())));
        assert!(look_once(&db, &m, &mut w, 24, true, T0 + 10).is_err());
        assert_eq!(w.looks_today, 1);
        assert_eq!(w.last_error, "down");
        assert_eq!(
            look_once(&db, &m, &mut w, 24, true, T0 + 90_000).unwrap(),
            LookOutcome::Expired
        );
    }
}
