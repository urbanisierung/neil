//! Iteration 5 polish: footer fitting, zoom as one scale, inspector paging, contrast.
mod common;
use common::*;
use neil_board::{BoardFilter, SessionView};
use neil_core::Light;
use neil_runner::PtyGuard;
use neil_ui::{
    Action::*,
    hints::{badge_px, fit_hints, footer_px},
    keymap::INSP_PAGE,
    paging,
    view::*,
    zoom::{self, Zoom},
    *,
};
use std::time::Instant;

fn guard(id: &neil_core::SessionId) -> Option<PtyGuard> {
    Some(PtyGuard {
        session_id: id.clone(),
        pid: 9,
        state: "working".into(),
        generation: 3,
        fingerprint: None,
        issued_at: Instant::now(),
    })
}

fn views() -> Vec<SessionView> {
    vec![
        view("a", Light::Red, "needs_me", None),
        view("b", Light::Green, "working", None),
    ]
}

fn state() -> UiState {
    let v = views();
    UiState {
        board: board(&cfg(), &v, BoardFilter::default()),
        all: board(&cfg(), &v, BoardFilter::default()),
        selected: Some(sid("a")),
        ..Default::default()
    }
}

/// Every mode / context the footer can be in.
fn contexts() -> Vec<UiState> {
    let mut out = vec![];
    let mut st = state();
    out.push(st);
    st = state();
    st.marked.insert(sid("b"));
    st.term_back = 12;
    st.query = "x".into();
    out.push(st);
    for mode in [
        Mode::Wizard,
        Mode::Filter,
        Mode::Palette,
        Mode::Note {
            buf: Default::default(),
            id: sid("a"),
        },
        Mode::Snooze {
            buf: Default::default(),
            id: sid("a"),
        },
        Mode::Notices,
        Mode::Search,
        Mode::Inbox,
        Mode::LineInput {
            buf: Default::default(),
            id: sid("a"),
        },
        Mode::Confirm(Confirm {
            kind: ConfirmKind::ArchiveMany,
            id: sid("a"),
            ids: vec![],
        }),
    ] {
        let mut st = state();
        st.mode = mode;
        out.push(st);
    }
    let mut st = state();
    st.help = true;
    out.push(st);
    out
}

#[test]
fn footer_never_overflows_at_any_width_and_mode() {
    let (c, km) = (cfg(), Keymap::defaults());
    let v = views();
    for st in contexts() {
        let label = mode_label(&st);
        for live in [true, false] {
            let hints = footer_hints(&st, &km, &c, Some(&v[0]), live);
            for width in (480..=1600).step_by(10) {
                for labels_wanted in [true, false] {
                    let f = fit_hints(hints.clone(), label, width as f32, labels_wanted);
                    let px = footer_px(label, &f.hints, &f.show);
                    assert!(
                        px <= width as f32,
                        "{label} live={live} w={width}: {px} px, hints {:?}",
                        f.hints
                    );
                    // the last hint (`?` in normal mode, `Esc` / `n` elsewhere) survives
                    assert_eq!(f.hints.last(), hints.last(), "{label} w={width}");
                    assert!(labels_wanted || f.labels() == 0);
                }
            }
        }
    }
}

#[test]
fn footer_drops_labels_one_by_one_then_hints() {
    let (c, km) = (cfg(), Keymap::defaults());
    let v = views();
    let st = state();
    let hints = footer_hints(&st, &km, &c, Some(&v[0]), true);
    let n = hints.len();
    let all = vec![true; n];
    let none = vec![false; n];
    let full = footer_px("NORMAL", &hints, &all);
    let f = fit_hints(hints.clone(), "NORMAL", full, true);
    assert!(f.labels() == n && f.hints == hints, "fits: nothing dropped");
    // a little less room: only the lowest-priority label goes, the first ones keep theirs
    let f = fit_hints(hints.clone(), "NORMAL", full - 1.0, true);
    assert_eq!(f.hints.len(), n);
    assert!(f.labels() >= n - 2, "{}", f.labels());
    assert!(
        f.show[0] && f.show[n - 1],
        "top priority and `?` keep labels"
    );
    assert!(!f.show[n - 2], "lowest priority goes first");
    let keys_only = footer_px("NORMAL", &hints, &none);
    let f = fit_hints(hints.clone(), "NORMAL", keys_only - 1.0, true);
    assert!(f.hints.len() < n && f.labels() == 0);
    assert_eq!(f.hints[0], hints[0]);
    assert_eq!(f.hints.last(), hints.last());
    let f = fit_hints(hints.clone(), "NORMAL", 10.0, true);
    assert_eq!(f.hints, vec![hints.last().unwrap().clone()]);
    assert!(badge_px("NORMAL") > 40.0);
}

#[test]
fn footer_keeps_most_labels_at_1100_and_all_at_1440() {
    let (c, km) = (cfg(), Keymap::defaults());
    let v = views();
    let st = state();
    let hints = footer_hints(&st, &km, &c, Some(&v[0]), true);
    let n = hints.len();
    let at = |w: f32| fit_hints(hints.clone(), "NORMAL", w, true);
    let f = at(1440.0);
    assert_eq!((f.labels(), f.hints.len()), (n, n), "all labels at 1440");
    let f = at(1100.0);
    assert_eq!(f.hints.len(), n, "no hint dropped at 1100");
    assert!(f.labels() >= n / 2, "1100: {} of {n} labels", f.labels());
    assert!(at(900.0).labels() >= 2);
    // compact windows keep what fits instead of dropping every label
    assert!(at(760.0).labels() >= 1, "760: {}", at(760.0).labels());
}

#[test]
fn zoom_steps_like_the_renderer_and_reset() {
    let z = Zoom::default();
    assert_eq!(z.percent(), 100);
    assert_eq!(z.zoom_in().zoom_in().percent(), 120);
    assert_eq!(z.zoom_out().zoom_out().percent(), 80);
    assert_eq!(z.zoom_in().zoom_in().reset(), z);
    assert!(Zoom(80).in_range() && Zoom(200).in_range());
    assert!(!Zoom(210).in_range() && !Zoom(70).in_range());
    assert!(Zoom(70).label().contains("Ctrl+0"));
    assert_eq!(Zoom(125).label(), "Zoom 125%");
    // the maths never see a zero or absurd factor, however far the renderer goes
    assert!(Zoom(0).factor() > 0.0 && Zoom(9000).factor() <= 5.0);
    assert_eq!(Zoom(500).zoom_in().zoom_in().zoom_in().percent(), 510);
    assert_eq!(Zoom(20).zoom_out().percent(), 20);
}

#[test]
fn zoom_reducer_sets_toast_and_resets_views() {
    let (c, v) = (cfg(), views());
    let ctx = ReduceCtx {
        cfg: &c,
        guard: &guard,
        has_decision: &|_| false,
        view: &|id| v.iter().find(|v| &v.facts.id == id).cloned(),
        screen: &|_| None,
        now: 1000,
    };
    let mut st = state();
    st.insp_top = 5;
    st.fleet_top = Some(3);
    reduce(&mut st, ZoomIn, &ctx);
    assert_eq!(st.zoom.percent(), 110);
    assert_eq!(st.toast.as_ref().unwrap().text, "Zoom 110%");
    assert_eq!((st.insp_top, st.fleet_top), (0, None));
    reduce(&mut st, ZoomOut, &ctx);
    reduce(&mut st, ZoomOut, &ctx);
    assert_eq!(st.zoom.percent(), 90);
    reduce(&mut st, ZoomReset, &ctx);
    assert_eq!(st.zoom, Zoom::default());
    assert_eq!(st.toast.as_ref().unwrap().text, "Zoom 100%");
    // bound in the keymap (help / docs are generated from it)
    let km = Keymap::defaults();
    assert_eq!(km.key_for(&ZoomIn).as_deref(), Some("Ctrl+="));
    assert_eq!(km.key_for(&ZoomReset).as_deref(), Some("Ctrl+0"));
}

#[test]
fn zoom_drives_fit_grid_paging_and_wheel_x_from_one_scale() {
    let (w, h) = (1400.0, 900.0);
    let at = |p: u16| zoom::logical(w, h, Zoom(p));
    // 100 %: identity
    assert_eq!(at(100), (w, h));
    // zoom in: fewer logical px => the inspector drops out at 1400/1.3 < 1100
    assert!(fit(at(100).0).inspector);
    assert!(!fit(at(130).0).inspector);
    assert!(fit(at(130).0).compact == (at(130).0 <= 760.0));
    // zoom out: more room => bigger grid
    let g100 = term_grid(at(100).0, at(100).1);
    let g125 = term_grid(at(125).0, at(125).1);
    let g80 = term_grid(at(80).0, at(80).1);
    assert!(g125.0 < g100.0 && g125.1 < g100.1, "{g125:?} < {g100:?}");
    assert!(g80.0 > g100.0 && g80.1 > g100.1, "{g80:?} > {g100:?}");
    // rail paging: the same rows need more pages when zoomed in
    assert!(fleet_px(at(125).1) < fleet_px(at(100).1));
    assert!(fleet_px(at(80).1) > fleet_px(at(100).1));
    assert!(inspector_px(at(125).1) < inspector_px(at(80).1));
    // wheel routing by x: a pointer at 1000 px on a 125 % window is at 800 logical
    assert_eq!(zoom::unzoom(1000.0, Zoom(125)), 800.0);
    let inspector_edge = |z: Zoom| 1400.0 - 300.0 * z.factor();
    // physical x of the inspector's left edge at 125 %: 1400 - 375
    assert_eq!(inspector_edge(Zoom(125)), 1025.0);
    assert_eq!(
        zoom::unzoom(1025.0, Zoom(125)),
        zoom::logical(1400.0, 0.0, Zoom(125)).0 - 300.0
    );
}

fn blocks(trace: usize, n_tl: usize) -> Vec<(InspBlock, f32)> {
    let w = why_view(
        &Why {
            trace: (0..trace)
                .map(|i| {
                    (
                        "a".into(),
                        "b".into(),
                        format!("rule{i}"),
                        "x == 1".repeat(8),
                    )
                })
                .collect(),
            considered: vec![],
            queues: vec![],
        },
        trace,
    );
    inspector_blocks(
        &[("State".into(), "needs you".into())],
        false,
        3,
        Some(&w),
        &[],
        &vec![true; n_tl],
    )
}

#[test]
fn inspector_pages_with_markers_and_clamps() {
    let b = blocks(6, 14);
    let total: f32 = b.iter().map(|x| x.1).sum();
    let avail = 600.0;
    assert!(total > avail, "the trace + timeline overflow: {total}");
    let (p, top) = inspector_page(&b, 0, avail);
    assert_eq!((p.above, top), (0, 0));
    assert!(p.below > 0 && p.has(InspBlock::Session));
    let shown: f32 = b.iter().filter(|x| p.has(x.0)).map(|x| x.1).sum();
    assert!(shown <= avail - 2.0 * paging::MORE_PX);
    // far past the end: clamped to the last full page, written back
    let (p, top) = inspector_page(&b, 10_000, avail);
    assert!(top < b.len() && p.below == 0 && p.above == top);
    assert!(p.has(InspBlock::Timeline(13)));
    let last: f32 = b[top..].iter().map(|x| x.1).sum();
    assert!(last <= avail - 2.0 * paging::MORE_PX);
    // scrolling is clamped at both ends and stays put when everything fits
    let h: Vec<f32> = b.iter().map(|x| x.1).collect();
    assert_eq!(paging::scroll(&h, 0, -INSP_PAGE, avail), 0);
    assert_eq!(paging::scroll(&h, 0, INSP_PAGE, avail), INSP_PAGE as usize);
    assert_eq!(paging::scroll(&h, top, 50, avail), top);
    assert_eq!(paging::scroll(&h, 5, 3, 100_000.0), 0);
    let (p, _) = inspector_page(&b, 3, 100_000.0);
    assert_eq!((p.above, p.below, p.shown.len()), (0, 0, b.len()));
}

#[test]
fn inspector_position_resets_on_selection_change_and_keys_page() {
    let (c, v) = (cfg(), views());
    let ctx = ReduceCtx {
        cfg: &c,
        guard: &guard,
        has_decision: &|_| false,
        view: &|id| v.iter().find(|v| &v.facts.id == id).cloned(),
        screen: &|_| None,
        now: 1000,
    };
    let mut st = state();
    reduce(&mut st, InspScroll(INSP_PAGE), &ctx);
    reduce(&mut st, InspScroll(INSP_PAGE), &ctx);
    assert_eq!(st.insp_top, 2 * INSP_PAGE as usize);
    reduce(&mut st, InspScroll(-100), &ctx);
    assert_eq!(st.insp_top, 0);
    st.insp_top = 4;
    reduce(&mut st, SelectDown, &ctx);
    assert_eq!(st.insp_top, 0, "another session starts at the top");
    // keys come from the keymap, repeat allowed, and are not answer keys
    let km = Keymap::defaults();
    assert_eq!(km.key_for(&InspScroll(INSP_PAGE)).as_deref(), Some("]"));
    let c = KeyChord::plain("]");
    assert_eq!(
        km.resolve_in(&c, &st, true),
        Some(InspScroll(INSP_PAGE)),
        "auto-repeat pages"
    );
    for a in [AnswerYes, AnswerNo, AnswerEnter] {
        assert_ne!(km.key_for(&a).as_deref(), Some("]"));
    }
}

#[test]
fn wcag_known_values() {
    use neil_ui::contrast::*;
    assert!((ratio([0, 0, 0], [255, 255, 255]) - 21.0).abs() < 1e-9);
    assert!((ratio([119, 119, 119], [255, 255, 255]) - 4.48).abs() < 0.01);
    assert_eq!(parse_hex("#fff"), Some([255; 3]));
    assert_eq!(parse_hex("rgba(0,0,0,.5)"), None);
}

#[test]
fn both_themes_meet_contrast_thresholds() {
    use neil_ui::contrast::audit;
    let css = include_str!("../assets/neil.css");
    let mut bad = vec![];
    for light in [false, true] {
        let all = audit(css, light);
        assert!(all.len() > 60);
        for c in all.iter().filter(|c| !c.ok()) {
            bad.push(format!(
                "{} {} on {}: {:?} < {}",
                c.theme, c.fg, c.bg, c.ratio, c.min
            ));
        }
    }
    assert!(bad.is_empty(), "contrast failures:\n{}", bad.join("\n"));
}

// ---- search in scrollback + copy -----------------------------------------------------------

macro_rules! rctx {
    ($c:expr, $v:expr, $dec:expr) => {
        ReduceCtx {
            cfg: &$c,
            guard: &guard,
            has_decision: &|_| $dec,
            view: &|id| $v.iter().find(|v| &v.facts.id == id).cloned(),
            screen: &|_| None,
            now: 1000,
        }
    };
}

#[test]
fn search_steps_wrap_and_header_tag_reads() {
    use neil_ui::search::*;
    assert_eq!((step(0, 3, 1), step(2, 3, 1), step(0, 3, -1)), (1, 0, 2));
    assert_eq!(step(5, 3, 1), 0, "stale index is clamped, not trusted");
    assert_eq!(step(0, 0, 1), 0);
    assert_eq!(label("", 0, 0, None), None);
    assert_eq!(
        label("fix", 1, 7, Some("Ctrl+G")).unwrap(),
        "match 2/7 · Ctrl+G next"
    );
    assert_eq!(label("fix", 0, 0, None).unwrap(), "no match for “fix”");
    assert_eq!(line_count("a\nb\n\n\n"), 2);
    assert_eq!(line_count(""), 0);
}

#[test]
fn search_mode_types_keys_and_moves_only_on_chords() {
    let (c, v) = (cfg(), views());
    let ctx = rctx!(c, v, true);
    let km = Keymap::defaults();
    let mut st = state();
    reduce(&mut st, SearchOpen, &ctx);
    assert!(matches!(st.mode, Mode::Search));
    assert_eq!(mode_label(&st), "SEARCH");
    // answer keys are text here, and never resolve to an answer
    for k in ["y", "n", "1", "g", "j"] {
        assert_eq!(km.resolve(&KeyChord::plain(k), &st.mode), None, "{k}");
    }
    for k in ["y", "n"] {
        type_text(&mut st, k);
    }
    assert_eq!(st.search, "yn");
    assert!(st.search_jump && st.search_hit == 0);
    backspace(&mut st);
    assert_eq!(st.search, "y");
    // next / previous are chords: Ctrl+G / Ctrl+Shift+G (and Enter keeps the place)
    let g = |shift| KeyChord::from_key_name("g", true, shift, false);
    assert_eq!(km.resolve(&g(false), &st.mode), Some(SearchNext));
    assert_eq!(km.resolve(&g(true), &st.mode), Some(SearchPrev));
    assert_eq!(
        km.resolve(&KeyChord::plain("enter"), &st.mode),
        Some(Submit)
    );
    // typed text is capped
    type_text(&mut st, &"x".repeat(200));
    assert!(st.search.as_str().chars().count() <= neil_ui::search::MAX_QUERY);
    // Enter keeps the query, Esc clears it
    reduce(&mut st, Submit, &ctx);
    assert!(matches!(st.mode, Mode::Normal) && !st.search.is_empty());
    assert!(
        footer_hints(&st, &km, &c, None, true)
            .iter()
            .any(|h| h.label == "next match")
    );
    reduce(&mut st, Cancel, &ctx);
    assert!(st.search.is_empty(), "Esc clears the search");
    reduce(&mut st, SearchOpen, &ctx);
    type_text(&mut st, "a");
    reduce(&mut st, Cancel, &ctx);
    assert!(st.search.is_empty() && matches!(st.mode, Mode::Normal));
}

#[test]
fn search_next_prev_move_the_view_only() {
    let (c, v) = (cfg(), views());
    let ctx = rctx!(c, v, false);
    let mut st = state();
    reduce(&mut st, SearchNext, &ctx);
    assert!(st.toast.as_ref().unwrap().text.contains("No search"));
    st.search = "x".into();
    st.search_matches = vec![0, 12, 40];
    assert!(
        reduce(&mut st, SearchNext, &ctx).is_empty(),
        "no command: view state only"
    );
    assert_eq!((st.search_hit, st.term_back), (1, 12));
    reduce(&mut st, SearchNext, &ctx);
    reduce(&mut st, SearchNext, &ctx);
    assert_eq!(
        (st.search_hit, st.term_back),
        (0, 0),
        "wraps to the live screen"
    );
    reduce(&mut st, SearchPrev, &ctx);
    assert_eq!((st.search_hit, st.term_back), (2, 40));
    // another session: matches are stale and dropped until the shell re-reads them
    st.selected = Some(sid("b"));
    reduce(&mut st, Select(sid("a")), &ctx);
    assert!(st.search_matches.is_empty());
}

#[test]
fn answers_stay_held_while_search_shows_history() {
    let (c, v) = (cfg(), views());
    let ctx = rctx!(c, v, true);
    let mut st = state();
    st.search = "x".into();
    st.search_matches = vec![0, 30];
    reduce(&mut st, SearchNext, &ctx);
    assert_eq!(st.term_back, 30);
    for a in [AnswerYes, AnswerNo, AnswerEnter, AnswerOption(1)] {
        st.term_back = 30;
        assert!(reduce(&mut st, a, &ctx).is_empty());
        assert!(st.toast.as_ref().unwrap().text.contains("scrolled back"));
    }
    // inside the search prompt nothing is an answer either
    reduce(&mut st, Cancel, &ctx);
    reduce(&mut st, SearchOpen, &ctx);
    for a in [AnswerYes, AnswerNo, AnswerEnter] {
        let km = Keymap::defaults();
        for (chord, act) in [("y", AnswerYes), ("n", AnswerNo), ("enter", AnswerEnter)] {
            if act == a {
                assert_ne!(
                    km.resolve(&KeyChord::plain(chord), &st.mode),
                    Some(a.clone())
                );
            }
        }
    }
}

#[test]
fn copy_is_a_chord_and_a_read_only_command() {
    let (c, v) = (cfg(), views());
    let ctx = rctx!(c, v, false);
    let km = Keymap::defaults();
    for a in [SearchOpen, SearchNext, SearchPrev, CopyTerm] {
        let k = km.key_for(&a).unwrap();
        assert!(k.starts_with("Ctrl+"), "{a:?} on {k}: never a bare key");
    }
    assert_eq!(km.key_for(&CopyTerm).as_deref(), Some("Ctrl+Y"));
    let mut st = state();
    st.term_back = 7;
    match reduce(&mut st, CopyTerm, &ctx).pop() {
        Some(Cmd::CopyTerm { id, back }) => assert_eq!((id, back), (sid("a"), 7)),
        other => panic!("{other:?}"),
    }
    st.selected = None;
    assert!(reduce(&mut st, CopyTerm, &ctx).is_empty());
    // in the palette, never as an answer
    st = state();
    let names: Vec<_> = neil_ui::palette::snapshot(&st, &c, Some(&v[0]), Some(&km), 1000)
        .iter()
        .map(|p| p.label.clone())
        .collect();
    assert!(names.iter().any(|n| n.contains("Search terminal history")));
}

#[test]
fn clipboard_helper_is_argv_only() {
    use neil_ui::clip::*;
    let have = |names: &'static [&'static str]| move |p: &str| names.contains(&p);
    assert_eq!(
        choose(true, &have(&["xclip", "wl-copy"])).unwrap().0,
        "wl-copy"
    );
    assert_eq!(
        choose(false, &have(&["xclip", "wl-copy"])).unwrap().0,
        "xclip"
    );
    assert_eq!(choose(false, &have(&["pbcopy"])).unwrap().0, "pbcopy");
    assert!(choose(false, &have(&[])).is_none());
    for w in [true, false] {
        for (prog, args) in candidates(w) {
            assert!(
                prog.chars().all(|c| c.is_ascii_alphanumeric() || c == '-'),
                "{prog}"
            );
            assert!(
                args.iter()
                    .all(|a| a.starts_with('-') || a.chars().all(char::is_alphanumeric))
            );
        }
    }
}

#[test]
fn policy_tags_show_flow_actions_only_and_stay_quiet() {
    use neil_orchestrator::{GhAction, PolicyVerdict};
    let v: Vec<PolicyVerdict> = GhAction::ALL
        .iter()
        .map(|&a| PolicyVerdict {
            action: a,
            allowed: a == GhAction::Comment,
            reason: "needs review_flow.auto_merge",
        })
        .collect();
    let t = policy_tags(&v);
    assert_eq!(
        t.len(),
        GhAction::FLOW.len(),
        "forbidden actions are not shown"
    );
    assert_eq!(t[0].label, "comment ✓");
    assert!(t[0].allowed);
    assert_eq!(t[3].label, "auto-merge — needs review_flow.auto_merge");
    assert!(!t[3].allowed);
    assert!(
        t.iter()
            .all(|x| !x.label.contains("force") && !x.label.contains("delete"))
    );
    assert!(policy_tags(&[]).is_empty());
}
