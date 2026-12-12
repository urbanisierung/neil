use super::*;
use neil_board::PrView;
use neil_core::Light;
use neil_rules::SessionFacts;
use serde_json::json;

const NOW: i64 = 1_000_000;

fn sv(state: &str, status: &str) -> SessionView {
    SessionView {
        facts: SessionFacts {
            id: "s-1".parse().unwrap(),
            repo: Some("acme/api".into()),
            status: status.into(),
            state: state.into(),
            light: Light::Grey,
            age_secs: 18 * 60,
            unread: 0,
            context: None,
            blocked_children: 0,
        },
        parent: None,
        title: "Fix the import paths".into(),
        overlay: Default::default(),
        prs: vec![],
        archived: false,
        attention: vec![],
        profile: "default".into(),
        cloud_session_id: Some("session_01Abc".into()),
        location: Location::Cloud,
        agent: Default::default(),
        discovered: true,
        subagents: vec![],
        branch: Some("claude/split-router".into()),
        status_child: false,
        last_change: 0,
        last_seen: None,
        work_dir: None,
        checkout: None,
        clone_plan: None,
    }
}

fn ev(kind: &str, at: i64, data: serde_json::Value) -> Event {
    Event {
        id: 1,
        session_id: "s-1".parse().unwrap(),
        ts: time::OffsetDateTime::from_unix_timestamp(at).unwrap(),
        kind: kind.into(),
        data,
    }
}

fn det(events: Vec<Event>, prs: Vec<PrInfo>) -> SessionDetail {
    SessionDetail {
        events,
        prs,
        now: NOW,
        ..Default::default()
    }
}

fn pr(stage: &str, checks: &str) -> PrInfo {
    PrInfo {
        repo: "acme/api".into(),
        number: 479,
        stage: stage.into(),
        checks: Some(checks.into()),
        updated_at: NOW - 2 * 86400,
        draft: Some(false),
        additions: Some(230),
        deletions: Some(41),
        ..Default::default()
    }
}

fn quiet_with_commits(n: u32) -> SessionDetail {
    det(
        vec![ev(
            "session.cloud_activity",
            NOW - 600,
            json!({"commits": n, "last_commit_at": NOW - 1080, "branch": "claude/split-router", "state": "cloud_quiet"}),
        )],
        vec![],
    )
}

#[test]
fn states_from_board_facts() {
    let d = det(vec![], vec![]);
    let s = |st: &str, status: &str| state(&sv(st, status), &d, false);
    assert_eq!(s("cloud_quiet", "exited"), State::Quiet);
    assert_eq!(s("cloud_active", "exited"), State::Moving);
    assert_eq!(s("cloud_waiting", "exited"), State::Asks { channel: false });
    assert_eq!(s("queued", "queued"), State::Starting);
    let mut local = sv("done", "exited");
    local.location = Location::Local;
    local.discovered = false;
    assert_eq!(state(&local, &d, false), State::Exited);
    let f = det(vec![], vec![pr("open", "failure")]);
    assert_eq!(
        state(&sv("cloud_quiet", "exited"), &f, false),
        State::CiFailed
    );
    let r = det(vec![], vec![pr("review", "success")]);
    assert_eq!(state(&sv("cloud_quiet", "exited"), &r, false), State::Ready);
    let m = det(vec![], vec![pr("merged", "success")]);
    assert_eq!(
        state(&sv("cloud_quiet", "exited"), &m, false),
        State::Merged
    );
}

#[test]
fn verdict_templates() {
    let v = |s, f: VerdictFacts| verdict(s, &f).unwrap();
    assert_eq!(
        v(
            State::Quiet,
            VerdictFacts {
                ahead: Some(12),
                ..Default::default()
            }
        ),
        "12 commits ahead of main, no pull request. Nothing waits for you."
    );
    assert_eq!(
        v(
            State::Quiet,
            VerdictFacts {
                ahead: Some(1),
                ..Default::default()
            }
        ),
        "1 commit ahead of main, no pull request. Nothing waits for you."
    );
    assert_eq!(
        v(
            State::Quiet,
            VerdictFacts {
                idle: 7200,
                ..Default::default()
            }
        ),
        "No commits yet. Last output 2h ago."
    );
    assert_eq!(
        v(
            State::Moving,
            VerdictFacts {
                last_hour: Some(3),
                ..Default::default()
            }
        ),
        "Working. 3 commits in the last hour."
    );
    assert_eq!(v(State::Moving, VerdictFacts::default()), "Working.");
    assert_eq!(
        v(
            State::CiFailed,
            VerdictFacts {
                pr: Some(479),
                checks_total: Some(5),
                checks_failed: Some(1),
                ..Default::default()
            }
        ),
        "1 of 5 checks failed on #479. The session is idle and does not know."
    );
    assert_eq!(
        v(
            State::CiFailed,
            VerdictFacts {
                pr: Some(479),
                moving: true,
                ..Default::default()
            }
        ),
        "Checks failed on #479. The session is working."
    );
    assert_eq!(
        v(
            State::Ready,
            VerdictFacts {
                pr: Some(479),
                checks_total: Some(5),
                add: Some(230),
                del: Some(41),
                files: Some(6),
                ..Default::default()
            }
        ),
        "#479 is ready for review: 5 checks ok, +230 −41 in 6 files."
    );
    assert_eq!(
        v(
            State::Ready,
            VerdictFacts {
                pr: Some(479),
                ..Default::default()
            }
        ),
        "#479 is ready for review."
    );
    assert_eq!(
        v(
            State::Merged,
            VerdictFacts {
                pr: Some(479),
                pr_age: 2 * 86400,
                ..Default::default()
            }
        ),
        "#479 merged 2d ago. Safe to archive."
    );
    assert_eq!(
        v(
            State::Exited,
            VerdictFacts {
                exit_code: Some(0),
                ran_secs: Some(41 * 60),
                ..Default::default()
            }
        ),
        "Ended ok after 41 min."
    );
    assert_eq!(
        v(
            State::Exited,
            VerdictFacts {
                exit_code: Some(2),
                ..Default::default()
            }
        ),
        "Ended with exit code 2."
    );
    assert_eq!(
        v(
            State::Quiet,
            VerdictFacts {
                pr: Some(12),
                pr_stage: "draft".into(),
                ..Default::default()
            }
        ),
        "#12 is draft. Nothing waits for you."
    );
    assert!(verdict(State::Asks { channel: false }, &VerdictFacts::default()).is_none());
}

#[test]
fn inspector_facts_have_no_empty_rows() {
    let mut v = sv("cloud_quiet", "exited");
    v.branch = None;
    let f = facts(&v, &det(vec![], vec![]), None, None);
    assert!(f.is_empty());
    let f = facts(
        &sv("cloud_quiet", "exited"),
        &quiet_with_commits(2),
        Some("Split the router module"),
        None,
    );
    let keys: Vec<_> = f.iter().map(|(k, _)| k.as_str()).collect();
    // The oldest event is a commit, not the spawn: Neil's record starts there (B6).
    assert_eq!(keys, ["Branch", "First seen", "Parent"]);
    assert!(f.iter().all(|(_, v)| !v.is_empty()));
}

#[test]
fn started_only_from_the_spawn_event() {
    let mut d = quiet_with_commits(2);
    d.events[0].kind = "session.spawned".into();
    let f = facts(&sv("cloud_quiet", "exited"), &d, None, None);
    assert_eq!(f[1].0, "Started");
    // An event written after the spawn with an earlier time (a question found on the
    // first screen, 25 minutes old) is where the record starts (B6).
    let first = d.events[0].ts;
    let mut late = d.events[0].clone();
    late.ts = first - time::Duration::minutes(25);
    late.kind = "vt.decision".into();
    d.events.push(late);
    let f = facts(&sv("cloud_quiet", "exited"), &d, None, None);
    assert_eq!(f[1].0, "First seen");
}

#[test]
fn brief_applies_without_a_terminal_here() {
    let cloud = sv("cloud_quiet", "exited");
    assert!(applies(&cloud, false, false));
    assert!(!applies(&cloud, false, true));
    let mut local = sv("working", "running");
    local.location = Location::Local;
    assert!(!applies(&local, true, false));
    local.facts.status = "exited".into();
    assert!(applies(&local, true, false));
}

#[test]
fn pick_belongs_to_its_session() {
    let a: SessionId = "s-1".parse().unwrap();
    let b: SessionId = "s-2".parse().unwrap();
    let p = Some((a.clone(), Pick::Option(2)));
    assert_eq!(pick_for(&p, Some(&a)), Some(Pick::Option(2)));
    assert_eq!(pick_for(&p, Some(&b)), None);
    assert_eq!(pick_for(&p, None), None);
}

#[test]
fn checks_block_without_names_uses_the_count() {
    let mut p = pr("open", "failure");
    p.checks_failing = Some(2);
    let ch = checks(&det(vec![], vec![p])).unwrap();
    assert_eq!(ch.failed.as_deref(), Some("2 checks"));
    let _ = PrView {
        repo: String::new(),
        number: 0,
        light: Light::Grey,
        stage: String::new(),
    };
}

#[test]
fn lists_from_the_detail_loader() {
    use neil_core::detail::{CommitRow, FileRow, Lists as D};
    let d = D {
        commits: vec![
            CommitRow {
                sha7: "c19e4aa".into(),
                subject: "Split".into(),
                at: NOW - 3 * 3600,
            },
            CommitRow {
                sha7: "a41c9e2".into(),
                subject: "Fix".into(),
                at: NOW - 18 * 60,
            },
        ],
        files: vec![
            FileRow {
                path: "a.rs".into(),
                status: 'M',
                additions: 1,
                deletions: 1,
            },
            FileRow {
                path: "b.rs".into(),
                status: 'M',
                additions: 140,
                deletions: 12,
            },
        ],
        total_commits: 2,
        total_files: 9,
        additions: 310,
        deletions: 120,
    };
    let l = Lists::from_detail(&d, NOW);
    assert_eq!(l.commits[0], ("18m".into(), "Fix".into(), "a41c9e2".into()));
    assert_eq!(l.files[0].0, "b.rs");
    assert_eq!(
        (l.ahead, l.files_total, l.last_hour),
        (Some(2), Some(9), Some(1))
    );
}

#[test]
fn recap_is_the_newest_cloud_status_recap_in_sentences() {
    let d = det(
        vec![
            ev(
                "session.cloud_status",
                NOW - 300,
                json!({"recap": "Old recap."}),
            ),
            ev(
                "session.cloud_status",
                NOW - 60,
                json!({"recap": "Split the router into two modules. Fixed the import paths after it."}),
            ),
            ev("session.cloud_status", NOW - 10, json!({"recap": ""})),
        ],
        vec![],
    );
    assert_eq!(
        recap_of(&d.events),
        vec![
            "Split the router into two modules.".to_string(),
            "Fixed the import paths after it.".to_string()
        ]
    );
    assert!(recap_of(&[]).is_empty());
}

#[test]
fn detail_target_cloud_branch_or_ended_local_dir() {
    let d = det(vec![], vec![]);
    assert_eq!(
        detail_target(&sv("cloud_quiet", "exited"), &d),
        Some(DetailTarget::Cloud {
            profile: "default".into(),
            repo: "acme/api".into(),
            branch: "claude/split-router".into()
        })
    );
    let mut no_branch = sv("cloud_quiet", "exited");
    no_branch.branch = None;
    assert_eq!(detail_target(&no_branch, &d), None);
    let mut local = sv("done", "exited");
    local.location = Location::Local;
    local.discovered = false;
    local.work_dir = Some("/w/api".into());
    assert_eq!(
        detail_target(&local, &d),
        Some(DetailTarget::Local {
            dir: "/w/api".into()
        })
    );
    local.facts.status = "running".into();
    assert_eq!(
        detail_target(&local, &d),
        None,
        "a running local session has its terminal"
    );
}
