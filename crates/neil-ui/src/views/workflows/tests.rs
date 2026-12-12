//! Tests of the Workflows lens body: rows, selection, levels, filter, output window and
//! the empty states (stage-spec §9.5, §17 rows 28, 29, 33).
use super::*;
use crate::keymap::Keymap;

const NOW: i64 = 1_000_000;

fn step(id: &str, status: &str, lines: usize) -> Step {
    Step {
        id: id.into(),
        attempt: 1,
        status: status.into(),
        started: NOW - 600,
        ended: Some(NOW - 540),
        error: (status == "failed").then(|| "exit 1".into()),
        results: vec![("pages".into(), "12".into())],
        output: (0..lines).map(|i| format!("{id} line {i}")).collect(),
        output_total: lines,
    }
}

fn run(id: &str, status: &str, ago: i64, steps: Option<Vec<Step>>) -> Run {
    Run {
        id: id.into(),
        trigger: "schedule".into(),
        status: status.into(),
        dry_run: false,
        started: NOW - ago,
        ended: (status != "running").then_some(NOW - ago + 90),
        error: None,
        steps,
    }
}

fn wf(name: &str, rule: &str, runs: Vec<Run>) -> Workflow {
    Workflow {
        name: name.into(),
        description: format!("{name} does a thing"),
        rule: rule.into(),
        enabled: true,
        next: if rule.is_empty() {
            String::new()
        } else {
            "next 2026-12-09 02:30 UTC".into()
        },
        problem: String::new(),
        runs,
    }
}

fn data() -> Data {
    Data {
        items: vec![
            wf(
                "nightly-docs",
                "cron 30 2 * * * UTC",
                vec![
                    run(
                        "run-a2",
                        "ok",
                        7200,
                        Some(vec![step("fetch", "ok", 3), step("build", "ok", 90)]),
                    ),
                    run("run-a1", "failed", 90_000, None),
                ],
            ),
            wf(
                "release-notes",
                "",
                vec![run(
                    "run-b1",
                    "failed",
                    900,
                    Some(vec![step("publish", "failed", 2)]),
                )],
            ),
            wf("empty-one", "every 6h", vec![]),
        ],
        dir: "/home/u/.config/neil/workflows".into(),
        error: None,
        loaded: true,
    }
}

fn state() -> (Data, State) {
    let mut s = State::default();
    s.opened();
    (data(), s)
}

fn press(d: &Data, s: &mut State, a: Act) -> Out {
    reduce(d, s, a, NOW)
}

#[test]
fn rows_name_the_schedule_and_the_last_run() {
    let (d, s) = state();
    let rows = rows_in(&d, &[], &s, NOW);
    assert_eq!(rows.len(), 3);
    assert_eq!(rows[0].key, "nightly-docs");
    assert_eq!(rows[0].detail, "daily 02:30 UTC · ok 2h ago");
    assert_eq!(rows[1].detail, "manual · failed 15m ago");
    assert_eq!(rows[2].detail, "every 6h · never run");
}

#[test]
fn a_workflow_that_cannot_run_says_why() {
    let mut d = data();
    d.items[0].problem = "step 2: unknown kind".into();
    let rows = workflow_rows(&d, &[], NOW);
    assert_eq!(rows[0].detail, "cannot run · step 2: unknown kind");
}

#[test]
fn opening_selects_the_first_row_at_the_top_level() {
    let (d, mut s) = state();
    s.wf.sel = 2;
    s.level = Level::Steps;
    s.opened();
    assert_eq!((s.level, s.wf.sel), (Level::Workflows, 0));
    assert!(s.want_load, "the app is asked to read the data");
    let w = selected_workflow(&d, &[], &s, NOW).unwrap();
    assert_eq!(w.name, "nightly-docs");
}

#[test]
fn row_keys_move_and_clamp() {
    let (d, mut s) = state();
    press(&d, &mut s, Act::Down);
    assert_eq!(s.wf.sel, 1);
    press(&d, &mut s, Act::End);
    assert_eq!(s.wf.sel, 2);
    press(&d, &mut s, Act::Down);
    assert_eq!(s.wf.sel, 2, "stops at the last row");
    press(&d, &mut s, Act::Home);
    press(&d, &mut s, Act::Up);
    assert_eq!(s.wf.sel, 0);
    press(&d, &mut s, Act::PageDown);
    assert_eq!(s.wf.sel, 2);
}

#[test]
fn enter_goes_down_a_level_and_esc_comes_back() {
    let (d, mut s) = state();
    press(&d, &mut s, Act::Open);
    assert_eq!(s.level, Level::Runs);
    let rows = rows_in(&d, &[], &s, NOW);
    assert_eq!(rows.len(), 2);
    assert_eq!(rows[0].text, "✓ ok · 2h ago");
    press(&d, &mut s, Act::Open);
    assert_eq!(s.level, Level::Steps);
    assert_eq!(rows_in(&d, &[], &s, NOW).len(), 2);
    assert_eq!(press(&d, &mut s, Act::Back), Out::Done);
    assert_eq!(s.level, Level::Runs);
    assert_eq!(press(&d, &mut s, Act::Back), Out::Done);
    assert_eq!(s.level, Level::Workflows);
    assert_eq!(
        press(&d, &mut s, Act::Back),
        Out::Bottom,
        "the lens is left at the top"
    );
}

#[test]
fn a_level_with_nothing_to_open_is_not_entered() {
    let (d, mut s) = state();
    // The workflow with no runs.
    press(&d, &mut s, Act::End);
    press(&d, &mut s, Act::Open);
    assert_eq!(s.level, Level::Workflows);
    // The older run, whose steps were not loaded.
    press(&d, &mut s, Act::Home);
    press(&d, &mut s, Act::Open);
    press(&d, &mut s, Act::Down);
    press(&d, &mut s, Act::Open);
    assert_eq!(s.level, Level::Runs);
    let lines = detail_lines(&d, &[], &s, NOW);
    assert!(lines.iter().any(|l| l.text.contains("not loaded")));
}

#[test]
fn the_selection_of_a_level_is_kept_when_it_is_left() {
    let (d, mut s) = state();
    press(&d, &mut s, Act::Down);
    press(&d, &mut s, Act::Open);
    press(&d, &mut s, Act::Back);
    assert_eq!(s.wf.sel, 1);
    assert_eq!(
        selected_workflow(&d, &[], &s, NOW).unwrap().name,
        "release-notes"
    );
}

#[test]
fn filter_narrows_the_workflows_and_restarts_the_selection() {
    let (d, mut s) = state();
    press(&d, &mut s, Act::End);
    s.set_filter("release");
    assert_eq!((s.level, s.wf.sel), (Level::Workflows, 0));
    let shown = list::view(&workflow_rows(&d, &[], NOW), &s.wf);
    assert_eq!(shown.len(), 1);
    assert_eq!(shown[0].row.key, "release-notes");
    // The schedule is found too.
    s.set_filter("every");
    let shown = list::view(&workflow_rows(&d, &[], NOW), &s.wf);
    assert_eq!(shown[0].row.key, "empty-one");
}

#[test]
fn a_filter_with_no_match_says_so_and_keeps_the_text() {
    let (d, mut s) = state();
    s.set_filter("zzz");
    let e = empty(&d, &s);
    assert_eq!(e.body, "No match for “zzz” in 3 workflows.");
    assert_eq!(s.wf.filter.text, "zzz");
}

#[test]
fn no_workflows_names_the_folder() {
    let d = Data {
        loaded: true,
        dir: "/w".into(),
        ..Data::default()
    };
    let e = empty(&d, &State::default());
    assert_eq!(e.body, "No workflows. They live in /w (docs/WORKFLOWS.md).");
    let not_yet = empty(&Data::default(), &State::default());
    assert_eq!(not_yet.body, "Reading the workflows…");
}

#[test]
fn reload_asks_the_app_to_read_again() {
    let (d, mut s) = state();
    assert_eq!(press(&d, &mut s, Act::Reload), Out::Reload);
}

#[test]
fn output_is_windowed_and_cut() {
    let mut d = data();
    let long = "x".repeat(MAX_COLS * 2);
    let st = &mut d.items[0].runs[0].steps.as_mut().unwrap()[1];
    st.output[0] = long;
    st.output_total = 90 + 500;
    let mut s = State::default();
    s.opened();
    press(&d, &mut s, Act::Open);
    press(&d, &mut s, Act::Open);
    press(&d, &mut s, Act::Down);
    let lines = detail_lines(&d, &[], &s, NOW);
    let out: Vec<_> = lines.iter().filter(|l| l.indent == 1).collect();
    assert_eq!(out.len(), WINDOW);
    assert_eq!(out[0].text.chars().count(), MAX_COLS);
    assert!(out[0].text.ends_with('…'));
    let head = lines.iter().find(|l| l.text.starts_with("Output")).unwrap();
    assert_eq!(
        head.text,
        format!(
            "Output, lines 501–{} of 590 · 500 earlier lines are not kept",
            500 + WINDOW
        )
    );
    // `]` pages the window; it stops at the end.
    press(&d, &mut s, Act::OutDown);
    assert_eq!(s.out_top, WINDOW);
    for _ in 0..10 {
        press(&d, &mut s, Act::OutDown);
    }
    assert_eq!(s.out_top, 90 - WINDOW);
    press(&d, &mut s, Act::OutUp);
    assert_eq!(s.out_top, 90 - 2 * WINDOW);
    // A new row restarts the window.
    press(&d, &mut s, Act::Up);
    assert_eq!(s.out_top, 0);
}

#[test]
fn a_step_with_no_output_says_so() {
    let mut d = data();
    d.items[0].runs[0].steps.as_mut().unwrap()[0].output.clear();
    let mut s = State::default();
    s.opened();
    press(&d, &mut s, Act::Open);
    press(&d, &mut s, Act::Open);
    let lines = detail_lines(&d, &[], &s, NOW);
    assert!(lines.iter().any(|l| l.text == "This step wrote no output."));
}

#[test]
fn the_screen_is_one_body_with_a_bounded_node_count() {
    let mut ui = UiState {
        stage_clock: NOW,
        ..UiState::default()
    };
    let mut big = data();
    // A long log and many workflows: the body stays bounded.
    big.items[0].runs[0].steps.as_mut().unwrap()[1] = step("build", "ok", MAX_OUT);
    for i in 0..MAX_WORKFLOWS {
        big.items.push(wf(&format!("w{i}"), "", vec![]));
    }
    ui.hub.data.workflows = big;
    ui.hub.workflows.opened();
    let km = Keymap::defaults();
    let scr = screen(&ui, &km);
    assert_eq!(
        (scr.view, scr.name, scr.label),
        (None, "workflows", "Workflows")
    );
    assert_eq!(scr.rows[0].row.key, "nightly-docs");
    assert!(scr.rows[0].selected);
    assert!(scr.empty.is_none());
    let mut s = ui.hub.workflows.clone();
    press(&ui.hub.data.workflows, &mut s, Act::Open);
    press(&ui.hub.data.workflows, &mut s, Act::Open);
    press(&ui.hub.data.workflows, &mut s, Act::Down);
    ui.hub.workflows = s;
    let scr = screen(&ui, &km);
    assert!(scr.lines.len() <= WINDOW + 12, "{} lines", scr.lines.len());
    assert_eq!(scr.title, "nightly-docs · build");
}

#[test]
fn a_failed_load_keeps_the_last_known_rows() {
    let mut ui = UiState::default();
    ui.hub.data.workflows = Data {
        error: Some("database is locked".into()),
        ..data()
    };
    ui.hub.workflows.opened();
    let scr = screen(&ui, &Keymap::defaults());
    assert_eq!(scr.rows.len(), 3);
    assert!(scr.error.unwrap().contains("database is locked"));
}

fn routine(name: &str, week: usize, failed: usize) -> Sched {
    Sched {
        trigger: format!("trig_{name}"),
        name: name.into(),
        week,
        failed_week: failed,
        last_verdict: "ok".into(),
        last_at: NOW - 60,
        last_session: "session_01X".into(),
    }
}

/// Z: the lens opens on the first routine (its detail shows), not on the empty group head.
#[test]
fn opens_on_the_first_routine_not_the_group_head() {
    let (d, mut s) = state();
    let sched = vec![routine("Issue sweep", 2, 1)];
    s.land(&d, &sched, NOW);
    let row = list::selected(&workflow_rows(&d, &sched, NOW), &s.wf).unwrap();
    assert_eq!(row.key, "nightly-docs");
    assert!(!detail_lines(&d, &sched, &s, NOW).is_empty());
    // Up from there selects the head: it is a row of its own once a key was pressed.
    reduce_with(&d, &sched, &mut s, Act::Up, NOW);
    assert_eq!(selected_key(&d, &sched, &s, NOW), SCHED_KEY);
}

/// Z: the head of Scheduled sums its rows: runs this week, failures, the next runs, and
/// "schedule on claude.ai" for a cloud routine (Neil never asks claude.ai for it).
#[test]
fn the_scheduled_head_shows_a_summary() {
    let (d, mut s) = state();
    let sched = vec![routine("Issue sweep", 2, 1)];
    s.fresh = false;
    assert_eq!(selected_key(&d, &sched, &s, NOW), SCHED_KEY);
    assert_eq!(title_of(&d, &sched, &s, NOW), "Scheduled");
    let text: Vec<String> = detail_lines(&d, &sched, &s, NOW)
        .iter()
        .map(DetailLine::plain)
        .collect();
    let all = text.join("\n");
    // nightly-docs: two runs in the week, one failed; the routine two, one failed.
    assert!(all.contains("4 runs · 2 failed"), "{all}");
    assert!(all.contains("3 scheduled"), "{all}");
    assert!(all.contains("Issue sweep · schedule on claude.ai"), "{all}");
    assert!(all.contains("nightly-docs · Wed 9 Dec 02:30 UTC"), "{all}");
    assert!(!all.contains("cron"), "{all}");
}
