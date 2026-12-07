//! The stage Line (docs/design/redesign/round3.md §2.3, round2.md §1.1): content, the
//! redaction rule and the drop order by width.
mod common;
use common::*;
use neil_board::{BoardFilter, SessionView};
use neil_core::{Light, sync_status::Tone as SourceTone};
use neil_ui::model::Mode;
use neil_ui::profiles::ProfileTag;
use neil_ui::registry::ViewId;
use neil_ui::stage::line::{
    CountKind, Drop, LineVm, NEXT_MAX, StageKind, Tone, fit_line, line_px, line_vm,
};
use neil_ui::views::ledger::limits::{Level, LimitLine};
use neil_ui::{UiState, set_board};

const NOW: i64 = 1_000_000;
/// Text that only a question or a command would hold.
const QUESTION: &str = "Drop the legacy token table?";
const COMMAND: &str = "rm -rf ./legacy-tokens";

fn session(id: &str, title: &str, light: Light, state: &str, changed: i64) -> SessionView {
    let mut v = view(id, light, state, None);
    v.title = title.into();
    v.prs.clear();
    v.last_change = changed;
    if state == "needs_me" {
        v.attention = vec![neil_rules::AttentionHit {
            name: format!("{QUESTION} {COMMAND}"),
            priority: 1,
            notify: vec![],
        }];
    }
    v
}

/// 5 waiting (s1 the longest), 1 stuck, 2 moving, 1 quiet.
fn fleet() -> Vec<SessionView> {
    let mut v: Vec<_> = (1..=5)
        .map(|i| {
            session(
                &format!("s{i}"),
                &format!("Task number {i}"),
                Light::Red,
                "needs_me",
                NOW - 30,
            )
        })
        .collect();
    v.push(session(
        "t1",
        "Stalled one",
        Light::Yellow,
        "stalled",
        NOW - 4000,
    ));
    v.push(session("m1", "Mover one", Light::Green, "working", NOW - 5));
    v.push(session("m2", "Mover two", Light::Green, "working", NOW - 5));
    v.push(session(
        "q1",
        "Quiet one",
        Light::Grey,
        "done",
        NOW - 90_000,
    ));
    v
}

fn state(views: &[SessionView]) -> UiState {
    let mut st = UiState::default();
    set_board(&mut st, board(&cfg(), views, BoardFilter::default()));
    for (i, v) in views.iter().enumerate() {
        if v.facts.state == "needs_me" {
            // earlier in the list = waiting longer
            st.inbox_waits
                .insert(v.facts.id.clone(), NOW - 600 + 60 * i as i64);
        }
    }
    st.rail = std::sync::Arc::new(neil_ui::rail::facts(
        views,
        &st.inbox_waits,
        &Default::default(),
        NOW,
    ));
    st.rail_now = NOW;
    st
}

fn limit(profile: &str, label: &str, pct: f64) -> LimitLine {
    LimitLine {
        profile: profile.into(),
        label: label.into(),
        pct: Some(pct),
        level: Level::of(Some(pct), false, false),
        reset: "resets 14:20 · in 1h 40m".into(),
        ..Default::default()
    }
}

fn two_profiles(st: &mut UiState) {
    st.profiles = vec![
        ProfileTag {
            name: "default".into(),
            label: "Work".into(),
        },
        ProfileTag {
            name: "personal".into(),
            label: "Personal".into(),
        },
    ];
    st.profile = "default".into();
    st.waiting_by_profile = vec![("default".into(), 5), ("personal".into(), 1)];
}

/// Every segment present: counts, two profiles, next with `+n`, both usage windows.
fn full() -> UiState {
    let mut st = state(&fleet());
    two_profiles(&mut st);
    st.hub.data.ledger.limits.lines =
        vec![limit("default", "5h", 62.0), limit("default", "7d", 31.0)];
    st
}

fn count(vm: &LineVm, k: CountKind) -> Option<usize> {
    vm.counts.iter().find(|c| c.kind == k).map(|c| c.n)
}

#[test]
fn content_of_a_full_line() {
    let vm = line_vm(&full(), None);
    assert_eq!(vm.mode, "TRIAGE");
    assert_eq!(count(&vm, CountKind::Needs), Some(5));
    assert_eq!(count(&vm, CountKind::Stuck), Some(1));
    assert_eq!(count(&vm, CountKind::Moving), Some(2));
    assert_eq!(count(&vm, CountKind::Quiet), Some(1));
    assert!(vm.count_words);
    assert!(vm.counts.iter().all(|c| !c.dim));
    let p: Vec<_> = vm
        .profiles
        .iter()
        .map(|p| (p.label.as_str(), p.waiting, p.active))
        .collect();
    assert_eq!(p, [("Work", 5, true), ("Personal", 1, false)]);
    let u: Vec<_> = vm
        .usage
        .iter()
        .map(|u| (u.label.as_str(), u.pct, u.tone))
        .collect();
    assert_eq!(u, [("5h", 62, Tone::Plain), ("7d", 31, Tone::Plain)]);
    assert!(vm.chips.is_empty(), "{:?}", vm.chips);
}

#[test]
fn next_is_title_repo_wait_longest_first_with_overflow() {
    let vm = line_vm(&full(), None);
    assert_eq!(vm.next.len(), NEXT_MAX);
    assert_eq!(vm.next_more, 2, "5 waiting, 3 listed");
    let texts: Vec<_> = vm.next.iter().map(|n| n.text()).collect();
    assert_eq!(
        texts,
        [
            "Task number 1 · api · 10m",
            "Task number 2 · api · 9m",
            "Task number 3 · api · 8m"
        ]
    );
    assert_eq!(vm.next[0].id, sid("s1"));
    // Three or fewer waiting: no `+n`.
    let st = state(&fleet()[2..]);
    let vm = line_vm(&st, None);
    assert_eq!((vm.next.len(), vm.next_more), (3, 0));
}

#[test]
fn the_line_never_holds_question_or_command_text() {
    let views = fleet();
    let mut st = full();
    // Everywhere a question or a command could reach the state the Line is built from.
    let mut facts = (*st.rail).clone();
    for f in facts.values_mut() {
        f.cause = format!("{QUESTION} {COMMAND}");
        f.branch = Some(COMMAND.into());
    }
    st.rail = std::sync::Arc::new(facts);
    st.input = QUESTION.into();
    st.selected = Some(views[0].facts.id.clone());
    st.mode = Mode::LineInput {
        buf: COMMAND.into(),
        id: views[0].facts.id.clone(),
    };
    st.source_ages = vec![(format!("cloud: {QUESTION} {COMMAND}"), SourceTone::Failed)];
    for width in [2400.0, 1440.0, 1024.0, 700.0, 300.0] {
        let vm = fit_line(line_vm(&st, None), width);
        let dbg = format!("{vm:?}");
        for secret in [QUESTION, COMMAND, "legacy token", "rm -rf"] {
            assert!(!dbg.contains(secret), "{secret:?} at {width}: {dbg}");
        }
    }
    let vm = line_vm(&st, None);
    assert_eq!(vm.mode, "INPUT");
    assert_eq!(vm.chips.len(), 1);
    assert_eq!(vm.chips[0].text, "stale: cloud failed");
}

#[test]
fn zero_counts_stay_and_are_dim() {
    let st = state(&[session(
        "q1",
        "Quiet one",
        Light::Grey,
        "done",
        NOW - 90_000,
    )]);
    let vm = line_vm(&st, None);
    assert_eq!(vm.mode, "READY", "nothing waits, nothing is stuck");
    let got: Vec<_> = vm.counts.iter().map(|c| (c.kind, c.n, c.dim)).collect();
    assert_eq!(
        got,
        [
            (CountKind::Needs, 0, true),
            (CountKind::Stuck, 0, true),
            (CountKind::Moving, 0, true),
            (CountKind::Quiet, 1, false),
        ]
    );
    assert!(vm.next.is_empty() && vm.next_more == 0);
    // No sessions at all: the four counts are still there.
    let vm = line_vm(&state(&[]), None);
    assert_eq!(vm.counts.len(), 4);
    assert!(vm.counts.iter().all(|c| c.n == 0 && c.dim));
    // Fitting keeps a zero needs-you and stuck at any width.
    let vm = fit_line(vm, 0.0);
    let kinds: Vec<_> = vm.counts.iter().map(|c| (c.kind, c.n)).collect();
    assert_eq!(kinds, [(CountKind::Needs, 0), (CountKind::Stuck, 0)]);
}

#[test]
fn profiles_only_with_more_than_one() {
    let mut st = state(&fleet());
    st.profiles = vec![ProfileTag {
        name: "default".into(),
        label: "Work".into(),
    }];
    st.profile = "default".into();
    st.waiting_by_profile = vec![("default".into(), 5)];
    st.profile_only = true;
    let vm = line_vm(&st, None);
    assert!(vm.profiles.is_empty());
    assert!(vm.chips.is_empty(), "no profile filter chip either");
    assert!(line_vm(&state(&fleet()), None).profiles.is_empty());
}

/// The fitted Line at every width from wide to nothing, as the distinct values in order.
fn sweep(vm: &LineVm) -> Vec<(f32, LineVm)> {
    let mut seen: Vec<(f32, LineVm)> = vec![];
    let mut w = line_px(vm).ceil() + 2.0;
    while w >= 0.0 {
        let f = fit_line(vm.clone(), w);
        if seen.last().is_none_or(|(_, last)| *last != f) {
            seen.push((w, f));
        }
        w -= 1.0;
    }
    seen
}

#[test]
fn drop_order_one_segment_per_step() {
    let vm = line_vm(&full(), None);
    let steps = sweep(&vm);
    // Full, a shorter `next`, then one more segment gone at each step, in the order of round 2 §1.1.
    // Before `next` goes as a whole it lists fewer items, the rest counted in `+n`.
    let mut want = vec![vm.clone()];
    for keep in [2, 1] {
        let mut v = vm.clone();
        v.next.truncate(keep);
        v.next_more = 5 - keep;
        want.push(v);
    }
    for d in Drop::ORDER {
        let mut next = want.last().unwrap().clone();
        d.apply(&mut next);
        assert_ne!(&next, want.last().unwrap(), "{d:?} drops something");
        want.push(next);
    }
    let got: Vec<_> = steps.iter().map(|(_, v)| v.clone()).collect();
    assert_eq!(got.len(), want.len(), "widths: {:?}", widths(&steps));
    assert_eq!(got, want);
    // Each step is narrower than the one before and fits its width, but for the last
    // (nothing left to drop).
    for (i, (w, v)) in steps.iter().enumerate() {
        if i + 1 < steps.len() {
            assert!(line_px(v) <= *w, "step {i} fits {w}");
        }
        if i > 0 {
            assert!(line_px(v) < line_px(&steps[i - 1].1));
        }
    }
    // What the narrowest Line still holds.
    let last = &steps.last().unwrap().1;
    assert_eq!(last.mode, "TRIAGE");
    assert_eq!(count(last, CountKind::Needs), Some(5));
    assert_eq!(count(last, CountKind::Stuck), Some(1));
    assert_eq!(last.counts.len(), 2);
    assert!(!last.count_words);
    assert_eq!(last.usage.len(), 1);
    assert_eq!(last.usage[0].label, "5h");
    assert_eq!(last.profiles.len(), 1);
    assert!(last.profiles[0].active);
}

fn widths(steps: &[(f32, LineVm)]) -> Vec<f32> {
    steps.iter().map(|(w, _)| *w).collect()
}

#[test]
fn drop_order_at_named_widths() {
    let vm = line_vm(&full(), None);
    // (next items, +n, quiet, moving, count words, usage windows, profiles)
    let shown = |w: f32| {
        let f = fit_line(vm.clone(), w);
        (
            f.next.len(),
            f.next_more,
            count(&f, CountKind::Quiet).is_some(),
            count(&f, CountKind::Moving).is_some(),
            f.count_words,
            f.usage.len(),
            f.profiles.len(),
        )
    };
    // The estimate is deterministic: this fixture's Line is about 1360 px wide.
    assert_eq!(shown(1600.0), (3, 2, true, true, true, 2, 2));
    assert_eq!(shown(1440.0), (3, 2, true, true, true, 2, 2));
    assert_eq!(shown(1280.0), (2, 3, true, true, true, 2, 2));
    assert_eq!(shown(1100.0), (1, 4, true, true, true, 2, 2));
    assert_eq!(shown(1000.0), (0, 0, true, true, true, 2, 2), "next");
    assert_eq!(shown(760.0), (0, 0, false, true, true, 2, 2), "quiet");
    assert_eq!(shown(700.0), (0, 0, false, false, true, 2, 2), "moving");
    assert_eq!(shown(600.0), (0, 0, false, false, false, 2, 2), "words");
    assert_eq!(shown(500.0), (0, 0, false, false, false, 1, 2), "7d");
    assert_eq!(shown(440.0), (0, 0, false, false, false, 1, 1), "profiles");
    assert_eq!(shown(0.0), shown(440.0), "nothing else is dropped");
    // Same input, same answer.
    assert_eq!(fit_line(vm.clone(), 900.0), fit_line(vm.clone(), 900.0));
}

#[test]
fn mode_word() {
    let mut st = full();
    let word = |st: &UiState, k: Option<StageKind>| line_vm(st, k).mode;
    assert_eq!(word(&st, Some(StageKind::Focus)), "FOCUS");
    assert_eq!(word(&st, Some(StageKind::Ready)), "READY");
    assert_eq!(word(&st, Some(StageKind::Lens("Queue".into()))), "QUEUE");
    st.view = ViewId::Prs;
    assert_eq!(word(&st, None), "PRS");
    st.view = ViewId::Sessions;
    st.mode = Mode::Terminal { id: sid("s1") };
    assert_eq!(word(&st, None), "TERMINAL");
    st.mode = Mode::Palette;
    assert_eq!(word(&st, Some(StageKind::Focus)), "COMMAND");
    st.mode = Mode::Filter;
    assert_eq!(word(&st, None), "INPUT");
    st.help = true;
    assert_eq!(word(&st, None), "HELP");
}

#[test]
fn usage_tones_and_unknown() {
    let mut st = full();
    st.hub.data.ledger.limits.lines = vec![
        limit("default", "5h", 91.0),
        limit("default", "7d", 75.0),
        limit("default", "7d opus", 99.0),
    ];
    let vm = line_vm(&st, None);
    let u: Vec<_> = vm
        .usage
        .iter()
        .map(|u| (u.label.as_str(), u.pct, u.tone))
        .collect();
    assert_eq!(u, [("5h", 91, Tone::Hot), ("7d", 75, Tone::Warn)]);
    st.hub.data.ledger.limits.lines = vec![limit("default", "5h", 74.0)];
    assert_eq!(line_vm(&st, None).usage[0].tone, Tone::Plain);
    st.hub.data.ledger.limits.stale = true;
    assert_eq!(line_vm(&st, None).usage[0].tone, Tone::Dim);
    st.hub.data.ledger.limits.lines.clear();
    assert!(line_vm(&st, None).usage.is_empty(), "unknown is never 0%");
}

#[test]
fn chips_only_when_true() {
    let mut st = full();
    assert!(line_vm(&st, None).chips.is_empty());
    st.profile_only = true;
    st.query = "router".into();
    st.source_ages = vec![
        ("local now".into(), SourceTone::Quiet),
        ("github 4m".into(), SourceTone::Stale),
    ];
    neil_ui::views::settings::draft::set(
        &mut st.hub.settings.edits,
        "global.layout",
        toml::Value::String("stage".into()),
    );
    let vm = line_vm(&st, None);
    let texts: Vec<_> = vm.chips.iter().map(|c| c.text.as_str()).collect();
    assert_eq!(
        texts,
        [
            "settings: unsaved",
            "profile filter: Work",
            "filter: router",
            "stale: github 4m"
        ]
    );
    // Chips are never dropped by the fit.
    assert_eq!(fit_line(vm.clone(), 0.0).chips, vm.chips);
    // A lens shows its own list filter, not the fleet's.
    st.view = ViewId::Prs;
    assert!(
        !line_vm(&st, None)
            .chips
            .iter()
            .any(|c| c.text.starts_with("filter:"))
    );
    st.hub.prs.list.filter = "tracing".into();
    assert!(
        line_vm(&st, None)
            .chips
            .iter()
            .any(|c| c.text == "filter: tracing")
    );
}

#[test]
fn equal_states_give_equal_lines() {
    // Rule 5: the GUI writes the signal only when the value changed.
    assert_eq!(line_vm(&full(), None), line_vm(&full(), None));
    let mut st = full();
    st.rail_now += 60;
    assert_ne!(line_vm(&full(), None), line_vm(&st, None), "waits moved on");
}

#[test]
fn aria_label_reads_counts_in_words_and_holds_no_question() {
    let st = state(&fleet());
    let vm = line_vm(&st, None);
    let label = neil_ui::stage::line::aria_label(&vm);
    assert!(label.starts_with(&format!("{}: ", vm.mode)), "{label}");
    for w in ["need you", "stuck", "moving", "quiet"] {
        assert!(label.contains(w), "{label}");
    }
    assert!(!label.contains(QUESTION) && !label.contains(COMMAND));
}
