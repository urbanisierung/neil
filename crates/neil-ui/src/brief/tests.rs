use super::*;
use neil_board::PrView;
use neil_core::{Light, config::Config};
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

fn cfg() -> Config {
    Config::default()
}

#[test]
fn center_kind_by_selection() {
    assert_eq!(center_kind(false, false, false), CenterKind::Zero);
    assert_eq!(center_kind(true, true, false), CenterKind::Terminal);
    assert_eq!(center_kind(true, false, false), CenterKind::Brief);
    assert_eq!(center_kind(true, true, true), CenterKind::Table);
    assert_eq!(center_kind(false, false, true), CenterKind::Table);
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
fn owners_case_cloud_quiet_brief() {
    let km = Keymap::defaults();
    let c = cfg();
    let lists = Lists::default();
    let ctx = Ctx {
        km: &km,
        cfg: &c,
        lists: &lists,
        screen: None,
        live: false,
        pick: None,
    };
    let b = brief(&sv("cloud_quiet", "exited"), &quiet_with_commits(12), &ctx);
    assert_eq!(b.state, State::Quiet);
    assert_eq!(
        b.verdict.as_deref(),
        Some("12 commits ahead of main, no pull request. Nothing waits for you.")
    );
    assert_eq!(b.header.chip, "quiet 18m");
    assert_eq!(b.header.meta, "acme/api · cloud · watch-only");
    let labels: Vec<_> = b.actions.iter().map(|a| a.label.as_str()).collect();
    assert_eq!(
        labels,
        ["create PR…", "open on claude.ai", "run locally…", "archive"]
    );
    assert!(b.actions[0].primary && b.actions[0].keys == "Enter");
    // No lists yet: no block is drawn (D10).
    assert!(b.blocks.is_empty());
    assert!(b.question.is_none());
}

#[test]
fn create_pr_is_the_github_form_for_the_branch() {
    let (p, l) = primary_of(
        State::Quiet,
        &sv("cloud_quiet", "exited"),
        &quiet_with_commits(3),
        &cfg(),
    )
    .unwrap();
    assert_eq!(l, "create PR…");
    assert_eq!(
        p,
        Primary::CreatePr {
            repo: "acme/api".into(),
            branch: "claude/split-router".into()
        }
    );
    // No commits: nothing to open a PR for.
    assert!(
        primary_of(
            State::Quiet,
            &sv("cloud_quiet", "exited"),
            &quiet_with_commits(0),
            &cfg()
        )
        .is_none()
    );
}

#[test]
fn lists_fill_blocks_in_order() {
    let km = Keymap::defaults();
    let c = cfg();
    let lists = Lists {
        commits: vec![(
            "18m".into(),
            "Fix the import paths".into(),
            "a41c9e2".into(),
        )],
        ahead: Some(12),
        files: vec![
            ("src/router/write.rs".into(), 140, 12),
            ("src/router/read.rs".into(), 96, 8),
        ],
        files_total: Some(9),
        recap: vec!["Split the router.".into()],
        ..Default::default()
    };
    let ctx = Ctx {
        km: &km,
        cfg: &c,
        lists: &lists,
        screen: None,
        live: false,
        pick: None,
    };
    let b = brief(&sv("cloud_quiet", "exited"), &quiet_with_commits(12), &ctx);
    assert!(matches!(b.blocks[0], Block::Recap(_)));
    assert!(matches!(b.blocks[1], Block::Commits { total: 12, .. }));
    match &b.blocks[2] {
        Block::Files {
            total, add, del, ..
        } => assert_eq!((*total, *add, *del), (9, 236, 20)),
        x => panic!("{x:?}"),
    }
}

#[test]
fn cloud_question_cannot_be_answered_here() {
    let km = Keymap::defaults();
    let c = cfg();
    let lists = Lists::default();
    let ctx = Ctx {
        km: &km,
        cfg: &c,
        lists: &lists,
        screen: None,
        live: false,
        pick: Some(Pick::Option(1)),
    };
    let b = brief(&sv("cloud_waiting", "exited"), &det(vec![], vec![]), &ctx);
    let q = b.question.unwrap();
    assert!(!q.channel && !q.typed);
    assert!(q.options.iter().all(|o| !o.picked));
    assert_eq!(b.actions[0].label, "answer on claude.ai");
    assert!(b.actions[0].primary);
    assert_eq!(b.actions[0].action, Action::OpenClaude);
    assert!(b.verdict.is_none());
}

#[test]
fn local_question_selects_then_sends() {
    let km = Keymap::defaults();
    let c = cfg();
    let lists = Lists::default();
    let screen = "Which palette?\n❯ 1. Use the default\n  2. Keep brand colours\n";
    let mut v = sv("needs_me", "running");
    v.location = Location::Local;
    v.discovered = false;
    v.cloud_session_id = None;
    let d = det(vec![], vec![]);
    let ctx = Ctx {
        km: &km,
        cfg: &c,
        lists: &lists,
        screen: Some(screen),
        live: true,
        pick: None,
    };
    let b = brief(&v, &d, &ctx);
    let q = b.question.clone().unwrap();
    assert!(q.channel);
    assert_eq!(q.options.len(), 2);
    assert!(q.options.iter().all(|o| !o.picked));
    assert_eq!(b.actions[0].label, "select the first option");
    let ctx = Ctx {
        pick: Some(Pick::Option(2)),
        ..ctx
    };
    let b = brief(&v, &d, &ctx);
    let q = b.question.unwrap();
    assert!(q.options[1].picked && !q.options[0].picked);
    assert_eq!(b.actions[0].label, "send “2”");
    assert_eq!(b.actions[1].label, "cancel");
}

#[test]
fn ci_failed_brief_has_checks_and_fix_ci_sends() {
    let km = Keymap::defaults();
    let c = example_cfg();
    let lists = Lists::default();
    let mut p = pr("open", "failure");
    p.check_runs = vec![
        ("test (ubuntu)".into(), "fail".into()),
        ("test (macos)".into(), "pass".into()),
        ("lint".into(), "pass".into()),
        ("build".into(), "pass".into()),
        ("docs".into(), "pass".into()),
    ];
    let d = det(
        vec![ev(
            "pr.checks_failed",
            NOW - 420,
            json!({"number": 479, "check": "test (ubuntu)", "lines": ["FAIL tests/list.spec.ts > cursor", "expected 50 items, received 49", "third"]}),
        )],
        vec![p],
    );
    let ctx = Ctx {
        km: &km,
        cfg: &c,
        lists: &lists,
        screen: None,
        live: false,
        pick: None,
    };
    let b = brief(&sv("cloud_idle", "exited"), &d, &ctx);
    assert_eq!(b.state, State::CiFailed);
    assert_eq!(b.header.chip, "CI failed 7m");
    assert_eq!(
        b.verdict.as_deref(),
        Some("1 of 5 checks failed on #479. The session is idle and does not know.")
    );
    assert_eq!(b.actions[0].label, "fix CI…");
    match &b.blocks[0] {
        Block::Checks(ch) => {
            assert_eq!(ch.failed.as_deref(), Some("test (ubuntu)"));
            assert_eq!(ch.lines.len(), 2);
            assert_eq!(ch.passed.len(), 4);
        }
        x => panic!("{x:?}"),
    }
    assert!(matches!(b.blocks[1], Block::FixCiSends(_)));
    assert_eq!(
        primary_of(State::CiFailed, &sv("cloud_idle", "exited"), &d, &c)
            .unwrap()
            .0,
        Primary::FixCi {
            repo: "acme/api".into(),
            number: 479
        }
    );
}

#[test]
fn exited_local_brief_has_result_steps_and_scrollback() {
    let km = Keymap::defaults();
    let c = example_cfg();
    let lists = Lists::default();
    let mut v = sv("done", "exited");
    v.location = Location::Local;
    v.discovered = false;
    v.cloud_session_id = None;
    let d = det(
        vec![
            ev("session.spawned", NOW - 3000, json!({})),
            ev("session.exited", NOW - 3000 + 41 * 60, json!({"code": 0})),
        ],
        vec![],
    );
    let screen = "line a\n\nline b\n";
    let ctx = Ctx {
        km: &km,
        cfg: &c,
        lists: &lists,
        screen: Some(screen),
        live: false,
        pick: None,
    };
    let b = brief(&v, &d, &ctx);
    assert_eq!(b.state, State::Exited);
    assert_eq!(b.verdict.as_deref(), Some("Ended ok after 41 min."));
    assert_eq!(b.actions[0].label, "follow-up in the same repo");
    assert!(b.actions[0].primary && b.actions[0].keys == "Enter");
    assert!(b.actions.iter().any(|a| a.action == Action::Archive));
    assert_eq!(
        b.blocks,
        vec![Block::Scrollback(vec!["line a".into(), "line b".into()])]
    );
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

fn example_cfg() -> Config {
    neil_core::config::load_str(include_str!("../../../../examples/neil.toml")).unwrap()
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

#[test]
fn loading_and_failed_lists_hold_one_block() {
    let km = Keymap::defaults();
    let c = cfg();
    let mk = |load: Load| Lists {
        load,
        ..Default::default()
    };
    let run = |l: &Lists| {
        brief(
            &sv("cloud_quiet", "exited"),
            &quiet_with_commits(12),
            &Ctx {
                km: &km,
                cfg: &c,
                lists: l,
                screen: None,
                live: false,
                pick: None,
            },
        )
        .blocks
    };
    assert_eq!(
        run(&mk(Load::Loading)),
        vec![Block::ListsLoading {
            commits: LIST_ROWS,
            files: LIST_ROWS
        }]
    );
    assert_eq!(
        run(&mk(Load::Failed("GitHub answered 403".into()))),
        vec![Block::ListsFailed("GitHub answered 403".into())]
    );
    assert!(run(&mk(Load::Idle)).is_empty());
}
