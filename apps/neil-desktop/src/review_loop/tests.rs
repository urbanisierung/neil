//! Acceptance of plan §2.2 with fixtures: `MockExec` for `gh`, an in-memory `Db`,
//! `MockSession` for the session. Demo data only.
use super::*;
use neil_core::review_loop::{MockCall, MockSession};
use neil_runner::{MockExec, Redactor, RunnerPolicy, WriteState};
use serde_json::{Value, json};

const REPO: &str = "acme/widgets";
const H1: &str = "1111111111111111111111111111111111111111";
const H2: &str = "2222222222222222222222222222222222222222";

#[derive(Default)]
struct J(Mutex<HashMap<(String, String), WriteState>>);
impl WriteJournal for J {
    fn record(&self, op: &str, key: &str, st: &WriteState) {
        self.0
            .lock()
            .unwrap()
            .insert((op.into(), key.into()), st.clone());
    }
    fn last(&self, op: &str, key: &str) -> Option<WriteState> {
        self.0
            .lock()
            .unwrap()
            .get(&(op.into(), key.into()))
            .cloned()
    }
}

fn rounds(author: &str, head: &str, pending: bool, review: Option<(&str, u32)>) -> String {
    let req = if pending {
        json!([{"requestedReviewer": {"__typename": "Bot", "login": "review-bot"}}])
    } else {
        json!([])
    };
    let rev: Vec<Value> = review
        .map(|(oid, n)| {
            json!({"databaseId": 9, "author": {"__typename": "Bot", "login": "review-bot"},
                   "state": "COMMENTED", "submittedAt": "2026-12-01T00:00:00Z",
                   "commit": {"oid": oid}, "comments": {"totalCount": n}})
        })
        .into_iter()
        .collect();
    json!({"data": {"viewer": {"login": "octo-dev"}, "repository": {"pullRequest": {
        "state": "OPEN", "author": {"login": author}, "headRefOid": head,
        "reviewRequests": {"nodes": req}, "reviews": {"nodes": rev}}}}})
    .to_string()
}

fn pr_view(head: &str) -> String {
    json!({"number": 7, "url": "https://github.com/acme/widgets/pull/7", "state": "OPEN",
           "isDraft": false, "reviewDecision": null, "reviewRequests": [], "autoMergeRequest": null,
           "mergeable": "MERGEABLE", "mergeStateStatus": "CLEAN", "author": {"login": "octo-dev"},
           "assignees": [], "headRefOid": head, "comments": [], "title": "Widget fix",
           "additions": 1, "deletions": 1, "headRefName": "fix/widgets"})
    .to_string()
}

fn threads() -> String {
    json!({"data": {"repository": {"pullRequest": {"reviewThreads": {"nodes": [
        {"isResolved": false, "isOutdated": false, "path": "src/lib.rs", "line": 3,
         "comments": {"nodes": [{"author": {"login": "review-bot"}, "body": "Check the bound."}]}}
    ]}}}}})
    .to_string()
}

fn cfg(max_rounds: u32) -> ReviewLoopCfg {
    ReviewLoopCfg {
        enabled: true,
        bot_logins: vec!["review-bot".into()],
        max_rounds,
        ..Default::default()
    }
}

fn repo_cfg() -> Repo {
    let src = "[[environments]]\nid=\"default\"\ncloud_env_id=\"env_demo\"\n[[repos]]\nslug=\"acme/widgets\"\npolicy=\"bosun\"\n";
    neil_core::config::load_str(src).unwrap().repos.remove(0)
}

struct T {
    runner: Runner<MockExec>,
    db: Db,
    cfg: ReviewLoopCfg,
    repo: Repo,
    session: Arc<MockSession>,
    journal: J,
    red: Redactor,
}

impl T {
    fn new(max_rounds: u32) -> Self {
        let runner = Runner::new(
            MockExec::new(),
            RunnerPolicy::with_writes(&["gh_copilot_review_request"]).unwrap(),
            Redactor::default(),
        );
        runner
            .exec()
            .ok("gh_api_get", "HTTP/2.0 200 OK\r\nEtag: \"e1\"\r\n\r\n{}");
        let db = Db::open_in_memory().unwrap();
        db.loop_start(REPO, 7, Some("s-demo"), 1).unwrap();
        Self {
            runner,
            db,
            cfg: cfg(max_rounds),
            repo: repo_cfg(),
            session: Arc::new(MockSession::idle()),
            journal: J::default(),
            red: Redactor::default(),
        }
    }
    fn ctx(&self) -> Ctx<'_, MockExec> {
        Ctx {
            runner: &self.runner,
            db: &self.db,
            cfg: &self.cfg,
            repo: Some(&self.repo),
            session: self.session.clone(),
            journal: &self.journal,
            redactor: &self.red,
        }
    }
    fn row(&self) -> LoopRow {
        self.db.loop_get(REPO, 7).unwrap().unwrap()
    }
    async fn tick(&self, key: Option<Key>) -> TickOut {
        let mut seen = Seen::default();
        tick(&self.ctx(), self.row(), key, &mut seen, 100)
            .await
            .unwrap()
    }
    fn writes(&self) -> usize {
        self.runner.exec().count("gh_copilot_review_request")
    }
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn manual_round_trip_writes_only_on_keys() {
    let t = T::new(3);
    let x = t.runner.exec();
    x.ok("gh_pr_review_rounds", &rounds("octo-dev", H1, true, None));
    x.ok(
        "gh_pr_review_rounds",
        &rounds("octo-dev", H1, false, Some((H1, 2))),
    );
    x.ok(
        "gh_pr_review_rounds",
        &rounds("octo-dev", H1, false, Some((H1, 2))),
    );
    x.ok(
        "gh_pr_review_rounds",
        &rounds("octo-dev", H2, false, Some((H1, 2))),
    );
    x.ok(
        "gh_pr_review_rounds",
        &rounds("octo-dev", H2, false, Some((H1, 2))),
    );
    x.ok(
        "gh_pr_review_rounds",
        &rounds("octo-dev", H2, true, Some((H1, 2))),
    );
    x.ok(
        "gh_pr_review_rounds",
        &rounds("octo-dev", H2, false, Some((H2, 0))),
    );
    x.ok("gh_pr_view", &pr_view(H1));
    x.ok("gh_pr_view", &pr_view(H2));
    x.ok("gh_pr_threads", &threads());
    x.ok("gh_copilot_review_request", "");

    // Review pending: waits, writes nothing.
    t.tick(None).await;
    assert_eq!(t.row().state, LoopState::CopilotWait);
    // Findings arrive: no brief without a key.
    t.tick(None).await;
    assert_eq!(t.row().state, LoopState::CopilotFindings);
    assert!(t.session.calls().is_empty());
    // Key: brief sent, session fixing.
    let o = t.tick(Some(Key::Brief)).await;
    assert_eq!(t.row().state, LoopState::Fixing, "{o:?}");
    let calls = t.session.calls();
    assert!(
        matches!(&calls[..], [MockCall::SendBrief { brief, .. }] if brief.contains("Check the bound"))
    );
    // Push: back to waiting, manual mode requests nothing.
    t.tick(None).await;
    assert_eq!(t.row().state, LoopState::CopilotWait);
    assert_eq!(t.writes(), 0);
    // Key: one Copilot request, keyed on the new head.
    let o = t.tick(Some(Key::RequestCopilot)).await;
    assert_eq!(t.writes(), 1, "{o:?}");
    assert!(
        t.db.loop_step_taken(REPO, 7, H2, Step::CopilotRequest)
            .unwrap()
    );
    // Clean review of the new head, no Slack channel: done.
    t.tick(None).await;
    let r = t.row();
    assert_eq!((r.state, r.head_sha.as_str()), (LoopState::Done, H2));
    assert_eq!(t.writes(), 1);
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_taken_step_is_never_written_twice() {
    let t = T::new(3);
    t.runner
        .exec()
        .ok("gh_pr_review_rounds", &rounds("octo-dev", H2, false, None));
    // Another instance took the key for this head first.
    assert!(
        (t.db)
            .loop_step_take(REPO, 7, H2, Step::CopilotRequest, 50)
            .unwrap()
    );
    let o = t.tick(Some(Key::RequestCopilot)).await;
    assert_eq!(t.writes(), 0);
    assert_eq!(
        o.steps,
        vec![(Step::CopilotRequest, "already taken".into())]
    );
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn round_four_is_refused_at_max_three() {
    let t = T::new(3);
    t.runner
        .exec()
        .ok("gh_pr_review_rounds", &rounds("octo-dev", H2, false, None));
    let mut r = t.row();
    r.round = 3;
    r.head_sha = H2.into();
    assert!(t.db.loop_save(&r, LoopState::CopilotWait, 10).unwrap());
    t.tick(Some(Key::RequestCopilot)).await;
    assert_eq!(t.row().state, LoopState::Capped);
    assert_eq!(t.writes(), 0);
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_foreign_pr_is_refused() {
    let t = T::new(3);
    t.runner.exec().ok(
        "gh_pr_review_rounds",
        &rounds("someone-else", H1, false, None),
    );
    let pr = PrRef {
        repo: REPO.parse().unwrap(),
        number: 7,
    };
    assert_eq!(
        check_start(&t.ctx(), &pr).await,
        Err("not your pull request".into())
    );
    // A running loop on it goes to `unknown` and writes nothing.
    t.tick(Some(Key::RequestCopilot)).await;
    assert_eq!(t.row().state, LoopState::Unknown);
    assert_eq!(t.writes(), 0);
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn unchanged_etag_skips_the_review_read() {
    let t = T::new(3);
    let x = t.runner.exec();
    // Queue: the 200 from `T::new`, then a 304 that sticks.
    x.ok("gh_api_get", "HTTP/2.0 304 Not Modified\r\n\r\n");
    x.ok("gh_pr_review_rounds", &rounds("octo-dev", H1, true, None));
    let mut seen = Seen {
        full: 90,
        ..Seen::default()
    };
    let o = tick(&t.ctx(), t.row(), None, &mut seen, 100).await.unwrap();
    assert!(!o.skipped);
    assert_eq!(seen.etag.as_deref(), Some("\"e1\""));
    let o = tick(&t.ctx(), t.row(), None, &mut seen, 170).await.unwrap();
    assert!(o.skipped);
    assert_eq!(x.count("gh_pr_review_rounds"), 1);
    assert!(due(None, 0) && !due(Some(&seen), 200) && due(Some(&seen), 230));
}

#[test]
fn notifies_only_on_states_that_need_a_look() {
    assert!(notify_on(LoopState::CopilotFindings) && notify_on(LoopState::Capped));
    assert!(!notify_on(LoopState::Fixing) && !notify_on(LoopState::CopilotWait));
    assert_eq!(status_of("HTTP/2.0 304 Not Modified\r\n"), Some(304));
}

/// The review queue lens's `LoopPort` (`hub::review_queue::QueuePort`) maps its keys onto
/// `start` and `press`: here a `Drive` over the same `MockExec` rig does what `start` and
/// `press` do after their leader and `enabled` checks.
#[cfg(feature = "app-handle")]
mod queue_port {
    use super::*;
    use crate::hub::review_queue::{Drive, QueuePort};
    use neil_ui::review_queue::LoopPort;

    struct D {
        t: Arc<T>,
        rt: tokio::runtime::Handle,
        log: Arc<Mutex<Vec<String>>>,
    }

    impl Drive for D {
        fn start(&self, repo: &str, pr: u64, session: Option<&str>) -> Result<bool, String> {
            self.log.lock().unwrap().push(format!("start {repo}#{pr}"));
            let p = PrRef {
                repo: repo.parse().unwrap(),
                number: pr,
            };
            self.rt.block_on(check_start(&self.t.ctx(), &p))?;
            (self.t.db.loop_start(repo, pr, session, 1)).map_err(|e| e.to_string())
        }
        fn press(&self, repo: &str, pr: u64, key: Key) -> Result<LoopState, String> {
            self.log
                .lock()
                .unwrap()
                .push(format!("press {repo}#{pr} {key:?}"));
            if key == Key::Stop {
                self.t.db.loop_stop(repo, pr).map_err(|e| e.to_string())?;
                return Ok(LoopState::Done);
            }
            let row = self.t.db.loop_get(repo, pr).unwrap().unwrap();
            let mut seen = Seen::default();
            self.rt
                .block_on(tick(&self.t.ctx(), row, Some(key), &mut seen, 100))?;
            Ok(self.t.db.loop_get(repo, pr).unwrap().unwrap().state)
        }
    }

    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn lens_keys_map_to_start_and_press() {
        let t = Arc::new(T::new(3));
        let x = t.runner.exec();
        // `s` on PR 8: the H25 check reads it (own, open), then the loop starts; a second `s`
        // is refused by the store.
        x.ok("gh_pr_review_rounds", &rounds("octo-dev", H1, false, None));
        x.ok("gh_pr_review_rounds", &rounds("octo-dev", H1, false, None));
        // `c` on PR 7: read (not requested), the keyed write, its verify (pending).
        x.ok("gh_pr_review_rounds", &rounds("octo-dev", H1, false, None));
        x.ok("gh_pr_view", &pr_view(H1));
        x.ok("gh_copilot_review_request", "");
        x.ok("gh_pr_review_rounds", &rounds("octo-dev", H1, true, None));
        // `b` while Copilot is pending: the loop sends nothing and says why.
        x.ok("gh_pr_review_rounds", &rounds("octo-dev", H1, true, None));
        let log = Arc::new(Mutex::new(vec![]));
        let port = QueuePort {
            drive: D {
                t: t.clone(),
                rt: tokio::runtime::Handle::current(),
                log: log.clone(),
            },
            db: t.db.clone(),
            thread: Arc::new(neil_core::review_loop::MockThread::new()),
        };
        let (t2, log2) = (t.clone(), log.clone());
        tokio::task::spawn_blocking(move || {
            assert_eq!(port.start(REPO, 8), Ok(()));
            assert_eq!(
                t2.db.loop_get(REPO, 8).unwrap().unwrap().state,
                LoopState::CopilotWait
            );
            assert!(port.start(REPO, 8).is_err(), "one loop per PR");
            assert_eq!(port.request_copilot(REPO, 7), Ok(()));
            assert_eq!(t2.writes(), 1);
            let e = port.brief(REPO, 7).unwrap_err();
            assert!(e.to_string().contains("no brief sent"), "{e}");
            assert!(t2.session.calls().is_empty());
            assert_eq!(port.mark_done(REPO, 7), Ok(()));
            assert_eq!(t2.db.loop_get(REPO, 7).unwrap(), None, "stop ends the loop");
            assert_eq!(
                *log2.lock().unwrap(),
                [
                    "start acme/widgets#8",
                    "start acme/widgets#8",
                    "press acme/widgets#7 RequestCopilot",
                    "press acme/widgets#7 Brief",
                    "press acme/widgets#7 Stop",
                ]
            );
        })
        .await
        .unwrap();
    }
}
