//! `[schedule]`: DST-correct next runs, jitter, the pure per-tick decision, validation,
//! persisted state, and the scheduler's tick with an injected clock.
use async_trait::async_trait;
use neil_runner::Secret;
use neil_storage::Db;
use neil_workflow::{
    ClaudeReq, Engine, GhRead, GhWrite, History, Host, Loaded, Origin, ProcOut, ProcSpec, Registry,
    Scheduler, SessionState, Workflow,
    def::{Missed, Overlap, Schedule},
    history::{NewRun, Start},
    schedule::{GRACE_SECS, Spec, State, Why, decide, fmt_ts},
    validate,
};
use serde_json::{Value, json};
use std::{
    sync::{Arc, Mutex},
    time::Duration,
};

/// Unix seconds of an RFC 3339 instant.
fn ts(s: &str) -> i64 {
    s.parse::<jiff::Timestamp>().unwrap().as_second()
}
fn show(t: i64) -> String {
    fmt_ts(t)
}

fn schedule(body: &str) -> Schedule {
    toml::from_str(body).unwrap()
}
/// Compiles a schedule body; `profile = "p"` is added.
fn spec(body: &str) -> Spec {
    Spec::compile(&schedule(&format!("profile = \"p\"\n{body}"))).unwrap()
}
/// Compile errors of a body used exactly as given.
fn errs(body: &str) -> Vec<String> {
    Spec::compile(&schedule(body)).unwrap_err()
}
fn has(es: &[String], needle: &str) -> bool {
    es.iter().any(|e| e.contains(needle))
}

/// Successive slots of a spec starting after `from`.
fn slots(s: &Spec, from: i64, n: usize) -> Vec<i64> {
    s.upcoming("w", from, n)
}

// ---------------------------------------------------------------- DST

#[test]
fn ny_spring_forward_skipped_time_fires_at_the_jump_once() {
    // America/New_York 2026-03-08: 02:00 EST jumps to 03:00 EDT at 07:00Z.
    let s = spec("cron = \"30 2 * * *\"\ntimezone = \"America/New_York\"");
    // Mar 7 02:30 EST = 07:30Z.
    assert_eq!(
        s.next_after(ts("2026-03-07T00:00:00Z")),
        Some(ts("2026-03-07T07:30:00Z"))
    );
    // 02:30 does not exist on Mar 8: it fires at the jump, 07:00Z.
    assert_eq!(
        s.next_after(ts("2026-03-07T07:30:00Z")),
        Some(ts("2026-03-08T07:00:00Z"))
    );
    // Once only: the next slot is the following day, 02:30 EDT = 06:30Z.
    assert_eq!(
        s.next_after(ts("2026-03-08T07:00:00Z")),
        Some(ts("2026-03-09T06:30:00Z"))
    );
}

#[test]
fn ny_spring_forward_three_oclock_job_fires_once_at_the_jump() {
    let s = spec("cron = \"0 3 * * *\"\ntimezone = \"America/New_York\"");
    // Mar 7 03:00 EST = 08:00Z; Mar 8 03:00 EDT = 07:00Z (the jump instant); Mar 9 07:00Z.
    let v = slots(&s, ts("2026-03-07T00:00:00Z"), 3);
    assert_eq!(
        v,
        [
            ts("2026-03-07T08:00:00Z"),
            ts("2026-03-08T07:00:00Z"),
            ts("2026-03-09T07:00:00Z")
        ],
        "{:?}",
        v.iter().map(|t| show(*t)).collect::<Vec<_>>()
    );
}

#[test]
fn ny_spring_forward_several_skipped_slots_collapse_without_duplicates() {
    // 02:00 and 02:30 are both skipped and 03:00 exists: all three map to 07:00Z, which
    // must appear once; then 03:30 EDT = 07:30Z.
    let s = spec("cron = \"0,30 2-3 * * *\"\ntimezone = \"America/New_York\"");
    let v = slots(&s, ts("2026-03-08T04:00:00Z"), 3);
    assert_eq!(
        v,
        [
            ts("2026-03-08T07:00:00Z"),
            ts("2026-03-08T07:30:00Z"),
            // next day 02:00 EDT = 06:00Z
            ts("2026-03-09T06:00:00Z")
        ],
        "{:?}",
        v.iter().map(|t| show(*t)).collect::<Vec<_>>()
    );
}

#[test]
fn ny_fall_back_repeated_time_fires_only_first_occurrence() {
    // 2026-11-01: 02:00 EDT falls back to 01:00 EST at 06:00Z; 01:30 happens at 05:30Z
    // (EDT) and again at 06:30Z (EST).
    let s = spec("cron = \"30 1 * * *\"\ntimezone = \"America/New_York\"");
    // Oct 31 01:30 EDT = 05:30Z.
    assert_eq!(
        s.next_after(ts("2026-10-30T12:00:00Z")),
        Some(ts("2026-10-31T05:30:00Z"))
    );
    assert_eq!(
        s.next_after(ts("2026-10-31T05:30:00Z")),
        Some(ts("2026-11-01T05:30:00Z"))
    );
    // Not again at 06:30Z; next is Nov 2 01:30 EST = 06:30Z.
    assert_eq!(
        s.next_after(ts("2026-11-01T05:30:00Z")),
        Some(ts("2026-11-02T06:30:00Z"))
    );
}

#[test]
fn ny_fall_back_half_hourly_has_no_duplicate_wall_clock_and_increases() {
    let s = spec("cron = \"*/30 * * * *\"\ntimezone = \"America/New_York\"");
    // From 04:00Z (00:00 EDT). Wall times 00:30, 01:00, 01:30 EDT = 04:30, 05:00, 05:30Z;
    // the repeated 01:00/01:30 EST (06:00Z, 06:30Z) are skipped; 02:00 EST = 07:00Z.
    let v = slots(&s, ts("2026-11-01T04:00:00Z"), 6);
    assert_eq!(
        v,
        [
            ts("2026-11-01T04:30:00Z"),
            ts("2026-11-01T05:00:00Z"),
            ts("2026-11-01T05:30:00Z"),
            ts("2026-11-01T07:00:00Z"),
            ts("2026-11-01T07:30:00Z"),
            ts("2026-11-01T08:00:00Z"),
        ],
        "{:?}",
        v.iter().map(|t| show(*t)).collect::<Vec<_>>()
    );
    // Whole-day property: strictly increasing instants, unique wall-clock times.
    let tz = jiff::tz::db().get("America/New_York").unwrap();
    let day = slots(&s, ts("2026-11-01T03:59:00Z"), 48);
    assert!(day.windows(2).all(|w| w[0] < w[1]));
    let walls: Vec<_> = day
        .iter()
        .map(|t| tz.to_datetime(jiff::Timestamp::from_second(*t).unwrap()))
        .collect();
    let mut uniq = walls.clone();
    uniq.sort();
    uniq.dedup();
    assert_eq!(uniq.len(), walls.len(), "a wall-clock time fired twice");
}

#[test]
fn berlin_weekday_0830_keeps_local_time_across_both_transitions() {
    let s = spec("cron = \"30 8 * * 1-5\"\ntimezone = \"Europe/Berlin\"");
    // Spring: Berlin jumps 02:00 CET -> 03:00 CEST on Sun 2026-03-29 at 01:00Z.
    // Fri Mar 27 08:30 CET = 07:30Z; Mon Mar 30 08:30 CEST = 06:30Z (weekend skipped).
    assert_eq!(
        s.next_after(ts("2026-03-26T08:00:00Z")),
        Some(ts("2026-03-27T07:30:00Z"))
    );
    assert_eq!(
        s.next_after(ts("2026-03-27T07:30:00Z")),
        Some(ts("2026-03-30T06:30:00Z"))
    );
    // Autumn: back 03:00 CEST -> 02:00 CET on Sun 2026-10-25 at 01:00Z.
    // Fri Oct 23 08:30 CEST = 06:30Z; Mon Oct 26 08:30 CET = 07:30Z.
    assert_eq!(
        s.next_after(ts("2026-10-22T08:00:00Z")),
        Some(ts("2026-10-23T06:30:00Z"))
    );
    assert_eq!(
        s.next_after(ts("2026-10-23T06:30:00Z")),
        Some(ts("2026-10-26T07:30:00Z"))
    );
}

#[test]
fn utc_zone_has_no_dst_and_minute_resolution() {
    let s = spec("cron = \"15 10 * * *\"\ntimezone = \"UTC\"");
    assert_eq!(
        s.next_after(ts("2026-06-01T10:15:00Z")),
        Some(ts("2026-06-02T10:15:00Z"))
    );
    assert_eq!(
        s.next_after(ts("2026-06-01T10:14:59Z")),
        Some(ts("2026-06-01T10:15:00Z"))
    );
}

// ---------------------------------------------------------------- every / window

#[test]
fn every_anchors_at_epoch_without_start() {
    let s = spec("every = \"90m\"");
    assert_eq!(s.next_after(0), Some(5400));
    assert_eq!(s.next_after(5399), Some(5400));
    assert_eq!(s.next_after(5400), Some(10800));
}

#[test]
fn every_with_window_start_inclusive_end_exclusive() {
    let s = spec(
        "every = \"1h\"\ntimezone = \"UTC\"\nstart = \"2026-01-01T00:00\"\nend = \"2026-01-01T03:00\"",
    );
    let (a, b, c, end) = (
        ts("2026-01-01T00:00:00Z"),
        ts("2026-01-01T01:00:00Z"),
        ts("2026-01-01T02:00:00Z"),
        ts("2026-01-01T03:00:00Z"),
    );
    // Before the start: the start itself (inclusive).
    assert_eq!(s.next_after(a - 100_000), Some(a));
    assert_eq!(s.next_after(a - 1), Some(a));
    assert_eq!(s.next_after(a), Some(b));
    assert_eq!(s.next_after(b), Some(c));
    // The slot at `end` is excluded; at or after end there is nothing.
    assert_eq!(s.next_after(c), None);
    assert_eq!(s.next_after(end - 1), None);
    assert_eq!(s.next_after(end), None);
    assert_eq!(s.next_after(end + 99_999), None);
    assert_eq!(s.upcoming("w", a - 1, 10), [a, b, c]);
}

#[test]
fn every_is_anchored_at_start_not_epoch() {
    // 7 minutes past the hour anchor: slots stay on :07.
    let s = spec("every = \"1h\"\ntimezone = \"UTC\"\nstart = \"2026-01-01T00:07\"");
    assert_eq!(
        s.next_after(ts("2026-01-01T05:30:00Z")),
        Some(ts("2026-01-01T06:07:00Z"))
    );
}

#[test]
fn every_is_absolute_across_dst() {
    // 24h steps keep their UTC spacing over the New York spring-forward.
    let s = spec("every = \"24h\"\ntimezone = \"America/New_York\"\nstart = \"2026-03-07T12:00\"");
    // 12:00 EST = 17:00Z, then +24h = Mar 8 17:00Z (13:00 EDT), no wall-clock correction.
    let v = slots(&s, ts("2026-03-07T00:00:00Z"), 2);
    assert_eq!(v, [ts("2026-03-07T17:00:00Z"), ts("2026-03-08T17:00:00Z")]);
}

#[test]
fn cron_window_start_and_end() {
    let s = spec(
        "cron = \"0 12 * * *\"\ntimezone = \"UTC\"\nstart = \"2026-05-10\"\nend = \"2026-05-12\"",
    );
    // Date-only means midnight in the zone. Before start: first noon on/after it.
    assert_eq!(
        s.next_after(ts("2026-01-01T00:00:00Z")),
        Some(ts("2026-05-10T12:00:00Z"))
    );
    assert_eq!(
        s.next_after(ts("2026-05-10T12:00:00Z")),
        Some(ts("2026-05-11T12:00:00Z"))
    );
    // May 12 12:00 is after end (May 12 00:00).
    assert_eq!(s.next_after(ts("2026-05-11T12:00:00Z")), None);
}

#[test]
fn window_in_a_zone_is_resolved_in_that_zone() {
    let s = spec("every = \"1h\"\ntimezone = \"Europe/Berlin\"\nstart = \"2026-12-02T09:00\"");
    // 09:00 CET = 08:00Z.
    assert_eq!(s.next_after(0), Some(ts("2026-12-02T08:00:00Z")));
}

// ---------------------------------------------------------------- jitter

#[test]
fn jitter_is_deterministic_in_range_and_varies() {
    let s = spec("every = \"1h\"\njitter = \"5m\"");
    let mut seen = std::collections::BTreeSet::new();
    for k in 1..=60i64 {
        let slot = k * 3600;
        let f = s.fire_at("wf", slot);
        assert_eq!(f, s.fire_at("wf", slot), "deterministic");
        assert!((slot..slot + 300).contains(&f), "{f} not in [{slot}, +300)");
        seen.insert(f - slot);
    }
    assert!(seen.len() > 10, "jitter should spread: {seen:?}");
    // Depends on the workflow name.
    let a: Vec<_> = (1..=20).map(|k| s.fire_at("a", k * 3600)).collect();
    let b: Vec<_> = (1..=20).map(|k| s.fire_at("b", k * 3600)).collect();
    assert_ne!(a, b);
}

#[test]
fn no_jitter_fires_exactly_on_the_slot() {
    let s = spec("every = \"1h\"");
    assert_eq!(s.fire_at("wf", 3600), 3600);
}

#[test]
fn upcoming_applies_jitter_and_counts() {
    let s = spec("every = \"1h\"\njitter = \"1m\"");
    let v = s.upcoming("wf", 0, 4);
    assert_eq!(v.len(), 4);
    for (i, f) in v.iter().enumerate() {
        let slot = (i as i64 + 1) * 3600;
        assert_eq!(*f, s.fire_at("wf", slot));
    }
    // A closed window yields fewer.
    let w = spec(
        "every = \"1h\"\ntimezone = \"UTC\"\nstart = \"2026-01-01T00:00\"\nend = \"2026-01-01T02:00\"",
    );
    assert_eq!(w.upcoming("wf", 0, 10).len(), 2);
    assert!(s.upcoming("wf", 0, 0).is_empty());
}

// ---------------------------------------------------------------- compile errors

#[test]
fn compile_fails_closed() {
    let ok = "profile = \"p\"\n";
    let cases: &[(&str, &str)] = &[
        ("profile = \"p\"\ncron = \"0 8 * * *\"", "timezone"),
        ("every = \"1h\"", "profile"),
        (
            "profile = \"p\"\ncron = \"0 8 * * *\"\ntimezone = \"Mars/Base\"",
            "unknown timezone",
        ),
        (
            "profile = \"p\"\ncron = \"0 8 * * *\"\ntimezone = \" UTC\"",
            "IANA",
        ),
        (
            "profile = \"p\"\ncron = \"0 8 * * *\"\ntimezone = \"\"",
            "IANA",
        ),
        (
            "profile = \"p\"\ncron = \"0 8 * * *\"\nevery = \"1h\"\ntimezone = \"UTC\"",
            "either cron or every",
        ),
        ("profile = \"p\"", "needs cron or every"),
        (
            "profile = \"p\"\nevery = \"1h\"\njitter = \"1h\"",
            "jitter must be smaller",
        ),
        ("profile = \"p\"\nevery = \"1h\"\njitter = \"2h\"", "jitter"),
        ("profile = \"p\"\nevery = \"30s\"", "at least 1m"),
        ("profile = \"p\"\nevery = \"1d\"\njitter = \"2h\"", "above"),
        (
            "profile = \"p\"\ncron = \"0 0 30 2 *\"\ntimezone = \"UTC\"",
            "never matches",
        ),
        (
            "profile = \"p\"\nevery = \"1h\"\ntimezone = \"UTC\"\nstart = \"2026-02-01\"\nend = \"2026-01-01\"",
            "before end",
        ),
        (
            "profile = \"p\"\nevery = \"1h\"\ntimezone = \"UTC\"\nstart = \"2026-02-01\"\nend = \"2026-02-01\"",
            "before end",
        ),
        (
            "profile = \"p\"\nevery = \"1h\"\ntimezone = \"UTC\"\nstart = \"yesterday\"",
            "start",
        ),
        (
            "profile = \"p\"\nevery = \"1h\"\nstart = \"2026-02-01\"",
            "timezone",
        ),
        (
            "profile = \"p\"\nevery = \"1h\"\nend = \"2026-02-01\"",
            "timezone",
        ),
        (
            "profile = \"Bad Name\"\nevery = \"1h\"",
            "not a profile name",
        ),
        (
            "profile = \"p\"\nevery = \"1h\"\n[inputs]\nx = \"${{ run.id }}\"",
            "no templates",
        ),
        (
            "profile = \"p\"\ncron = \"61 * * * *\"\ntimezone = \"UTC\"",
            "cron",
        ),
        (
            "profile = \"p\"\nevery = \"1h\"\nmax_runtime = \"soon\"",
            "max_runtime",
        ),
    ];
    for (body, want) in cases {
        let es = errs(body);
        assert!(has(&es, want), "{body:?}: wanted {want:?} in {es:?}");
    }
    // Sanity: the same shapes compile when fixed.
    assert!(Spec::compile(&schedule(&format!("{ok}every = \"1h\""))).is_ok());
}

#[test]
fn compile_reports_every_problem_at_once() {
    let es = errs("cron = \"0 8 * * *\"\nevery = \"30s\"");
    assert!(has(&es, "timezone") || has(&es, "either cron or every"));
    assert!(has(&es, "profile"));
    assert!(has(&es, "at least 1m"));
    assert!(es.len() >= 3, "{es:?}");
}

#[test]
fn fingerprint_changes_with_the_definition() {
    let a = spec("every = \"1h\"");
    let b = spec("every = \"1h\"");
    let c = spec("every = \"2h\"");
    assert_eq!(a.fingerprint, b.fingerprint);
    assert_ne!(a.fingerprint, c.fingerprint);
}

#[test]
fn schedule_defaults() {
    let s = spec("every = \"1h\"");
    assert!(s.enabled);
    assert_eq!(s.missed, Missed::Skip);
    assert_eq!(s.overlap, Overlap::Skip);
    assert_eq!(s.profile, "p");
    let t = spec(
        "every = \"1h\"\nmissed = \"run-once\"\noverlap = \"queue\"\nmax_runtime = \"5m\"\nenabled = false\n[inputs]\nk = \"v\"",
    );
    assert_eq!(t.missed, Missed::RunOnce);
    assert_eq!(t.overlap, Overlap::Queue);
    assert_eq!(t.max_runtime, Some(Duration::from_secs(300)));
    assert!(!t.enabled);
    assert_eq!(t.inputs["k"], "v");
}

// ---------------------------------------------------------------- decide

const N: i64 = 3600 * 1000; // an hour boundary; every = "1h" anchors at the epoch

fn hourly(extra: &str) -> Spec {
    spec(&format!("every = \"1h\"\n{extra}"))
}

#[test]
fn decide_fresh_state_only_schedules() {
    let s = hourly("");
    let mut st = State::default();
    let p = decide(&s, "w", &mut st, N + 10, false);
    assert_eq!(p.run, None);
    assert!(p.notes.is_empty());
    assert_eq!(st.next_due, Some(N + 3600));
    assert_eq!(st.fingerprint, s.fingerprint);
    // Not due yet: nothing changes.
    let before = st.clone();
    let p = decide(&s, "w", &mut st, N + 3599, false);
    assert_eq!(p, Default::default());
    assert_eq!(st, before);
}

#[test]
fn decide_on_time_runs_and_advances() {
    let s = hourly("");
    let mut st = State::default();
    decide(&s, "w", &mut st, N + 10, false);
    let p = decide(&s, "w", &mut st, N + 3600, false);
    assert_eq!(p.run, Some((N + 3600, Why::Due)));
    assert!(p.notes.is_empty());
    assert_eq!(st.next_due, Some(N + 7200));
    assert_eq!(st.last_run, Some(N + 3600));
    // Same instant again: slot already consumed.
    assert_eq!(decide(&s, "w", &mut st, N + 3600, false).run, None);
}

#[test]
fn decide_grace_boundary() {
    let s = hourly("");
    let due = |late: i64| {
        let mut st = State::default();
        decide(&s, "w", &mut st, N + 10, false);
        let p = decide(&s, "w", &mut st, N + 3600 + late, false);
        (p, st)
    };
    // Exactly GRACE_SECS late is still on time.
    assert_eq!(due(GRACE_SECS).0.run, Some((N + 3600, Why::Due)));
    // One second more is late; missed = skip.
    let (p, st) = due(GRACE_SECS + 1);
    assert_eq!(p.run, None);
    assert_eq!(p.notes.len(), 1, "{:?}", p.notes);
    assert!(p.notes[0].contains("missed"), "{:?}", p.notes);
    assert!(p.notes[0].contains(&show(N + 3600)), "{:?}", p.notes);
    assert!(st.next_due.unwrap() > N + 3600 + GRACE_SECS + 1);
}

#[test]
fn decide_missed_skip_after_long_sleep_advances_past_now() {
    let s = hourly("");
    let mut st = State {
        fingerprint: s.fingerprint.clone(),
        next_due: Some(N + 3600),
        ..Default::default()
    };
    let now = N + 3600 * 50 + 5;
    let p = decide(&s, "w", &mut st, now, false);
    assert_eq!(p.run, None);
    assert_eq!(p.notes.len(), 1);
    assert_eq!(st.next_due, Some(N + 3600 * 51));
    // And the next tick does nothing more.
    assert_eq!(decide(&s, "w", &mut st, now + 1, false), Default::default());
}

#[test]
fn decide_missed_run_once_catches_up_exactly_once() {
    let s = hourly("missed = \"run-once\"");
    let mut st = State {
        fingerprint: s.fingerprint.clone(),
        next_due: Some(N + 3600),
        ..Default::default()
    };
    // Slept through 49 slots.
    let now = N + 3600 * 50 + 5;
    let p = decide(&s, "w", &mut st, now, false);
    assert_eq!(p.run, Some((N + 3600, Why::CatchUp)));
    assert_eq!(st.next_due, Some(N + 3600 * 51));
    // No burst afterwards, then back to normal.
    assert_eq!(decide(&s, "w", &mut st, now + 1, false).run, None);
    assert_eq!(decide(&s, "w", &mut st, now + 2, false).run, None);
    let p = decide(&s, "w", &mut st, N + 3600 * 51, false);
    assert_eq!(p.run, Some((N + 3600 * 51, Why::Due)));
}

#[test]
fn decide_overlap_skip_while_running() {
    let s = hourly("");
    let mut st = State {
        fingerprint: s.fingerprint.clone(),
        next_due: Some(N + 3600),
        ..Default::default()
    };
    let p = decide(&s, "w", &mut st, N + 3600, true);
    assert_eq!(p.run, None);
    assert_eq!(p.notes.len(), 1);
    assert!(p.notes[0].contains("still running"), "{:?}", p.notes);
    assert_eq!(st.next_due, Some(N + 7200));
    assert_eq!(st.queued, None);
}

#[test]
fn decide_overlap_queue_runs_after_the_blocker_ends_one_at_a_time() {
    let s = hourly("overlap = \"queue\"");
    let mut st = State {
        fingerprint: s.fingerprint.clone(),
        next_due: Some(N + 3600),
        ..Default::default()
    };
    // Slot 1 comes while running: queued.
    let p = decide(&s, "w", &mut st, N + 3600, true);
    assert_eq!(p.run, None);
    assert_eq!(st.queued, Some(N + 3600));
    assert!(p.notes[0].contains("queued"), "{:?}", p.notes);
    // Slot 2 comes while still running: the queue holds one; the new slot is dropped.
    let p = decide(&s, "w", &mut st, N + 7200, true);
    assert_eq!(p.run, None);
    assert_eq!(st.queued, Some(N + 3600));
    assert!(p.notes[0].contains("one run is queued"), "{:?}", p.notes);
    // Still running between slots: nothing.
    assert_eq!(decide(&s, "w", &mut st, N + 7300, true).run, None);
    assert_eq!(st.queued, Some(N + 3600));
    // The blocker ends: the queued slot starts, once.
    let p = decide(&s, "w", &mut st, N + 7400, false);
    assert_eq!(p.run, Some((N + 3600, Why::Queued)));
    assert_eq!(st.queued, None);
    assert_eq!(decide(&s, "w", &mut st, N + 7401, false).run, None);
}

#[test]
fn decide_queued_run_waits_while_the_blocker_still_runs() {
    let s = hourly("overlap = \"queue\"");
    let mut st = State {
        fingerprint: s.fingerprint.clone(),
        next_due: Some(N + 7200),
        queued: Some(N + 3600),
        ..Default::default()
    };
    assert_eq!(decide(&s, "w", &mut st, N + 3700, true).run, None);
    assert_eq!(st.queued, Some(N + 3600));
}

#[test]
fn decide_disabled_by_toggle_clears_and_never_runs() {
    let s = hourly("");
    let mut st = State {
        fingerprint: s.fingerprint.clone(),
        next_due: Some(N + 3600),
        queued: Some(N),
        enabled: Some(false),
        ..Default::default()
    };
    let p = decide(&s, "w", &mut st, N + 3600, false);
    assert_eq!(p, Default::default());
    assert_eq!(st.next_due, None);
    assert_eq!(st.queued, None);
    assert!(st.next_fire(&s, "w", N).is_none());
}

#[test]
fn decide_file_disabled_and_toggle_override() {
    let s = hourly("enabled = false");
    let mut st = State::default();
    assert_eq!(decide(&s, "w", &mut st, N + 10, false), Default::default());
    assert_eq!(st.next_due, None, "disabled by the file: nothing scheduled");
    // User toggles on over the file.
    st.enabled = Some(true);
    assert!(st.enabled(&s));
    decide(&s, "w", &mut st, N + 10, false);
    assert_eq!(st.next_due, Some(N + 3600));
}

#[test]
fn decide_reenable_recomputes_from_now_without_a_stale_fire() {
    let s = hourly("");
    let mut st = State::default();
    decide(&s, "w", &mut st, N + 10, false);
    assert_eq!(st.next_due, Some(N + 3600));
    st.enabled = Some(false);
    decide(&s, "w", &mut st, N + 20, false);
    assert_eq!(st.next_due, None);
    // Re-enabled long after the old slot.
    st.enabled = Some(true);
    let now = N + 3600 * 10 + 30;
    let p = decide(&s, "w", &mut st, now, false);
    assert_eq!(
        p,
        Default::default(),
        "no run for a slot from while it was off"
    );
    assert_eq!(st.next_due, Some(N + 3600 * 11));
}

#[test]
fn decide_fingerprint_change_resets_next_due_and_queue() {
    let old = hourly("");
    let new = hourly("jitter = \"1m\"");
    assert_ne!(old.fingerprint, new.fingerprint);
    let mut st = State {
        fingerprint: old.fingerprint.clone(),
        next_due: Some(N - 7200), // long overdue under the old definition
        queued: Some(N - 3600),
        ..Default::default()
    };
    let p = decide(&new, "w", &mut st, N + 10, false);
    assert_eq!(p, Default::default());
    assert_eq!(st.fingerprint, new.fingerprint);
    assert_eq!(st.queued, None);
    assert_eq!(st.next_due, Some(N + 3600));
}

#[test]
fn decide_respects_jitter_for_the_fire_time() {
    let s = hourly("jitter = \"10m\"");
    let slot = N + 3600;
    let fire = s.fire_at("w", slot);
    let mut st = State {
        fingerprint: s.fingerprint.clone(),
        next_due: Some(slot),
        ..Default::default()
    };
    if fire > slot {
        assert_eq!(decide(&s, "w", &mut st, fire - 1, false).run, None);
    }
    assert_eq!(
        decide(&s, "w", &mut st, fire, false).run,
        Some((slot, Why::Due))
    );
}

#[test]
fn decide_stops_at_the_window_end() {
    let s = spec(
        "every = \"1h\"\ntimezone = \"UTC\"\nstart = \"2026-01-01T00:00\"\nend = \"2026-01-01T02:00\"",
    );
    let (a, b) = (ts("2026-01-01T00:00:00Z"), ts("2026-01-01T01:00:00Z"));
    let mut st = State::default();
    decide(&s, "w", &mut st, a - 10, false);
    assert_eq!(st.next_due, Some(a));
    assert_eq!(decide(&s, "w", &mut st, a, false).run, Some((a, Why::Due)));
    assert_eq!(decide(&s, "w", &mut st, b, false).run, Some((b, Why::Due)));
    assert_eq!(st.next_due, None, "nothing after the window");
    // With next_due None the tick recomputes: still nothing, and it does not loop.
    assert_eq!(
        decide(&s, "w", &mut st, b + 7200, false),
        Default::default()
    );
    assert_eq!(st.next_due, None);
}

#[test]
fn state_next_fire() {
    let s = hourly("jitter = \"5m\"");
    let mut st = State::default();
    assert_eq!(st.next_fire(&s, "w", N + 5), Some(s.fire_at("w", N + 3600)));
    st.fingerprint = s.fingerprint.clone();
    st.next_due = Some(N + 7200);
    assert_eq!(st.next_fire(&s, "w", N + 5), Some(s.fire_at("w", N + 7200)));
    // A stale fingerprint falls back to recomputing.
    st.fingerprint = "other".into();
    assert_eq!(st.next_fire(&s, "w", N + 5), Some(s.fire_at("w", N + 3600)));
}

#[test]
fn fmt_ts_format() {
    assert_eq!(fmt_ts(ts("2026-12-02T08:30:00Z")), "2026-12-02 08:30Z");
}

// ---------------------------------------------------------------- whole-workflow validation

fn wf_src(head: &str, sched: &str) -> String {
    format!(
        "name = \"w\"\n{head}\n{sched}\n[[step]]\nid = \"a\"\nkind = \"notify\"\ntitle = \"t\"\n"
    )
}
fn check(src: &str) -> Vec<String> {
    validate(&Workflow::parse(src).unwrap(), &Registry::builtin())
}
const GOOD: &str = "[schedule]\nevery = \"1h\"\nprofile = \"p\"\n";

#[test]
fn validate_accepts_a_good_schedule() {
    let es = check(&wf_src("", GOOD));
    assert!(es.is_empty(), "{es:?}");
    let es = check(&wf_src(
        "",
        "[schedule]\ncron = \"30 8 * * 1-5\"\ntimezone = \"Europe/Berlin\"\nprofile = \"p\"\n",
    ));
    assert!(es.is_empty(), "{es:?}");
}

#[test]
fn validate_rejects_bad_schedules() {
    let bad: &[(&str, &str)] = &[
        (
            "[schedule]\ncron = \"0 8 * * *\"\nprofile = \"p\"\n",
            "timezone",
        ),
        ("[schedule]\nevery = \"1h\"\n", "profile"),
        (
            "[schedule]\ncron = \"0 8 * * *\"\ntimezone = \"Nope/Zone\"\nprofile = \"p\"\n",
            "unknown timezone",
        ),
        (
            "[schedule]\ncron = \"0 0 30 2 *\"\ntimezone = \"UTC\"\nprofile = \"p\"\n",
            "never matches",
        ),
        (
            "[schedule]\nevery = \"1h\"\nprofile = \"p\"\n[schedule.inputs]\nx = \"1\"\n",
            "unknown input",
        ),
        (
            "[schedule]\nevery = \"1h\"\nprofile = \"p\"\n[schedule.inputs]\nx = \"${{ run.id }}\"\n",
            "no templates",
        ),
    ];
    for (sched, want) in bad {
        let es = check(&wf_src("", sched));
        assert!(has(&es, want), "{sched:?}: wanted {want:?} in {es:?}");
    }
}

#[test]
fn validate_rejects_legacy_cron_trigger_pointing_at_schedule() {
    let src = wf_src("[[trigger]]\nkind = \"cron\"\ncron = \"0 8 * * *\"\n", "");
    let es = check(&src);
    assert!(has(&es, "[schedule]"), "{es:?}");
    // Also with the old utc_offset field.
    let src = wf_src(
        "[[trigger]]\nkind = \"cron\"\ncron = \"0 8 * * *\"\nutc_offset = \"+02:00\"\n",
        "",
    );
    assert!(has(&check(&src), "[schedule]"));
}

#[test]
fn validate_schedule_inputs_against_declared_inputs() {
    let head = "[inputs.repo]\nrequired = true\n[inputs.note]\ndefault = \"d\"\n";
    // Required input without a value.
    let es = check(&wf_src(head, GOOD));
    assert!(has(&es, "required input \"repo\""), "{es:?}");
    // Provided: fine, and optional ones may be left out.
    let ok = format!("{GOOD}[schedule.inputs]\nrepo = \"acme/api\"\n");
    let es = check(&wf_src(head, &ok));
    assert!(es.is_empty(), "{es:?}");
    // Unknown input.
    let bad = format!("{GOOD}[schedule.inputs]\nrepo = \"a/b\"\nnope = \"x\"\n");
    let es = check(&wf_src(head, &bad));
    assert!(has(&es, "unknown input \"nope\""), "{es:?}");
}

#[test]
fn parse_rejects_unknown_schedule_fields_and_values() {
    assert!(Workflow::parse(&wf_src("", "[schedule]\nevery = \"1h\"\nbogus = 1\n")).is_err());
    assert!(
        Workflow::parse(&wf_src(
            "",
            "[schedule]\nevery = \"1h\"\nmissed = \"sometimes\"\n"
        ))
        .is_err()
    );
    assert!(
        Workflow::parse(&wf_src(
            "",
            "[schedule]\nevery = \"1h\"\noverlap = \"parallel\"\n"
        ))
        .is_err()
    );
}

// ---------------------------------------------------------------- history

fn hist() -> History {
    History::new(Db::open_in_memory().unwrap()).unwrap()
}

#[test]
fn history_sched_state_default_and_save() {
    let h = hist();
    assert_eq!(h.sched_state("w").unwrap(), State::default());
    let st = State {
        fingerprint: "fp".into(),
        next_due: Some(42),
        enabled: None,
        queued: Some(7),
        last_run: Some(5),
    };
    h.save_sched("w", &st).unwrap();
    assert_eq!(h.sched_state("w").unwrap(), st);
    assert_eq!(h.sched_state("other").unwrap(), State::default());
}

#[test]
fn history_set_enabled_clears_next_and_queue_and_survives_save() {
    let h = hist();
    h.save_sched(
        "w",
        &State {
            fingerprint: "fp".into(),
            next_due: Some(42),
            queued: Some(7),
            last_run: Some(5),
            enabled: None,
        },
    )
    .unwrap();
    h.set_sched_enabled("w", Some(false)).unwrap();
    let st = h.sched_state("w").unwrap();
    assert_eq!(st.enabled, Some(false));
    assert_eq!((st.next_due, st.queued), (None, None));
    assert_eq!(st.last_run, Some(5), "history of runs is kept");
    assert_eq!(st.fingerprint, "fp");

    // A tick that loaded the state before the toggle must not undo it.
    h.save_sched(
        "w",
        &State {
            fingerprint: "fp".into(),
            next_due: Some(99),
            enabled: None,
            ..Default::default()
        },
    )
    .unwrap();
    let st = h.sched_state("w").unwrap();
    assert_eq!(
        st.enabled,
        Some(false),
        "save_sched must not overwrite the toggle"
    );
    assert_eq!(st.next_due, Some(99));

    // Back to following the file.
    h.set_sched_enabled("w", None).unwrap();
    assert_eq!(h.sched_state("w").unwrap().enabled, None);
}

#[test]
fn history_set_enabled_on_a_workflow_never_scheduled() {
    let h = hist();
    h.set_sched_enabled("fresh", Some(true)).unwrap();
    let st = h.sched_state("fresh").unwrap();
    assert_eq!(st.enabled, Some(true));
    assert_eq!(st.fingerprint, "");
    assert_eq!(st.next_due, None);
}

fn new_run<'a>(id: &'a str, wf: &'a str, now: i64, dry: bool, inputs: &'a Value) -> NewRun<'a> {
    NewRun {
        id,
        workflow: wf,
        sha256: "x",
        trigger: "schedule",
        dedupe: None,
        inputs,
        dry_run: dry,
        now,
    }
}

#[test]
fn history_running_tracks_live_runs() {
    let h = hist();
    let none = json!({});
    assert!(!h.running("w", 1000).unwrap());
    assert_eq!(
        h.start(&new_run("r1", "w", 1000, false, &none)).unwrap(),
        Start::Started
    );
    assert!(h.running("w", 1000).unwrap());
    assert!(!h.running("other", 1000).unwrap());
    // Heartbeat window: stale after 180s without one.
    assert!(h.running("w", 1000 + 180).unwrap());
    assert!(
        !h.running("w", 1000 + 181).unwrap(),
        "stale heartbeat is not live"
    );
    h.heartbeat("r1", 1500).unwrap();
    assert!(h.running("w", 1600).unwrap());
    h.finish("r1", "ok", None, 1601).unwrap();
    assert!(!h.running("w", 1601).unwrap());
}

#[test]
fn history_running_ignores_dry_runs() {
    let h = hist();
    let none = json!({});
    h.start(&new_run("d1", "w", 1000, true, &none)).unwrap();
    assert!(!h.running("w", 1000).unwrap());
}

// ---------------------------------------------------------------- scheduler (injected clock)

#[derive(Default)]
struct Mock {
    notes: Mutex<Vec<String>>,
}
#[async_trait]
impl Host for Mock {
    async fn spawn_claude(&self, _: ClaudeReq) -> Result<String, String> {
        Err("unused".into())
    }
    async fn session_state(&self, _: &str) -> Result<SessionState, String> {
        Err("unused".into())
    }
    async fn pending_question(&self, _: &str) -> Result<Option<String>, String> {
        Ok(None)
    }
    async fn answer(&self, _: &str, _: &str) -> Result<(), String> {
        Ok(())
    }
    async fn run_process(&self, _: ProcSpec) -> Result<ProcOut, String> {
        Err("unused".into())
    }
    async fn gh_read(&self, _: GhRead, _: &str) -> Result<Value, String> {
        Err("unused".into())
    }
    async fn gh_write(&self, _: GhWrite) -> Result<String, String> {
        Err("unused".into())
    }
    async fn notify(&self, t: &str, x: &str) -> Result<(), String> {
        self.notes.lock().unwrap().push(format!("{t}: {x}"));
        Ok(())
    }
    fn secret(&self, _: &str) -> Result<Secret, String> {
        Err("none".into())
    }
    fn poll(&self) -> Duration {
        Duration::from_millis(1)
    }
}

fn loaded(src: &str) -> Loaded {
    let wf = Workflow::parse(src).unwrap();
    let errors = validate(&wf, &Registry::builtin());
    assert!(errors.is_empty(), "{errors:?}");
    Loaded {
        wf,
        path: "/x/sched.toml".into(),
        sha256: "abc".into(),
        origin: Origin::User,
        trusted: true,
        errors,
    }
}

const HOURLY_WF: &str = r#"
name = "ticker"
[schedule]
every = "1h"
profile = "ops"
[[step]]
id = "n"
kind = "notify"
title = "tick"
"#;

struct Rig {
    sched: Scheduler,
    h: History,
    profiles: Arc<Mutex<Vec<String>>>,
    host: Arc<Mock>,
    rx: tokio::sync::mpsc::UnboundedReceiver<neil_workflow::LogLine>,
}

fn rig(fail_engine: bool) -> Rig {
    let h = hist();
    let host = Arc::new(Mock::default());
    let mk = {
        let (host, h) = (host.clone(), h.clone());
        move || {
            Arc::new(Engine::new(
                Registry::builtin(),
                host.clone(),
                Some(h.clone()),
            ))
        }
    };
    let profiles = Arc::new(Mutex::new(vec![]));
    let p2 = profiles.clone();
    let mk2 = mk.clone();
    let (tx, rx) = tokio::sync::mpsc::unbounded_channel();
    let sched = Scheduler {
        engine: mk(),
        engine_for: Box::new(move |p| {
            p2.lock().unwrap().push(p.to_string());
            if fail_engine {
                Err("no such profile".into())
            } else {
                Ok(mk2())
            }
        }),
        history: h.clone(),
        load: Box::new(Vec::new),
        sink: Some(tx),
        every: Duration::from_secs(1),
    };
    Rig {
        sched,
        h,
        profiles,
        host,
        rx,
    }
}

/// Waits until `n` runs of `ticker` exist and none is still running.
async fn settle(h: &History, n: usize) -> Vec<neil_workflow::history::RunRow> {
    for _ in 0..200 {
        let rs = h.runs(Some("ticker"), 50).unwrap();
        if rs.len() >= n && rs.iter().all(|r| r.status != "running") {
            return rs;
        }
        tokio::time::sleep(Duration::from_millis(10)).await;
    }
    panic!(
        "runs did not settle: {:?}",
        h.runs(Some("ticker"), 50).unwrap()
    );
}

#[tokio::test]
async fn scheduler_first_tick_schedules_then_due_tick_runs_once() {
    let r = rig(false);
    let ls = vec![loaded(HOURLY_WF)];
    let t0 = 7200 + 10; // between slots at 7200 and 10800

    r.sched.tick_schedules(&ls, t0);
    tokio::time::sleep(Duration::from_millis(50)).await;
    assert!(
        r.h.runs(Some("ticker"), 10).unwrap().is_empty(),
        "fresh state only schedules"
    );
    assert_eq!(r.h.sched_state("ticker").unwrap().next_due, Some(10800));
    assert!(r.profiles.lock().unwrap().is_empty());

    // Not yet due.
    r.sched.tick_schedules(&ls, 10799);
    tokio::time::sleep(Duration::from_millis(20)).await;
    assert!(r.h.runs(Some("ticker"), 10).unwrap().is_empty());

    // Due: exactly one run, started through the engine for the schedule's profile.
    r.sched.tick_schedules(&ls, 10800);
    let rs = settle(&r.h, 1).await;
    assert_eq!(rs.len(), 1);
    assert_eq!(rs[0].trigger, "schedule");
    assert_eq!(rs[0].status, "ok", "{:?}", rs[0]);
    assert_eq!(*r.profiles.lock().unwrap(), ["ops"]);
    assert_eq!(r.host.notes.lock().unwrap().len(), 1);
    assert_eq!(r.h.sched_state("ticker").unwrap().next_due, Some(14400));

    // A second tick at the same time starts nothing.
    r.sched.tick_schedules(&ls, 10800);
    tokio::time::sleep(Duration::from_millis(50)).await;
    assert_eq!(r.h.runs(Some("ticker"), 10).unwrap().len(), 1);
}

#[tokio::test]
async fn scheduler_dedupes_a_slot_even_if_the_state_is_lost() {
    let r = rig(false);
    let ls = vec![loaded(HOURLY_WF)];
    r.sched.tick_schedules(&ls, 7210);
    r.sched.tick_schedules(&ls, 10800);
    settle(&r.h, 1).await;

    // Another process / restored backup puts the same slot due again.
    let mut st = r.h.sched_state("ticker").unwrap();
    st.next_due = Some(10800);
    r.h.save_sched("ticker", &st).unwrap();
    r.sched.tick_schedules(&ls, 10801);
    tokio::time::sleep(Duration::from_millis(100)).await;
    let rs = r.h.runs(Some("ticker"), 10).unwrap();
    assert_eq!(
        rs.len(),
        1,
        "dedupe key sched:<slot> stops a duplicate: {rs:?}"
    );
    assert_eq!(r.host.notes.lock().unwrap().len(), 1);
}

#[tokio::test]
async fn scheduler_missed_slot_is_skipped_by_default_with_a_note() {
    let mut r = rig(false);
    let ls = vec![loaded(HOURLY_WF)];
    r.sched.tick_schedules(&ls, 7210);
    // Slept through the 10800 slot (and more).
    r.sched.tick_schedules(&ls, 10800 + 3600 * 5 + 1);
    tokio::time::sleep(Duration::from_millis(50)).await;
    assert!(r.h.runs(Some("ticker"), 10).unwrap().is_empty());
    let mut lines = vec![];
    while let Ok(l) = r.rx.try_recv() {
        lines.push(l.line);
    }
    assert!(lines.iter().any(|l| l.contains("missed")), "{lines:?}");
    assert_eq!(
        r.h.sched_state("ticker").unwrap().next_due,
        Some(10800 + 3600 * 6)
    );
}

#[tokio::test]
async fn scheduler_run_once_catch_up_uses_the_missed_trigger() {
    let r = rig(false);
    let src = HOURLY_WF.replace(
        "profile = \"ops\"",
        "profile = \"ops\"\nmissed = \"run-once\"",
    );
    let ls = vec![loaded(&src)];
    r.sched.tick_schedules(&ls, 7210);
    r.sched.tick_schedules(&ls, 10800 + 3600 * 5 + 1);
    let rs = settle(&r.h, 1).await;
    assert_eq!(rs.len(), 1);
    assert_eq!(rs[0].trigger, "schedule:missed");
    r.sched.tick_schedules(&ls, 10800 + 3600 * 5 + 2);
    tokio::time::sleep(Duration::from_millis(50)).await;
    assert_eq!(r.h.runs(Some("ticker"), 10).unwrap().len(), 1);
}

#[tokio::test]
async fn scheduler_engine_for_error_never_starts_a_run() {
    let mut r = rig(true);
    let ls = vec![loaded(HOURLY_WF)];
    r.sched.tick_schedules(&ls, 7210);
    r.sched.tick_schedules(&ls, 10800);
    tokio::time::sleep(Duration::from_millis(100)).await;
    assert!(r.h.runs(Some("ticker"), 10).unwrap().is_empty());
    assert_eq!(
        *r.profiles.lock().unwrap(),
        ["ops"],
        "asked for the schedule's profile"
    );
    assert!(r.host.notes.lock().unwrap().is_empty());
    let mut lines = vec![];
    while let Ok(l) = r.rx.try_recv() {
        lines.push(l.line);
    }
    assert!(
        lines
            .iter()
            .any(|l| l.contains("not started") && l.contains("ops")),
        "{lines:?}"
    );
}

#[tokio::test]
async fn scheduler_disabled_by_toggle_never_runs_and_ignores_non_scheduled() {
    let r = rig(false);
    let plain =
        loaded("name = \"plain\"\n[[step]]\nid = \"a\"\nkind = \"notify\"\ntitle = \"t\"\n");
    let ls = vec![loaded(HOURLY_WF), plain];
    r.h.set_sched_enabled("ticker", Some(false)).unwrap();
    r.sched.tick_schedules(&ls, 7210);
    r.sched.tick_schedules(&ls, 10800);
    tokio::time::sleep(Duration::from_millis(50)).await;
    assert!(r.h.runs(None, 10).unwrap().is_empty());
    assert!(r.profiles.lock().unwrap().is_empty());
    assert_eq!(r.h.sched_state("plain").unwrap(), State::default());
}

#[tokio::test]
async fn scheduler_skips_a_slot_while_a_run_is_live() {
    let r = rig(false);
    let ls = vec![loaded(HOURLY_WF)];
    r.sched.tick_schedules(&ls, 7210);
    // A live run (heartbeat at the tick time).
    let none = json!({});
    r.h.start(&new_run("live", "ticker", 10800, false, &none))
        .unwrap();
    r.sched.tick_schedules(&ls, 10800);
    tokio::time::sleep(Duration::from_millis(50)).await;
    let rs = r.h.runs(Some("ticker"), 10).unwrap();
    assert_eq!(rs.len(), 1, "only the live one: {rs:?}");
    assert_eq!(rs[0].id, "live");
    assert_eq!(r.h.sched_state("ticker").unwrap().next_due, Some(14400));
}

#[test]
fn history_step_output_is_the_tail_of_one_step() {
    use neil_workflow::history::{LogRow, NewRun};
    let h = hist();
    h.start(&NewRun {
        id: "r1",
        workflow: "w",
        sha256: "x",
        trigger: "palette",
        dedupe: None,
        inputs: &serde_json::json!({}),
        dry_run: false,
        now: 10,
    })
    .unwrap();
    for i in 0..10 {
        let step = if i % 2 == 0 { "a" } else { "b" };
        h.log(
            "r1",
            &LogRow {
                seq: i,
                ts: 10 + i,
                step: Some(step.into()),
                line: format!("line {i}"),
            },
        )
        .unwrap();
    }
    let (lines, total) = h.step_output("r1", "a", 3).unwrap();
    assert_eq!(
        (lines, total),
        (["line 4", "line 6", "line 8"].map(String::from).to_vec(), 5)
    );
    let (lines, total) = h.step_output("r1", "b", 100).unwrap();
    assert_eq!((lines.len(), total), (5, 5));
    assert_eq!(h.step_output("r1", "none", 5).unwrap(), (vec![], 0));
    assert_eq!(h.step_output("other", "a", 5).unwrap(), (vec![], 0));
}

#[test]
fn schedule_rule_names_the_cron_or_the_interval() {
    use neil_workflow::def::Workflow;
    let rule = |s: &str| {
        let w = Workflow::parse(&format!(
            "name = \"w\"\n[[step]]\nid = \"a\"\nkind = \"log\"\n{s}"
        ))
        .unwrap();
        Spec::rule(w.schedule.as_ref().unwrap())
    };
    assert_eq!(
        rule("[schedule]\ncron = \"30 2 * * *\"\ntimezone = \"UTC\"\nprofile = \"p\"\n"),
        "cron 30 2 * * * UTC"
    );
    assert_eq!(
        rule("[schedule]\nevery = \"6h\"\nprofile = \"p\"\n"),
        "every 6h"
    );
}

// ---------------------------------------------------------------- host (multi-machine)

fn cloud_wf(sched: &str) -> String {
    format!(
        "name = \"w\"\n{sched}\n[[step]]\nid = \"a\"\nkind = \"claude\"\nprompt = \"x\"\nwhere = \"cloud\"\n"
    )
}

#[test]
fn scheduled_cloud_step_without_host_warns_never_errors() {
    for host in ["", "host = \" \"\n"] {
        let src = cloud_wf(&format!("{GOOD}{host}"));
        assert!(check(&src).is_empty(), "no hard error");
        let wf = Workflow::parse(&src).unwrap();
        assert!(Spec::compile(wf.schedule.as_ref().unwrap()).is_ok());
        assert!(has(&neil_workflow::warnings(&wf), "host"));
    }
    let wf = Workflow::parse(&cloud_wf(&format!("{GOOD}host = \"laptop\"\n"))).unwrap();
    assert!(check(&cloud_wf(&format!("{GOOD}host = \"laptop\"\n"))).is_empty());
    assert!(neil_workflow::warnings(&wf).is_empty());
    // Local-only or unscheduled: no warning.
    assert!(neil_workflow::warnings(&Workflow::parse(&wf_src("", GOOD)).unwrap()).is_empty());
    assert!(neil_workflow::warnings(&Workflow::parse(&cloud_wf("")).unwrap()).is_empty());
}

#[test]
fn host_delay_is_deterministic_per_host_within_90s() {
    let a = spec("every = \"1h\"\nhost = \"laptop\"");
    let b = spec("every = \"1h\"\nhost = \"desktop\"");
    let none = spec("every = \"1h\"");
    let mut diff = 0;
    for k in 1..=40i64 {
        let slot = k * 3600;
        let (fa, fb) = (a.fire_at("w", slot), b.fire_at("w", slot));
        assert_eq!(fa, a.fire_at("w", slot));
        assert!((slot..slot + 90).contains(&fa), "{fa}");
        assert_eq!(fa - slot, a.fire_at("other", slot) - slot, "per host only");
        diff += (fa != fb) as i32;
        assert_eq!(none.fire_at("w", slot), slot, "no host, no delay");
    }
    assert!(diff > 0, "hosts must differ");
    // Adds to jitter, stays deterministic.
    let j = spec("every = \"1h\"\nhost = \"laptop\"\njitter = \"5m\"");
    assert_eq!(j.fire_at("w", 3600), j.fire_at("w", 3600));
}
