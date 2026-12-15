//! Activity, source ages and block heads (stage-spec §7.1, §7.2; PLAN task 8.1).
use neil_core::Event;
use neil_ui::brief::Lists;
use neil_ui::model::{PrInfo, SessionDetail};
use neil_ui::stage::activity::{
    self, ActivitySrc, Archived, CheckResult, FIRST_SEEN, FOOT, HandOff, activity_vm, checks_vm,
    commits_vm, find, page_down, page_up, rows, window,
};
use neil_ui::stage::handoff::Moved;
use neil_ui::stage::reach::{
    RowSource, SourceAsOf, changed_head, checks_head, commits_head, fact_source, head_ages,
    source_age,
};
use serde_json::{Value, json};

const NOW: i64 = 2_000_000_000;
const AS_OF: SourceAsOf = SourceAsOf {
    cloud: Some(NOW - 12),
    github: Some(NOW - 41),
};

fn ev(id: i64, kind: &str, at: i64, data: Value) -> Event {
    Event {
        id,
        session_id: "s1".parse().unwrap(),
        ts: time::OffsetDateTime::from_unix_timestamp(at).unwrap(),
        kind: kind.into(),
        data,
    }
}

/// A watched ask with a pull request, oldest first.
fn events() -> Vec<Event> {
    let pr = |extra: Value| {
        let mut d = json!({"number": 482, "url": "https://github.com/acme/api/pull/482"});
        d.as_object_mut()
            .unwrap()
            .extend(extra.as_object().unwrap().clone());
        d
    };
    vec![
        ev(
            1,
            "session.discovered",
            NOW - 9000,
            json!({"repo": "acme/api", "branch": "claude/rotate-auth-tokens"}),
        ),
        ev(
            2,
            "session.cloud_status",
            NOW - 8990,
            json!({"state": "cloud_busy", "detail": "", "recap": "Moved token issuance."}),
        ),
        ev(
            3,
            "pr.seen",
            NOW - 7000,
            pr(json!({"state": "OPEN", "checks": "pending"})),
        ),
        ev(
            4,
            "pr.pushed",
            NOW - 5000,
            pr(json!({"head_sha": "a3f91c2d00aa"})),
        ),
        ev(
            5,
            "pr.checks_passed",
            NOW - 4000,
            pr(json!({"from": "pending"})),
        ),
        ev(
            6,
            "session.cloud_status",
            NOW - 3000,
            json!({
                "state": "cloud_waiting",
                "detail": "Drop the legacy token table?",
                "pending_action": "DROP TABLE tokens",
                "recap": "It stopped before the cleanup step.",
            }),
        ),
        ev(7, "pr.review_requested", NOW - 2000, pr(json!({}))),
        ev(8, "pr.commented", NOW - 1000, pr(json!({"new": 1}))),
    ]
}

fn src<'a>(events: &'a [Event], commits: &'a [(String, String, String)]) -> ActivitySrc<'a> {
    ActivitySrc {
        events,
        commits,
        state: "cloud_waiting",
        cloud_checked: Some(NOW - 12),
        hand_off: None,
        first_seen: None,
        now: NOW,
        linked: true,
    }
}

#[test]
fn rows_are_newest_first_with_one_source_each() {
    let evs = events();
    let commits = vec![(
        "18m".to_string(),
        "Dual-read verify, backfill job".to_string(),
        "a3f91c2".to_string(),
    )];
    let r = rows(&src(&evs, &commits));
    assert!(r.windows(2).all(|w| w[0].at >= w[1].at), "{r:#?}");
    let got: Vec<(RowSource, &str)> = r.iter().map(|x| (x.source, x.text.as_str())).collect();
    assert_eq!(
        got,
        [
            (RowSource::Neil, "cloud check: still waiting for you"),
            (RowSource::Github, "1 new comment on #482"),
            (RowSource::Github, "review requested on #482"),
            (RowSource::Cloud, "state changed: working → waiting for you"),
            (RowSource::Github, "checks passed on #482"),
            (
                RowSource::Github,
                "push a3f91c2 “Dual-read verify, backfill job” to #482"
            ),
            (RowSource::Github, "pull request #482 found · open"),
            (RowSource::Cloud, "state: working"),
            (RowSource::Neil, FIRST_SEEN),
        ]
    );
    assert_eq!(r[0].at, NOW - 12);
    assert_eq!(r.last().unwrap().at, NOW - 9000);
}

/// The question, the pending command and the recap of a status event are not Activity.
#[test]
fn rows_never_carry_question_command_or_recap_text() {
    let evs = events();
    for r in rows(&src(&evs, &[])) {
        for bad in [
            "Drop the legacy",
            "DROP TABLE",
            "cleanup step",
            "Moved token",
        ] {
            assert!(!r.text.contains(bad), "{}", r.text);
        }
    }
}

#[test]
fn free_text_from_github_is_redacted_and_cut() {
    let secret = format!("ghp_{}", "a".repeat(36));
    let evs = vec![ev(
        1,
        "pr.pushed",
        NOW - 50,
        json!({"number": 7, "head_sha": "0123456789abcdef"}),
    )];
    let commits = vec![(
        String::new(),
        format!("token {secret} {}", "x".repeat(300)),
        "0123456".to_string(),
    )];
    let r = rows(&src(&evs, &commits));
    let push = r.iter().find(|x| x.text.starts_with("push")).unwrap();
    assert!(!push.text.contains(&secret), "{}", push.text);
    assert!(push.text.chars().count() <= 140, "{}", push.text.len());
}

#[test]
fn a_status_event_with_the_same_state_is_no_row() {
    let evs = vec![
        ev(
            1,
            "session.cloud_status",
            NOW - 300,
            json!({"state": "cloud_waiting"}),
        ),
        ev(
            2,
            "session.cloud_status",
            NOW - 200,
            json!({"state": "cloud_waiting", "detail": "other words"}),
        ),
    ];
    let mut s = src(&evs, &[]);
    s.cloud_checked = None;
    let r = rows(&s);
    assert_eq!(r.len(), 1, "{r:#?}");
    assert_eq!(r[0].text, "state: waiting for you");
}

#[test]
fn hand_off_rows_are_neils() {
    let evs = events();
    let mut s = src(&evs, &[]);
    s.cloud_checked = None;
    s.state = "cloud_busy";
    s.hand_off = Some(HandOff::Moved(Moved {
        opened_at: NOW - 100,
        after_s: 40,
    }));
    let r = rows(&s);
    assert_eq!(
        (r[0].at, r[0].source, r[0].text.as_str()),
        (
            NOW - 60,
            RowSource::Neil,
            "you opened it on claude.ai · it moved again after 40s"
        )
    );
    // Opened, no check since: the age only (§7.4, mockup 47).
    s.hand_off = Some(HandOff::Opened { at: NOW - 100 });
    let r = rows(&s);
    assert_eq!(
        (r[0].at, r[0].source, r[0].text.as_str()),
        (
            NOW - 100,
            RowSource::Neil,
            "you opened it on claude.ai 1m ago"
        )
    );
    // A cloud check after the open saw the same state: "no change since".
    s.cloud_checked = Some(NOW - 12);
    s.state = "cloud_waiting";
    s.hand_off = Some(HandOff::Opened { at: NOW - 600 });
    let r = rows(&s);
    let open = r
        .iter()
        .find(|x| x.at == NOW - 600)
        .expect("the hand-off row");
    assert_eq!(
        (open.source, open.text.as_str()),
        (
            RowSource::Neil,
            "you opened it on claude.ai 10m ago · no change since"
        )
    );
    // A check before the open says nothing about what came after it.
    s.cloud_checked = Some(NOW - 700);
    let r = rows(&s);
    let open = r
        .iter()
        .find(|x| x.at == NOW - 600)
        .expect("the hand-off row");
    assert_eq!(open.text, "you opened it on claude.ai 10m ago");
}

fn many(n: usize) -> Vec<Event> {
    (0..n)
        .map(|i| {
            let at = NOW - 100_000 + i as i64 * 60;
            match i % 3 {
                0 => ev(
                    i as i64,
                    "session.cloud_status",
                    at,
                    json!({"state": if i % 2 == 0 { "cloud_busy" } else { "cloud_waiting" }}),
                ),
                1 => ev(
                    i as i64,
                    "pr.pushed",
                    at,
                    json!({"number": 9, "head_sha": "abcdef012345"}),
                ),
                _ => ev(i as i64, "pr.commented", at, json!({"number": 9, "new": 2})),
            }
        })
        .collect()
}

#[test]
fn windowing_pages_without_loss_and_the_foot_is_on_the_last_page() {
    let evs = many(500);
    let mut s = src(&evs, &[]);
    s.cloud_checked = None;
    let all = rows(&s);
    assert_eq!(all.len(), 500);
    let per = 16;
    let (mut off, mut seen) = (0, vec![]);
    loop {
        let vm = activity_vm(&all, off, per, AS_OF, NOW, Archived::No, None);
        assert_eq!(vm.rows, window(&all, off, per));
        assert_eq!((vm.total, vm.offset, vm.per), (500, off, per));
        assert_eq!(vm.pages, 500usize.div_ceil(per));
        assert_eq!(vm.page, off / per);
        seen.extend(vm.rows.iter().cloned());
        let next = page_down(off, per, all.len());
        assert_eq!(vm.foot.is_some(), next == off, "the foot only at the end");
        if next == off {
            assert_eq!(vm.foot, Some(FOOT));
            assert_eq!(FOOT, "Start of what Neil has seen.");
            break;
        }
        off = next;
    }
    assert_eq!(seen, all, "no row lost or doubled");
    assert_eq!(page_up(off, per), off - per);
    assert_eq!(page_up(0, per), 0);
    // Out of range: the last page, never an empty window.
    let vm = activity_vm(&all, 10_000, per, AS_OF, NOW, Archived::No, None);
    assert!(!vm.rows.is_empty() && vm.foot.is_some());
    assert!(window(&all, 0, 0).is_empty());
}

#[test]
fn find_filters_by_text_and_source() {
    let evs = events();
    let all = rows(&src(&evs, &[]));
    assert_eq!(find(&all, "").len(), all.len());
    let hits = find(&all, "REVIEW");
    assert_eq!(hits.len(), 1);
    assert_eq!(hits[0].text, "review requested on #482");
    assert!(
        find(&all, "github")
            .iter()
            .all(|r| r.source == RowSource::Github)
    );
    assert_eq!(find(&all, "github").len(), 5);
    assert!(find(&all, "no such thing").is_empty());
}

#[test]
fn empty_and_archived_texts() {
    let clock = |t: i64| format!("T{}", t - NOW);
    // Only "first seen" (and a check that saw no change): the empty text, no rows.
    let evs = vec![ev(1, "session.discovered", NOW - 500, json!({}))];
    let all = rows(&src(&evs, &[]));
    assert_eq!(all.len(), 2);
    let vm = activity_vm(
        &all,
        0,
        8,
        AS_OF,
        NOW,
        Archived::No,
        activity::first_seen(&evs),
    );
    assert!(vm.rows.is_empty() && vm.foot.is_none());
    assert_eq!(
        vm.empty_text(&clock).as_deref(),
        Some("Neil first saw this session at T-500. Nothing has changed since.")
    );
    assert_eq!(vm.head, "", "no row shown, no source age");
    // No event at all, first seen from the caller.
    let mut s = src(&[], &[]);
    s.cloud_checked = None;
    s.first_seen = Some(NOW - 900);
    let all = rows(&s);
    let vm = activity_vm(&all, 0, 8, AS_OF, NOW, Archived::No, s.first_seen);
    assert_eq!(
        vm.empty_text(&clock).as_deref(),
        Some("Neil first saw this session at T-900. Nothing has changed since.")
    );
    // First seen unknown: no time is made up.
    let vm = activity_vm(&[], 0, 8, AS_OF, NOW, Archived::No, None);
    let t = vm.empty_text(&clock).unwrap();
    assert!(
        !t.contains(" at ") && t.contains("Nothing has changed"),
        "{t}"
    );
    // With rows: no empty text.
    let evs = events();
    let all = rows(&src(&evs, &[]));
    let vm = activity_vm(&all, 0, 8, AS_OF, NOW, Archived::No, None);
    assert_eq!(vm.empty_text(&clock), None);
    assert_eq!((vm.archived.as_deref(), vm.state_word), (None, None));
    // Archived on claude.ai.
    let at = Some(NOW - 2 * 86400 - 5);
    let vm = activity_vm(&all, 0, 8, AS_OF, NOW, Archived::OnCloud { at }, None);
    assert_eq!(
        vm.archived.as_deref(),
        Some("Archived on claude.ai 2d ago.")
    );
    assert_eq!(vm.state_word, Some("Done"));
    let vm = activity_vm(&all, 0, 8, AS_OF, NOW, Archived::OnCloud { at: None }, None);
    assert_eq!(vm.archived.as_deref(), Some("Archived on claude.ai."));
    assert!(!vm.archived.unwrap().contains("0s"));
}

/// PLAN phase 8: a polled row always has its source age in the block head.
#[test]
fn a_polled_row_always_has_its_source_age_in_the_head() {
    let evs = many(200);
    let mut all = rows(&src(&evs, &[]));
    all.extend(rows(&src(&events(), &[])));
    for as_of in [
        AS_OF,
        SourceAsOf::default(),
        SourceAsOf {
            cloud: Some(NOW - 5),
            github: None,
        },
    ] {
        for per in [1, 3, 7, 16] {
            let mut off = 0;
            loop {
                let vm = activity_vm(&all, off, per, as_of, NOW, Archived::No, None);
                for s in [RowSource::Cloud, RowSource::Github] {
                    let shown = vm.rows.iter().any(|r| r.source == s);
                    let part = source_age(s, as_of, NOW);
                    assert!(!part.is_empty() && part.starts_with(s.tag()));
                    assert_eq!(
                        vm.head.contains(&part),
                        shown,
                        "{} / {:?}",
                        vm.head,
                        vm.rows
                    );
                }
                assert!(!vm.head.contains("neil"));
                let next = page_down(off, per, all.len());
                if next == off {
                    break;
                }
                off = next;
            }
        }
    }
    use RowSource::*;
    assert_eq!(
        head_ages([Github, Neil, Cloud, Github], AS_OF, NOW),
        "cloud 12s ago · github 41s ago"
    );
    assert_eq!(head_ages([Github], AS_OF, NOW), "github 41s ago");
    assert_eq!(head_ages([Neil], AS_OF, NOW), "");
    assert_eq!(
        changed_head(AS_OF, NOW, 8, 14),
        "github 41s ago · top 8 of 14"
    );
    assert_eq!(checks_head(AS_OF, NOW), "github 41s ago");
    assert_eq!(commits_head(AS_OF, NOW, 5), "github 41s ago · newest 5");
}

#[test]
fn an_unknown_age_is_never_0s() {
    use RowSource::*;
    let none = SourceAsOf::default();
    let zero = SourceAsOf {
        cloud: Some(0),
        github: Some(-4),
    };
    for as_of in [none, zero] {
        for now in [0, NOW] {
            let texts = [
                head_ages([Cloud, Github], as_of, now),
                changed_head(as_of, now, 8, 14),
                checks_head(as_of, now),
                commits_head(as_of, now, 5),
            ];
            for t in texts {
                assert!(!t.contains("0s") && !t.contains(" ago"), "{t}");
                assert!(t.contains("not checked yet"), "{t}");
            }
        }
    }
    assert_eq!(
        head_ages([Cloud, Github], none, NOW),
        "cloud not checked yet · github not checked yet"
    );
    assert_eq!(
        changed_head(none, NOW, 8, 14),
        "github not checked yet · top 8 of 14"
    );
    // No clock value yet: the check is known, its age is not. No age is claimed.
    let t = head_ages([Cloud, Github], AS_OF, 0);
    assert!(!t.contains("0s") && !t.contains("ago"), "{t}");
    assert_eq!(t, "cloud checked · github checked");
    // A real zero is a real age.
    let just = SourceAsOf {
        cloud: Some(NOW),
        github: None,
    };
    assert_eq!(head_ages([Cloud], just, NOW), "cloud 0s ago");
}

/// I22: the age text comes from the time and the one clock that is passed, nothing else.
#[test]
fn head_ages_come_from_the_clock_only() {
    use neil_ui::stage::age::AgeClock;
    let mut clock = AgeClock::default();
    let as_of = SourceAsOf {
        cloud: Some(NOW - 3),
        github: Some(NOW - 3),
    };
    let mut texts = std::collections::BTreeSet::new();
    for wall in NOW..NOW + 60 {
        clock.tick(wall);
        let t = head_ages([RowSource::Cloud], as_of, clock.now());
        let shown: i64 = (t
            .strip_prefix("cloud ")
            .and_then(|t| t.strip_suffix("s ago")))
        .unwrap_or_else(|| panic!("{t}"))
        .parse()
        .unwrap();
        let truth = wall - (NOW - 3);
        assert!(shown <= truth && shown >= truth - 10, "{shown} vs {truth}");
        texts.insert(t);
    }
    assert!(texts.len() <= 7, "one text per clock step: {texts:?}");
    // Equal without a tick, however often it is built.
    let all = rows(&src(&events(), &[]));
    let a = activity_vm(&all, 0, 8, AS_OF, clock.now(), Archived::No, None);
    assert_eq!(
        a,
        activity_vm(&all, 0, 8, AS_OF, clock.now(), Archived::No, None)
    );
    // The modules read no clock of their own.
    for f in ["src/stage/activity.rs", "src/stage/reach.rs"] {
        let s = std::fs::read_to_string(format!("{}/{f}", env!("CARGO_MANIFEST_DIR"))).unwrap();
        for bad in ["SystemTime", "now_utc", "Instant::now"] {
            assert!(!s.contains(bad), "{f} reads {bad}");
        }
    }
}

#[test]
fn facts_have_one_source_per_row() {
    use RowSource::*;
    for (name, want) in [
        ("State", Cloud),
        ("Since", Cloud),
        ("Last event", Cloud),
        ("Branch", Cloud),
        ("Origin", Cloud),
        ("PR", Github),
        ("Checks", Github),
        ("Diff", Github),
        ("Note", Neil),
        ("Age", Neil),
    ] {
        assert_eq!(fact_source(name, true), want, "{name}");
    }
    // Hosted: Neil's own facts; only what GitHub gave is polled.
    assert_eq!(fact_source("State", false), Neil);
    assert_eq!(fact_source("Branch", false), Neil);
    assert_eq!(fact_source("PR", false), Github);
    let srcs = ["State", "Branch", "PR"].map(|n| fact_source(n, true));
    assert_eq!(
        head_ages(srcs, AS_OF, NOW),
        "cloud 12s ago · github 41s ago"
    );
    assert_eq!(
        head_ages([fact_source("PR", true)], AS_OF, NOW),
        "github 41s ago"
    );
}

#[test]
fn checks_by_name_and_commits_newest() {
    let d = SessionDetail {
        prs: vec![PrInfo {
            repo: "acme/api".into(),
            number: 482,
            updated_at: NOW - 100,
            check_runs: vec![
                ("lint".into(), "pass".into()),
                ("build".into(), "pass".into()),
                ("unit tests".into(), "fail".into()),
                ("docs".into(), "pending".into()),
                ("e2e".into(), "skipping".into()),
            ],
            ..Default::default()
        }],
        ..Default::default()
    };
    let c = checks_vm(&d, AS_OF, NOW).unwrap();
    assert_eq!(c.head, "github 41s ago");
    let got: Vec<(&str, CheckResult)> =
        c.rows.iter().map(|r| (r.name.as_str(), r.result)).collect();
    assert_eq!(
        got,
        [
            ("lint", CheckResult::Passed),
            ("build", CheckResult::Passed),
            ("unit tests", CheckResult::Failed),
            ("docs", CheckResult::Running),
            ("e2e", CheckResult::Skipped),
        ]
    );
    assert!(
        c.rows
            .iter()
            .all(|r| r.at.is_none() && r.duration_s.is_none())
    );
    assert_eq!(c.summary, "2 passed · 1 failed · 1 running · 1 skipped");
    assert_eq!(CheckResult::Passed.word(), "passed");
    assert!(checks_vm(&SessionDetail::default(), AS_OF, NOW).is_none());

    let l = Lists {
        commits: (0..7)
            .map(|i| {
                (
                    format!("{i}m"),
                    format!("subject {i}"),
                    format!("sha000{i}"),
                )
            })
            .collect(),
        commit_at: (0..7).map(|i| NOW - i * 60).collect(),
        ..Default::default()
    };
    let c = commits_vm(&l, activity::COMMITS_ROWS, AS_OF, NOW).unwrap();
    assert_eq!(c.head, "github 41s ago · newest 5");
    assert_eq!(c.rows.len(), 5);
    assert_eq!(
        (
            c.rows[0].sha.as_str(),
            c.rows[0].subject.as_str(),
            c.rows[0].at
        ),
        ("sha0000", "subject 0", Some(NOW))
    );
    let c = commits_vm(&l, activity::COMMITS_ROWS_WITH_PR, AS_OF, NOW).unwrap();
    assert_eq!(
        (c.head.as_str(), c.rows.len()),
        ("github 41s ago · newest 2", 2)
    );
    // Times unknown (an older list): no time, never 0.
    let l = Lists {
        commit_at: vec![],
        ..l
    };
    assert!(
        commits_vm(&l, 5, AS_OF, NOW)
            .unwrap()
            .rows
            .iter()
            .all(|r| r.at.is_none())
    );
    assert!(commits_vm(&Lists::default(), 5, AS_OF, NOW).is_none());
}

#[test]
fn time_text_is_day_and_clock_in_the_zone() {
    assert_eq!(activity::time_text(0, 0), "Thu 00:00");
    assert_eq!(activity::time_text(0, 3600), "Thu 01:00");
}

/// §7.2: "Equal events that follow each other are one row with `× n` and the time of
/// the newest."
#[test]
fn equal_events_that_follow_each_other_are_one_row() {
    let c =
        |i: i64, at: i64, new: u64| ev(i, "pr.commented", at, json!({"number": 482, "new": new}));
    let evs = vec![
        c(1, NOW - 900, 1),
        ev(2, "pr.checks_pending", NOW - 800, json!({"number": 482})),
        c(3, NOW - 700, 1),
        c(4, NOW - 600, 1),
        c(5, NOW - 500, 1),
        c(6, NOW - 400, 2),
        ev(7, "pr.checks_pending", NOW - 300, json!({"number": 482})),
        ev(8, "pr.checks_pending", NOW - 200, json!({"number": 482})),
    ];
    let mut s = src(&evs, &[]);
    s.cloud_checked = None;
    let r = rows(&s);
    let got: Vec<(i64, &str, usize)> = r.iter().map(|x| (x.at, x.text.as_str(), x.n)).collect();
    assert_eq!(
        got,
        [
            // Two that follow each other: one row, the time of the newest.
            (NOW - 200, "checks running on #482", 2),
            (NOW - 400, "2 new comments on #482", 1),
            (NOW - 500, "1 new comment on #482", 3),
            // Equal to the row at the top, but another event lies between: its own row.
            (NOW - 800, "checks running on #482", 1),
            (NOW - 900, "1 new comment on #482", 1),
        ]
    );
    let times: Vec<Option<String>> = r.iter().map(|x| x.times()).collect();
    assert_eq!(times[0].as_deref(), Some("× 2"));
    assert_eq!(times[1], None, "one event has no count");
    assert_eq!(times[2].as_deref(), Some("× 3"));
    // Equal text of another source is another row.
    assert!(r.iter().all(|x| x.source == RowSource::Github));
}

#[test]
fn paging_counts_the_collapsed_rows() {
    // 40 events: 10 runs of 4 equal comments, each run closed by a push.
    let evs: Vec<Event> = (0..50i64)
        .map(|i| {
            let at = NOW - 10_000 + i * 60;
            if i % 5 == 4 {
                ev(i, "pr.pushed", at, json!({"number": 9}))
            } else {
                ev(i, "pr.commented", at, json!({"number": 9, "new": 1}))
            }
        })
        .collect();
    let mut s = src(&evs, &[]);
    s.cloud_checked = None;
    let all = rows(&s);
    assert_eq!(all.len(), 20, "{all:#?}");
    assert_eq!(all.iter().map(|r| r.n).sum::<usize>(), 50, "no event lost");
    let vm = activity_vm(&all, 0, 8, AS_OF, NOW, Archived::No, None);
    assert_eq!((vm.total, vm.pages, vm.rows.len()), (20, 3, 8));
    assert_eq!(vm.rows[1].n, 4);
    assert_eq!(vm.foot, None);
    let off = page_down(page_down(0, 8, all.len()), 8, all.len());
    let vm = activity_vm(&all, off, 8, AS_OF, NOW, Archived::No, None);
    assert_eq!((vm.offset, vm.rows.len(), vm.foot), (16, 4, Some(FOOT)));
    // A find keeps the count of a row.
    let hits = find(&all, "comment");
    assert_eq!(hits.len(), 10);
    assert!(hits.iter().all(|r| r.n == 4));
}
