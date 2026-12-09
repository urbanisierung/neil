//! The stage Line (docs/design/redesign/stage-spec.md §5, task 4.2): every segment, the
//! counts from the queue's one function, the drop order step by step, the 700 px rule, the
//! redaction rule (I10) and `+n` (§3.1, I16).
mod common;
use common::*;
#[path = "support/stage_fixture.rs"]
mod stage_fixture;
use neil_board::{BoardFilter, SessionView};
use neil_core::{Light, sync_status::Tone as SourceTone};
use neil_ui::model::Mode;
use neil_ui::profiles::ProfileTag;
use neil_ui::registry::ViewId;
use neil_ui::stage::fit::StageClass;
use neil_ui::stage::line::{
    Chip, Drop, FleetKind, LineTarget, LineVm, NEXT_MAX, StageKind, Tone, aria_label, fit_for,
    fit_line, line_px, line_vm,
};
use neil_ui::stage::queue::{Counts, ItemKey, ItemKind, Queue, QueueItem, refresh};
use neil_ui::stage::reach::SourceAsOf;
use neil_ui::views::ledger::limits::{Level, LimitLine};
use neil_ui::{UiState, set_board};
use stage_fixture::{F_COUNTS, Fixture, fixture_f, fixture_f2};
use std::sync::Arc;

const NOW: i64 = 1_000_000;
/// Text that only a question or a command would hold.
const QUESTION: &str = "Drop the legacy token table?";
const COMMAND: &str = "rm -rf ./legacy-tokens";
/// The stored last message of a watched session (§7): on the stage only.
const LAST_MESSAGE: &str = "Every active token now reads from tokens_v2";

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
    st.rail = Arc::new(neil_ui::rail::facts(
        views,
        &st.inbox_waits,
        &Default::default(),
        NOW,
    ));
    st.rail_now = NOW;
    st.stage_clock = NOW;
    refresh(&mut st, views, NOW);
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
}

/// A queue holding only counts (and no items), for the wording tests.
fn counted(c: Counts) -> UiState {
    let mut st = UiState {
        stage_clock: NOW,
        ..Default::default()
    };
    st.stage.queue = Arc::new(Queue {
        counts: c,
        all: c,
        ..Default::default()
    });
    st
}

fn queued(kind: ItemKind, id: &str, since: i64, watched: bool) -> QueueItem {
    QueueItem {
        key: ItemKey::new(kind, id),
        kind,
        ask: None,
        since,
        wait_at_least: watched && kind == ItemKind::Ask,
        pinned: false,
        skipped: false,
        derived: false,
        profile: "default".into(),
        here: !watched,
        watched,
        title: format!("Title {id}"),
        repo: "acme/web".into(),
        pr: None,
        why: None,
    }
}

fn texts(vm: &LineVm) -> Vec<String> {
    let mut v: Vec<String> = vec![vm.mode.clone(), vm.total_text()];
    v.extend(vm.kinds.iter().map(|k| k.text(vm.words)));
    v.extend(vm.more_kinds.iter().map(|m| m.text()));
    if vm.opened > 0 {
        v.push(format!("[opened] {}", vm.opened));
    }
    v.extend(vm.fleet.iter().map(|f| f.text(vm.words)));
    v.extend(vm.profiles.iter().map(|p| p.text()));
    v.extend(vm.source.clone());
    v.extend(vm.chips.iter().map(|c| c.text.clone()));
    v
}

fn has(vm: &LineVm, text: &str) -> bool {
    texts(vm).iter().any(|t| t == text)
}

fn with_fixture_clock(fx: &Fixture, cloud_ago: i64) -> UiState {
    let mut st = fx.state.clone_for_line();
    st.source_as_of = SourceAsOf {
        cloud: Some(fx.now - cloud_ago),
        github: Some(fx.now - 30),
    };
    st
}

trait CloneForLine {
    fn clone_for_line(&self) -> UiState;
}

impl CloneForLine for UiState {
    /// The parts the Line reads.
    fn clone_for_line(&self) -> UiState {
        let mut st = UiState {
            stage_clock: self.stage_clock,
            rail_now: self.rail_now,
            ..Default::default()
        };
        st.stage.queue = self.stage.queue.clone();
        st
    }
}

// ---------------------------------------------------------------------------------------
// Every segment, on F and F2
// ---------------------------------------------------------------------------------------

fn every_segment(fx: &Fixture, what: &str) {
    let mut st = with_fixture_clock(fx, 12);
    let c = F_COUNTS;
    let vm = line_vm(&st, None, None);
    assert_eq!(vm.mode, "Triage", "{what}");
    assert_eq!(vm.total_text(), "75 waiting · oldest ≥ 2d", "{what}");
    assert!(fx.oldest_is_watched_ask(), "{what}");
    let k: Vec<_> = vm.kinds.iter().map(|k| k.text(true)).collect();
    assert_eq!(
        k,
        ["40 asks (10 here)", "23 stuck", "PR 9", "run 2", "config 1"],
        "{what}"
    );
    assert_eq!(vm.opened, 2, "{what}");
    let f: Vec<_> = vm.fleet.iter().map(|f| f.text(true)).collect();
    assert_eq!(f, ["208 moving", "300 review", "1,427 quiet"], "{what}");
    assert_eq!(vm.source.as_deref(), Some("cloud 12s"), "{what}");
    assert!(vm.profiles.is_empty(), "{what}: one profile");
    assert!(vm.chips.is_empty(), "{what}: {:?}", vm.chips);
    // Numbers are the fixture's, from the queue's one function.
    let q = &st.stage.queue;
    assert_eq!(
        (q.counts.asks, q.counts.stuck, q.counts.prs, q.counts.runs),
        (c.asks, c.stuck, c.prs, c.runs)
    );
    assert_eq!(vm.total, c.total, "{what}");
    // The fitted Line at 1920 is the same (nothing to drop).
    assert_eq!(fit_line(vm.clone(), 2400.0).kinds, vm.kinds, "{what}");
    // No watched session in the queue's population: no source age.
    st.stage.queue = Arc::new(Queue {
        watched: 0,
        ..(*st.stage.queue).clone()
    });
    assert_eq!(line_vm(&st, None, None).source, None, "{what}");
}

#[test]
fn every_segment_on_f() {
    every_segment(&fixture_f(), "F");
}

#[test]
fn every_segment_on_f2() {
    let fx = fixture_f2();
    every_segment(&fx, "F2");
    assert_eq!(fx.state.stage.queue.watched, stage_fixture::F2_WATCHED);
}

#[test]
fn one_ask_is_singular_and_here_hides_when_equal() {
    let c = |asks, here| Counts {
        asks,
        asks_here: here,
        total: asks,
        ..Default::default()
    };
    let text = |c| {
        let vm = line_vm(&counted(c), None, None);
        (vm.kinds[0].text(true), vm.kinds[0].text(false))
    };
    assert_eq!(text(c(1, 1)), ("1 ask".into(), "1".into()));
    assert_eq!(text(c(1, 0)), ("1 ask (0 here)".into(), "1 (0)".into()));
    assert_eq!(text(c(2, 2)), ("2 asks".into(), "2".into()));
    assert_eq!(
        text(c(40, 10)),
        ("40 asks (10 here)".into(), "40 (10)".into())
    );
    // Never `1 asks`.
    for n in 0..5 {
        for h in 0..=n {
            let (w, _) = text(c(n, h));
            assert!(!w.contains("1 asks"), "{w}");
        }
    }
}

#[test]
fn zero_is_drawn_dim_not_hidden() {
    let vm = line_vm(&counted(Counts::default()), None, None);
    let got: Vec<_> = vm.kinds.iter().map(|k| (k.kind, k.n, k.dim)).collect();
    assert_eq!(
        got,
        [
            (ItemKind::Ask, 0, true),
            (ItemKind::Stuck, 0, true),
            (ItemKind::Pr, 0, true),
            (ItemKind::Run, 0, true),
            (ItemKind::Config, 0, true),
        ],
        "Neil items exist from phase 14: none, none drawn"
    );
    assert_eq!(vm.total_text(), "0 waiting");
    assert!(vm.fleet.iter().all(|f| f.n == 0 && f.dim));
    assert_eq!(vm.fleet.len(), 3);
    assert_eq!(vm.opened, 0, "[opened] is hidden at zero");
    assert!(!texts(&vm).iter().any(|t| t.contains("opened")));
    // A nonzero count is not dim; Neil items come first.
    let vm = line_vm(
        &counted(Counts {
            neil: 2,
            asks: 1,
            asks_here: 1,
            total: 3,
            ..Default::default()
        }),
        None,
        None,
    );
    assert_eq!(vm.kinds[0].text(true), "Neil 2");
    assert!(!vm.kinds[0].dim && !vm.kinds[1].dim && vm.kinds[2].dim);
    assert_eq!(vm.kinds[1].text(true), "1 ask");
}

#[test]
fn oldest_is_the_longest_wait_and_gets_the_lower_bound_mark() {
    let mut st = counted(Counts {
        asks: 2,
        stuck: 1,
        total: 3,
        ..Default::default()
    });
    let items = vec![
        queued(ItemKind::Ask, "a", NOW - 3600, false),
        queued(ItemKind::Stuck, "b", NOW - 2 * 86400, false),
        queued(ItemKind::Ask, "c", NOW - 600, true),
    ];
    st.stage.queue = Arc::new(Queue {
        items: items.clone(),
        counts: st.stage.queue.counts,
        ..Default::default()
    });
    assert_eq!(
        line_vm(&st, None, None).total_text(),
        "3 waiting · oldest 2d"
    );
    // The oldest is a watched ask: `≥`.
    let mut old = items;
    old.push(queued(ItemKind::Ask, "w", NOW - 3 * 86400, true));
    let counts = Counts {
        asks: 3,
        stuck: 1,
        total: 4,
        ..Default::default()
    };
    st.stage.queue = Arc::new(Queue {
        items: old,
        counts,
        ..Default::default()
    });
    assert_eq!(
        line_vm(&st, None, None).total_text(),
        "4 waiting · oldest ≥ 3d"
    );
    // Ages come from `stage_clock`: it moves, the text moves; `rail_now` does not matter.
    st.stage_clock = NOW + 86400;
    st.rail_now = 5;
    assert_eq!(
        line_vm(&st, None, None).total_text(),
        "4 waiting · oldest ≥ 4d"
    );
}

/// A wait of unknown age (no start, or one not older than a clock step) is never `0s`: the
/// `next` entry drops it and the total's `oldest` ignores it.
#[test]
fn a_wait_of_unknown_age_is_never_0s_in_next_and_total() {
    let mut st = counted(Counts::default());
    let items = vec![
        queued(ItemKind::Ask, "a", 0, true),
        queued(ItemKind::Ask, "b", NOW, true),
        queued(ItemKind::Ask, "c", NOW - 600, true),
    ];
    let counts = Counts {
        asks: 3,
        total: 3,
        ..Default::default()
    };
    st.stage.queue = Arc::new(Queue {
        items: items.clone(),
        counts,
        ..Default::default()
    });
    let vm = line_vm(&st, None, None);
    assert_eq!(vm.total_text(), "3 waiting · oldest ≥ 10m");
    let texts: Vec<_> = vm.next.iter().map(|n| n.text()).collect();
    assert!(texts.iter().all(|t| !t.contains("0s")), "{texts:?}");
    assert!(texts.iter().all(|t| !t.contains('≥')), "{texts:?}");
    // Nothing known at all: the total says no age.
    st.stage.queue = Arc::new(Queue {
        items: items[..2].to_vec(),
        counts: Counts {
            asks: 2,
            total: 2,
            ..Default::default()
        },
        ..Default::default()
    });
    let vm = line_vm(&st, None, None);
    assert_eq!(vm.total_text(), "2 waiting");
    assert!(!aria_label(&vm).contains("0s"));
}

#[test]
fn every_target_is_named() {
    let fx = fixture_f();
    let st = with_fixture_clock(&fx, 12);
    let vm = line_vm(&st, None, None);
    assert_eq!(vm.total_target(), LineTarget::Queue);
    assert!(vm.kinds.iter().all(|k| k.target() == LineTarget::Queue));
    assert_eq!(vm.opened_target(), LineTarget::Handled);
    assert!(vm.fleet.iter().all(|f| f.target() == LineTarget::Sessions));
    assert_eq!(vm.usage_target(), LineTarget::Ledger);
    assert_eq!(vm.profiles_target(), LineTarget::Profiles);
    assert_eq!(vm.menu_target(), LineTarget::Menu);
    // `next` puts that item on the stage.
    for n in &vm.next {
        assert_eq!(n.target(), LineTarget::Item(n.key.clone()));
    }
}

// ---------------------------------------------------------------------------------------
// `next`, `+n` and the item on the stage
// ---------------------------------------------------------------------------------------

#[test]
fn next_entries_are_tag_title_repo_cloud_wait() {
    let fx = fixture_f();
    let st = with_fixture_clock(&fx, 12);
    let q = st.stage.queue.clone();
    let vm = line_vm(&st, None, None);
    assert_eq!(vm.next.len(), NEXT_MAX);
    assert_eq!(NEXT_MAX, 2);
    for (n, item) in vm.next.iter().zip(&q.items) {
        assert_eq!(n.key, item.key);
        assert_eq!(n.kind, item.kind);
        assert_eq!(n.watched, item.watched);
    }
    // The head of F is a watched ask: `cloud` and a lower-bound wait.
    let head = &vm.next[0];
    assert!(head.watched && head.kind == ItemKind::Ask);
    let t = head.text();
    assert!(t.contains(" · cloud · ≥ "), "{t}");
    assert!(t.starts_with(&head.title), "{t}");
    assert_eq!(head.tag(), "ask");
    assert_eq!(vm.next_more, 75 - 2);
    // The item on the stage is not listed and is not in `+n`.
    let on = q.items[0].key.clone();
    let vm = line_vm(&st, None, Some(&on));
    assert!(vm.next.iter().all(|n| n.key != on));
    assert_eq!(vm.next[0].key, q.items[1].key);
    assert_eq!(vm.next_more, 75 - 1 - 2);
    assert_eq!(vm.on_stage, 1);
    // A key that is not in the queue is not on the stage.
    let gone = ItemKey::new(ItemKind::Ask, "gone");
    assert_eq!(line_vm(&st, None, Some(&gone)).on_stage, 0);
    // The kind tags.
    let tags: Vec<_> = [
        ItemKind::Neil,
        ItemKind::Ask,
        ItemKind::Stuck,
        ItemKind::Pr,
        ItemKind::Run,
        ItemKind::Config,
    ]
    .iter()
    .map(|k| neil_ui::stage::line::kind_tag(*k))
    .collect();
    assert_eq!(tags, ["Neil", "ask", "stuck", "PR", "run", "config"]);
}

#[test]
fn next_count_by_width_class_and_plus_n_always_adds_up() {
    let fx = fixture_f();
    let st = with_fixture_clock(&fx, 12);
    let on = st.stage.queue.items[3].key.clone();
    for stage in [None, Some(&on)] {
        let vm = line_vm(&st, None, stage);
        let on_stage = usize::from(stage.is_some());
        // Room enough: two entries from the wide class, one below it.
        for (class, entries) in [
            (StageClass::Wide, 2),
            (StageClass::Mid, 1),
            (StageClass::Narrow, 1),
            (StageClass::Compact, 1),
        ] {
            let f = fit_for(vm.clone(), f32::MAX, class);
            assert_eq!(f.next.len(), entries, "{class:?}");
            assert_eq!(f.next_more, 75 - on_stage - entries, "{class:?}");
        }
        // Whatever the width: `+n` = total − on stage − shown, or no `next` at all.
        let mut w = 2400.0;
        while w >= 0.0 {
            let f = fit_line(vm.clone(), w);
            if f.next.is_empty() {
                assert_eq!(f.next_more, 0, "{w}");
            } else {
                assert_eq!(f.next_more, f.total - on_stage - f.next.len(), "{w}");
            }
            w -= 25.0;
        }
    }
}

// ---------------------------------------------------------------------------------------
// Profiles, source age, chips
// ---------------------------------------------------------------------------------------

/// F with 14 of its queue items in profile `personal` (sessions 0..), the rest `default`.
fn two_profile_fixture() -> (Fixture, Vec<SessionView>) {
    let fx = fixture_f();
    let mut views = fx.views.clone();
    let mut left = 14;
    let queued: std::collections::BTreeSet<_> = fx
        .state
        .stage
        .queue
        .items
        .iter()
        .filter(|i| i.kind.session())
        .map(|i| i.key.id.clone())
        .collect();
    for v in views.iter_mut() {
        if left > 0 && queued.contains(v.facts.id.as_str()) {
            v.profile = "personal".into();
            left -= 1;
        }
    }
    (fx, views)
}

#[test]
fn profiles_show_from_1600_and_only_with_more_than_one() {
    let (fx, views) = two_profile_fixture();
    let mut st = with_fixture_clock(&fx, 12);
    st.rail = fx.state.rail.clone();
    st.stage.extra = fx.state.stage.extra.clone();
    st.stage.opened = fx.state.stage.opened.clone();
    refresh(&mut st, &views, fx.now);
    // One profile configured: never.
    assert!(line_vm(&st, None, None).profiles.is_empty());
    two_profiles(&mut st);
    let vm = line_vm(&st, None, None);
    let p: Vec<_> = vm.profiles.iter().map(|p| p.text()).collect();
    assert_eq!(p, ["Work 61", "Personal 14"]);
    assert!(vm.profiles[0].active && !vm.profiles[1].active);
    assert_eq!(vm.profiles.iter().map(|p| p.n).sum::<usize>(), vm.total);
    // From 1600 wide (the class), when the Line has the room.
    let at = |w: f32| {
        fit_for(vm.clone(), f32::MAX, StageClass::of(w))
            .profiles
            .len()
    };
    assert_eq!((at(1600.0), at(2400.0)), (2, 2));
    assert_eq!((at(1599.0), at(1200.0), at(900.0), at(500.0)), (0, 0, 0, 0));
    assert_eq!(fit_line(vm.clone(), 2400.0).profiles.len(), 2);
    assert!(fit_line(vm.clone(), 1599.0).profiles.is_empty());
}

#[test]
fn source_age_chips_and_the_three_poll_limit() {
    let fx = fixture_f();
    let line = |cloud_ago: i64, github_ago: i64| {
        let mut st = with_fixture_clock(&fx, cloud_ago);
        st.source_as_of.github = Some(fx.now - github_ago);
        line_vm(&st, None, None)
    };
    // Fresh: the age, no chip.
    let vm = line(12, 30);
    assert_eq!(vm.source.as_deref(), Some("cloud 12s"));
    assert!(vm.chips.is_empty());
    // Exactly three polls (180 s) is not yet stale.
    let vm = line(180, 180);
    assert_eq!(vm.source.as_deref(), Some("cloud 3m"));
    assert!(vm.chips.is_empty());
    // Older: a warn chip instead of the plain age.
    let vm = line(360, 30);
    assert_eq!(vm.source, None);
    assert_eq!(
        vm.chips,
        [Chip {
            text: "stale: cloud 6m".into(),
            tone: Tone::Warn,
            target: None
        }]
    );
    let vm = line(10, 240);
    assert_eq!(vm.source.as_deref(), Some("cloud 10s"));
    assert_eq!(vm.chips.len(), 1);
    assert_eq!(vm.chips[0].text, "stale: github 4m");
    assert_eq!(vm.chips[0].tone, Tone::Warn);
    // Both.
    let texts: Vec<_> = line(400, 400)
        .chips
        .iter()
        .map(|c| c.text.clone())
        .collect();
    assert_eq!(texts, ["stale: cloud 6m", "stale: github 6m"]);
    // No watched session: no age (the chip is still true).
    let mut st = with_fixture_clock(&fx, 12);
    st.stage.queue = Arc::new(Queue {
        watched: 0,
        ..(*st.stage.queue).clone()
    });
    assert_eq!(line_vm(&st, None, None).source, None);
    // The age follows the one clock.
    let mut st = with_fixture_clock(&fx, 12);
    st.stage_clock += 10;
    assert_eq!(
        line_vm(&st, None, None).source.as_deref(),
        Some("cloud 22s")
    );
    // A failed read: its own hot chip, no error text.
    let mut st = with_fixture_clock(&fx, 12);
    st.source_ages = vec![(format!("cloud: {QUESTION} {COMMAND}"), SourceTone::Failed)];
    let vm = line_vm(&st, None, None);
    assert_eq!(vm.chips.len(), 1);
    assert_eq!(vm.chips[0].text, "stale: cloud failed");
    assert_eq!(vm.chips[0].tone, Tone::Hot);
}

#[test]
fn filter_chips_with_their_hidden_counts() {
    let (fx, views) = two_profile_fixture();
    let mut st = with_fixture_clock(&fx, 12);
    st.rail = fx.state.rail.clone();
    st.stage.extra = fx.state.stage.extra.clone();
    st.stage.opened = fx.state.stage.opened.clone();
    two_profiles(&mut st);
    // The profile filter.
    st.stage.profile = Some("default".into());
    refresh(&mut st, &views, fx.now);
    let q = st.stage.queue.clone();
    assert_eq!(q.hidden_profile, 14);
    let vm = line_vm(&st, None, None);
    assert_eq!(vm.total, 61, "filtered");
    assert!(
        has(&vm, "profile filter: Work · 14 hidden"),
        "{:?}",
        texts(&vm)
    );
    assert_eq!(vm.chips[0].target, Some(LineTarget::Filter));
    // `here` as well: the away items among the profile's.
    st.stage.here_only = true;
    refresh(&mut st, &views, fx.now);
    let q = st.stage.queue.clone();
    assert!(q.hidden_here > 0);
    assert_eq!(q.hidden, q.hidden_profile + q.hidden_here);
    let vm = line_vm(&st, None, None);
    assert!(has(&vm, "profile filter: Work · 14 hidden"));
    assert!(has(
        &vm,
        &format!("filter: here · {} away hidden", q.hidden_here)
    ));
    // `here` alone.
    st.stage.profile = None;
    refresh(&mut st, &views, fx.now);
    let q = st.stage.queue.clone();
    let vm = line_vm(&st, None, None);
    assert!(
        !vm.chips
            .iter()
            .any(|c| c.text.starts_with("profile filter"))
    );
    assert!(has(
        &vm,
        &format!("filter: here · {} away hidden", q.hidden)
    ));
    assert_eq!(q.hidden_profile, 0);
    // The chips are never dropped.
    for w in [1920.0, 1100.0, 700.0, 0.0] {
        let f = fit_line(vm.clone(), w);
        assert!(
            has(&f, &format!("filter: here · {} away hidden", q.hidden)),
            "{w}"
        );
    }
    // The mode word with a filter and no item is `Filtered`.
    let mut st = with_fixture_clock(&fx, 12);
    st.stage.here_only = true;
    st.stage.queue = Arc::new(Queue {
        hidden: 5,
        hidden_here: 5,
        all: Counts {
            total: 5,
            asks: 5,
            ..Default::default()
        },
        ..Default::default()
    });
    assert_eq!(line_vm(&st, None, None).mode, "Filtered");
}

#[test]
fn other_chips_only_when_true() {
    let mut st = state(&fleet());
    assert!(line_vm(&st, None, None).chips.is_empty());
    st.query = "router".into();
    neil_ui::views::settings::draft::set(
        &mut st.hub.settings.edits,
        "global.layout",
        toml::Value::String("stage".into()),
    );
    let vm = line_vm(&st, None, None);
    let texts: Vec<_> = vm.chips.iter().map(|c| c.text.as_str()).collect();
    assert_eq!(texts, ["settings: unsaved", "filter: router"]);
    assert_eq!(vm.chips[1].target, Some(LineTarget::Filter));
    assert_eq!(fit_line(vm.clone(), 0.0).chips, vm.chips);
    // A lens shows its own list filter, not the fleet's.
    st.view = ViewId::Prs;
    assert!(
        !line_vm(&st, None, None)
            .chips
            .iter()
            .any(|c| c.text.starts_with("filter:"))
    );
    st.hub.prs.list.filter = "tracing".into();
    assert!(
        line_vm(&st, None, None)
            .chips
            .iter()
            .any(|c| c.text == "filter: tracing")
    );
}

/// r4 decision 1: setup incomplete and an integration that needs the person are a Line chip
/// in words (the classic tab badge), and a click opens what needs them.
#[test]
fn setup_and_integrations_are_a_chip_that_opens_them() {
    use neil_core::onboard::{
        State,
        status::{Checklist, Item, ItemState, Need, Page},
    };
    let mut st = state(&fleet());
    let item = |id: &str| Item {
        id: id.into(),
        page: Page::Agents,
        need: Need::Required,
        state: ItemState::Missing,
        title: id.into(),
        detail: String::new(),
        fix: None,
    };
    st.setup = Some(neil_ui::model::SetupInfo {
        state: State::default(),
        detected: Default::default(),
        dismissed: false,
        hidden: false,
        checklist: Some(Checklist {
            items: vec![item("agent.claude"), item("github.auth")],
        }),
    });
    let vm = line_vm(&st, None, None);
    let chip = vm.chips.iter().find(|c| c.text.starts_with("setup:"));
    let chip = chip.expect("a setup chip");
    assert_eq!(chip.text, "setup: 2 open");
    assert_eq!(chip.target, Some(LineTarget::Setup));
    // Dismissed: no chip.
    if let Some(s) = st.setup.as_mut() {
        s.dismissed = true;
    }
    let vm = line_vm(&st, None, None);
    assert!(!vm.chips.iter().any(|c| c.text.starts_with("setup:")));
}

// ---------------------------------------------------------------------------------------
// Drop order: one test per step
// ---------------------------------------------------------------------------------------

/// F with two profiles, a stale chip, the `here` filter chip and both usage windows: every
/// segment of the Line, with long enough text that every step is needed at wide widths.
fn everything() -> UiState {
    let (fx, views) = two_profile_fixture();
    let mut st = with_fixture_clock(&fx, 12);
    st.rail = fx.state.rail.clone();
    st.stage.extra = fx.state.stage.extra.clone();
    st.stage.opened = fx.state.stage.opened.clone();
    two_profiles(&mut st);
    refresh(&mut st, &views, fx.now);
    st.source_as_of.github = Some(fx.now - 400);
    st.query = "router".into();
    neil_ui::views::settings::draft::set(
        &mut st.hub.settings.edits,
        "global.layout",
        toml::Value::String("stage".into()),
    );
    st.hub.data.ledger.limits.lines =
        vec![limit("default", "5h", 62.0), limit("default", "7d", 31.0)];
    st
}

/// The widest Line, as `fit_for` starts it at the wide class.
fn wide(vm: &LineVm) -> LineVm {
    fit_for(vm.clone(), f32::MAX, StageClass::Wide)
}

/// The Line after each step of the drop order, from the full one: what each step takes.
fn chain(vm: &LineVm) -> Vec<(Drop, LineVm)> {
    let mut v = wide(vm);
    Drop::ORDER
        .iter()
        .map(|d| {
            assert!(d.apply(&mut v), "{d:?} drops something");
            (*d, v.clone())
        })
        .collect()
}

/// What no width ever takes: mode, total with oldest, asks, stuck, `[opened]`, the chips.
#[derive(Debug, PartialEq)]
struct Core {
    mode: String,
    total: usize,
    oldest: String,
    kinds: Vec<(ItemKind, usize)>,
    opened: usize,
    chips: Vec<Chip>,
}

fn never_dropped(vm: &LineVm) -> Core {
    let kinds = vm
        .kinds
        .iter()
        .filter(|k| matches!(k.kind, ItemKind::Neil | ItemKind::Ask | ItemKind::Stuck))
        .map(|k| (k.kind, k.n))
        .collect();
    Core {
        mode: vm.mode.clone(),
        total: vm.total,
        oldest: vm.oldest.clone(),
        kinds,
        opened: vm.opened,
        chips: vm.chips.clone(),
    }
}

#[test]
fn every_drop_step_is_the_last_applied_at_its_width() {
    let st = everything();
    let full = line_vm(&st, None, None);
    let base = wide(&full);
    assert_eq!(base.profiles.len(), 2);
    assert_eq!(base.next.len(), 2);
    assert!(base.next.iter().all(|n| !n.repo.is_empty()));
    assert_eq!(base.usage.len(), 2);
    assert!(base.words && !base.fleet.is_empty() && base.source.is_some());
    let chips: Vec<_> = base.chips.iter().map(|c| c.text.as_str()).collect();
    assert_eq!(
        chips,
        ["stale: github 6m", "settings: unsaved", "filter: router"]
    );
    let core = never_dropped(&base);
    let steps = chain(&base);
    assert_eq!(
        steps.iter().map(|(d, _)| *d).collect::<Vec<_>>(),
        [
            Drop::NextRepo,
            Drop::NextExtra,
            Drop::Profiles,
            Drop::Usage7d,
            Drop::Fleet,
            Drop::Next,
            Drop::Usage,
            Drop::BoxedKinds,
            Drop::CountWords,
        ]
    );
    // Exactly what each step takes.
    let mut prev = base.clone();
    for (d, v) in &steps {
        let mut want = prev.clone();
        match d {
            Drop::NextRepo => want.next.iter_mut().for_each(|n| n.repo.clear()),
            Drop::NextExtra => {
                want.next.truncate(1);
                want.next_more = want.total - want.on_stage - 1;
            }
            Drop::Profiles => want.profiles.clear(),
            Drop::CountWords => want.words = false,
            Drop::Usage7d => want.usage.retain(|u| u.label != "7d"),
            Drop::Fleet => {
                want.fleet.clear();
                want.source = None;
            }
            Drop::Next => {
                want.next.clear();
                want.next_more = 0;
            }
            Drop::Usage => want.usage.clear(),
            Drop::BoxedKinds => {
                want.kinds
                    .retain(|k| !matches!(k.kind, ItemKind::Pr | ItemKind::Run | ItemKind::Config));
                want.more_kinds = Some(neil_ui::stage::line::MoreKinds {
                    n: 12,
                    prs: 9,
                    runs: 2,
                    config: 1,
                    short: false,
                });
            }
        }
        assert_eq!(v, &want, "{d:?}");
        assert_ne!(v, &prev, "{d:?} changed something");
        assert!(line_px(v) < line_px(&prev), "{d:?} makes it narrower");
        assert_eq!(never_dropped(v), core, "{d:?} keeps the never-dropped set");
        prev = v.clone();
    }
    // The width that makes each step the last applied: it fits, and the step before did not.
    let mut before = base.clone();
    for (d, v) in &steps {
        let w = line_px(v).ceil();
        assert!(
            line_px(&before) > w,
            "{d:?}: the step before does not fit {w}"
        );
        // Short-form rule aside (700 px), the Line at that width is this step's.
        let got = fit_for(full.clone(), w, StageClass::Wide);
        if w >= 700.0 {
            assert_eq!(&got, v, "{d:?} at {w}");
        }
        // One pixel less and the next step is applied (the last has none).
        before = v.clone();
    }
    for pair in steps.windows(2) {
        let (d, _) = &pair[0];
        let w = line_px(&pair[0].1).ceil() - 1.0;
        if w >= 700.0 {
            assert_eq!(
                fit_for(full.clone(), w, StageClass::Wide),
                pair[1].1,
                "after {d:?}"
            );
        }
    }
    // At no width, however small, is the never-dropped set touched.
    for w in [0.0, 100.0, 300.0, 699.0, 700.0, 900.0] {
        assert_eq!(never_dropped(&fit_line(full.clone(), w)), core, "{w}");
    }
}

#[test]
fn what_each_width_has_lost() {
    let st = everything();
    let full = line_vm(&st, None, None);
    let base = wide(&full);
    let steps = chain(&base);
    let at = |w: f32| fit_for(full.clone(), w, StageClass::Wide);
    assert_eq!(at(line_px(&base)), base);
    // One pixel under the Line of the step before: this step has been applied, and only the
    // steps before it.
    let mut prev = base.clone();
    for (i, (d, v)) in steps.iter().enumerate() {
        let s = at(line_px(&prev) - 1.0);
        assert_eq!(&s, v, "{d:?}");
        assert!(
            s.next.iter().all(|n| n.repo.is_empty()),
            "{d:?}: the repo of `next` goes first"
        );
        assert_eq!(
            s.next.len() == 1 && s.next_more == 74,
            (1..=4).contains(&i),
            "{d:?}"
        );
        assert_eq!(s.profiles.is_empty(), i >= 2, "{d:?}");
        assert_eq!(s.usage.iter().any(|u| u.label == "7d"), i < 3, "{d:?}");
        assert_eq!(s.fleet.is_empty(), i >= 4, "{d:?}");
        assert_eq!(
            s.source.is_none(),
            i >= 4,
            "{d:?}: the source age goes with the fleet"
        );
        assert_eq!(s.next.is_empty(), i >= 5, "{d:?}");
        assert_eq!(s.usage.is_empty(), i >= 6, "{d:?}");
        assert_eq!(s.more_kinds.is_some(), i >= 7, "{d:?}");
        assert_eq!(!s.words, i >= 8, "{d:?}: the count words go last");
        prev = v.clone();
    }
    // Up to the last step the counts keep their words; the last makes `(10 here)` `(10)`.
    let s = &steps[7].1;
    assert_eq!(s.kinds[0].text(s.words), "40 asks (10 here)");
    assert_eq!(s.kinds[1].text(s.words), "23 stuck");
    let s = &steps[8].1;
    assert_eq!(s.kinds[0].text(s.words), "40 (10)");
    assert_eq!(s.kinds[1].text(s.words), "23");
}

#[test]
fn boxed_kinds_become_plus_12_and_under_700_px_plus_12_alone() {
    let st = everything();
    let full = line_vm(&st, None, None);
    // Everything before the boxed kinds is gone; the Line is wider than 700 px.
    let steps = chain(&wide(&full));
    let before = &steps[6].1;
    assert!(line_px(before) > 700.0, "{}", line_px(before));
    let at700 = fit_line(full.clone(), 700.0);
    let m = at700.more_kinds.as_ref().expect("collapsed at 700");
    assert_eq!(m.text(), "+12: 9 PR 2 run 1 config");
    assert!(!m.short);
    assert!(
        !at700
            .kinds
            .iter()
            .any(|k| matches!(k.kind, ItemKind::Pr | ItemKind::Run | ItemKind::Config))
    );
    let under = fit_line(full.clone(), 699.0);
    let m = under.more_kinds.as_ref().expect("collapsed under 700");
    assert_eq!(m.text(), "+12");
    assert!(m.short);
    // Both read in words for a screen reader.
    assert!(aria_label(&at700).contains("9 pull requests, 2 runs, 1 config change"));
    // Wider than the collapse point nothing is collapsed.
    assert!(fit_line(full, 1800.0).more_kinds.is_none());
    // The sum is the three counts; zero kinds collapse into nothing.
    let mut c = F_COUNTS;
    c.prs = 0;
    c.runs = 0;
    c.config = 0;
    let st = counted(Counts {
        asks: c.asks,
        asks_here: c.asks_here,
        stuck: c.stuck,
        total: c.asks + c.stuck,
        ..Default::default()
    });
    let vm = fit_line(line_vm(&st, None, None), 0.0);
    assert!(vm.more_kinds.is_none());
}

#[test]
fn width_classes_start_the_line_differently() {
    let st = everything();
    let full = line_vm(&st, None, None);
    // Wide: two entries and the profiles (when they fit).
    let w = fit_line(full.clone(), 2400.0);
    assert_eq!((w.next.len(), w.profiles.len()), (2, 2));
    // Mid: one entry, no profiles (the class's start; this fixture's chips and words take
    // the room of `next` at 1500 px).
    let m = fit_for(full.clone(), f32::MAX, StageClass::Mid);
    assert_eq!((m.next.len(), m.profiles.len()), (1, 0));
    // Narrow and compact start with one entry as well; the overflow takes it when needed.
    for w in [1050.0, 850.0] {
        assert!(fit_line(full.clone(), w).next.len() <= 1, "{w}");
    }
    // No width makes a Line that is wider than it needs to be: a fitted Line fits, unless it
    // is down to what never goes.
    let mut w = 2400.0;
    while w > 500.0 {
        let f = fit_line(full.clone(), w);
        assert!(
            line_px(&f) <= w || f.next.is_empty() && f.usage.is_empty(),
            "{w}"
        );
        w -= 37.0;
    }
}

#[test]
fn fit_is_deterministic_and_the_fleet_goes_before_next() {
    let st = everything();
    let full = line_vm(&st, None, None);
    assert_eq!(fit_line(full.clone(), 900.0), fit_line(full.clone(), 900.0));
    // At every width: `next` present implies fleet present.
    let mut w = 2400.0;
    while w >= 0.0 {
        let f = fit_line(full.clone(), w);
        // The fleet goes before `next`, `next` before usage.
        if !f.fleet.is_empty() {
            assert!(!f.next.is_empty() && !f.usage.is_empty(), "{w}");
        }
        if !f.next.is_empty() {
            assert!(!f.usage.is_empty(), "{w}");
        }
        w -= 10.0;
    }
}

// ---------------------------------------------------------------------------------------
// Mode word
// ---------------------------------------------------------------------------------------

#[test]
fn mode_word_is_plain_capitalised() {
    let mut st = state(&fleet());
    let word = |st: &UiState, k: Option<StageKind>| line_vm(st, k, None).mode;
    assert_eq!(word(&st, None), "Triage");
    assert_eq!(word(&st, Some(StageKind::Triage)), "Triage");
    assert_eq!(word(&st, Some(StageKind::Focus)), "Focus");
    assert_eq!(word(&st, Some(StageKind::Lens("Queue".into()))), "Queue");
    st.view = ViewId::Prs;
    assert_eq!(word(&st, None), "PRs");
    st.view = ViewId::Sessions;
    st.mode = Mode::Terminal { id: sid("s1") };
    assert_eq!(word(&st, None), "Terminal");
    st.mode = Mode::Palette;
    assert_eq!(word(&st, Some(StageKind::Focus)), "Find");
    st.mode = Mode::Search;
    assert_eq!(word(&st, None), "Find");
    st.mode = Mode::LineInput {
        buf: String::new().into(),
        id: sid("s1"),
    };
    assert_eq!(word(&st, None), "Answer");
    st.mode = Mode::Filter;
    assert_eq!(word(&st, None), "Input");
    st.help = true;
    assert_eq!(word(&st, None), "Help");
    // No word is in capitals.
    for w in [
        "Triage", "Focus", "Terminal", "Answer", "Input", "Find", "Help", "Clear",
    ] {
        assert!(w.chars().skip(1).all(|c| c.is_lowercase()), "{w}");
    }
}

#[test]
fn a_stage_without_an_item_is_clear_filtered_or_stale() {
    let mut st = state(&[session(
        "q1",
        "Quiet one",
        Light::Grey,
        "done",
        NOW - 90_000,
    )]);
    // Nothing was checked yet: no all-clear (I17, task 6.5).
    assert_eq!(line_vm(&st, None, None).mode, "Stale");
    st.source_as_of.github = Some(NOW - 5);
    assert_eq!(line_vm(&st, None, None).mode, "Clear");
    let mut none = state(&[]);
    none.source_as_of.github = Some(NOW - 5);
    assert_eq!(line_vm(&none, None, None).mode, "Clear");
    // Every source stale and nothing to show: Stale.
    let mut stale = state(&[]);
    stale.source_as_of = SourceAsOf {
        cloud: Some(NOW - 1000),
        github: Some(NOW - 900),
    };
    assert_eq!(line_vm(&stale, None, None).mode, "Stale");
    // One source fresh: not every source is stale.
    stale.source_as_of.github = Some(NOW - 5);
    assert_eq!(line_vm(&stale, None, None).mode, "Clear");
    // Items on the stage never say Clear.
    assert_eq!(line_vm(&state(&fleet()), None, None).mode, "Triage");
}

// ---------------------------------------------------------------------------------------
// Usage, equality, redaction, label
// ---------------------------------------------------------------------------------------

#[test]
fn usage_tones_and_unknown() {
    let mut st = state(&fleet());
    st.hub.data.ledger.limits.lines = vec![
        limit("default", "5h", 91.0),
        limit("default", "7d", 75.0),
        limit("default", "7d opus", 99.0),
    ];
    let vm = line_vm(&st, None, None);
    let u: Vec<_> = vm
        .usage
        .iter()
        .map(|u| (u.label.as_str(), u.pct, u.tone))
        .collect();
    assert_eq!(u, [("5h", 91, Tone::Hot), ("7d", 75, Tone::Warn)]);
    st.hub.data.ledger.limits.lines = vec![limit("default", "5h", 74.0)];
    assert_eq!(line_vm(&st, None, None).usage[0].tone, Tone::Plain);
    st.hub.data.ledger.limits.stale = true;
    assert_eq!(line_vm(&st, None, None).usage[0].tone, Tone::Dim);
    st.hub.data.ledger.limits.lines.clear();
    assert!(
        line_vm(&st, None, None).usage.is_empty(),
        "unknown is never 0%"
    );
    let mut st = state(&fleet());
    st.hub.data.ledger.limits.lines =
        vec![limit("default", "5h", 62.0), limit("default", "7d", 31.0)];
    let vm = line_vm(&st, None, None);
    assert_eq!(
        vm.usage
            .iter()
            .map(|u| format!("{} {}%", u.label, u.pct))
            .collect::<Vec<_>>(),
        ["5h 62%", "7d 31%"]
    );
}

#[test]
fn equal_states_give_equal_lines_and_the_line_reads_no_clock() {
    // Rule 5: the GUI writes the signal only when the value changed.
    let a = everything();
    let b = everything();
    assert_eq!(line_vm(&a, None, None), line_vm(&b, None, None));
    // A moved `rail_now` changes nothing: ages come from the one clock.
    let mut c = everything();
    c.rail_now += 600;
    assert_eq!(line_vm(&a, None, None), line_vm(&c, None, None));
    // The clock moves, the ages move.
    let mut d = everything();
    d.stage_clock += 3600;
    assert_ne!(line_vm(&a, None, None), line_vm(&d, None, None));
    // No wall-clock read and no `rail::age` in the Line's code.
    let src = include_str!("../src/stage/line.rs");
    let code = src.split("#[cfg(test)]").next().unwrap();
    for pat in ["SystemTime", "Instant::now", "Utc::now", "rail::age"] {
        assert!(!code.contains(pat), "line.rs uses {pat}");
    }
}

#[test]
fn the_line_never_holds_question_or_command_text() {
    let mut views = fleet();
    // A watched ask whose stored last message asks the question (task 8.2).
    let mut watched = session("w1", "Watched one", Light::Red, "cloud_waiting", NOW - 40);
    watched.location = neil_core::Location::Cloud;
    watched.cloud_session_id = Some("session_01DemoWatched".into());
    watched.facts.status = "exited".into();
    views.push(watched.clone());
    assert!(neil_ui::stage::reach::reach(&watched, false).watched());
    let mut st = state(&views);
    let stored = neil_core::Event {
        id: 1,
        session_id: watched.facts.id.clone(),
        ts: time::OffsetDateTime::from_unix_timestamp(NOW - 40).unwrap(),
        kind: "session.cloud_status".into(),
        data: serde_json::json!({
            "state": "cloud_waiting",
            "last_message": format!("{LAST_MESSAGE}. {QUESTION}"),
        }),
    };
    let read = neil_ui::stage::watched::away_ask(Some(std::slice::from_ref(&stored)));
    assert_eq!(read.title(), QUESTION, "the stage reads it");
    // Everywhere a question or a command could reach the state the Line is built from.
    let mut facts = (*st.rail).clone();
    for f in facts.values_mut() {
        f.cause = format!("{QUESTION} {COMMAND} {LAST_MESSAGE}");
        f.branch = Some(COMMAND.into());
    }
    st.rail = Arc::new(facts);
    st.input = QUESTION.into();
    st.selected = Some(views[0].facts.id.clone());
    st.mode = Mode::LineInput {
        buf: COMMAND.into(),
        id: views[0].facts.id.clone(),
    };
    st.source_ages = vec![(
        format!("cloud: {QUESTION} {COMMAND} {LAST_MESSAGE}"),
        SourceTone::Failed,
    )];
    // With nothing on the stage, and with the watched ask on it.
    let on = ItemKey::new(ItemKind::Ask, watched.facts.id.to_string());
    assert!(st.stage.queue.items.iter().any(|i| i.key == on));
    for width in [2400.0, 1440.0, 1024.0, 700.0, 300.0] {
        for stage in [None, Some(&on)] {
            let vm = fit_line(line_vm(&st, None, stage), width);
            let dbg = format!("{vm:?} {}", aria_label(&vm));
            for secret in [
                QUESTION,
                COMMAND,
                LAST_MESSAGE,
                "legacy token",
                "rm -rf",
                "tokens_v2",
            ] {
                assert!(!dbg.contains(secret), "{secret:?} at {width}: {dbg}");
            }
        }
    }
    let vm = line_vm(&st, None, None);
    assert_eq!(vm.mode, "Answer");
    assert_eq!(vm.chips.len(), 1);
    assert_eq!(vm.chips[0].text, "stale: cloud failed");
}

#[test]
fn i10_no_fixture_question_text_on_the_line_of_f_and_f2() {
    for (fx, what) in [(fixture_f(), "F"), (fixture_f2(), "F2")] {
        let mut st = with_fixture_clock(&fx, 400);
        st.profile_only = false;
        let on = st.stage.queue.items[0].key.clone();
        let mut asks = 0;
        for m in &fx.meta {
            if let Some(a) = &m.ask {
                asks += 1;
                assert!(a.question.contains("Demo question"));
            }
        }
        assert!(asks > 0, "{what}");
        for width in [2400.0, 1920.0, 1440.0, 1100.0, 900.0, 700.0, 699.0, 300.0] {
            for stage in [None, Some(&on)] {
                let vm = fit_line(line_vm(&st, None, stage), width);
                let dbg = format!("{vm:?} {} {:?}", aria_label(&vm), texts(&vm));
                for secret in ["Demo question", "apply change"] {
                    assert!(!dbg.contains(secret), "{what} {secret:?} at {width}");
                }
                for m in fx.meta.iter().filter_map(|m| m.ask.as_ref()) {
                    assert!(!dbg.contains(&m.question), "{what} at {width}");
                }
            }
        }
    }
}

#[test]
fn aria_label_reads_counts_in_words_and_holds_no_question() {
    let fx = fixture_f();
    let st = with_fixture_clock(&fx, 12);
    let vm = line_vm(&st, None, None);
    let label = aria_label(&vm);
    assert!(
        label.starts_with("Triage. 75 waiting, oldest at least 2 days."),
        "{label}"
    );
    for w in [
        "40 asks, 10 here",
        "23 stuck",
        "9 pull requests",
        "2 runs",
        "1 config change",
        "2 opened",
        "208 moving",
        "300 review",
        "1,427 quiet",
    ] {
        assert!(label.contains(w), "{w} in {label}");
    }
    // Words survive a narrow Line: the label says what the marks say.
    let narrow = fit_line(vm.clone(), 300.0);
    assert!(!narrow.words);
    let l = aria_label(&narrow);
    assert!(
        l.contains("40 asks, 10 here") && l.contains("23 stuck"),
        "{l}"
    );
    // One ask: singular.
    let one = line_vm(
        &counted(Counts {
            asks: 1,
            asks_here: 1,
            total: 1,
            ..Default::default()
        }),
        None,
        None,
    );
    assert!(aria_label(&one).contains("1 ask,") || aria_label(&one).contains("1 ask."));
    assert!(!aria_label(&one).contains("1 asks"));
    assert!(!label.contains("Demo question"));
}

#[test]
fn fleet_kinds_have_their_own_words() {
    assert_eq!(FleetKind::Moving.word(), "moving");
    assert_eq!(FleetKind::Review.word(), "review");
    assert_eq!(FleetKind::Quiet.word(), "quiet");
}

#[test]
fn next_text_clips_long_titles_and_holds_only_title_repo_cloud_wait() {
    let mut st = counted(Counts {
        asks: 1,
        total: 1,
        ..Default::default()
    });
    let mut it = queued(ItemKind::Ask, "x", NOW - 86400, true);
    it.title = "A very long title that goes on and on and on".into();
    st.stage.queue = Arc::new(Queue {
        items: vec![it],
        counts: st.stage.queue.counts,
        watched: 1,
        ..Default::default()
    });
    let vm = line_vm(&st, None, None);
    let t = vm.next[0].text();
    assert!(t.chars().count() < 60, "{t}");
    assert!(t.ends_with(" · web · cloud · ≥ 1d"), "{t}");
}
