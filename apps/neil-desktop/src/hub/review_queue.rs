//! `HubHooks::review_loop`: the review queue lens's loader and ports (docs/REVIEW_LOOP.md,
//! docs/research/round-3-plan.md §2.5). Every function here blocks: the lens calls them on
//! jobs only.
//!
//! * The loader reads the `review_loop` rows, the PRs of Neil's sessions and the external PRs
//!   from storage (no `gh`), and leaves out the rows snoozed in `row_overlay`.
//! * [`QueuePort`] maps the lens keys onto the loop: `c` → `press(RequestCopilot)`, `b` →
//!   `press(Brief)`, `d` → `press(Stop)`, `s` → `start`. Each outward step there is taken in
//!   `loop_step` before it runs (H24). `z` writes the row snooze; `p` stores the posted thread.
use super::HubCtx;
use neil_core::review_loop::{
    Finding, FindingSource, LoopState, PortError, SessionPort, Step, ThreadPort, ThreadRef,
};
use neil_github::loop_flow::Key;
use neil_storage::{Db, ThreadWatchRow, step_key};
use neil_ui::handle::RowOp;
use neil_ui::review_queue::{Item, LoopHooks, LoopPort, LoopRow, Ports, Section};
use neil_ui::stage::queue::{ItemKey, ItemKind};
use std::collections::HashSet;
use std::sync::{Arc, OnceLock};

fn now() -> i64 {
    time::OffsetDateTime::now_utc().unix_timestamp()
}

/// The section of a PR under a loop.
fn section(s: LoopState) -> Section {
    use LoopState::*;
    match s {
        CopilotFindings | SlackFindings | Capped | Unknown => Section::Returned,
        CopilotWait | Fixing => Section::WaitBot,
        SlackPosted | SlackWait | SlackReplied => Section::WaitHuman,
        CopilotClean => Section::Clean,
        Done => Section::Done,
    }
}

fn pr_url(repo: &str, pr: u64) -> String {
    format!("https://github.com/{repo}/pull/{pr}")
}

/// The queue now. `visible`: the profile scope's repository filter.
pub(crate) fn items(
    db: &Db,
    max_rounds: u32,
    visible: &dyn Fn(&str) -> bool,
    now: i64,
) -> Vec<Item> {
    let snoozed: HashSet<String> = (super::rows::snoozed(db, now).into_iter())
        .map(|k| k.id)
        .collect();
    let key = |repo: &str, pr: u64| format!("{repo}#{pr}").to_ascii_lowercase();
    let mut titles = std::collections::HashMap::new();
    let mut out: Vec<Item> = vec![];
    let mut seen = HashSet::new();
    // Neil's sessions' open PRs and the external ones: titles, and the rows without a loop.
    let mut plain = vec![];
    for (_, prs) in db.prs_all().unwrap_or_default() {
        for p in prs {
            if matches!(p.stage.as_str(), "merged" | "closed") {
                continue;
            }
            let t = (p.snapshot.get("title").and_then(|x| x.as_str())).unwrap_or_default();
            titles.insert(key(&p.repo, p.number), t.to_string());
            plain.push((p.repo, p.number, Section::WaitHuman, p.updated_at));
        }
    }
    for p in db.list_ext_prs(None).unwrap_or_default() {
        titles.insert(key(&p.repo, p.number), p.title.clone());
        let sec = if p.role == "review" {
            Section::Needs
        } else {
            Section::WaitHuman
        };
        plain.push((p.repo, p.number, sec, p.updated_at));
    }
    for r in db.loops().unwrap_or_default() {
        let k = key(&r.repo, r.pr);
        // `done today`: a loop that ended more than a day ago is not listed.
        if r.state == LoopState::Done && now - r.updated_at > 86_400 {
            seen.insert(k);
            continue;
        }
        if !seen.insert(k.clone()) || snoozed.contains(&k) || !visible(&r.repo) {
            continue;
        }
        let watch = (db.thread_watch_by_key(&step_key(&r.repo, r.pr as i64, &r.head_sha)))
            .ok()
            .flatten();
        let thread = match (&r.slack_channel, &r.slack_ts) {
            (Some(c), Some(t)) => Some(ThreadRef::new(c.clone(), t.clone())),
            _ => watch.as_ref().map(|w| ThreadRef::new(&w.channel, &w.ts)),
        };
        out.push(Item {
            title: titles.get(&k).cloned().unwrap_or_default(),
            repo: r.repo.clone(),
            pr: r.pr.min(u32::MAX as u64) as u32,
            section: section(r.state),
            at: r.updated_at,
            lp: Some(LoopRow {
                state: r.state,
                round: r.round,
                max_rounds,
                looks: watch.as_ref().map_or(0, |w| w.looks_today),
                max_looks: crate::slack_thread::daily_cap(),
                // H23: no source reports cloud Auto-fix (`CloudSession` has no such field), so
                // every row says "unknown". See docs/REVIEW_LOOP.md, "One driver per PR".
                auto_fix: None,
                session: r.session_id.clone(),
                thread,
                cursor: watch.map(|w| w.cursor).unwrap_or_default(),
                slack_root: neil_bridge::thread::root_text(&pr_url(&r.repo, r.pr)).ok(),
                slack_reply: (!r.head_sha.is_empty())
                    .then(|| neil_bridge::thread::reply_text(&r.head_sha, r.findings.len()).ok())
                    .flatten(),
                findings: r.findings,
            }),
        });
    }
    for (repo, pr, section, at) in plain {
        let k = key(&repo, pr);
        if !seen.insert(k.clone()) || snoozed.contains(&k) || !visible(&repo) {
            continue;
        }
        out.push(Item {
            title: titles.get(&k).cloned().unwrap_or_default(),
            repo,
            pr: pr.min(u32::MAX as u64) as u32,
            section,
            at,
            lp: None,
        });
    }
    out
}

/// What drives the loop: the real `review_loop::{start, press}` or the demo's store writes.
/// Blocking.
pub(crate) trait Drive: Send + Sync {
    fn start(&self, repo: &str, pr: u64, session: Option<&str>) -> Result<bool, String>;
    fn press(&self, repo: &str, pr: u64, key: Key) -> Result<LoopState, String>;
}

/// The real loop (leader only, `[review_loop] enabled`, H25 checked by `start`).
struct WireDrive(Arc<crate::wire::Wire>, tokio::runtime::Handle);

impl Drive for WireDrive {
    // `block_on` on a handle: the caller is a job thread outside the runtime.
    fn start(&self, repo: &str, pr: u64, session: Option<&str>) -> Result<bool, String> {
        self.1
            .block_on(crate::review_loop::start(&self.0, repo, pr, session))
    }
    fn press(&self, repo: &str, pr: u64, key: Key) -> Result<LoopState, String> {
        self.1
            .block_on(crate::review_loop::press(&self.0, repo, pr, key))
    }
}

/// `neil demo`: no `gh`, no session. Writes the demo store as the loop would, keyed the same
/// way (`loop_step`), so the keys can be tried.
pub(crate) struct DemoDrive(pub Db);

const DEMO_HEAD: &str = "0000000000000000000000000000000000000d3e";

impl Drive for DemoDrive {
    fn start(&self, repo: &str, pr: u64, session: Option<&str>) -> Result<bool, String> {
        (self.0.loop_start(repo, pr, session, now())).map_err(|e| e.to_string())
    }
    fn press(&self, repo: &str, pr: u64, key: Key) -> Result<LoopState, String> {
        let db = &self.0;
        let e = |e: neil_storage::StorageError| e.to_string();
        if key == Key::Stop {
            db.loop_stop(repo, pr).map_err(e)?;
            return Ok(LoopState::Done);
        }
        let mut row = (db.loop_get(repo, pr).map_err(e)?)
            .ok_or_else(|| "no loop on this pull request".to_string())?;
        let old = row.state;
        if row.head_sha.is_empty() {
            row.head_sha = DEMO_HEAD.into();
        }
        let step = match (key, old) {
            (Key::RequestCopilot, LoopState::CopilotWait | LoopState::Fixing) => {
                Some(Step::CopilotRequest)
            }
            (Key::Brief, LoopState::CopilotFindings) => Some(Step::Brief),
            _ => None,
        };
        let Some(step) = step else {
            return Ok(old);
        };
        let at = now();
        if !(db.loop_step_take(repo, pr, &row.head_sha, step, at)).map_err(e)? {
            return Ok(old);
        }
        row.state = match step {
            Step::CopilotRequest if row.round >= 3 => LoopState::Capped,
            Step::CopilotRequest => {
                // The demo's Copilot answers at once with one finding.
                row.round += 1;
                row.findings = vec![Finding {
                    source: FindingSource::Copilot,
                    author: "review-bot".into(),
                    path: "src/widgets.rs".into(),
                    line: 42,
                    text: "Demo: cap the retries of the thumbnail fetch".into(),
                }];
                LoopState::CopilotFindings
            }
            _ => LoopState::Fixing,
        };
        db.loop_save(&row, old, at).map_err(e)?;
        Ok(row.state)
    }
}

/// The lens's [`LoopPort`] over a [`Drive`].
pub(crate) struct QueuePort<D> {
    pub drive: D,
    pub db: Db,
    /// Slack, for the keyed root and reply (`slack_thread::{post_root_once, reply_once}`).
    pub thread: Arc<dyn ThreadPort>,
}

fn failed(m: impl Into<String>) -> PortError {
    PortError::Failed(m.into())
}

impl<D: Drive> QueuePort<D> {
    /// Presses `key`; an error when the loop did not get to a state `ok` accepts (the row's
    /// last error, or `why`).
    fn press(
        &self,
        repo: &str,
        pr: u32,
        key: Key,
        ok: fn(LoopState) -> bool,
        why: &str,
    ) -> Result<(), PortError> {
        let s = self.drive.press(repo, pr as u64, key).map_err(failed)?;
        if s == LoopState::Capped {
            return Err(PortError::Capped(format!(
                "round cap reached; the loop is {s}"
            )));
        }
        if ok(s) {
            return Ok(());
        }
        let last = (self.db.loop_get(repo, pr as u64).ok().flatten())
            .map(|r| r.last_error)
            .filter(|e| !e.is_empty());
        Err(failed(
            last.unwrap_or_else(|| format!("{why} (loop is {s})")),
        ))
    }

    /// The loop row, with the head commit the keyed Slack steps are keyed on.
    fn row_with_head(&self, repo: &str, pr: u32) -> Result<neil_storage::LoopRow, PortError> {
        let row = (self
            .db
            .loop_get(repo, pr as u64)
            .map_err(|e| failed(e.to_string()))?)
        .ok_or_else(|| failed("no loop on this pull request"))?;
        if row.head_sha.is_empty() {
            return Err(failed(
                "the head commit is not read yet: wait for the loop's first check",
            ));
        }
        Ok(row)
    }

    /// Stores the thread on the loop row (compare-and-set on its state).
    fn store_thread(
        &self,
        mut row: neil_storage::LoopRow,
        t: &ThreadRef,
        at: i64,
    ) -> Result<(), PortError> {
        if row.slack_channel.as_deref() == Some(&t.channel)
            && row.slack_ts.as_deref() == Some(&t.ts)
        {
            return Ok(());
        }
        let old = row.state;
        (row.slack_channel, row.slack_ts) = (Some(t.channel.clone()), Some(t.ts.clone()));
        if !(self.db.loop_save(&row, old, at)).map_err(|e| failed(e.to_string()))? {
            return Err(failed("loop row changed meanwhile; the thread is watched"));
        }
        Ok(())
    }

    /// The session of a Neil PR (`pr` tracker), for a new loop.
    fn session_of(&self, repo: &str, pr: u64) -> Option<String> {
        (self.db.prs_all().ok()?.into_iter())
            .find(|(_, v)| {
                v.iter()
                    .any(|p| p.number == pr && p.repo.eq_ignore_ascii_case(repo))
            })
            .map(|(id, _)| id.to_string())
    }
}

impl<D: Drive> LoopPort for QueuePort<D> {
    fn request_copilot(&self, repo: &str, pr: u32) -> Result<(), PortError> {
        self.press(
            repo,
            pr,
            Key::RequestCopilot,
            |s| matches!(s, LoopState::CopilotWait | LoopState::CopilotFindings),
            "Copilot was not asked",
        )
    }
    fn mark_done(&self, repo: &str, pr: u32) -> Result<(), PortError> {
        self.press(repo, pr, Key::Stop, |s| s == LoopState::Done, "not stopped")
    }
    fn brief(&self, repo: &str, pr: u32) -> Result<(), PortError> {
        self.press(
            repo,
            pr,
            Key::Brief,
            |s| s == LoopState::Fixing,
            "no brief sent: the session must be idle and the loop must have findings",
        )
    }
    fn start(&self, repo: &str, pr: u32) -> Result<(), PortError> {
        let sid = self.session_of(repo, pr as u64);
        match self.drive.start(repo, pr as u64, sid.as_deref()) {
            Ok(true) => Ok(()),
            Ok(false) => Err(failed("this PR is already under a loop")),
            Err(e) => Err(failed(e)),
        }
    }
    fn snooze(&self, repo: &str, pr: u32, until: i64) -> Result<(), PortError> {
        let k = ItemKey::new(ItemKind::Pr, format!("{repo}#{pr}"));
        match super::rows::set(&self.db, &k, &RowOp::Snooze(Some(until))) {
            Ok(true) => Ok(()),
            Ok(false) => Err(failed("this PR has no row to snooze")),
            Err(e) => Err(failed(e)),
        }
    }
    fn post_root(&self, repo: &str, pr: u32, channel: &str) -> Result<bool, PortError> {
        let row = self.row_with_head(repo, pr)?;
        let (n, at) = (pr as i64, now());
        let key = step_key(repo, n, &row.head_sha);
        let e = |e: neil_storage::StorageError| failed(e.to_string());
        let known = self.db.thread_watch_by_key(&key).map_err(e)?;
        // H24: `post_root_once` takes the `slack_root` step of this head before the write; a
        // known thread or a taken step posts nothing.
        let k = crate::slack_thread::Key {
            repo,
            pr: n,
            sha: &row.head_sha,
        };
        let url = pr_url(repo, pr as u64);
        let t = crate::slack_thread::post_root_once(&self.db, &*self.thread, k, channel, &url, at)?;
        self.store_thread(row, &t, at)?;
        Ok(known.is_none())
    }
    fn reply_fixed(&self, repo: &str, pr: u32) -> Result<bool, PortError> {
        let row = self.row_with_head(repo, pr)?;
        let n = pr as i64;
        let e = |e: neil_storage::StorageError| failed(e.to_string());
        let t = match (&row.slack_channel, &row.slack_ts) {
            (Some(c), Some(ts)) => ThreadRef::new(c.clone(), ts.clone()),
            _ => (self
                .db
                .thread_watch_by_key(&step_key(repo, n, &row.head_sha)))
            .map_err(e)?
            .map(|w| ThreadRef::new(w.channel, w.ts))
            .ok_or_else(|| failed("no Slack thread yet"))?,
        };
        let k = crate::slack_thread::Key {
            repo,
            pr: n,
            sha: &row.head_sha,
        };
        crate::slack_thread::reply_once(&self.db, &*self.thread, &t, k, row.findings.len(), now())
    }
    fn set_thread(&self, repo: &str, pr: u32, t: &ThreadRef) -> Result<(), PortError> {
        let e = |e: neil_storage::StorageError| failed(e.to_string());
        let mut row = (self.db.loop_get(repo, pr as u64).map_err(e)?)
            .ok_or_else(|| failed("no loop on this pull request"))?;
        let (n, at) = (pr as i64, now());
        // H24: the root of this head is posted; the loop's own root step must not post again.
        let step = Step::SlackRoot.as_str();
        let _ = (self.db).thread_claim_step(repo, n, &row.head_sha, step, at);
        let key = step_key(repo, n, &row.head_sha);
        (self.db)
            .thread_watch_add(&ThreadWatchRow::new(&t.channel, &t.ts, &key, at))
            .map_err(e)?;
        let old = row.state;
        (row.slack_channel, row.slack_ts) = (Some(t.channel.clone()), Some(t.ts.clone()));
        if !self.db.loop_save(&row, old, at).map_err(e)? {
            return Err(failed("loop row changed meanwhile; the thread is watched"));
        }
        Ok(())
    }
}

/// [`ThreadPort`] over Claude's Slack connector, built on first use (on a job thread: it
/// looks up the connector).
struct LazySlack {
    w: Arc<crate::wire::Wire>,
    port: OnceLock<Result<crate::slack_thread::SlackThreadPort, PortError>>,
}

impl LazySlack {
    fn get(&self) -> Result<&crate::slack_thread::SlackThreadPort, PortError> {
        let m = &self.w.cfg.mentions;
        let owners = [&m.user_id, &m.handle]
            .into_iter()
            .filter(|s| !s.is_empty())
            .cloned()
            .collect();
        (self.port)
            .get_or_init(|| crate::slack_thread::SlackThreadPort::from_wire(&self.w, owners))
            .as_ref()
            .map_err(Clone::clone)
    }
}

impl ThreadPort for LazySlack {
    fn post_root(&self, channel: &str, text: &str) -> Result<ThreadRef, PortError> {
        self.get()?.post_root(channel, text)
    }
    fn reply(&self, thread: &ThreadRef, text: &str) -> Result<(), PortError> {
        self.get()?.reply(thread, text)
    }
    fn look(
        &self,
        thread: &ThreadRef,
        cursor: &str,
    ) -> Result<neil_core::review_loop::Looked, PortError> {
        self.get()?.look(thread, cursor)
    }
}

/// The real ports. Call inside the runtime (start-up).
pub fn ports(w: &Arc<crate::wire::Wire>) -> Ports {
    let rt = tokio::runtime::Handle::current();
    let session: Arc<dyn SessionPort> = Arc::new(neil_orchestrator::loop_send::LoopSender::new(
        w.orchestrator.clone(),
        w.db.clone(),
        rt.clone(),
    ));
    let thread: Arc<dyn ThreadPort> = Arc::new(LazySlack {
        w: w.clone(),
        port: OnceLock::new(),
    });
    Ports {
        thread: thread.clone(),
        session,
        lp: Arc::new(QueuePort {
            drive: WireDrive(w.clone(), rt),
            db: w.db.clone(),
            thread,
        }),
    }
}

/// `neil demo`'s ports: the demo store, a made-up Slack and an idle made-up session.
pub fn demo_ports(db: Db) -> Ports {
    let thread: Arc<dyn ThreadPort> = Arc::new(neil_core::review_loop::MockThread::new());
    Ports {
        thread: thread.clone(),
        session: Arc::new(neil_core::review_loop::MockSession::idle()),
        lp: Arc::new(QueuePort {
            drive: DemoDrive(db.clone()),
            db,
            thread,
        }),
    }
}

pub(crate) fn hooks(ctx: Arc<HubCtx>, ports: Ports) -> LoopHooks {
    let demo = ctx.config_home.is_some();
    let channel = (ctx.cfg.review_loop.channel.clone()).or_else(|| demo.then(|| "#reviews".into()));
    LoopHooks {
        load: Arc::new(move |now| {
            let scope = (ctx.scope)();
            let max = ctx.cfg.review_loop.max_rounds;
            items(&ctx.db, max, &|r| scope.repo_visible(r), now)
        }),
        ports,
        channel,
        by_loop: true,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use neil_core::project::{ActivityKind, NewActivity};

    const NOW: i64 = 1_797_156_000;

    fn ext(db: &Db, n: u64, role: &str) {
        db.upsert_ext_pr(&neil_storage::ExtPrRow {
            repo: "acme/widgets".into(),
            number: n,
            role: role.into(),
            title: format!("Demo change {n}"),
            url: format!("https://github.com/acme/widgets/pull/{n}"),
            author: "you".into(),
            state: "open".into(),
            draft: false,
            updated_at: NOW - 60,
            fetched_at: NOW,
        })
        .unwrap();
    }

    #[test]
    fn loader_sections_snooze_and_unknown_auto_fix() {
        let db = Db::open_in_memory().unwrap();
        ext(&db, 42, "author");
        ext(&db, 43, "review");
        ext(&db, 44, "author");
        let row = NewActivity {
            kind: ActivityKind::WatchPr,
            key: "acme/widgets#44".into(),
            title: "#44".into(),
            repo: Some("acme/widgets".into()),
            account: None,
            parent: None,
        };
        db.activities_sync(&[row], NOW).unwrap();
        let all = |_: &str| true;
        assert_eq!(items(&db, 3, &all, NOW).len(), 3);
        // The demo drive: `s` starts a loop, `c` gets findings (keyed once per head).
        let port = QueuePort {
            drive: DemoDrive(db.clone()),
            db: db.clone(),
            thread: Arc::new(neil_core::review_loop::MockThread::new()),
        };
        port.start("acme/widgets", 42).unwrap();
        port.request_copilot("acme/widgets", 42).unwrap();
        port.snooze("acme/widgets", 44, NOW + 3600).unwrap();
        let v = items(&db, 3, &all, NOW);
        let keys: Vec<_> = v.iter().map(|i| (i.key(), i.section)).collect();
        assert_eq!(
            keys,
            [
                ("acme/widgets#42".to_string(), Section::Returned),
                ("acme/widgets#43".to_string(), Section::Needs),
            ],
            "snoozed #44 is hidden"
        );
        let lp = v[0].lp.as_ref().unwrap();
        assert_eq!(
            (lp.state, lp.round, lp.auto_fix),
            (LoopState::CopilotFindings, 1, None)
        );
        assert_eq!(v[0].title, "Demo change 42");
        port.brief("acme/widgets", 42).unwrap();
        let r = db.loop_get("acme/widgets", 42).unwrap().unwrap();
        assert_eq!(r.state, LoopState::Fixing);
        assert!(
            db.loop_step_taken("acme/widgets", 42, &r.head_sha, Step::Brief)
                .unwrap()
        );
        assert_eq!(items(&db, 3, &all, NOW + 7200).len(), 3, "awake again");
    }

    /// `p` and `f` take their `loop_step` key before the write (H24) and post the thread
    /// lane's templates: a second press, or a second instance, posts nothing.
    #[test]
    fn slack_root_and_reply_post_once_per_head() {
        use neil_core::review_loop::{MockCall, MockThread};
        let db = Db::open_in_memory().unwrap();
        let slack = Arc::new(MockThread::new());
        let port = QueuePort {
            drive: DemoDrive(db.clone()),
            db: db.clone(),
            thread: slack.clone(),
        };
        let other = QueuePort {
            drive: DemoDrive(db.clone()),
            db: db.clone(),
            thread: slack.clone(),
        };
        port.start("acme/widgets", 42).unwrap();
        let e = port.post_root("acme/widgets", 42, "#reviews").unwrap_err();
        assert!(e.to_string().contains("head commit"), "{e}");
        assert!(slack.calls().is_empty(), "no head: nothing sent");
        port.request_copilot("acme/widgets", 42).unwrap();
        assert_eq!(port.post_root("acme/widgets", 42, "#reviews"), Ok(true));
        assert_eq!(port.post_root("acme/widgets", 42, "#reviews"), Ok(false));
        assert_eq!(other.post_root("acme/widgets", 42, "#reviews"), Ok(false));
        let roots: Vec<_> = (slack.calls().into_iter())
            .filter_map(|c| match c {
                MockCall::PostRoot { text, .. } => Some(text),
                _ => None,
            })
            .collect();
        assert_eq!(
            roots,
            [
                "@Claude please review https://github.com/acme/widgets/pull/42. Reply here with numbered findings."
            ]
        );
        // The loader shows the thread and the same templates in the preview.
        let v = items(&db, 3, &|_| true, NOW);
        let lp = v[0].lp.as_ref().unwrap();
        assert!(lp.thread.is_some());
        assert_eq!(lp.slack_root.as_deref(), Some(roots[0].as_str()));
        assert_eq!(
            lp.slack_reply.as_deref(),
            Some("Fixed in 0000000: 1 findings addressed.")
        );
        assert_eq!(port.reply_fixed("acme/widgets", 42), Ok(true));
        assert_eq!(other.reply_fixed("acme/widgets", 42), Ok(false));
        let replies = (slack.calls().iter())
            .filter(|c| matches!(c, MockCall::Reply { text, .. } if text.starts_with("Fixed in 0000000")))
            .count();
        assert_eq!(replies, 1);
    }
}
