//! Per-frame budgets of the UI view-model at 2000 sessions. `cargo bench -p neil-ui --bench
//! budgets` exits non-zero when one is exceeded (see docs/BENCHMARKS.md).
mod common;
use common::*;
use neil_ui::palette::search;
use neil_ui::view::fleet_rows_for;
use std::time::{Duration, Instant};

fn median(mut f: impl FnMut(), n: usize) -> Duration {
    let mut v: Vec<Duration> = (0..n)
        .map(|_| {
            let t = Instant::now();
            f();
            t.elapsed()
        })
        .collect();
    v.sort();
    v[n / 2]
}

/// The stage Line (redesign PLAN.md task 1.4): built and fitted in every frame case.
fn line(st: &neil_ui::UiState) -> neil_ui::stage::line::LineVm {
    neil_ui::stage::line::fit_line(neil_ui::stage::line::line_vm(st, None, None), 1440.0)
}

fn main() {
    let cfg = cfg();
    let views = fleet(2000);
    let st = state_for(&views, &cfg);
    let items = palette_items(&views);
    let ms = Duration::from_millis;
    let chart = neil_ui::chart::Chart::new(
        "b",
        "bench",
        neil_ui::chart::Kind::Line,
        neil_ui::chart::Axis::Time,
        "",
    )
    .series(
        "s",
        (0..10_000)
            .map(|i| (f64::from(i) * 60.0, f64::from((i * 7919) % 1000)))
            .collect(),
    );
    // The 1 Hz board read's change test on an idle fleet (ages one second older, printed
    // the same): the whole fleet is compared. It formatted two Debug strings (2.9 ms).
    let aged = |d: u64| -> Vec<_> {
        views
            .iter()
            .cloned()
            .map(|mut v| {
                v.facts.age_secs = 3600 + v.facts.age_secs % 60 + d;
                v
            })
            .collect()
    };
    let (read, older) = (aged(0), aged(1));
    let checks = vec![
        (
            "board read change test @2000 (1 Hz)",
            median(
                || {
                    std::hint::black_box(
                        neil_ui::model::same_views(&read, &older)
                            || neil_ui::model::same_shown_views(&read, &older),
                    );
                },
                50,
            ),
            Duration::from_micros(500),
        ),
        // The frame budget (60 fps = 16 ms) minus the GUI toolkit: view-model gets 2 ms.
        (
            "frame view-model (rows+line) @2000",
            median(
                || {
                    std::hint::black_box((fleet_rows_for(&st), line(&st)));
                },
                50,
            ),
            ms(2),
        ),
        (
            "palette search per keystroke @2000",
            median(
                || {
                    std::hint::black_box(search(&items, "refactor mod"));
                },
                30,
            ),
            ms(15),
        ),
        (
            "chart layout 10k points @900px",
            median(
                || {
                    std::hint::black_box(neil_ui::chart::layout(
                        &chart,
                        900.0,
                        160.0,
                        neil_ui::chart::Theme::Dark,
                    ));
                },
                30,
            ),
            ms(2),
        ),
    ];
    // Round-3 rail (docs/design/ui-redesign/round-3.md §5.2): facts in the board read, the
    // shaped rail per frame; 2000 sessions and the "200 sessions, 20 waiting" fleet.
    let mut checks = checks;
    // `reach` (redesign PLAN.md task 4.4): per session, on data change only (not per frame).
    // Half the fleet is watched, so both arms run.
    let mixed: Vec<_> = views
        .iter()
        .cloned()
        .enumerate()
        .map(|(i, mut v)| {
            if i % 2 == 0 {
                v.location = neil_core::Location::Cloud;
                v.cloud_session_id = Some(format!("session_{i:08}"));
                v.facts.state = "cloud_waiting".into();
            }
            v
        })
        .collect();
    let unavailable = vec!["other".to_string()];
    checks.push((
        "reach @2000",
        median(
            || {
                std::hint::black_box(neil_ui::stage::reach::reach_all(&mixed, &unavailable));
            },
            50,
        ),
        Duration::from_micros(300),
    ));
    // The queue (task 4.5): built and ordered on data change only. 2000 sessions, 75 items:
    // 60 sessions that ask or are stuck (half of them watched) and 15 outside items.
    {
        use neil_ui::stage::queue;
        let now = 2_000_000_000i64;
        let fleet: Vec<_> = (mixed.iter().cloned().enumerate())
            .map(|(i, mut v)| {
                v.last_change = now - 60 - (i as i64 * 37) % 90_000;
                let (light, hosted, cloud) = match i {
                    i if i < 40 => (neil_core::Light::Red, "needs_me", "cloud_waiting"),
                    i if i < 60 => (neil_core::Light::Yellow, "stalled", "cloud_failed"),
                    i if i % 5 == 0 => (neil_core::Light::Green, "working", "cloud_running"),
                    _ => (neil_core::Light::Grey, "done", "cloud_done"),
                };
                if i % 5 == 0 && i >= 60 {
                    v.last_change = now - 30;
                }
                v.facts.light = light;
                v.facts.state = if i % 2 == 0 { cloud } else { hosted }.into();
                v.archived = false;
                v.attention.clear();
                v.prs.clear();
                v
            })
            .collect();
        let rail = neil_ui::rail::facts(&fleet, &Default::default(), &Default::default(), now);
        let reach = neil_ui::stage::reach::reach_all(&fleet, &unavailable);
        let extra: Vec<_> = (0..15)
            .map(|i| queue::ExtItem {
                kind: [
                    queue::ItemKind::Pr,
                    queue::ItemKind::Run,
                    queue::ItemKind::Config,
                ][i % 3],
                id: format!("ext-{i}"),
                since: now - 600 * (i as i64 + 1),
                pinned: false,
                profile: "default".into(),
                title: format!("Outside item {i}"),
                repo: "acme/api".into(),
                pr: None,
                why: None,
            })
            .collect();
        let opened = Default::default();
        let input = queue::QueueInput {
            views: &fleet,
            rail: &rail,
            reach: &reach,
            extra: &extra,
            opened: &opened,
            skipped: &[],
            profile: None,
            here_only: false,
            stuck_after: queue::STUCK_AFTER_SECS,
            now,
        };
        let q = queue::build(&input);
        assert_eq!((fleet.len(), q.items.len()), (2000, 75), "{:?}", q.counts);
        checks.push((
            "queue build + order @2000 / 75",
            median(
                || {
                    std::hint::black_box(queue::build(std::hint::black_box(&input)));
                },
                50,
            ),
            Duration::from_micros(500),
        ));
        // PLAN phase 14: the same fleet with every kind in the queue. 60 sessions that
        // ask or are stuck, 6 pull requests, and what `stage::other_items` feeds from its
        // sources: 4 runs, 1 config change and 4 Neil items (a restart, an integration, a
        // limit, sessions to resume). Timed: the feed of a board read (nothing changed)
        // and the build with its order.
        use neil_ui::stage::other_items;
        let mut st = neil_ui::UiState {
            ..Default::default()
        };
        st.hub.data.feed.runs = (0..50)
            .map(|i| neil_ui::updates::RunResult {
                id: format!("run-{i}"),
                workflow: format!("workflow-{}", i % 8),
                status: if i % 8 < 4 { "failed" } else { "ok" }.into(),
                started: now - 900 * (i as i64 + 1),
                ended: Some(now - 900 * (i as i64 + 1) + 60),
                ..Default::default()
            })
            .collect();
        st.stage.told = other_items::Told {
            restart: Some(now - 300),
            config: Some(now - 1200),
            ..Default::default()
        };
        st.integrations = Some(neil_ui::integrations::HubInfo {
            need_you: 1,
            statuses: vec![(
                neil_core::integrations::Id::Slack,
                neil_core::integrations::Status::NeedsSetup,
            )],
            hidden: false,
        });
        st.hub.data.ledger.limits.lines = vec![neil_ui::views::ledger::limits::LimitLine {
            label: "5h".into(),
            pct: Some(100.0),
            ..Default::default()
        }];
        st.resumable = vec![(fleet[0].facts.id.clone(), "Left over".into())];
        st.stage.extra = (0..6)
            .map(|i| queue::ExtItem {
                kind: queue::ItemKind::Pr,
                id: format!("acme/api#{i}"),
                since: now - 600 * (i as i64 + 1),
                pinned: false,
                profile: "default".into(),
                title: format!("Pull request {i}"),
                repo: "acme/api".into(),
                pr: Some(neil_ui::stage::pr_items::PrWhy::Review),
                why: None,
            })
            .collect();
        assert!(other_items::feed(&mut st, now));
        let all = queue::QueueInput {
            extra: &st.stage.extra,
            ..input
        };
        let c = queue::build(&all).counts;
        assert_eq!(
            (c.total, c.neil, c.prs, c.runs, c.config, c.asks + c.stuck),
            (75, 4, 6, 4, 1, 60),
            "{c:?}"
        );
        checks.push((
            "queue build @2000 / 75, all kinds",
            median(
                || {
                    assert!(other_items::fed(std::hint::black_box(&st), now).is_none());
                    std::hint::black_box(queue::build(std::hint::black_box(&all)));
                },
                50,
            ),
            Duration::from_micros(500),
        ));
    }
    // The stage reducer (redesign PLAN.md phase 5): one key-down through
    // `stage::event` on a state of 2000 sessions and a queue of 60 session items, every
    // hosted one showing a question. The slowest of the keys below counts: answer keys,
    // `Esc`, `Down` (a step onto the way back), a stray key (lock) and a layer.
    {
        use neil_ui::stage::{self, queue};
        let now = 2_000_000_000i64;
        let fleet: Vec<_> = (mixed.iter().cloned().enumerate())
            .map(|(i, mut v)| {
                v.last_change = now - 60 - (i as i64 * 37) % 90_000;
                if i < 60 {
                    v.facts.light = neil_core::Light::Red;
                    v.facts.state = if i % 2 == 0 {
                        "cloud_waiting"
                    } else {
                        "needs_me"
                    }
                    .into();
                    v.archived = false;
                }
                v.attention.clear();
                v
            })
            .collect();
        let mut st = state_for(&fleet, &cfg);
        st.rail = std::sync::Arc::new(neil_ui::rail::facts(
            &fleet,
            &Default::default(),
            &Default::default(),
            now,
        ));
        st.attach_unavailable = unavailable.clone();
        queue::refresh(&mut st, &fleet, now);
        assert!(
            st.stage.queue.items.len() >= 30,
            "{:?}",
            st.stage.queue.counts
        );
        let index: std::collections::HashMap<_, _> = (fleet.iter().enumerate())
            .map(|(i, v)| (v.facts.id.clone(), i))
            .collect();
        let hosted = |id: &neil_core::SessionId| {
            (index.get(id)).filter(|i| fleet[**i].facts.state == "needs_me")
        };
        let guard = |id: &neil_core::SessionId| {
            hosted(id).map(|_| neil_runner::PtyGuard {
                session_id: id.clone(),
                pid: 9,
                state: "needs_me".into(),
                generation: 3,
                fingerprint: None,
                issued_at: Instant::now(),
            })
        };
        let has_decision = |id: &neil_core::SessionId| hosted(id).is_some();
        let view = |id: &neil_core::SessionId| index.get(id).map(|i| fleet[*i].clone());
        let screen =
            |id: &neil_core::SessionId| hosted(id).map(|_| "Apply the change? (y/n)\n".to_string());
        let ctx = neil_ui::ReduceCtx {
            cfg: &cfg,
            guard: &guard,
            has_decision: &has_decision,
            view: &view,
            screen: &screen,
            now,
        };
        let mut clock = now * 1000;
        let mut press = |st: &mut neil_ui::UiState, key: &str| {
            let chord = neil_ui::KeyChord::plain(key);
            let typed = (key.chars().count() == 1).then_some(key);
            let ev = stage::Input::Key {
                chord: &chord,
                typed,
                repeat: false,
            };
            clock += 1;
            std::hint::black_box(stage::event(st, ev, &ctx, clock));
        };
        // To the first hosted ask: its answer keys are bound.
        let ask = stage::keys::Scope::Object(stage::keys::ObjectKind::HostedAskYesNo);
        for _ in 0..60 {
            press(&mut st, "down");
            if stage::scope(&st, &ctx) == ask {
                break;
            }
        }
        assert_eq!(stage::scope(&st, &ctx), ask, "a hosted ask is on the stage");
        // PLAN 7.6: the stage frame (Triage, a hosted ask on the stage, 2000 sessions):
        // the line and the pane view-model, as the render fn makes them.
        {
            let frame = || {
                let l = stage::line::fit_line(stage::line::line_vm(&st, None, None), 1440.0);
                let p = stage::pane::screen(&st, &ctx, 1200.0, now);
                std::hint::black_box((l, p));
            };
            assert!(
                stage::pane::screen(&st, &ctx, 1200.0, now).is_some(),
                "the pane draws"
            );
            checks.push((
                "frame view-model, stage Triage @2000",
                median(frame, 50),
                ms(2),
            ));
        }
        // PLAN 15.4: the same frame at 1920 with the third column (up next and the fleet
        // table of 2000 sessions over their repositories).
        {
            let frame = || {
                let l = stage::line::fit_line(stage::line::line_vm(&st, None, None), 1920.0);
                let p = stage::pane::screen(&st, &ctx, 1920.0, now);
                std::hint::black_box((l, p));
            };
            let wide = match stage::pane::screen(&st, &ctx, 1920.0, now) {
                Some(stage::pane::StageScreen::Pane(p)) => p.wide.is_some(),
                _ => false,
            };
            assert!(wide, "the wide Triage has its third column");
            checks.push((
                "frame view-model, stage Triage wide @2000",
                median(frame, 50),
                ms(2),
            ));
        }
        // PLAN phase 13: the frame of a Focus stage with three hosted panes at 1920, as
        // the render fn makes it: the line and one screen per pane. The pane in focus has
        // the live terminal; the two others draw the snapshot the window keeps (§8).
        {
            use stage::{pane, snapshots};
            let asks: Vec<_> = (fleet.iter())
                .filter(|v| v.facts.state == "needs_me")
                .map(|v| v.facts.id.clone())
                .take(3)
                .collect();
            assert_eq!(asks.len(), 3);
            // The stage is put back after the measurement.
            let was = (
                st.win_w,
                st.stage_vm.kind,
                std::mem::take(&mut st.stage_vm.panes),
                st.stage_vm.focus,
            );
            st.win_w = 1920.0;
            st.stage_vm.kind = stage::StageKind::Focus;
            st.stage_vm.panes = (asks.iter())
                .map(|id| {
                    stage::Pane::new(
                        stage::ObjectRef::Session(id.clone()),
                        stage::StageKind::Focus,
                    )
                })
                .collect();
            st.stage_vm.focus = 1;
            let st3 = &st;
            let mut snaps = snapshots::Snaps::default();
            // B50: each snapshot brings the tail of its history, as the window reads it.
            let tail: String = (0..snapshots::TAIL_LINES)
                .map(|i| format!("● Bash cargo test -p api routes::case_{i}"))
                .chain(["Apply the change? (y/n)".to_string()])
                .collect::<Vec<_>>()
                .join("\n");
            for id in snapshots::background_sessions(st3) {
                let term = neil_ui::TermSnap {
                    grid: None,
                    html: "<pre>Apply the change? (y/n)</pre>".into(),
                    text: "Apply the change? (y/n)\n".into(),
                    back: 0,
                    max_back: 0,
                };
                let t = Some(tail.clone());
                snaps.put_with(&id, Some(term), t, snapshots::Gen::Known(1), 0);
            }
            assert_eq!(snaps.len(), 2);
            let src = pane::PaneSrc {
                snaps: Some(&snaps),
                ..Default::default()
            };
            let panes = pane::screens_with(st3, &ctx, &src, 1920.0, now);
            let count = |want_live: bool| {
                (panes.iter())
                    .filter(|p| match &p.screen {
                        pane::StageScreen::Pane(vm) => vm.blocks.iter().any(|b| match b.block {
                            pane::Block::Live(_) => want_live,
                            pane::Block::Snapshot(_) => !want_live,
                            _ => false,
                        }),
                        _ => false,
                    })
                    .count()
            };
            assert_eq!((panes.len(), count(true), count(false)), (3, 1, 2));
            let frame = || {
                let l = stage::line::fit_line(stage::line::line_vm(st3, None, None), 1920.0);
                let p = pane::screens_with(st3, &ctx, &src, 1920.0, now);
                std::hint::black_box((l, p));
            };
            let took = median(frame, 50);
            checks.push(("frame view-model, stage three panes @2000", took, ms(2)));
            (
                st.win_w,
                st.stage_vm.kind,
                st.stage_vm.panes,
                st.stage_vm.focus,
            ) = was;
        }
        // C6: the stage with no item at 1440 over the same 2000 sessions: the card and the
        // frame under it (Moving now is one pass over the facts). Put back after.
        {
            use stage::pane;
            let was = (
                std::mem::take(&mut st.stage_vm.panes),
                std::mem::take(&mut st.stage.queue),
            );
            let blocks = match pane::screen(&st, &ctx, 1440.0, now) {
                Some(pane::StageScreen::Clear(c)) => c.blocks.len(),
                _ => 0,
            };
            assert_eq!(blocks, 3, "the clear frame has its three blocks");
            let frame = || {
                let l = stage::line::fit_line(stage::line::line_vm(&st, None, None), 1440.0);
                let p = pane::screen(&st, &ctx, 1440.0, now);
                std::hint::black_box((l, p));
            };
            checks.push((
                "frame view-model, stage clear @2000",
                median(frame, 50),
                ms(2),
            ));
            (st.stage_vm.panes, st.stage.queue) = was;
        }
        let (mut slowest, mut moved) = (Duration::ZERO, false);
        for k in [
            "y", "esc", "down", "n", "left", "s", "esc", "?", "esc", "enter",
        ] {
            slowest = slowest.max(median(|| press(&mut st, k), 50));
            moved |= !st.stage_vm.back.is_empty();
        }
        assert!(moved, "the keys moved the stage");
        checks.push((
            "stage reduce, one key @2000",
            slowest,
            Duration::from_micros(50),
        ));
        // The strip (PLAN 12.3, stage-spec §8.2): a hosted pane in Focus over the queue
        // of this state, two of its items put off. One case is what a data change
        // costs: `strip::sync`, the strip view-model in terminal focus and the menu's band.
        {
            use stage::strip;
            let quiet = (views.iter().map(|v| &v.facts.id))
                .find(|id| !(st.stage.queue.items.iter()).any(|i| i.key.id == id.as_str()))
                .expect("a session that is no queue item");
            st.stage_vm.kind = stage::StageKind::Focus;
            st.stage_vm.panes = vec![stage::Pane::new(
                stage::ObjectRef::Session(quiet.clone()),
                stage::StageKind::Focus,
            )];
            st.stage_vm.focus = 0;
            st.stage.put_off = (st.stage.queue.items.iter().take(2))
                .map(|i| i.key.clone())
                .collect();
            strip::sync(&mut st, 0);
            let named = st.stage_vm.strip.named.clone();
            assert!(named.is_some(), "the strip names an item");
            let pane = st.stage_vm.panes[0].clone();
            let strip_vm = |st: &neil_ui::UiState, width_px: f32| {
                strip::vm(&strip::Src {
                    st,
                    scope: stage::keys::Scope::Terminal,
                    pane: &pane,
                    work_dir: Some("/home/demo/src/api"),
                    width_px,
                    now,
                    utc_offset: 0,
                    watched: None,
                    queued: false,
                })
            };
            let drawn = strip_vm(&st, 1440.0);
            assert_eq!((drawn.boxed.is_some(), drawn.chips.len()), (true, 2));
            assert!(drawn.text.contains("more"), "{}", drawn.text);
            checks.push((
                "strip vm @2000 (sync + strip x2 + band)",
                median(
                    || {
                        strip::sync(&mut st, 0);
                        // The narrow width takes every step of the drop order.
                        let s = (strip_vm(&st, 1440.0), strip_vm(&st, 420.0));
                        std::hint::black_box((s, strip::band(&st, now)));
                    },
                    200,
                ),
                Duration::from_micros(50),
            ));
            assert_eq!(
                st.stage_vm.strip.named, named,
                "sync writes on a change only"
            );
        }
    }
    // The age clock (task 4.6): one tick, then 2000 age texts re-made, written when changed.
    {
        let mut clock = neil_ui::stage::age::AgeClock::default();
        let mut slots = vec![String::new(); 2000];
        let mut wall = 1_700_000_000i64;
        checks.push((
            "age tick @2000",
            median(
                || {
                    wall += 10;
                    clock.tick(wall);
                    let now = clock.now();
                    for (i, s) in slots.iter_mut().enumerate() {
                        let t = neil_ui::stage::age::age_text(now - (i as i64 * 7) % 5000, now);
                        std::hint::black_box(neil_ui::stage::age::set_if_changed(s, t));
                    }
                },
                50,
            ),
            Duration::from_micros(100),
        ));
    }
    for (n, label) in [(2000, "@2000"), (200, "@200 (20 waiting)")] {
        let mut views = fleet(n);
        if n == 200 {
            // every fifth session waits in `fleet`; keep half of them: 20 waiting
            for (i, v) in views.iter_mut().enumerate() {
                if v.facts.state == "needs_me" && i % 10 != 1 {
                    v.facts.light = neil_core::Light::Green;
                    v.facts.state = "working".into();
                    v.attention.clear();
                }
            }
        }
        let mut st = state_for(&views, &cfg);
        st.rail_px = 800.0;
        let rail = |st: &mut neil_ui::UiState| {
            st.rail = std::sync::Arc::new(neil_ui::rail::facts(
                &views,
                &Default::default(),
                &Default::default(),
                1_000_000,
            ));
        };
        checks.push((
            Box::leak(format!("rail facts (board read) {label}").into_boxed_str()),
            median(|| rail(&mut st), 30),
            ms(2),
        ));
        rail(&mut st);
        if n == 2000 {
            // Inside the frame cases below as well; alone here to see its share.
            checks.push((
                "line view-model @2000",
                median(
                    || {
                        std::hint::black_box(line(&st));
                    },
                    50,
                ),
                Duration::from_micros(300),
            ));
        }
        checks.push((
            Box::leak(format!("frame view-model, round-3 rail {label}").into_boxed_str()),
            median(
                || {
                    std::hint::black_box((fleet_rows_for(&st), line(&st)));
                },
                50,
            ),
            ms(2),
        ));
        // Relevance rail (docs/design/sidebar-relevance.md): ACTIVE on top, groups closed.
        st.relevance = Some(neil_ui::rail::Relevance::default());
        checks.push((
            Box::leak(format!("frame view-model, relevance rail {label}").into_boxed_str()),
            median(
                || {
                    std::hint::black_box((fleet_rows_for(&st), line(&st)));
                },
                50,
            ),
            ms(2),
        ));
        // Status mode: flat status groups, closed.
        st.group_by = neil_ui::rail::GroupBy::Status;
        checks.push((
            Box::leak(format!("frame view-model, status rail {label}").into_boxed_str()),
            median(
                || {
                    std::hint::black_box((fleet_rows_for(&st), line(&st)));
                },
                50,
            ),
            ms(2),
        ));
        st.group_by = neil_ui::rail::GroupBy::Repo;
        st.relevance = None;
    }
    // The lens (PLAN 10.5, stage-spec §9.3): `lens_window` alone, and a frame whose pane is
    // the Sessions lens, 2 and 1 columns of 40 lines with a peek, cached rows (a key, then
    // `lens_vm`; at 2 columns also with the loaded detail and Changed of the peek). Own cases: the frame budget is 2 ms for the model of the pane.
    {
        use neil_ui::stage::{Input, LensId, event, lens};
        let lines: Vec<u8> = (0..2000)
            .map(|i| if i % 50 == 0 { 0x80 } else { 1 + (i % 2) as u8 })
            .collect();
        checks.push((
            "lens_window @2000",
            median(
                || {
                    std::hint::black_box(neil_ui::view::lens_window(&lines, 700, 40 * 24, 4));
                },
                200,
            ),
            Duration::from_micros(300),
        ));
        let view = |id: &neil_core::SessionId| views.iter().find(|v| &v.facts.id == id).cloned();
        let screen = |_: &neil_core::SessionId| Some("Compiling demo\nworking\n".to_string());
        let ctx = neil_ui::ReduceCtx {
            cfg: &cfg,
            guard: &|_| None,
            has_decision: &|_| false,
            view: &view,
            screen: &screen,
            now: 0,
        };
        let mut st = state_for(&views, &cfg);
        st.rail = std::sync::Arc::new(neil_ui::rail::facts(
            &views,
            &Default::default(),
            &Default::default(),
            1_000_000,
        ));
        for k in ["alt+s", "j"] {
            let c: neil_ui::KeyChord = k.parse().unwrap();
            let typed = (c.key.len() == 1 && !c.alt).then(|| c.key.clone());
            event(
                &mut st,
                Input::Key {
                    chord: &c,
                    typed: typed.as_deref(),
                    repeat: false,
                },
                &ctx,
                0,
            );
        }
        // The row pass of the Sessions lens (PLAN 10b.11, §9.3 "Cost"): made on a data,
        // filter, sort, layout, fold or page change only. The key table is kept; its
        // keys are made when a title changes.
        lens::refresh(&mut st);
        checks.push((
            "lens_rows @2000",
            median(
                || {
                    std::hint::black_box(lens::rebuilt(&st, LensId::Sessions));
                },
                200,
            ),
            ms(1),
        ));
        // The same with no fold: every session is sorted into its group (the largest sort).
        let kept = st.rail.clone();
        let mut open = (*kept).clone();
        for f in open.values_mut() {
            (f.last_change, f.seen, f.discovered) = (st.rail_now.max(1), None, false);
        }
        st.rail = std::sync::Arc::new(open);
        lens::refresh(&mut st);
        checks.push((
            "lens_rows @2000, no fold",
            median(
                || {
                    std::hint::black_box(lens::rebuilt(&st, LensId::Sessions));
                },
                200,
            ),
            ms(1),
        ));
        st.rail = kept;
        lens::refresh(&mut st);
        let titles: Vec<String> = (views.iter().enumerate())
            .map(|(i, v)| format!("{} ({})", v.title, i % 40))
            .collect();
        checks.push((
            "title_key x2000",
            median(
                || {
                    for t in &titles {
                        std::hint::black_box(neil_ui::stage::title_key::title_key(t));
                    }
                },
                200,
            ),
            Duration::from_micros(200),
        ));
        for cols in [2usize, 1] {
            lens::set_page(
                &mut st,
                LensId::Sessions,
                40 * neil_ui::view::LENS_LINE_PX,
                cols,
            );
            lens::refresh(&mut st);
            std::hint::black_box(lens::built(&st, LensId::Sessions));
            let vm = lens::lens_vm(&st, LensId::Sessions, &ctx, 0, false);
            assert!(
                vm.peek.is_some()
                    && vm.columns.len() == cols
                    && vm.columns.iter().map(Vec::len).sum::<usize>() >= cols * 30,
                "{} rows",
                vm.columns.iter().map(Vec::len).sum::<usize>()
            );
            checks.push((
                Box::leak(
                    format!("frame view-model, lens {cols} columns + peek @2000").into_boxed_str(),
                ),
                median(
                    || {
                        std::hint::black_box((
                            lens::lens_vm(&st, LensId::Sessions, &ctx, 0, false),
                            line(&st),
                        ));
                    },
                    50,
                ),
                ms(2),
            ));
            if cols == 2 {
                // The peek with what the window loaded off the thread (PLAN 10b.9): the
                // detail and Changed of the selected session.
                let detail = neil_ui::model::SessionDetail::default();
                let lists = neil_ui::brief::Lists {
                    commits: (0..3)
                        .map(|i| {
                            (
                                "3m".into(),
                                format!("Move routes {i}"),
                                format!("a41f9c{i}"),
                            )
                        })
                        .collect(),
                    ahead: Some(4),
                    files: (0..3)
                        .map(|i| (format!("src/router/f{i}.rs"), 148, 6))
                        .collect(),
                    files_total: Some(4),
                    ..neil_ui::brief::Lists::default()
                };
                let src = neil_ui::stage::peek::PeekSrc {
                    detail: Some(&detail),
                    lists: Some(&lists),
                    checks_error: None,
                };
                checks.push((
                    "frame view-model, lens 2 columns + loaded peek @2000",
                    median(
                        || {
                            std::hint::black_box((
                                lens::lens_vm_with(&st, LensId::Sessions, &ctx, 0, false, &src),
                                line(&st),
                            ));
                        },
                        50,
                    ),
                    ms(2),
                ));
                // A watched peek (PLAN 11.5): the state block, 32 rows of Activity and the
                // source ages of the selected watched session, with a detail of 200 events.
                let view_w =
                    |id: &neil_core::SessionId| mixed.iter().find(|v| &v.facts.id == id).cloned();
                let ctx_w = neil_ui::ReduceCtx {
                    cfg: &cfg,
                    guard: &|_| None,
                    has_decision: &|_| false,
                    view: &view_w,
                    screen: &screen,
                    now: 0,
                };
                let mut st_w = state_for(&mixed, &cfg);
                st_w.rail = std::sync::Arc::new(neil_ui::rail::facts(
                    &mixed,
                    &Default::default(),
                    &Default::default(),
                    1_000_000,
                ));
                for k in ["alt+s", "j"] {
                    let c: neil_ui::KeyChord = k.parse().unwrap();
                    let typed = (c.key.len() == 1 && !c.alt).then(|| c.key.clone());
                    event(
                        &mut st_w,
                        Input::Key {
                            chord: &c,
                            typed: typed.as_deref(),
                            repeat: false,
                        },
                        &ctx_w,
                        0,
                    );
                }
                lens::set_page(
                    &mut st_w,
                    LensId::Sessions,
                    40 * neil_ui::view::LENS_LINE_PX,
                    2,
                );
                lens::refresh(&mut st_w);
                let on_page = lens::lens_vm(&st_w, LensId::Sessions, &ctx_w, 0, false);
                let watched = (on_page.columns.iter().flatten())
                    .filter_map(|r| r.id.clone())
                    .find(|id| {
                        matches!(id, neil_ui::stage::lens::RowId::Object(
                            neil_ui::stage::ObjectRef::Session(s)
                        ) if mixed.iter().any(|v| &v.facts.id == s && v.cloud_session_id.is_some()))
                    })
                    .expect("a watched row on the page");
                let neil_ui::stage::lens::RowId::Object(neil_ui::stage::ObjectRef::Session(sid)) =
                    &watched
                else {
                    unreachable!()
                };
                (st_w.stage_vm.lenses.iter_mut())
                    .find(|l| l.0 == LensId::Sessions)
                    .expect("the Sessions lens state")
                    .1
                    .selected = Some(watched.clone());
                let event = |i: i64| neil_core::Event {
                    id: i,
                    session_id: sid.clone(),
                    ts: time::OffsetDateTime::from_unix_timestamp(1_000_000 - 3000 + i * 10)
                        .unwrap(),
                    kind: "pr.checks_failed".into(),
                    data: serde_json::json!({"number": 489, "check": format!("check {}", i / 3)}),
                };
                let detail = neil_ui::model::SessionDetail {
                    events: (0..200).map(event).collect(),
                    ..Default::default()
                };
                let src = neil_ui::stage::peek::PeekSrc {
                    detail: Some(&detail),
                    lists: None,
                    checks_error: None,
                };
                let w = lens::lens_vm_with(&st_w, LensId::Sessions, &ctx_w, 1_000_000, false, &src);
                let p = w.peek.as_ref().expect("a peek");
                assert!(
                    p.state_block.is_some()
                        && p.activity.as_ref().is_some_and(|a| !a.rows.is_empty())
                );
                checks.push((
                    "frame view-model, lens 2 columns + watched peek @2000",
                    median(
                        || {
                            std::hint::black_box((
                                lens::lens_vm_with(
                                    &st_w,
                                    LensId::Sessions,
                                    &ctx_w,
                                    1_000_000,
                                    false,
                                    &src,
                                ),
                                line(&st_w),
                            ));
                        },
                        50,
                    ),
                    ms(2),
                ));
            }
        }
        // The Queue lens (PLAN 11.1, §9.2): the row pass over the queue with its sort, and
        // the frame's model of a pane that shows it with Handled and a peek.
        st.stage.queue = std::sync::Arc::new(neil_ui::stage::queue::of(&st, &views, 1_000_000));
        st.stage_vm.handled = (0..20)
            .map(|i| neil_ui::stage::HandledAct {
                key: neil_ui::stage::queue::ItemKey::new(
                    neil_ui::stage::queue::ItemKind::Ask,
                    views[i].facts.id.as_str(),
                ),
                act: neil_ui::stage::ActKind::Snoozed,
                at: 999_000 - i as i64,
            })
            .collect();
        lens::set_page(&mut st, LensId::Queue, 40 * neil_ui::view::LENS_LINE_PX, 2);
        lens::refresh(&mut st);
        let queue_vm = lens::lens_vm(&st, LensId::Queue, &ctx, 0, false);
        eprintln!(
            "queue items {}, page rows {}",
            st.stage.queue.items.len(),
            queue_vm.columns.iter().map(Vec::len).sum::<usize>()
        );
        checks.push((
            "queue_lens_rows",
            median(
                || {
                    std::hint::black_box(lens::rebuilt(&st, LensId::Queue));
                },
                200,
            ),
            ms(1),
        ));
        checks.push((
            "frame view-model, queue lens + peek",
            median(
                || {
                    std::hint::black_box((
                        lens::lens_vm(&st, LensId::Queue, &ctx, 0, false),
                        line(&st),
                    ));
                },
                50,
            ),
            ms(2),
        ));
    }
    // Activity (PLAN 8.1, stage-spec §7.2): one window of 500 events with its head, as a
    // `PgDn` makes it. The rows are built on data change, not here.
    {
        use neil_ui::stage::{activity, reach::SourceAsOf};
        let now = 1_700_000_000i64;
        let events: Vec<neil_core::Event> = (0..500i64)
            .map(|i| neil_core::Event {
                id: i,
                session_id: "s1".parse().unwrap(),
                ts: time::OffsetDateTime::from_unix_timestamp(now - 50_000 + i * 60).unwrap(),
                kind: ["session.cloud_status", "pr.pushed", "pr.commented"][i as usize % 3].into(),
                data: serde_json::json!({
                    "state": if i % 2 == 0 { "cloud_busy" } else { "cloud_waiting" },
                    "number": 482, "head_sha": "a3f91c2d00aa", "new": 2,
                }),
            })
            .collect();
        let rows = activity::rows(&activity::ActivitySrc {
            events: &events,
            commits: &[],
            state: "cloud_waiting",
            cloud_checked: None,
            hand_off: None,
            first_seen: None,
            now,
            linked: true,
        });
        assert_eq!(rows.len(), 500);
        let as_of = SourceAsOf {
            cloud: Some(now - 12),
            github: Some(now - 41),
        };
        let window = |off: usize| {
            activity::activity_vm(&rows, off, 16, as_of, now, activity::Archived::No, None)
        };
        let vm = window(240);
        assert!(
            vm.rows.len() == 16 && vm.head == "cloud 12s ago · github 41s ago",
            "{} rows, head {:?}",
            vm.rows.len(),
            vm.head
        );
        let mut off = 0;
        checks.push((
            "activity window @500 events",
            median(
                || {
                    off = activity::page_down(off, 16, rows.len());
                    std::hint::black_box(window(off));
                },
                200,
            ),
            Duration::from_micros(100),
        ));
    }
    let mut bad = false;
    for (name, got, budget) in checks {
        let ok = got <= budget;
        bad |= !ok;
        println!(
            "{} {name}: {got:?} (budget {budget:?})",
            if ok { "ok  " } else { "FAIL" }
        );
    }
    if bad {
        std::process::exit(1);
    }
}
