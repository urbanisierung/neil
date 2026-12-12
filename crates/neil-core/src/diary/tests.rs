use super::memory::*;
use super::*;
use std::path::Path;

/// 2026-12-02 (Wed) 12:00 UTC.
const WED: i64 = 1_796_212_800;

fn e(id: &str, created_at: i64) -> Entry {
    Entry {
        id: id.into(),
        created_at,
        ..Default::default()
    }
}

fn t(id: i64, parent: Option<i64>, title: &str) -> Topic {
    Topic {
        id,
        parent,
        title: title.into(),
        archived: false,
    }
}

/// Unix seconds of a UTC civil date at 12:00 (via the same days-from-civil formula).
fn ts(y: i64, m: i64, d: i64, h: i64) -> i64 {
    let y2 = if m <= 2 { y - 1 } else { y };
    let era = y2.div_euclid(400);
    let yoe = y2 - era * 400;
    let mp = (m + 9) % 12;
    let doy = (153 * mp + 2) / 5 + d - 1;
    let doe = yoe * 365 + yoe / 4 - yoe / 100 + doy;
    (era * 146_097 + doe - 719_468) * 86_400 + h * 3600
}

#[test]
fn timeline_groups_days_and_weeks() {
    let es = vec![
        e("a", WED),
        e("b", WED + 60),
        e("c", WED - 86_400),
        e("d", WED - 7 * 86_400),
    ];
    let w = timeline(&es, 0);
    assert_eq!(w.len(), 2);
    assert_eq!(w[0].key, "2026-W49");
    assert_eq!(w[0].label, "WEEK 49");
    assert_eq!(w[0].days.len(), 2);
    assert_eq!(w[0].days[0].key, "2026-12-02");
    assert_eq!(w[0].days[0].label, "Wed 2 Dec");
    assert_eq!(w[0].days[0].entries, vec![1, 0]);
    assert_eq!(w[0].days[1].key, "2026-12-01");
    assert_eq!(w[1].key, "2026-W48");
}

#[test]
fn timeline_iso_year_border() {
    let es = vec![
        e("a", ts(2026, 1, 1, 12)),
        e("b", ts(2021, 1, 1, 12)),
        e("c", ts(2024, 12, 30, 12)),
    ];
    let w = timeline(&es, 0);
    let keys: Vec<_> = w.iter().map(|w| w.key.as_str()).collect();
    assert_eq!(keys, ["2026-W01", "2025-W01", "2020-W53"]);
}

#[test]
fn timeline_offset_crosses_midnight() {
    // 2026-12-02 23:30 UTC is 2026-12-03 (Thu) at +1h.
    let es = vec![e("a", ts(2026, 12, 2, 23) + 1800)];
    assert_eq!(timeline(&es, 0)[0].days[0].key, "2026-12-02");
    assert_eq!(timeline(&es, 3600)[0].days[0].key, "2026-12-03");
    assert_eq!(timeline(&es, 3600)[0].days[0].label, "Thu 3 Dec");
    // Sunday night -> Monday moves into the next ISO week.
    let sun = vec![e("a", ts(2026, 12, 6, 23) + 1800)];
    assert_eq!(timeline(&sun, 0)[0].key, "2026-W49");
    assert_eq!(timeline(&sun, 3600)[0].key, "2026-W50");
    // Negative offset.
    assert_eq!(timeline(&es, -86_400 / 2)[0].days[0].key, "2026-12-02");
}

#[test]
fn timeline_includes_archived_and_sorts_ties_by_id() {
    let mut a = e("b", WED);
    a.archived = true;
    let es = vec![a, e("a", WED)];
    let w = timeline(&es, 0);
    assert_eq!(w[0].days[0].entries.len(), 2);
    assert_eq!(w[0].days[0].entries, vec![1, 0]); // id "a" before "b"
}

#[test]
fn topic_path_cases() {
    assert_eq!(
        parse_topic_path("payments / retries"),
        Ok(("payments".into(), Some("retries".into())))
    );
    assert_eq!(parse_topic_path("payments"), Ok(("payments".into(), None)));
    assert_eq!(
        parse_topic_path("  a   b /  c  d "),
        Ok(("a b".into(), Some("c d".into())))
    );
    assert_eq!(parse_topic_path(""), Err(PathError::Empty));
    assert_eq!(parse_topic_path("a/"), Err(PathError::Empty));
    assert_eq!(parse_topic_path("/a"), Err(PathError::Empty));
    assert_eq!(parse_topic_path("a/b/c"), Err(PathError::TooDeep));
    let long = "é".repeat(80);
    let (a, _) = parse_topic_path(&long).unwrap();
    assert_eq!(a.chars().count(), 60);
    assert!(!PathError::Empty.to_string().is_empty());
}

#[test]
fn tree_nests_and_lists_no_topic_by_repo() {
    let topics = vec![
        t(1, None, "payments"),
        t(2, Some(1), "retries"),
        t(3, None, "Auth"),
        t(4, Some(1), "Billing"),
        Topic {
            archived: true,
            ..t(5, None, "old")
        },
    ];
    let mut e0 = e("e0", 10);
    e0.topic = Some(2);
    let mut e1 = e("e1", 20);
    e1.topic = Some(2);
    let mut e2 = e("e2", 5);
    e2.topic = Some(1);
    let mut e3 = e("e3", 1);
    e3.repo = Some("zeta".into());
    let mut e4 = e("e4", 2);
    e4.repo = Some("alpha".into());
    e4.archived = true;
    let e5 = e("e5", 3);
    let mut e6 = e("e6", 4);
    e6.topic = Some(5); // archived topic -> no topic
    e6.repo = Some("alpha".into());
    let mut e7 = e("e7", 6);
    e7.topic = Some(99); // unknown
    let es = vec![e0, e1, e2, e3, e4, e5, e6, e7];
    let (areas, none) = topics_tree(&topics, &es);
    let titles: Vec<_> = areas.iter().map(|a| a.topic.title.as_str()).collect();
    assert_eq!(titles, ["Auth", "payments"]);
    let p = &areas[1];
    assert_eq!(p.entries, vec![2]);
    let ct: Vec<_> = p.children.iter().map(|c| c.topic.title.as_str()).collect();
    assert_eq!(ct, ["Billing", "retries"]);
    assert_eq!(p.children[1].entries, vec![1, 0]); // newest first
    let names: Vec<_> = none.iter().map(|(r, _)| r.as_str()).collect();
    assert_eq!(names, ["alpha", "zeta", "(no repo)"]);
    assert_eq!(none[0].1, vec![6, 4]); // e6 (t=4) then e4 (t=2)
    assert_eq!(none[2].1, vec![7, 5]);
}

#[test]
fn path_and_area_of() {
    let topics = vec![t(1, None, "payments"), t(2, Some(1), "retries")];
    assert_eq!(
        topic_path(&topics, 2).as_deref(),
        Some("payments / retries")
    );
    assert_eq!(topic_path(&topics, 1).as_deref(), Some("payments"));
    assert_eq!(topic_path(&topics, 9), None);
    assert_eq!(area_of(&topics, 2), Some(1));
    assert_eq!(area_of(&topics, 1), Some(1));
    assert_eq!(area_of(&topics, 9), None);
}

#[test]
fn matches_entry_fields() {
    let topics = vec![t(1, None, "payments"), t(2, Some(1), "Retries")];
    let mut en = e("x", 1);
    en.title = "Fix login".into();
    en.repo = Some("acme/web".into());
    en.note = Some("remember the Flaky test".into());
    en.pr_titles = vec!["Backoff for webhooks".into()];
    en.summary = Some("Added jitter".into());
    en.topic = Some(2);
    for q in [
        "",
        "login",
        "ACME",
        "flaky",
        "webhooks",
        "retries",
        "payments / ret",
        "jitter",
    ] {
        assert!(matches_entry(&en, &topics, q), "{q}");
    }
    assert!(!matches_entry(&en, &topics, "nope"));
}

#[test]
fn learnings() {
    assert_eq!(parse_learning("rule: x"), ("rule".into(), "x".into()));
    assert_eq!(
        parse_learning("  TODO:   buy milk "),
        ("todo".into(), "buy milk".into())
    );
    assert_eq!(
        parse_learning("Learning: y"),
        ("learning".into(), "y".into())
    );
    assert_eq!(
        parse_learning("plain  text"),
        ("learning".into(), "plain  text".into())
    );
    assert_eq!(parse_learning(&"a".repeat(600)).1.chars().count(), 500);
    let l = Learning {
        text: "Use Jitter".into(),
        kind: "rule".into(),
        status: "proposed".into(),
        ..Default::default()
    };
    assert!(learning_matches(&l, "jitter"));
    assert!(learning_matches(&l, "RULE"));
    assert!(learning_matches(&l, "propos"));
    assert!(!learning_matches(&l, "zzz"));
}

#[test]
fn memory_files() {
    let d = tempfile::tempdir().unwrap();
    assert!(memory_dir(d.path(), "/a/b").ends_with("projects/-a-b/memory"));
    assert!(list_memory(&d.path().join("missing")).is_empty());
    let m = d.path().join("mem");
    std::fs::create_dir_all(m.join("sub.md")).unwrap();
    std::fs::write(m.join("b.md"), "b").unwrap();
    std::fs::write(m.join("a.md"), "a").unwrap();
    std::fs::write(m.join("c.txt"), "c").unwrap();
    let names: Vec<_> = list_memory(&m).into_iter().map(|f| f.name).collect();
    assert_eq!(names, ["a.md", "b.md"]);
    assert_eq!(claude_md(d.path()), None);
    std::fs::write(d.path().join("CLAUDE.md"), "hi").unwrap();
    assert_eq!(claude_md(d.path()), Some(d.path().join("CLAUDE.md")));
}

#[test]
fn read_capped_truncates_on_char_boundary() {
    let d = tempfile::tempdir().unwrap();
    let p = d.path().join("f.md");
    std::fs::write(&p, "héllo wörld").unwrap();
    assert_eq!(read_capped(&p, 100).unwrap(), "héllo wörld");
    let cut = read_capped(&p, 2).unwrap(); // 'h' + half of 'é'
    assert_eq!(cut, "h\n… (truncated)");
    assert!(read_capped(Path::new("/nonexistent/zz"), 5).is_err());
}
