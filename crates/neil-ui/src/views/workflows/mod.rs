//! The Workflows lens body (stage-spec §9.5, §12.4, §17 row 33; PLAN task 15.1): the
//! workflows with their schedule and last run, the runs of one workflow, the steps of one
//! run and the output of one step. There is no classic tab for it and no `ViewId`: the
//! classic layout is untouched. The stage lens draws [`screen`] through the one
//! `ViewScreen`, like the hub lenses, so the body is a list, a detail and no new component.
//!
//! - **Data** ([`Data`]). Loaded by the app off the UI thread (`HubHooks::workflows`, the
//!   desktop's `hub/workflows.rs`) on `r`, on opening the lens and on a Feed change. A
//!   bounded snapshot: at most [`MAX_RUNS`] runs a workflow, the steps of the newest
//!   [`STEP_RUNS`] of them, the last [`MAX_OUT`] lines of each step. A run whose steps were
//!   not loaded says so in its detail; nothing is read on the UI thread.
//! - **Levels** ([`Level`]). The list is one level at a time: workflows, then the runs of
//!   the selected workflow (`Enter`), then the steps of the selected run (`Enter`). The
//!   centre shows what the selected row holds: a workflow's schedule and recent runs, a
//!   run's steps, a step's output. `Esc` goes up one level; at the top it leaves the lens.
//! - **Output.** The output of a step is the workflow's own text. It is drawn as plain
//!   lines, [`WINDOW`] at a time, each cut at [`MAX_COLS`] characters; `[` `]` page the
//!   window. The node count of the body stays under the budget whatever the log.
//! - **Filter.** `/` filters the workflows by name, schedule and last run (the filter of
//!   the lens, [`State::set_filter`]); it applies to the top level only.
//! - **Keys** are the shared ones of the lens ([`Act`], mapped in `stage::wf_lens`): row
//!   keys, `Enter`, `Esc`, `/`, `r`. Nothing here writes or runs anything.
//! - **Ages** are made from `UiState::stage_clock` (I22), never from the wall clock.
use crate::keymap::Keymap;
use crate::lineedit::LineEdit;
use crate::model::UiState;
use crate::routines::Sched;
use crate::stage::age::age_short;
use crate::view::{EmptyState, Hint};
use crate::views::{DetailLine, LineStyle, Screen, list};

pub mod cron;

/// Runs kept for each workflow.
pub const MAX_RUNS: usize = 8;
/// Of those, the newest this many carry their steps and output.
pub const STEP_RUNS: usize = 4;
/// Output lines kept for a step (its last lines).
pub const MAX_OUT: usize = 200;
/// Output lines drawn at once.
pub const WINDOW: usize = 30;
/// Characters of an output line drawn.
pub const MAX_COLS: usize = 200;
/// Workflows listed.
pub const MAX_WORKFLOWS: usize = 200;
/// Rows a `PgUp` or `PgDn` moves.
const PAGE: i32 = 10;

/// One step of a run, with its output.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Step {
    pub id: String,
    pub attempt: u32,
    pub status: String,
    pub started: i64,
    pub ended: Option<i64>,
    pub error: Option<String>,
    /// What the step returned, as `name`, short text (a result of the step, not a log).
    pub results: Vec<(String, String)>,
    /// The last lines of the step's output (at most [`MAX_OUT`]).
    pub output: Vec<String>,
    /// Lines the step wrote in all.
    pub output_total: usize,
}

/// One run of a workflow.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Run {
    pub id: String,
    pub trigger: String,
    pub status: String,
    pub dry_run: bool,
    pub started: i64,
    pub ended: Option<i64>,
    pub error: Option<String>,
    /// `None`: the steps of this run were not loaded (an older run).
    pub steps: Option<Vec<Step>>,
}

/// A workflow file with its schedule and recent runs, newest run first.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Workflow {
    pub name: String,
    pub description: String,
    /// The schedule as the file says it (`cron 30 2 * * * UTC`, `every 6h`); empty: manual.
    pub rule: String,
    /// Whether the schedule fires (the file's flag and the person's toggle).
    pub enabled: bool,
    /// `next 2026-12-09 02:30 UTC`, `off`, or why there is none; empty without a schedule.
    pub next: String,
    /// Why the workflow cannot run (a load error, untrusted); empty: it can.
    pub problem: String,
    pub runs: Vec<Run>,
}

/// What the app loaded.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Data {
    pub items: Vec<Workflow>,
    /// Where the workflow files live (the empty state names it).
    pub dir: String,
    /// Why the load failed; the last known items stay.
    pub error: Option<String>,
    /// The first load has come in.
    pub loaded: bool,
}

/// Which list the lens shows.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Level {
    #[default]
    Workflows,
    Runs,
    Steps,
}

/// The keys of the lens (§12.4), as the reducer reads them.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Act {
    Down,
    Up,
    Home,
    End,
    PageDown,
    PageUp,
    /// `Enter`: one level down.
    Open,
    /// `Esc`: one level up.
    Back,
    /// `[` `]`: the output window up, down.
    OutUp,
    OutDown,
    /// `r`.
    Reload,
    /// `Alt+Enter`: the routine on claude.ai.
    OpenWeb,
}

/// What a key did.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Out {
    /// Handled inside the lens.
    Done,
    /// The app loads the data again.
    Reload,
    /// `Esc` at the top level: nothing to peel here.
    Bottom,
    /// Open this cloud session (the last run of a routine) on claude.ai.
    OpenRun(String),
    /// Open this routine on claude.ai (its schedule is there).
    OpenRoutine(String),
    /// Open the claude.ai session list.
    OpenHome,
}

/// The state of the lens: the level, the selection of each level, the output window.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct State {
    pub level: Level,
    /// Workflows; its filter is the lens filter.
    pub wf: list::ListState,
    pub run: list::ListState,
    pub step: list::ListState,
    /// First output line drawn.
    pub out_top: usize,
    /// The app is asked to load the data: set when the lens opens and by `r`, cleared by
    /// [`crate::views::Hub::set_workflows`]. The app reads it on its tick.
    pub want_load: bool,
    /// Opened and no key yet: a group head at the selection is passed for its first row,
    /// so the lens opens on the first routine with its detail (the data may come later).
    pub fresh: bool,
}

impl State {
    /// The lens was opened (§9.1): the first workflow, the top level.
    pub fn opened(&mut self) {
        self.level = Level::Workflows;
        self.wf.sel = 0;
        self.run.sel = 0;
        self.step.sel = 0;
        self.out_top = 0;
        self.want_load = true;
        self.fresh = true;
    }

    /// [`State::fresh`]: the selection on the first row under a group head at the top.
    fn land(&mut self, d: &Data, sched: &[Sched], now: i64) {
        if !self.fresh || self.level != Level::Workflows {
            return;
        }
        let vis = list::visible(&workflow_rows(d, sched, now), &self.wf);
        let at = self.wf.sel.min(vis.len().saturating_sub(1));
        if vis.get(at).is_some_and(|r| r.header) && at + 1 < vis.len() {
            self.wf.sel = at + 1;
        }
    }

    /// The text of the lens filter changed: the workflows narrow, the selection restarts.
    pub fn set_filter(&mut self, text: &str) {
        if self.wf.filter.text != text {
            self.wf.filter = LineEdit::with_text(text, false);
        }
        self.wf.editing = false;
        self.wf.sel = 0;
        self.level = Level::Workflows;
        self.out_top = 0;
    }

    fn list(&self) -> &list::ListState {
        match self.level {
            Level::Workflows => &self.wf,
            Level::Runs => &self.run,
            Level::Steps => &self.step,
        }
    }

    fn list_mut(&mut self) -> &mut list::ListState {
        match self.level {
            Level::Workflows => &mut self.wf,
            Level::Runs => &mut self.run,
            Level::Steps => &mut self.step,
        }
    }
}

/// Age text for a row: `2h`, `5m`, `now` under ten seconds.
fn ago(t: i64, now: i64) -> String {
    if t <= 0 {
        return String::new();
    }
    if now - t < crate::stage::age::STEP {
        return "now".into();
    }
    age_short(t, now)
}

/// `42s`, `3m 05s`, `1h 02m`.
fn duration(from: i64, to: i64) -> String {
    let d = (to - from).max(0);
    match d {
        0..=59 => format!("{d}s"),
        60..=3599 => format!("{}m {:02}s", d / 60, d % 60),
        _ => format!("{}h {:02}m", d / 3600, d % 3600 / 60),
    }
}

fn run_time(r: &Run, now: i64) -> String {
    match r.ended {
        Some(e) => duration(r.started, e),
        None if r.status == "running" => duration(r.started, now.max(r.started)),
        None => String::new(),
    }
}

/// The word of a status in a list: the stored one.
fn word(s: &str) -> &str {
    if s.is_empty() { "unknown" } else { s }
}

/// A mark that is not colour alone (§15): `✓` ok, `✗` failed, `…` running, `·` else.
fn mark(status: &str) -> &'static str {
    match status {
        "ok" | "done" | "success" => "✓",
        "failed" | "error" => "✗",
        "running" => "…",
        _ => "·",
    }
}

/// The last run of `w` as a short phrase.
fn last_run(w: &Workflow, now: i64) -> String {
    match w.runs.first() {
        None => "never run".into(),
        Some(r) if r.status == "running" => format!("running {}", ago(r.started, now)),
        Some(r) => format!("{} {} ago", word(&r.status), ago(r.started, now)),
    }
}

/// The schedule of `w` as a short phrase for a row.
fn schedule_of(w: &Workflow) -> String {
    match (w.rule.is_empty(), w.enabled) {
        (true, _) => "manual".into(),
        (false, true) => cron::words(&w.rule),
        (false, false) => format!("{} (off)", cron::words(&w.rule)),
    }
}

/// The rows of the top level, before the filter.
fn workflow_rows(d: &Data, sched: &[Sched], now: i64) -> Vec<list::Row> {
    let mut rows: Vec<list::Row> = d
        .items
        .iter()
        .map(|w| {
            let mut r = list::Row::new(&w.name, &w.name);
            r.detail = if w.problem.is_empty() {
                format!("{} · {}", schedule_of(w), last_run(w, now))
            } else {
                format!("cannot run · {}", w.problem)
            };
            r
        })
        .collect();
    group_rows(&mut rows, d, sched, now);
    rows
}

fn run_rows(w: &Workflow, now: i64) -> Vec<list::Row> {
    w.runs
        .iter()
        .map(|r| {
            let mut row = list::Row::new(
                &r.id,
                format!(
                    "{} {} · {} ago",
                    mark(&r.status),
                    word(&r.status),
                    ago(r.started, now)
                ),
            );
            let dry = if r.dry_run { " · dry run" } else { "" };
            row.detail = format!("{} · {}{dry}", r.trigger, run_time(r, now)).replace(" · ·", " ·");
            row
        })
        .collect()
}

fn step_key(s: &Step) -> String {
    format!("{}#{}", s.id, s.attempt)
}

fn step_rows(r: &Run, now: i64) -> Vec<list::Row> {
    r.steps
        .iter()
        .flatten()
        .map(|s| {
            let again = if s.attempt > 1 {
                format!(" (try {})", s.attempt)
            } else {
                String::new()
            };
            let mut row =
                list::Row::new(step_key(s), format!("{} {}{again}", mark(&s.status), s.id));
            let end = s.ended.unwrap_or(now.max(s.started));
            row.detail = format!("{} · {}", word(&s.status), duration(s.started, end));
            row
        })
        .collect()
}

/// The selected workflow of the top level (after the filter).
fn selected_workflow<'a>(
    d: &'a Data,
    sched: &[Sched],
    s: &State,
    now: i64,
) -> Option<&'a Workflow> {
    let row = list::selected(&workflow_rows(d, sched, now), &s.wf)?;
    d.items.iter().find(|w| w.name == row.key)
}

const HOME_KEY: &str = "rt:home";

fn selected_key(d: &Data, sched: &[Sched], s: &State, now: i64) -> String {
    list::selected(&workflow_rows(d, sched, now), &s.wf).map_or_else(String::new, |r| r.key)
}

/// The selected routine row of the top level.
fn selected_sched(d: &Data, sched: &[Sched], s: &State, now: i64) -> Option<Sched> {
    let key = selected_key(d, sched, s, now);
    let t = key.strip_prefix("rt:")?;
    sched.iter().find(|x| x.trigger == t).cloned()
}

/// `no runs`, `one run`, `4 runs` with `this week`.
fn runs_week(n: usize) -> String {
    match n {
        0 => "no runs this week".into(),
        1 => "one run this week".into(),
        n => format!("{n} runs this week"),
    }
}

/// `4 runs this week · last failed 2h 0m ago`, the detail of a routine row.
fn sched_detail(x: &Sched, now: i64) -> String {
    let age = match crate::stage::age::age_text(x.last_at, now) {
        a if a.is_empty() => String::new(),
        a => format!(" {a} ago"),
    };
    format!(
        "{} · last {}{age}",
        runs_week(x.week),
        word(&x.last_verdict)
    )
}

fn sched_lines(x: &Sched, now: i64) -> Vec<DetailLine> {
    vec![
        field("Runs", sched_detail(x, now)),
        field("Schedule", "schedule on claude.ai"),
        plain("Enter opens the last run. Alt+Enter opens the routine on claude.ai."),
    ]
}

/// Group the rows (D1): scheduled workflows and cloud routines under "Scheduled", the rest
/// under "Manual". With no cloud routine the list stays flat (each row says its schedule).
fn group_rows(rows: &mut Vec<list::Row>, d: &Data, sched: &[Sched], now: i64) {
    let is_sched = |w: &Workflow| !w.rule.is_empty();
    if sched.is_empty() {
        return;
    }
    let mut out = vec![];
    let head = |key: &str, text: &str| {
        let mut h = list::Row::new(key, text);
        h.header = true;
        h
    };
    out.push(head(SCHED_KEY, "Scheduled"));
    for (w, r) in d.items.iter().zip(rows.iter()) {
        if is_sched(w) {
            let mut r = r.clone();
            r.group = Some("hdr:scheduled".into());
            out.push(r);
        }
    }
    for x in sched {
        let mut r = list::Row::new(format!("rt:{}", x.trigger), x.name.clone());
        r.detail = sched_detail(x, now);
        r.group = Some("hdr:scheduled".into());
        out.push(r);
    }
    let mut f = list::Row::new(HOME_KEY, "Other routines are on claude.ai");
    f.group = Some("hdr:scheduled".into());
    out.push(f);
    if d.items.iter().any(|w| !is_sched(w)) {
        out.push(head(MANUAL_KEY, "Manual"));
        for (w, r) in d.items.iter().zip(rows.iter()) {
            if !is_sched(w) {
                let mut r = r.clone();
                r.group = Some("hdr:manual".into());
                out.push(r);
            }
        }
    }
    *rows = out;
}

/// The selected run of the workflow in focus.
fn selected_run<'a>(w: &'a Workflow, s: &State, now: i64) -> Option<&'a Run> {
    let row = list::selected(&run_rows(w, now), &s.run)?;
    w.runs.iter().find(|r| r.id == row.key)
}

fn selected_step<'a>(r: &'a Run, s: &State, now: i64) -> Option<&'a Step> {
    let row = list::selected(&step_rows(r, now), &s.step)?;
    r.steps.iter().flatten().find(|x| step_key(x) == row.key)
}

/// The rows of the level in focus, before the filter of the top level.
pub fn rows(ui: &UiState) -> Vec<list::Row> {
    let sched = crate::routines::scheduled(&ui.hub.data.feed.routines, ui.stage_clock);
    rows_in(
        &ui.hub.data.workflows,
        &sched,
        &ui.hub.workflows,
        ui.stage_clock,
    )
}

fn rows_in(d: &Data, sched: &[Sched], s: &State, now: i64) -> Vec<list::Row> {
    match s.level {
        Level::Workflows => workflow_rows(d, sched, now),
        Level::Runs => selected_workflow(d, sched, s, now)
            .map(|w| run_rows(w, now))
            .unwrap_or_default(),
        Level::Steps => selected_workflow(d, sched, s, now)
            .and_then(|w| selected_run(w, s, now))
            .map(|r| step_rows(r, now))
            .unwrap_or_default(),
    }
}

/// One key of the lens. The selection of a level is clamped to its rows; a level with no
/// row to open is not entered.
pub fn reduce(d: &Data, s: &mut State, a: Act, now: i64) -> Out {
    reduce_with(d, &[], s, a, now)
}

/// [`reduce`] with the scheduled cloud routines of the lens (D1).
pub fn reduce_with(d: &Data, sched: &[Sched], s: &mut State, a: Act, now: i64) -> Out {
    s.land(d, sched, now);
    s.fresh = false;
    let rows = rows_in(d, sched, s, now);
    let n = list::visible(&rows, s.list()).len();
    let last = n.saturating_sub(1) as i64;
    let at = s.list().sel.min(n.saturating_sub(1)) as i64;
    let moved = |s: &mut State, to: i64| {
        s.list_mut().sel = to.clamp(0, last) as usize;
        // A new row restarts the window of the output.
        s.out_top = 0;
    };
    match a {
        Act::Down => moved(s, at + 1),
        Act::Up => moved(s, at - 1),
        Act::Home => moved(s, 0),
        Act::End => moved(s, last),
        Act::PageDown => moved(s, at + i64::from(PAGE)),
        Act::PageUp => moved(s, at - i64::from(PAGE)),
        Act::Open => {
            if n == 0 {
                return Out::Done;
            }
            if s.level == Level::Workflows {
                if let Some(x) = selected_sched(d, sched, s, now) {
                    return Out::OpenRun(x.last_session);
                }
                if selected_key(d, sched, s, now) == HOME_KEY {
                    return Out::OpenHome;
                }
            }
            match s.level {
                Level::Workflows
                    if selected_workflow(d, sched, s, now).is_some_and(|w| !w.runs.is_empty()) =>
                {
                    s.level = Level::Runs;
                    s.run.sel = 0;
                }
                Level::Runs => {
                    let has = selected_workflow(d, sched, s, now)
                        .and_then(|w| selected_run(w, s, now))
                        .is_some_and(|r| r.steps.as_ref().is_some_and(|x| !x.is_empty()));
                    if has {
                        s.level = Level::Steps;
                        s.step.sel = 0;
                    }
                }
                _ => {}
            }
            s.out_top = 0;
        }
        Act::Back => {
            s.out_top = 0;
            match s.level {
                Level::Workflows => return Out::Bottom,
                Level::Runs => s.level = Level::Workflows,
                Level::Steps => s.level = Level::Runs,
            }
        }
        Act::OutDown | Act::OutUp => {
            let total = match s.level {
                Level::Steps => selected_workflow(d, sched, s, now)
                    .and_then(|w| selected_run(w, s, now))
                    .and_then(|r| selected_step(r, s, now))
                    .map_or(0, |x| x.output.len()),
                _ => 0,
            };
            let top = s.out_top as i64 + if a == Act::OutDown { 1 } else { -1 } * WINDOW as i64;
            let max = total.saturating_sub(WINDOW) as i64;
            s.out_top = top.clamp(0, max) as usize;
        }
        Act::Reload => return Out::Reload,
        Act::OpenWeb => {
            return match (s.level, selected_sched(d, sched, s, now)) {
                (Level::Workflows, Some(x)) => Out::OpenRoutine(x.trigger),
                (Level::Workflows, None) if selected_key(d, sched, s, now) == HOME_KEY => {
                    Out::OpenHome
                }
                _ => Out::Done,
            };
        }
    }
    Out::Done
}

fn field(label: &str, text: impl Into<String>) -> DetailLine {
    DetailLine::field(label, text)
}

fn plain(text: impl Into<String>) -> DetailLine {
    DetailLine::new(LineStyle::Plain, text)
}

fn clip(s: &str) -> String {
    if s.chars().count() <= MAX_COLS {
        return s.to_string();
    }
    let mut t: String = s.chars().take(MAX_COLS - 1).collect();
    t.push('…');
    t
}

fn workflow_lines(w: &Workflow, now: i64) -> Vec<DetailLine> {
    let mut v = vec![];
    if !w.description.is_empty() {
        v.push(plain(clip(&w.description)));
    }
    v.push(field("Schedule", schedule_of(w)));
    if !w.next.is_empty() {
        v.push(field("Next", cron::next_words(&w.next)));
    }
    if !w.problem.is_empty() {
        v.push(field("Cannot run", clip(&w.problem)));
    }
    v.push(field("Last run", last_run(w, now)));
    v.push(DetailLine::new(LineStyle::Plain, ""));
    if w.runs.is_empty() {
        v.push(plain(
            "No runs yet. Start it from the palette, or wait for its schedule.",
        ));
        return v;
    }
    v.push(plain(format!("Runs (newest {})", w.runs.len())));
    for r in &w.runs {
        v.push(
            plain(format!(
                "{} {} · {} ago · {}",
                mark(&r.status),
                word(&r.status),
                ago(r.started, now),
                r.trigger
            ))
            .indent(1),
        );
    }
    v.push(plain("Enter opens the runs."));
    v
}

fn run_lines(r: &Run, now: i64) -> Vec<DetailLine> {
    let mut v = vec![
        field("Status", format!("{} {}", mark(&r.status), word(&r.status))),
        field(
            "Trigger",
            format!("{}{}", r.trigger, if r.dry_run { " (dry run)" } else { "" }),
        ),
        field("Started", format!("{} ago", ago(r.started, now))),
        field("Took", run_time(r, now)),
    ];
    if let Some(e) = r.error.as_deref().filter(|e| !e.is_empty()) {
        v.push(field("Error", clip(e)));
    }
    v.push(plain(""));
    match &r.steps {
        None => v.push(plain(
            "The steps of this run are not loaded (only the newest runs keep them).",
        )),
        Some(s) if s.is_empty() => v.push(plain("This run recorded no steps.")),
        Some(s) => {
            v.push(plain(format!("Steps ({})", s.len())));
            for x in s {
                let end = x.ended.unwrap_or(now.max(x.started));
                v.push(
                    plain(format!(
                        "{} {} · {}",
                        mark(&x.status),
                        x.id,
                        duration(x.started, end)
                    ))
                    .indent(1),
                );
            }
            v.push(plain("Enter opens the steps."));
        }
    }
    v
}

fn step_lines(x: &Step, top: usize, now: i64) -> Vec<DetailLine> {
    let end = x.ended.unwrap_or(now.max(x.started));
    let mut v = vec![
        field("Status", format!("{} {}", mark(&x.status), word(&x.status))),
        field("Took", duration(x.started, end)),
    ];
    if x.attempt > 1 {
        v.push(field("Try", x.attempt.to_string()));
    }
    if let Some(e) = x.error.as_deref().filter(|e| !e.is_empty()) {
        v.push(field("Error", clip(e)));
    }
    for (k, val) in x.results.iter().take(8) {
        v.push(field(k, clip(val)));
    }
    v.push(plain(""));
    if x.output.is_empty() {
        v.push(plain("This step wrote no output."));
        return v;
    }
    let top = top.min(x.output.len().saturating_sub(1));
    let to = (top + WINDOW).min(x.output.len());
    let cut = x.output_total.saturating_sub(x.output.len());
    let from_line = cut + top + 1;
    let to_line = cut + to;
    let more = if cut > 0 && top == 0 {
        format!(" · {cut} earlier lines are not kept")
    } else {
        String::new()
    };
    v.push(plain(format!(
        "Output, lines {from_line}–{to_line} of {}{more}",
        x.output_total
    )));
    for l in &x.output[top..to] {
        v.push(plain(clip(l)).indent(1));
    }
    if to < x.output.len() {
        v.push(plain("] shows the next lines."));
    }
    v
}

const SCHED_KEY: &str = "hdr:scheduled";
const MANUAL_KEY: &str = "hdr:manual";

/// `9 runs`, `one run`, `no runs`.
fn runs_n(n: usize) -> String {
    match n {
        0 => "no runs".into(),
        1 => "one run".into(),
        n => format!("{n} runs"),
    }
}

/// The runs of `w` in the last seven days, and of those the failed ones.
fn week_of(w: &Workflow, now: i64) -> (usize, usize) {
    let r = w
        .runs
        .iter()
        .filter(|r| now - r.started <= crate::routines::WEEK_SECS);
    r.fold((0, 0), |(n, f), r| {
        (n + 1, f + usize::from(r.status == "failed"))
    })
}

/// The detail of a group head (Z): the runs of its rows this week, the failures, and when
/// each scheduled row runs next (`schedule on claude.ai` for a cloud routine: Neil never
/// asks claude.ai for it).
fn group_lines(key: &str, d: &Data, sched: &[Sched], now: i64) -> Vec<DetailLine> {
    let scheduled = key == SCHED_KEY;
    let ws: Vec<&Workflow> = d
        .items
        .iter()
        .filter(|w| w.rule.is_empty() != scheduled)
        .collect();
    let (mut runs, mut failed) = ws.iter().fold((0, 0), |(n, f), w| {
        let (a, b) = week_of(w, now);
        (n + a, f + b)
    });
    if scheduled {
        runs += sched.iter().map(|x| x.week).sum::<usize>();
        failed += sched.iter().map(|x| x.failed_week).sum::<usize>();
    }
    let rows = ws.len() + if scheduled { sched.len() } else { 0 };
    let what = match (scheduled, rows) {
        (true, 1) => "1 scheduled".to_string(),
        (true, n) => format!("{n} scheduled"),
        (false, 1) => "1 run by hand".to_string(),
        (false, n) => format!("{n} run by hand"),
    };
    let fails = match failed {
        0 => "none failed".to_string(),
        n => format!("{n} failed"),
    };
    let mut v = vec![
        field("Rows", what),
        field("This week", format!("{} · {fails}", runs_n(runs))),
    ];
    if scheduled {
        v.push(plain(""));
        v.push(plain("Next runs"));
        for w in &ws {
            let next = match (w.enabled, w.next.is_empty()) {
                (false, _) => "off".to_string(),
                (true, true) => schedule_of(w),
                (true, false) => cron::next_words(&w.next)
                    .trim_start_matches("next ")
                    .to_string(),
            };
            v.push(plain(format!("{} · {next}", w.name)).indent(1));
        }
        for x in sched {
            v.push(plain(format!("{} · schedule on claude.ai", x.name)).indent(1));
        }
    } else {
        v.push(plain(""));
        v.push(plain("These run when you start them (“run a workflow”)."));
    }
    v
}

fn group_of(d: &Data, sched: &[Sched], s: &State, now: i64) -> Option<String> {
    if s.level != Level::Workflows {
        return None;
    }
    let k = selected_key(d, sched, s, now);
    (k == SCHED_KEY || k == MANUAL_KEY).then_some(k)
}

fn title_of(d: &Data, sched: &[Sched], s: &State, now: i64) -> String {
    match group_of(d, sched, s, now).as_deref() {
        Some(SCHED_KEY) => return "Scheduled".into(),
        Some(_) => return "Manual".into(),
        None => {}
    }
    if let Some(x) = selected_sched(d, sched, s, now) {
        return x.name;
    }
    let Some(w) = selected_workflow(d, sched, s, now) else {
        return "Workflows".into();
    };
    match s.level {
        Level::Workflows => w.name.clone(),
        Level::Runs => selected_run(w, s, now).map_or_else(
            || w.name.clone(),
            |r| format!("{} · run {}", w.name, short(&r.id)),
        ),
        Level::Steps => {
            let step = selected_workflow(d, sched, s, now)
                .and_then(|w| selected_run(w, s, now))
                .and_then(|r| selected_step(r, s, now));
            match step {
                Some(x) => format!("{} · {}", w.name, x.id),
                None => w.name.clone(),
            }
        }
    }
}

/// The tail of a run id, for a title.
fn short(id: &str) -> String {
    let n = id.chars().count();
    if n <= 12 {
        id.to_string()
    } else {
        id.chars().skip(n - 12).collect()
    }
}

fn detail_lines(d: &Data, sched: &[Sched], s: &State, now: i64) -> Vec<DetailLine> {
    if let Some(k) = group_of(d, sched, s, now) {
        return group_lines(&k, d, sched, now);
    }
    if let Some(x) = selected_sched(d, sched, s, now) {
        return sched_lines(&x, now);
    }
    let Some(w) = selected_workflow(d, sched, s, now) else {
        return vec![];
    };
    match s.level {
        Level::Workflows => workflow_lines(w, now),
        Level::Runs => selected_run(w, s, now)
            .map(|r| run_lines(r, now))
            .unwrap_or_default(),
        Level::Steps => selected_run(w, s, now)
            .and_then(|r| selected_step(r, s, now))
            .map(|x| step_lines(x, s.out_top, now))
            .unwrap_or_default(),
    }
}

/// §17 row 33 and row 29: no workflows, or none that match the filter.
pub fn empty(d: &Data, s: &State) -> EmptyState {
    let text = s.wf.filter.text.trim();
    if !d.items.is_empty() && !text.is_empty() {
        return EmptyState {
            title: "No match".into(),
            body: format!("No match for “{text}” in {} workflows.", d.items.len()),
            hints: vec![Hint {
                keys: "Esc".into(),
                label: "clear filter".into(),
            }],
        };
    }
    if !d.loaded {
        return EmptyState {
            title: "Workflows".into(),
            body: "Reading the workflows…".into(),
            hints: vec![],
        };
    }
    let dir = if d.dir.is_empty() {
        "your workflows folder".to_string()
    } else {
        d.dir.clone()
    };
    EmptyState {
        title: "No workflows".into(),
        body: format!("No workflows. They live in {dir} (docs/WORKFLOWS.md)."),
        hints: vec![Hint {
            keys: "r".into(),
            label: "read again".into(),
        }],
    }
}

fn footer(s: &State, km: &Keymap) -> Vec<Hint> {
    let mut h = super::list_hints(km, "open");
    let back = match s.level {
        Level::Workflows => None,
        Level::Runs => Some("workflows"),
        Level::Steps => Some("runs"),
    };
    if let Some(label) = back {
        h.push(Hint {
            keys: "Esc".into(),
            label: format!("back to {label}"),
        });
    }
    if s.level == Level::Steps {
        h.push(Hint {
            keys: "[ ]".into(),
            label: "page output".into(),
        });
    }
    h
}

/// Everything the lens draws: the one [`Screen`] of the shared `ViewScreen`.
pub fn screen(ui: &UiState, km: &Keymap) -> Screen {
    let (d, now) = (&ui.hub.data.workflows, ui.stage_clock);
    let sched = crate::routines::scheduled(&ui.hub.data.feed.routines, now);
    let sched = sched.as_slice();
    let mut landed = ui.hub.workflows.clone();
    landed.land(d, sched, now);
    let s = &landed;
    let all = rows_in(d, sched, s, now);
    let l = s.list();
    let shown = list::view(&all, l);
    let empty = if shown.is_empty() {
        Some(empty(d, s))
    } else {
        None
    };
    let lines = detail_lines(d, sched, s, now);
    Screen {
        view: None,
        name: "workflows",
        label: "Workflows",
        rows: shown,
        filter: (!s.wf.filter.text.is_empty()).then(|| s.wf.filter.clone()),
        editing: false,
        title: title_of(d, sched, s, now),
        detail: lines.iter().map(DetailLine::plain).collect(),
        lines,
        // Z (stage rubric: at most 2 columns): the detail says it all; no third column.
        inspector: vec![],
        empty,
        error: d
            .error
            .as_ref()
            .map(|e| {
                format!("Could not read the workflows: {e}. Shown: last known. r reads again.")
            })
            .or_else(|| crate::stage::sessions_head::line(ui)),
        footer: footer(s, km),
        prompt: None,
        charts: vec![],
    }
}

#[cfg(test)]
mod tests;
