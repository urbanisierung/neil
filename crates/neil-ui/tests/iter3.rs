//! Iteration 3: palette, confirm, overlay edits, numbered answers, fold, stable order,
//! fleet window, wizard back, inspector extras.
mod common;
use common::*;
use neil_board::{BoardFilter, SessionView};
use neil_core::{Light, SessionId};
use neil_orchestrator::OverlayEdit;
use neil_runner::{Answer, PtyGuard};
use neil_ui::{Action::*, view::*, *};
use std::time::Instant;

const MENU: &str = "Run tests?\n❯ 1. Yes\n  2. Always\n  3. No\n";

fn guard(id: &SessionId) -> Option<PtyGuard> {
    Some(PtyGuard {
        session_id: id.clone(),
        pid: 9,
        state: "needs_me".into(),
        generation: 3,
        fingerprint: Some([1; 32]),
        issued_at: Instant::now(),
    })
}

fn views() -> Vec<SessionView> {
    let mut a = view("a", Light::Red, "needs_me", None);
    a.title = "Rotate auth tokens".into();
    a.attention = vec![neil_rules::AttentionHit {
        name: "decision".into(),
        priority: 100,
        notify: vec![],
    }];
    let mut b = view("b", Light::Green, "working", None);
    b.title = "Paginate list endpoints".into();
    let mut c = view("c", Light::Grey, "done", None);
    c.title = "Document the release flow".into();
    c.facts.status = "exited".into();
    c.facts.repo = Some("acme/web".into());
    vec![a, b, c]
}

fn state(v: &[SessionView]) -> UiState {
    let c = cfg();
    let mut st = UiState::default();
    set_board(&mut st, board(&c, v, BoardFilter::default()));
    st
}

macro_rules! ctx {
    ($c:expr, $v:expr) => {
        ctx!($c, $v, guard, 1000)
    };
    ($c:expr, $v:expr, $g:expr, $now:expr) => {
        ReduceCtx {
            cfg: &$c,
            guard: &$g,
            has_decision: &|id| id.as_str() == "a",
            view: &|id| $v.iter().find(|v| &v.facts.id == id).cloned(),
            screen: &|id| (id.as_str() == "a").then(|| MENU.to_string()),
            now: $now,
        }
    };
}

#[test]
fn fuzzy_score_prefers_word_starts_and_needs_every_word() {
    use neil_ui::palette::score;
    assert!(score("", "anything").is_some());
    assert!(score("arch", "Archive session…") > score("arch", "Search archives"));
    assert!(
        score("tgl unr", "Toggle unread only").is_some(),
        "subsequence"
    );
    assert_eq!(score("pin zebra", "Pin session"), None);
    assert!(
        score("PAG", "Paginate list endpoints").is_some(),
        "case-insensitive"
    );
}

#[test]
fn palette_lists_actions_and_sessions_and_runs_the_pick() {
    let (c, v) = (cfg(), views());
    let ctx = ctx!(c, v);
    let mut st = state(&v);
    st.selected = Some(sid("b"));
    assert!(reduce(&mut st, Palette, &ctx).is_empty());
    assert!(matches!(st.mode, Mode::Palette));
    let km = Keymap::defaults();
    let pv = palette_view(&st, &km).unwrap();
    assert!(pv.total > PALETTE_ROWS && pv.items.len() == PALETTE_ROWS && pv.picked == 0);
    // answers are never in the palette; a running session can be terminated from it
    let all = neil_ui::palette::snapshot(&st, &c, v.get(1), Some(&km), 1000);
    let labels: Vec<_> = all.iter().map(|i| i.label.as_str()).collect();
    assert!(!labels.contains(&"Answer yes") && labels.contains(&"Terminate session…"));
    assert!(
        labels.contains(&"Rotate auth tokens"),
        "sessions are listed"
    );
    let pin = all.iter().find(|i| i.action == TogglePin).unwrap();
    assert_eq!(pin.keys.as_deref(), Some("p"));

    // type → best hit is the session; Enter selects it and closes the palette
    type_text(&mut st, "rotate");
    let pv = palette_view(&st, &km).unwrap();
    assert_eq!(pv.items[0].label, "Rotate auth tokens");
    assert_eq!(pv.items[0].light, Some(Light::Red));
    assert!(reduce(&mut st, Submit, &ctx).is_empty());
    assert!(matches!(st.mode, Mode::Normal));
    assert_eq!(st.selected, Some(sid("a")));

    // a command hit runs through the same reducer path as its key
    reduce(&mut st, Palette, &ctx);
    type_text(&mut st, "mute");
    let cmds = reduce(&mut st, Submit, &ctx);
    assert!(
        matches!(&cmds[..], [Cmd::Overlay { id, edit: OverlayEdit::Mute(true) }] if id == &sid("a"))
    );
    // no hit: nothing runs
    reduce(&mut st, Palette, &ctx);
    type_text(&mut st, "zzzz");
    assert!(reduce(&mut st, Submit, &ctx).is_empty());
    assert!(st.toast.is_some() && matches!(st.mode, Mode::Normal));
    // arrows wrap; Esc closes without running
    reduce(&mut st, Palette, &ctx);
    reduce(&mut st, ChoicePrev, &ctx);
    assert!(st.choice > 0);
    reduce(&mut st, Cancel, &ctx);
    assert!(matches!(st.mode, Mode::Normal));
}

#[test]
fn palette_finds_sessions_hidden_by_the_filter() {
    let (c, v) = (cfg(), views());
    let ctx = ctx!(c, v);
    let mut st = state(&v);
    reduce(&mut st, Filter, &ctx);
    type_text(&mut st, "paginate");
    reduce(&mut st, Submit, &ctx);
    assert!(st.board.find(&sid("c")).is_none());
    reduce(&mut st, Select(sid("c")), &ctx);
    assert_eq!(st.selected, Some(sid("c")));
    assert!(st.query.is_empty());
}

#[test]
fn archive_and_terminate_ask_first() {
    let (c, v) = (cfg(), views());
    let ctx = ctx!(c, v);
    let km = Keymap::defaults();
    let mut st = state(&v);
    // running session: archive is refused in words, terminate asks
    st.selected = Some(sid("b"));
    assert!(reduce(&mut st, Archive, &ctx).is_empty());
    assert!(matches!(st.mode, Mode::Normal) && st.toast.is_some());
    assert!(
        reduce(&mut st, Terminate, &ctx).is_empty(),
        "no command before the answer"
    );
    let cv = confirm_view(&st).unwrap();
    assert!(cv.danger && cv.title.contains("Paginate list endpoints"));
    assert_eq!(mode_label(&st), "CONFIRM");
    // only y / Enter / n / Esc mean anything while the question is open
    let key = |k: &str, st: &UiState| km.resolve(&KeyChord::plain(k), &st.mode);
    assert_eq!(key("y", &st), Some(Submit));
    assert_eq!(key("n", &st), Some(Cancel));
    assert_eq!(key("x", &st), None);
    assert_eq!(key("a", &st), None);
    reduce(&mut st, Cancel, &ctx);
    assert!(matches!(st.mode, Mode::Normal));
    reduce(&mut st, Terminate, &ctx);
    let cmds = reduce(&mut st, Submit, &ctx);
    assert!(matches!(&cmds[..], [Cmd::Terminate(id)] if id == &sid("b")));
    assert!(matches!(st.mode, Mode::Normal));

    // ended session: terminate refused, archive asks
    st.selected = Some(sid("c"));
    assert!(reduce(&mut st, Terminate, &ctx).is_empty());
    assert!(matches!(st.mode, Mode::Normal));
    reduce(&mut st, Archive, &ctx);
    assert!(!confirm_view(&st).unwrap().danger);
    let cmds = reduce(&mut st, Submit, &ctx);
    assert!(
        matches!(&cmds[..], [Cmd::Batch(neil_ui::bulk::Batch::Archive(ids))] if ids == &[sid("c")])
    );

    // a running session whose terminal is elsewhere cannot be stopped from here
    let none = |_: &SessionId| None;
    let far = ctx!(c, v, none, 1000);
    st.selected = Some(sid("b"));
    assert!(reduce(&mut st, Terminate, &far).is_empty());
    assert!(matches!(st.mode, Mode::Normal));
}

#[test]
fn overlay_keys_toggle_and_respect_config() {
    let (c, mut v) = (cfg(), views());
    v[1].overlay.pinned = true;
    v[1].overlay.snooze_until = Some(5000);
    v[1].overlay.note = Some("ask Sam".into());
    let mut st = state(&v);
    st.selected = Some(sid("b"));
    {
        let ctx = ctx!(c, v);
        let one = |st: &mut UiState, a| match reduce(st, a, &ctx).pop() {
            Some(Cmd::Overlay { edit, .. }) => edit,
            other => panic!("{other:?}"),
        };
        assert_eq!(one(&mut st, TogglePin), OverlayEdit::Pin(false));
        assert_eq!(one(&mut st, ToggleMute), OverlayEdit::Mute(true));
        assert_eq!(
            one(&mut st, Snooze),
            OverlayEdit::Snooze(None),
            "asleep → wake"
        );
        assert_eq!(one(&mut st, SnoozeFor(60)), OverlayEdit::Snooze(Some(60)));
        // note: edit starts from the current text; Enter saves, Esc drops
        assert!(reduce(&mut st, EditNote, &ctx).is_empty());
        assert!(matches!(&st.mode, Mode::Note { buf, .. } if buf == "ask Sam"));
        assert!(prompt_view(&st, &c).unwrap().label.contains("note for"));
        type_text(&mut st, "!");
        backspace(&mut st);
        type_text(&mut st, "?");
        assert_eq!(
            one(&mut st, Submit),
            OverlayEdit::Note(Some("ask Sam?".into()))
        );
        reduce(&mut st, EditNote, &ctx);
        assert!(reduce(&mut st, Cancel, &ctx).is_empty());
    }
    // an expired snooze counts as awake
    {
        let late = ctx!(c, v, guard, 9000);
        let cmds = reduce(&mut st, Snooze, &late);
        assert!(matches!(
            &cmds[..],
            [Cmd::Overlay {
                edit: OverlayEdit::Snooze(Some(3600)),
                ..
            }]
        ));
    }
    // config narrowed: the key says so and nothing is emitted; the palette does not offer it
    let mut narrow = cfg();
    narrow.overlay.allow = vec!["pin".into()];
    let ctx = ctx!(narrow, v);
    for a in [ToggleMute, Snooze, EditNote, SnoozeFor(60)] {
        assert!(reduce(&mut st, a, &ctx).is_empty());
        assert!(st.toast.as_ref().unwrap().text.contains("overlay.allow"));
        assert!(matches!(st.mode, Mode::Normal));
    }
    assert_eq!(reduce(&mut st, TogglePin, &ctx).len(), 1);
    let items = neil_ui::palette::snapshot(&st, &narrow, v.get(1), None, 1000);
    assert!(
        items
            .iter()
            .all(|i| !matches!(i.action, ToggleMute | EditNote | SnoozeFor(_)))
    );
}

#[test]
fn number_keys_answer_only_options_on_screen() {
    let (c, v) = (cfg(), views());
    let ctx = ctx!(c, v);
    let mut st = state(&v);
    st.selected = Some(sid("a"));
    // D1: a digit selects and never sends; Enter sends what is selected.
    assert!(reduce(&mut st, AnswerOption(2), &ctx).is_empty());
    assert!(st.pick.is_some());
    let cmds = reduce(&mut st, AnswerEnter, &ctx);
    assert!(st.pick.is_none());
    match &cmds[..] {
        [Cmd::Answer { a, .. }] => assert_eq!(a.bytes(), b"2"),
        other => panic!("{other:?}"),
    }
    assert_eq!(
        cmd_label(&cmds[0], &st.board).unwrap(),
        "Sent option 2 to “Rotate auth tokens”"
    );
    // 4 is not offered, 0 is never a digit, b has no prompt
    for n in [4, 0, 10] {
        assert!(reduce(&mut st, AnswerOption(n), &ctx).is_empty(), "{n}");
        assert!(st.toast.is_some());
    }
    st.selected = Some(sid("b"));
    assert!(reduce(&mut st, AnswerOption(1), &ctx).is_empty());
    // defaults bind 1–9; config may bind answer_option:N, nothing else
    let km = Keymap::defaults();
    assert_eq!(
        km.resolve(&KeyChord::plain("3"), &Mode::Normal),
        Some(AnswerOption(3))
    );
    assert_eq!(Action::parse("answer_option:9"), Some(AnswerOption(9)));
    assert_eq!(Action::parse("answer_option:0"), None);
    assert_eq!(Action::parse("answer_option:12"), None);
    assert_eq!(Answer::Yes.bytes(), b"y\r");
}

#[test]
fn groups_fold_and_jumps_unfold() {
    let (c, v) = (cfg(), views());
    let ctx = ctx!(c, v);
    let mut st = state(&v);
    st.selected = Some(sid("b"));
    let key = group_of(&st.board, &sid("b")).unwrap();
    reduce(&mut st, ToggleCollapse, &ctx);
    assert!(st.collapsed.contains(&key));
    let rows = fleet_rows_in(&st.board, None, &st.collapsed);
    let head = rows.iter().find(|r| r.key == key).unwrap();
    assert!(head.collapsed && head.count == 2 && head.needs == 1);
    assert!(!visible_ids(&st).contains(&sid("a")));
    // j / k only walk what is listed
    reduce(&mut st, SelectDown, &ctx);
    assert_eq!(st.selected, Some(sid("c")));
    // jumping to what needs you unfolds its group
    reduce(&mut st, NextNeedsMe, &ctx);
    assert_eq!(st.selected, Some(sid("a")));
    assert!(st.collapsed.is_empty());
    reduce(&mut st, ToggleGroup(key.clone()), &ctx);
    reduce(&mut st, ToggleGroup(key), &ctx);
    assert!(st.collapsed.is_empty());
}

#[test]
fn stable_order_keeps_rows_in_place_and_urgency_marks_the_moved_row() {
    let (c, mut v) = (cfg(), views());
    let mut st = state(&v);
    let order =
        |st: &UiState| -> Vec<String> { visible_ids(st).iter().map(|i| i.to_string()).collect() };
    assert_eq!(order(&st), ["a", "b", "c"], "urgency: red first");
    assert!(st.moved.is_empty());
    // a is answered: it turns green and drops below b → marked as moved
    v[0].facts.light = Light::Green;
    v[0].facts.state = "working".into();
    v[0].attention.clear();
    set_board(&mut st, board(&c, &v, BoardFilter::default()));
    assert_eq!(order(&st), ["b", "a", "c"]);
    assert_eq!(st.moved, [sid("a")]);
    let mut rows = fleet_rows(&st.board, None);
    annotate_rows(&mut rows, &v, 0, &st.moved);
    assert!(rows.iter().any(|r| r.moved && r.id == Some(sid("a"))));

    // by name: the same change moves nothing
    reduce(&mut st, ToggleStable, &ctx!(c, v));
    assert!(st.stable && st.moved.is_empty());
    assert_eq!(
        order(&st),
        ["b", "a", "c"],
        "Paginate < Rotate within the group"
    );
    v[1].facts.light = Light::Red;
    set_board(&mut st, board(&c, &v, BoardFilter::default()));
    assert_eq!(order(&st), ["b", "a", "c"]);
    assert!(st.moved.is_empty());
    assert_eq!(top_bar_for(&st).filters[0].action, Some(ToggleStable));
}

#[test]
fn fleet_window_shows_the_page_with_the_selection() {
    let c = cfg();
    let v: Vec<_> = (0..30)
        .map(|i| view(&format!("s{i:02}"), Light::Green, "working", None))
        .collect();
    let b = board(&c, &v, BoardFilter::default());
    let all = fleet_rows(&b, None);
    // everything fits: untouched
    let w = fleet_window(all.clone(), 10_000.0);
    assert_eq!((w.rows.len(), w.above, w.below), (all.len(), 0, 0));
    for pick in ["s00", "s14", "s29"] {
        let rows = fleet_rows(&b, Some(&sid(pick)));
        let w = fleet_window(rows, 400.0);
        assert!(w.rows.iter().any(|r| r.selected), "{pick} is on screen");
        assert_eq!(
            w.above + w.below + w.rows.iter().filter(|r| r.id.is_some()).count(),
            30
        );
        let px: f32 = w
            .rows
            .iter()
            .map(|r| if r.id.is_some() { 42.0 } else { 30.0 })
            .sum();
        assert!(px <= 400.0 - 48.0 + 0.1, "{px}");
    }
    // neighbours on one page share the window: moving inside a page does not shift the list
    let a = fleet_window(fleet_rows(&b, Some(&sid("s01"))), 400.0);
    let z = fleet_window(fleet_rows(&b, Some(&sid("s02"))), 400.0);
    assert_eq!((a.above, a.below), (z.above, z.below));
    assert!(fleet_px(900.0) > 700.0);
}

#[test]
fn wizard_steps_back_with_backspace() {
    let (c, v) = (cfg(), views());
    let ctx = ctx!(c, v);
    let mut st = state(&v);
    let id = c.wizard[0].id.clone();
    reduce(&mut st, OpenWizard(id), &ctx);
    let first = wizard::prompt(&st, &c).unwrap();
    assert!(!first.choices.is_empty());
    reduce(&mut st, Submit, &ctx); // take the highlighted repo
    let second = wizard::prompt(&st, &c).unwrap();
    assert_eq!(second.done.len(), 1);
    let hints: Vec<_> = footer_hints(&st, &Keymap::defaults(), &c, None, false)
        .into_iter()
        .map(|h| h.label)
        .collect();
    assert!(hints.contains(&"back".to_string()));
    reduce(&mut st, WizardBack, &ctx);
    let again = wizard::prompt(&st, &c).unwrap();
    assert_eq!((again.label.clone(), again.done.len()), (first.label, 0));
    assert_eq!(again.picked, first.picked);
    // on the first step there is nowhere to go
    reduce(&mut st, WizardBack, &ctx);
    assert_eq!(wizard::prompt(&st, &c).unwrap().step, again.step);
}

#[test]
fn pr_link_is_only_ever_a_github_pull_url() {
    assert_eq!(
        PrLink::new("acme/api", 482).unwrap().url(),
        "https://github.com/acme/api/pull/482"
    );
    for bad in [
        "acme",
        "acme/api/x",
        "-x/api",
        "acme/api?x=1",
        "acme/a b",
        "a/b#c",
        "../etc",
        "",
    ] {
        assert!(PrLink::new(bad, 1).is_none(), "{bad}");
    }
    assert!(PrLink::new("acme/api", 0).is_none());
    // the reducer builds it from the tracked PR, never from text
    let (c, mut v) = (cfg(), views());
    let mut st = state(&v);
    st.selected = Some(sid("b"));
    {
        let ctx = ctx!(c, v);
        let cmds = reduce(&mut st, OpenPr, &ctx);
        match &cmds[..] {
            [Cmd::OpenPr(l)] => assert_eq!(l.url(), "https://github.com/acme/api/pull/7"),
            other => panic!("{other:?}"),
        }
        assert_eq!(
            cmd_label(&cmds[0], &st.board).unwrap(),
            "Opened acme/api#7 in the browser"
        );
    }
    v[1].prs.clear();
    let ctx = ctx!(c, v);
    assert!(reduce(&mut st, OpenPr, &ctx).is_empty());
    assert!(st.toast.is_some());
}

#[test]
fn pr_indicators_and_why_view() {
    let c = cfg();
    let pr = PrInfo {
        repo: "acme/api".into(),
        number: 9,
        stage: "review".into(),
        light: Light::Blue,
        checks: Some("failure".into()),
        approved: Some(false),
        review_requested: Some(true),
        auto_merge: Some(true),
        mergeable: Some("CONFLICTING".into()),
        ..Default::default()
    };
    let card = pr_cards(&[pr, PrInfo::default()], &c, 100).remove(0);
    let labels: Vec<_> = card.indicators.iter().map(|i| i.label.as_str()).collect();
    assert_eq!(
        labels,
        [
            "checks failed",
            "review requested",
            "auto-merge on",
            "conflicts"
        ]
    );
    assert_eq!(card.indicators[0].tone, Tone::Attention);
    assert!(
        pr_cards(&[PrInfo::default()], &c, 100)[0]
            .indicators
            .is_empty()
    );

    let why = Why {
        trace: vec![
            (
                "unknown".into(),
                "working".into(),
                "activity".into(),
                "event.kind == \"vt.activity\"".into(),
            ),
            (
                "working".into(),
                "needs_me".into(),
                "decision".into(),
                "token ghp_abcdefghijklmnopqrstuvwxyz0123456789".into(),
            ),
        ],
        considered: vec![
            ("decision".into(), "x".into(), Ok(true)),
            ("stall".into(), "y".into(), Ok(false)),
            ("broken".into(), "z".into(), Err("boom".into())),
        ],
        queues: vec!["needs-me".into()],
    };
    let w = why_view(&why, 8);
    assert_eq!(w.trace[0].label, "working → needs you", "newest first");
    assert!(
        !w.trace[0].expr.contains("ghp_abcdefghijklmnopqrstuvwxyz"),
        "redacted"
    );
    let tones: Vec<_> = w.considered.iter().map(|c| c.tone).collect();
    assert_eq!(tones, [Tone::Good, Tone::Neutral, Tone::Attention]);
    assert_eq!(context_class(90, &c), "tag tag-warn");
    assert_eq!(context_class(10, &c), "tag");
}

#[test]
fn timeline_words_for_the_new_events() {
    let ev = |id: i64, kind: &str, data: serde_json::Value| neil_core::Event {
        id,
        session_id: sid("a"),
        ts: time::OffsetDateTime::from_unix_timestamp(10).unwrap(),
        kind: kind.into(),
        data,
    };
    let t = timeline(
        &[
            ev(
                1,
                "vt.decision",
                serde_json::json!({"line": "❯ 1. Yes", "question": "Run tests?"}),
            ),
            ev(
                2,
                "user.answered",
                serde_json::json!({"via": "Local", "answer": "Option 2"}),
            ),
            ev(
                3,
                "user.overlay",
                serde_json::json!({"kind": "snooze", "on": true}),
            ),
            ev(
                4,
                "user.overlay",
                serde_json::json!({"kind": "note", "on": false}),
            ),
            ev(5, "vt.decision", serde_json::json!({"line": "❯ 1. Yes"})),
        ],
        20,
        10,
    );
    let got: Vec<_> = t
        .iter()
        .rev()
        .map(|i| (i.label.as_str(), i.detail.as_str()))
        .collect();
    assert_eq!(
        got,
        [
            ("Asked you", "Run tests?"),
            ("You answered option 2", ""),
            ("You snoozed it", ""),
            ("You cleared the note", ""),
            ("Asked you", ""),
        ]
    );
    assert_eq!(
        cmd_feedback_for("Archived", false, Err("boom".into())).text,
        "Not done — boom"
    );
}

// ---- safety review, iteration 3 ----

#[test]
fn palette_runs_what_was_on_screen_and_never_answers() {
    let (c, mut v) = (cfg(), views());
    let mut st = state(&v);
    st.selected = Some(sid("b"));
    reduce(&mut st, Palette, &ctx!(c, v));
    let first = palette_view(&st, &Keymap::defaults()).unwrap().items[0].clone();
    assert_eq!(first.action, LineInput);
    // the session hits a prompt while the palette is open: the list does not shift
    v[1].facts.state = "needs_me".into();
    let ctx = ctx!(c, v);
    assert_eq!(
        palette_view(&st, &Keymap::defaults()).unwrap().items[0],
        first
    );
    let cmds = reduce(&mut st, Submit, &ctx);
    assert!(cmds.is_empty(), "{cmds:?}");
    assert!(
        matches!(st.mode, Mode::LineInput { .. }),
        "ran the row that was shown"
    );
    reduce(&mut st, Cancel, &ctx);
    // no palette entry is an answer, whatever the session state
    for sel in &v {
        let items = neil_ui::palette::snapshot(&st, &c, Some(sel), None, 1000);
        assert!(items.iter().all(|i| !matches!(
            i.action,
            AnswerYes | AnswerNo | AnswerEnter | AnswerOption(_)
        )));
    }
}

#[test]
fn palette_click_picks_the_row_not_a_lookalike_label() {
    let (c, mut v) = (cfg(), views());
    v[2].title = "Send /compact".into(); // a session titled like a command
    let ctx = ctx!(c, v);
    let mut st = state(&v);
    st.selected = Some(sid("a"));
    reduce(&mut st, Palette, &ctx);
    let hits = neil_ui::palette::search(&st.palette, "");
    let row = hits
        .iter()
        .position(|h| h.action == Select(sid("c")))
        .unwrap();
    let cmds = reduce(&mut st, PickHit(row), &ctx);
    assert!(cmds.is_empty(), "{cmds:?}");
    assert_eq!(st.selected, Some(sid("c")));
    // out of range / palette closed: nothing
    assert!(reduce(&mut st, PickHit(0), &ctx).is_empty());
    reduce(&mut st, Palette, &ctx);
    assert!(reduce(&mut st, PickHit(999), &ctx).is_empty());
    assert!(matches!(st.mode, Mode::Normal));
}

#[test]
fn held_keys_and_covered_screens_do_not_act() {
    let (c, v) = (cfg(), views());
    let ctx = ctx!(c, v);
    let km = Keymap::defaults();
    let mut st = state(&v);
    let key = |k: &str, st: &UiState, repeat| km.resolve_in(&KeyChord::plain(k), st, repeat);
    // auto-repeat only moves
    assert_eq!(key("j", &st, true), Some(SelectDown));
    for k in ["y", "n", "enter", "1", "x", "a", "p", "i"] {
        assert!(key(k, &st, false).is_some(), "{k}");
        assert_eq!(key(k, &st, true), None, "{k} repeated");
    }
    // a held Enter cannot walk through a confirm question
    st.selected = Some(sid("b"));
    reduce(&mut st, Terminate, &ctx);
    assert_eq!(key("enter", &st, true), None);
    assert_eq!(key("y", &st, true), None);
    assert_eq!(key("enter", &st, false), Some(Submit));
    reduce(&mut st, Cancel, &ctx);
    // behind the help overlay only closing it works
    reduce(&mut st, ToggleHelp, &ctx);
    for k in ["y", "n", "enter", "1", "x", "a", "j", "i"] {
        assert_eq!(key(k, &st, false), None, "{k} behind help");
    }
    assert_eq!(key("?", &st, false), Some(ToggleHelp));
    assert_eq!(key("esc", &st, false), Some(Cancel));
}

#[test]
fn answers_wait_after_the_app_moved_the_selection() {
    let (c, mut v) = (cfg(), views());
    let mut st = state(&v);
    st.selected = Some(sid("b"));
    assert!(!st.jumped);
    // b leaves the board: the selection falls to a (which needs you)
    let b = v.remove(1);
    set_board(&mut st, board(&c, &v, BoardFilter::default()));
    assert_eq!(st.selected, Some(sid("a")));
    assert!(st.jumped);
    for a in [AnswerYes, AnswerNo, AnswerEnter, AnswerOption(1)] {
        assert!(reduce(&mut st, a, &ctx!(c, v)).is_empty());
        assert!(st.toast.is_some());
    }
    st.jumped = false; // the shell clears it after a moment
    assert!(reduce(&mut st, AnswerOption(1), &ctx!(c, v)).is_empty());
    assert_eq!(reduce(&mut st, AnswerEnter, &ctx!(c, v)).len(), 1);
    // a selection the user made is never held back
    v.push(b);
    set_board(&mut st, board(&c, &v, BoardFilter::default()));
    reduce(&mut st, Select(sid("b")), &ctx!(c, v));
    assert!(!st.jumped);
}

#[test]
fn a_menu_that_is_not_anchored_shows_but_cannot_be_clicked() {
    let km = Keymap::defaults();
    let v = views();
    let d = decision_view(&v[0], Some("Run?\n❯ 1. Yes\n  2. No\n$ "), true, &km).unwrap();
    assert_eq!(d.options.len(), 2);
    assert!(
        d.options
            .iter()
            .all(|o| o.action.is_none() && o.keys.is_none())
    );
    let d = decision_view(&v[0], Some(MENU), true, &km).unwrap();
    assert!(d.options.iter().all(|o| o.action.is_some()));
}

/// D1/D2 (round 3 WP5): digits only select an answer option; `Enter` sends only a selected
/// option; `Esc` and leaving the session clear the selection.
#[test]
fn digits_select_and_enter_sends_only_the_selection() {
    let (c, v) = (cfg(), views());
    let ctx = ctx!(c, v);
    let mut st = state(&v);
    st.selected = Some(sid("a"));
    // First Enter selects the option under the prompt's cursor; nothing is sent.
    assert!(reduce(&mut st, AnswerEnter, &ctx).is_empty());
    assert!(st.pick.is_some());
    // Esc clears it.
    assert!(reduce(&mut st, Cancel, &ctx).is_empty());
    assert!(st.pick.is_none());
    // A digit selects; leaving the session clears it.
    assert!(reduce(&mut st, AnswerOption(2), &ctx).is_empty());
    assert!(st.pick.is_some());
    reduce(&mut st, Select(sid("b")), &ctx);
    assert!(st.pick.is_none());
    // b has no prompt: a digit does nothing (no command, nothing selected).
    assert!(reduce(&mut st, AnswerOption(1), &ctx).is_empty());
    assert!(st.pick.is_none());
}

/// A digit chord is an answer key and nothing else: no other action is bound to a digit in
/// Normal mode, so outside a question a digit cannot do anything.
#[test]
fn no_digit_chord_outside_a_question() {
    let km = Keymap::defaults();
    for n in 0..=9u8 {
        let a = km.resolve(&KeyChord::plain(&n.to_string()), &Mode::Normal);
        match a {
            None => assert_eq!(n, 0),
            Some(AnswerOption(m)) => assert_eq!(m, n),
            Some(other) => panic!("digit {n} is bound to {other:?}"),
        }
    }
}
