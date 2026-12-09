//! PLAN 16.2: the stage when room is short (stage-spec §4.1 width classes, §4.2 measures,
//! §4.4 block priority, §5 the Line's drop order, §16 zoom 80 to 200 %). View-model only: a
//! logical window width is the window width over the zoom, so a 1440 px window at 200 % is
//! 720 and compact. Watched panes at shrinking heights are in the unit tests of
//! `cloud_pane` and `watch_pane` (they need the detail fixture of those modules).
#[path = "support/stage_fixture.rs"]
mod stage_fixture;

use neil_core::{
    SessionId,
    config::{Config, load_str},
};
use neil_runner::PtyGuard;
use neil_ui::{
    ReduceCtx, UiState,
    brief::Lists,
    stage::{
        self, ObjectRef,
        fit::{StageClass, stage_fit},
        line::{Drop, fit_for, fit_line, line_of, line_px},
        pane::{
            Block, ChipRole, PaneSrc, PaneVm, SHORT_PANE_CHIPS, SHORT_PANE_PX, StageScreen,
            TERMINAL_LINES, TERMINAL_LINES_MIN, TERMINAL_LINES_SHORT, block_px, body_px,
            screens_with,
        },
    },
};
use stage_fixture::*;
use std::{collections::BTreeMap, time::Instant};

/// The window widths of §4.1 and what a 200 % zoom makes of them.
const WIDTHS: [f32; 4] = [760.0, 1024.0, 1440.0, 1920.0];
const HEIGHTS: [f32; 10] = [
    1080.0, 900.0, 760.0, 650.0, 560.0, 500.0, 450.0, 400.0, 350.0, 300.0,
];

struct H {
    fx: Fixture,
    cfg: Config,
    index: BTreeMap<SessionId, usize>,
    lists: Lists,
}

impl H {
    fn new() -> H {
        let fx = fixture_f();
        let index = (fx.views.iter().enumerate())
            .map(|(i, v)| (v.facts.id.clone(), i))
            .collect();
        let lists = Lists {
            recap: (0..4).map(|i| format!("recap line {i}")).collect(),
            files: (0..6).map(|i| (format!("src/f{i}.rs"), 10, 2)).collect(),
            files_total: Some(6),
            ..Default::default()
        };
        H {
            cfg: load_str(include_str!("../../../examples/neil.toml")).unwrap(),
            index,
            fx,
            lists,
        }
    }

    fn with<R>(&mut self, f: impl FnOnce(&mut UiState, &ReduceCtx) -> R) -> R {
        let H { fx, cfg, index, .. } = self;
        let Fixture {
            views,
            meta,
            state,
            now,
            ..
        } = &mut *fx;
        let hosted = |id: &SessionId| index.get(id).filter(|i| !meta[**i].watched).copied();
        let guard = |id: &SessionId| {
            hosted(id).map(|i| PtyGuard {
                session_id: id.clone(),
                pid: 9,
                state: views[i].facts.state.clone(),
                generation: 3,
                fingerprint: None,
                issued_at: Instant::now(),
            })
        };
        let has_decision = |id: &SessionId| {
            index
                .get(id)
                .is_some_and(|i| views[*i].facts.state == "needs_me")
        };
        let view = |id: &SessionId| index.get(id).map(|i| views[*i].clone());
        // A long screen: forty lines of output, then the question.
        let screen = |id: &SessionId| {
            hosted(id).map(|i| {
                let mut s: String = (0..40).map(|n| format!("output line {n}\n")).collect();
                match &meta[i].ask {
                    Some(a) => s.push_str(&format!("{} (y/n)\n", a.question)),
                    None => s.push_str("working\n"),
                }
                s
            })
        };
        let ctx = ReduceCtx {
            cfg,
            guard: &guard,
            has_decision: &has_decision,
            view: &view,
            screen: &screen,
            now: *now,
        };
        f(state, &ctx)
    }

    /// The hosted ask of the fixture that is first in the queue, on the stage alone.
    fn hosted_ask(&mut self) {
        self.with(|st, _| stage::start(st));
        let key = (self.fx.state.stage.queue.items.iter())
            .find(|i| {
                i.here
                    && i.ask.is_some()
                    && !i.watched
                    && matches!(i.kind, stage::queue::ItemKind::Ask)
            })
            .map(|i| i.key.clone())
            .expect("a hosted ask");
        let o = ObjectRef::of_item(&key).unwrap();
        self.with(|st, _| stage::open(st, o));
    }

    /// The pane in focus, as the window at `w` x `h` logical px makes it.
    fn pane(&mut self, w: f32, h: f32) -> PaneVm {
        self.fx.state.win_w = w;
        self.fx.state.win_h = h;
        let now = self.fx.now;
        let lists = self.lists.clone();
        let src = PaneSrc {
            lists: Some(&lists),
            ..Default::default()
        };
        let screens = self.with(|st, ctx| screens_with(st, ctx, &src, w, now));
        match screens.into_iter().find(|p| p.focused).map(|p| p.screen) {
            Some(StageScreen::Pane(vm)) => *vm,
            other => panic!("no pane at {w} x {h}: {other:?}"),
        }
    }
}

/// The names of the blocks of the pane, in order.
fn names(vm: &PaneVm) -> Vec<&'static str> {
    (vm.blocks.iter())
        .map(|b| match &b.block {
            Block::Decision(_) => "card",
            Block::Terminal(_) => "terminal",
            Block::Facts { .. } => "facts",
            Block::Recap(_) => "recap",
            Block::Changed { .. } => "changed",
            Block::UpNext(_) => "upnext",
            _ => "other",
        })
        .collect()
}

fn term_lines(vm: &PaneVm) -> Option<usize> {
    vm.blocks.iter().find_map(|b| match &b.block {
        Block::Terminal(l) => Some(l.len()),
        _ => None,
    })
}

/// The compact classes: every width under 900, at the heights of a window and of a zoom.
const COMPACT_WIDTHS: [f32; 5] = [380.0, 480.0, 600.0, 720.0, 899.0];

// ---------------------------------------------------------------------------------------
// §4.1: zoom 200 % is the logical width over two
// ---------------------------------------------------------------------------------------

#[test]
fn zoom_200_percent_of_every_window_is_the_class_of_half_its_width() {
    for (w, class) in [
        (760.0, StageClass::Compact),
        (1024.0, StageClass::Compact),
        (1440.0, StageClass::Compact),
        (1920.0, StageClass::Narrow),
    ] {
        assert_eq!(StageClass::of(w / 2.0), class, "{w} at 200 %");
        assert_eq!(stage_fit(w / 2.0).class, class, "{w} at 200 %");
    }
    // 1440 x 900 at 200 % is 720 x 450: compact, one pane, no right column, no peek.
    let f = stage_fit(720.0);
    assert_eq!((f.panes_max, f.right_col, f.peek), (1, None, false));
}

// ---------------------------------------------------------------------------------------
// §4.4: Triage, hosted, compact
// ---------------------------------------------------------------------------------------

/// The order is card, terminal lines, facts row, recap, Changed, Up next; at every height the
/// blocks kept are a prefix of that order (a block never shows while an earlier one is gone),
/// the terminal keeps 5 to 12 lines, Facts at most three rows.
#[test]
fn hosted_compact_blocks_keep_the_order_and_the_minimums_at_every_height() {
    let order = ["card", "terminal", "facts", "recap", "changed", "upnext"];
    for w in COMPACT_WIDTHS {
        let mut h = H::new();
        h.hosted_ask();
        let mut prev: Option<(usize, usize)> = None;
        for ht in HEIGHTS {
            let vm = h.pane(w, ht);
            assert!(vm.compact && !vm.short || w < SHORT_PANE_PX, "{w} x {ht}");
            let n = names(&vm);
            // The short pane puts three lines first, then the card (§4.4).
            let (a, b) = if w < SHORT_PANE_PX {
                ("terminal", "card")
            } else {
                ("card", "terminal")
            };
            assert_eq!((n[0], n[1]), (a, b), "{w} x {ht}: {n:?}");
            let mut n = n;
            n.swap(0, if w < SHORT_PANE_PX { 1 } else { 0 });
            // A subsequence of the table, with no gap: a prefix.
            let kept: Vec<_> = order.iter().filter(|o| n.contains(o)).copied().collect();
            assert_eq!(n, kept, "{w} x {ht}: order");
            assert_eq!(
                kept,
                order[..kept.len()],
                "{w} x {ht}: a later block shows over a gone one"
            );
            let lines = term_lines(&vm).unwrap();
            if w < SHORT_PANE_PX {
                assert_eq!(lines, TERMINAL_LINES_SHORT, "{w} x {ht}");
            } else {
                assert!(
                    (TERMINAL_LINES_MIN..=TERMINAL_LINES).contains(&lines),
                    "{w} x {ht}: {lines} lines"
                );
            }
            for b in &vm.blocks {
                if let Block::Facts { rows, .. } = &b.block {
                    assert!(rows.len() <= 3, "{w} x {ht}: {} facts", rows.len());
                }
            }
            // Shrinking the height only takes: fewer blocks and fewer lines.
            if let Some((pn, pl)) = prev {
                assert!(kept.len() <= pn, "{w} x {ht}: a block came back");
                assert!(lines <= pl, "{w} x {ht}: the terminal grew");
            }
            prev = Some((kept.len(), lines));
            // What yielded is named: behind `]`.
            assert_eq!(
                vm.behind.is_empty(),
                kept.len() == order.len() || vm.blocks.is_empty(),
                "{w} x {ht}: behind {:?}, shown {n:?}",
                vm.behind
            );
        }
    }
}

/// Everything that is drawn fits the body, unless the card and the least terminal alone are
/// more than it (they never yield).
#[test]
fn hosted_compact_blocks_fit_the_height() {
    for w in [600.0, 720.0, 899.0] {
        let mut h = H::new();
        h.hosted_ask();
        for ht in HEIGHTS {
            let vm = h.pane(w, ht);
            let used: f32 = vm.blocks.iter().map(|b| block_px(&b.block)).sum();
            let floor: f32 = (vm.blocks.iter().take(2)).map(|b| block_px(&b.block)).sum();
            let room = body_px(ht, false);
            if floor <= room {
                assert!(
                    used <= room,
                    "{w} x {ht}: {used} px in {room}: {:?}",
                    names(&vm)
                );
            } else {
                assert_eq!(vm.blocks.len(), 2, "{w} x {ht}: only card and terminal");
                assert_eq!(term_lines(&vm), Some(TERMINAL_LINES_MIN), "{w} x {ht}");
            }
        }
    }
}

/// A tall window shows all of it and nothing is behind `]`; zoomed to 200 % (a 450 px high
/// window) the card and the terminal keep their room and the rest is behind.
#[test]
fn hosted_compact_at_zoom_200_keeps_the_card_and_the_terminal() {
    let mut h = H::new();
    h.hosted_ask();
    let tall = h.pane(720.0, 1600.0);
    assert!(tall.behind.is_empty(), "{:?}", tall.behind);
    assert_eq!(term_lines(&tall), Some(TERMINAL_LINES));
    let z = h.pane(720.0, 450.0);
    assert_eq!(&names(&z)[..2], ["card", "terminal"]);
    assert!(!z.behind.is_empty(), "something is behind `]`");
    assert!(term_lines(&z).unwrap() >= TERMINAL_LINES_MIN);
}

/// What moved behind `]` is paged by `]`: with Facts out of the page, `]` shows them.
#[test]
fn what_yielded_is_reached_by_the_pager_key() {
    let mut h = H::new();
    h.hosted_ask();
    let vm = h.pane(720.0, 450.0);
    assert!(vm.behind.contains(&"facts"), "{:?}", vm.behind);
    // `]` is a key of the hosted session: a chip of the row, or in the `.` list when the
    // row has no room for it.
    let on_row = vm.actions.chips.iter().any(|c| c.action == "facts_next");
    assert!(on_row || vm.actions.dropped > 0, "no way to `]`");
    // Page 1: the facts, in the place of the lines; the card stays.
    h.with(|st, _| st.stage_vm.panes[0].facts_page = 1);
    let p1 = h.pane(720.0, 450.0);
    let n = names(&p1);
    assert_eq!(n[0], "card");
    assert!(n.contains(&"facts") && !n.contains(&"terminal"), "{n:?}");
}

// ---------------------------------------------------------------------------------------
// §4.4: the short pane (under 560 px) and the action row
// ---------------------------------------------------------------------------------------

#[test]
fn the_short_pane_has_three_lines_then_the_card_and_five_chips() {
    for w in [380.0, 480.0, 559.0] {
        let mut h = H::new();
        h.hosted_ask();
        let vm = h.pane(w, 700.0);
        assert!(vm.short, "{w}");
        assert_eq!(&names(&vm)[..2], ["terminal", "card"], "{w}");
        assert_eq!(term_lines(&vm), Some(TERMINAL_LINES_SHORT), "{w}");
        let acts = vm
            .actions
            .chips
            .iter()
            .filter(|c| c.role == ChipRole::Act)
            .count();
        assert!(acts <= SHORT_PANE_CHIPS, "{w}: {acts} chips");
        let dot = (vm
            .actions
            .chips
            .iter()
            .find(|c| c.role == ChipRole::AllActions))
        .unwrap();
        if vm.actions.dropped > 0 {
            assert_eq!(
                dot.label,
                format!("all actions (+{})", vm.actions.dropped),
                "{w}"
            );
        }
        assert!(vm.actions.chips.iter().any(|c| c.role == ChipRole::Menu));
    }
}

/// Chips go whole from the end of the rank order; the labels stay; `.` and `,` stay; the
/// row is as wide as the pane unless only `.` and `,` are left.
#[test]
fn the_action_row_drops_chips_whole_at_every_width() {
    let mut h = H::new();
    h.hosted_ask();
    let full = h.pane(3000.0, 900.0).actions;
    let all: Vec<_> = (full.chips.iter().filter(|c| c.role == ChipRole::Act))
        .map(|c| (c.cap.clone(), c.label.clone()))
        .collect();
    assert!(all.len() >= 4, "{all:?}");
    for w in COMPACT_WIDTHS.into_iter().chain(WIDTHS) {
        let row = h.pane(w, 900.0).actions;
        let acts: Vec<_> = (row.chips.iter().filter(|c| c.role == ChipRole::Act))
            .map(|c| (c.cap.clone(), c.label.clone()))
            .collect();
        assert_eq!(acts, all[..acts.len()], "{w}: a prefix, labels whole");
        assert_eq!(acts.len() + row.dropped, all.len(), "{w}");
        let dot = (row.chips.iter().find(|c| c.role == ChipRole::AllActions)).expect("`.`");
        assert!(
            row.chips.iter().any(|c| c.role == ChipRole::Menu),
            "`,` stays"
        );
        assert_eq!(
            dot.label.contains("(+"),
            row.dropped > 0,
            "{w}: {} dropped, `{}`",
            row.dropped,
            dot.label
        );
        if row.dropped > 0 {
            assert!(
                dot.label.ends_with(&format!("(+{})", row.dropped)),
                "{}",
                dot.label
            );
        }
        if w < SHORT_PANE_PX {
            assert!(acts.len() <= SHORT_PANE_CHIPS, "{w}");
        }
        let px = stage::pane::row_px(&row.chips);
        assert!(px <= w || acts.is_empty(), "{w}: the row is {px} px");
    }
}

// ---------------------------------------------------------------------------------------
// §5: the Line
// ---------------------------------------------------------------------------------------

/// The segments the Line has at a width, as the drop that took the last one.
fn applied(vm: &stage::line::LineVm, start: &stage::line::LineVm) -> usize {
    let mut v = start.clone();
    for (i, d) in Drop::ORDER.iter().enumerate() {
        if &v == vm {
            return i;
        }
        d.apply(&mut v);
    }
    Drop::ORDER.len()
}

/// At 760, 1024, 1440, 1920 and at half of each (zoom 200 %) the drop order is §5's: the
/// Line is the wide Line less the first n drops of the order, n never falls as the width
/// shrinks, and the text is not wider than the Line unless only what is never dropped is
/// left.
#[test]
fn the_line_drops_in_the_order_of_the_spec_at_every_width_and_zoom() {
    let mut h = H::new();
    h.with(|st, _| stage::start(st));
    h.fx.state.stage_clock = h.fx.now;
    let st = &h.fx.state;
    let full = line_of(st);
    let mut widths: Vec<f32> = WIDTHS.iter().flat_map(|w| [*w, w / 2.0]).collect();
    widths.sort_by(f32::total_cmp);
    let mut last: Option<usize> = None;
    for w in widths.into_iter().rev() {
        let class = StageClass::of(w);
        let got = fit_line(full.clone(), w);
        // The Line the class starts from, then the drops.
        let start = fit_for(full.clone(), f32::MAX, class);
        let n = applied(&got, &start);
        let mut want = start.clone();
        for d in &Drop::ORDER[..n] {
            d.apply(&mut want);
        }
        // Under 700 px the boxed kinds are `+12` alone.
        let mut got_cmp = got.clone();
        if let Some(m) = got_cmp.more_kinds.as_mut() {
            m.short = false;
        }
        let mut want_cmp = want.clone();
        if let Some(m) = want_cmp.more_kinds.as_mut() {
            m.short = false;
        }
        assert_eq!(
            got_cmp, want_cmp,
            "{w}: the Line is the first {n} drops of the order"
        );
        if let Some(l) = last {
            assert!(n >= l, "{w}: a drop came back ({n} < {l})");
        }
        last = Some(n);
        // Never wider than the Line, unless every drop is spent.
        if line_px(&got) > w {
            assert_eq!(
                n,
                Drop::ORDER.len(),
                "{w}: {} px with a drop left",
                line_px(&got)
            );
        }
        // What is never dropped is there.
        assert_eq!(got.mode, full.mode);
        assert_eq!(got.total, full.total);
        assert_eq!(got.oldest, full.oldest);
        for k in [stage::queue::ItemKind::Ask, stage::queue::ItemKind::Stuck] {
            assert!(got.kinds.iter().any(|s| s.kind == k), "{w}: {k:?}");
        }
    }
}

/// The first drops of §5 happen in this order at the widths of the Line: the repo of `next`,
/// the extra `next` entries, profiles, the count words, usage 7d, the fleet, `next`, usage,
/// the boxed kinds.
#[test]
fn the_drop_order_is_the_one_of_section_5() {
    use Drop::*;
    assert_eq!(
        Drop::ORDER,
        [
            NextRepo, NextExtra, Profiles, Usage7d, Fleet, Next, Usage, BoxedKinds, CountWords
        ]
    );
}

/// In a compact window (any zoom of any window) the Line has no `next` repo and no peek of
/// text it cannot hold: the estimate fits 760 and 380 for the common fixtures.
#[test]
fn the_line_of_the_fixture_fits_when_the_core_fits() {
    let mut h = H::new();
    h.with(|st, _| stage::start(st));
    let full = line_of(&h.fx.state);
    for w in [380.0, 512.0, 720.0, 760.0, 960.0, 1024.0, 1440.0, 1920.0] {
        let got = fit_line(full.clone(), w);
        let core = fit_line(full.clone(), 0.0);
        assert!(
            line_px(&got) <= w || got == core,
            "{w}: {} px and a drop left",
            line_px(&got)
        );
    }
}

// ---------------------------------------------------------------------------------------
// §4.4 row 1: Triage, hosted, right column
// ---------------------------------------------------------------------------------------

/// The right column (card · Facts · Changed · Up next) fits the body: Facts goes from six
/// rows to three, then Changed and Up next yield whole and are named in `behind`; the
/// order is kept and Facts keeps three rows.
#[test]
fn the_right_column_of_hosted_triage_fits_the_height() {
    let order = ["card", "facts", "changed", "upnext"];
    for w in [900.0, 1024.0, 1100.0, 1440.0] {
        let mut h = H::new();
        h.hosted_ask();
        let mut prev = order.len();
        for ht in [1200.0, 900.0, 768.0, 700.0, 640.0, 560.0, 480.0, 400.0] {
            let vm = h.pane(w, ht);
            assert!(!vm.compact, "{w} x {ht}");
            let right: Vec<&Block> = (vm.blocks.iter())
                .filter(|b| b.col == stage::pane::Col::Right)
                .map(|b| &b.block)
                .collect();
            let n: Vec<&str> = (right.iter())
                .map(|b| match b {
                    Block::Decision(_) => "card",
                    Block::Facts { .. } => "facts",
                    Block::Changed { .. } => "changed",
                    Block::UpNext(_) => "upnext",
                    _ => "other",
                })
                .filter(|n| *n != "other")
                .collect();
            // Changed sits beside the recap at 1440 and is not in the column.
            let want: Vec<&str> = (order.iter().copied()).filter(|o| n.contains(o)).collect();
            assert_eq!(n, want, "{w} x {ht}: order");
            assert!(n[..2.min(n.len())] == order[..2.min(n.len())]);
            assert!(n.len() <= prev, "{w} x {ht}: a block came back");
            prev = n.len();
            for b in &right {
                if let Block::Facts { rows, .. } = b {
                    assert!(
                        (3..=6).contains(&rows.len()),
                        "{w} x {ht}: {} rows",
                        rows.len()
                    );
                }
            }
            let used: f32 = right.iter().map(|b| block_px(b)).sum();
            let body = body_px(ht, false);
            let floor: f32 = (right.iter().take(2)).map(|b| block_px(b)).sum();
            if floor <= body {
                assert!(used <= body, "{w} x {ht}: {used} px in {body}: {n:?}");
            }
            // At 1440 Changed is beside the recap, not in this column.
            if w < 1100.0 && n.len() < order.len() {
                assert!(!vm.behind.is_empty(), "{w} x {ht}: {n:?}");
            }
            assert!(
                !vm.behind.contains(&"changed") || !n.contains(&"changed"),
                "{w} x {ht}: named behind and shown"
            );
        }
    }
}
