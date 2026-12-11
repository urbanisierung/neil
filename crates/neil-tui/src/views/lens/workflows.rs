//! Workflows lens (3.4): the cell view of `neil_ui::views::workflows::Data` in three levels
//! (workflows, runs, steps) with the detail of the selected row beside it. Navigation is the
//! GUI's own reducer (`reduce`); only the rows and detail lines are laid out here.

use super::artifacts::Job;
use crate::rt::hits::MouseAct;
use crate::rt::{Fx, MouseIn};
use crate::ui::vlist::{ListState, VList};
use crate::ui::{Node, RenderCx, Role, col, row, tone};
use crate::views::stage::other::{Lines, Ln};
use crate::{App, Msg as RootMsg};
use neil_ui::stage::age::age_short;
use neil_ui::views::workflows::{
    Act, Data, Level, Out, Run, State as Nav, Step, Workflow, cron, empty, reduce,
};
use ratatui::buffer::Buffer;
use ratatui::crossterm::event::{KeyCode, KeyEvent, KeyModifiers};
use ratatui::layout::Rect;
use std::rc::Rc;
use std::sync::Arc;

/// The focus and hit id of the list.
pub const ID: &str = "workflows";

/// Messages of this lens.
#[derive(Clone, Debug)]
pub enum Msg {
    /// Data from the loader job (`HubHooks::workflows`, off the loop thread).
    Loaded(Arc<Data>),
    /// The stage clock (seconds), for ages.
    Now(i64),
    /// A lens key: move, open, back, page the output.
    Key(Act),
    /// A row of the level in focus (mouse).
    Select(usize),
    /// Wheel over the list, rows.
    Scroll(i32),
}

/// The lens's state, kept in the app (`App::lenses`).
#[derive(Debug)]
pub struct State {
    pub data: Option<Arc<Data>>,
    pub nav: Nav,
    pub now: i64,
    pub list: Rc<ListState>,
}

impl Default for State {
    fn default() -> Self {
        Self {
            data: None,
            nav: Nav::default(),
            now: 0,
            list: ListState::new(),
        }
    }
}

fn sel_mut(n: &mut Nav) -> &mut usize {
    match n.level {
        Level::Workflows => &mut n.wf.sel,
        Level::Runs => &mut n.run.sel,
        Level::Steps => &mut n.step.sel,
    }
}

pub fn update(app: &mut App, m: Msg, fx: &mut Fx) {
    let s = &mut app.lenses.workflows;
    match m {
        Msg::Loaded(d) => s.data = Some(d),
        Msg::Now(t) => s.now = t,
        Msg::Key(a) => {
            let out = match &s.data {
                Some(d) => reduce(d, &mut s.nav, a, s.now),
                None if a == Act::Reload => Out::Reload,
                None => Out::Done,
            };
            s.list.follow();
            match out {
                Out::Reload => drop(app.lenses.io.send(Job::Workflows)),
                Out::Bottom => super::close(app, fx),
                // TODO: `OpenRun` / `OpenWeb` (claude.ai in the browser) have no job yet.
                _ => {}
            }
        }
        Msg::Select(i) => {
            let n = s
                .data
                .as_deref()
                .map_or(0, |d| rows(d, &s.nav, s.now).len());
            *sel_mut(&mut s.nav) = i.min(n.saturating_sub(1));
            s.nav.out_top = 0;
        }
        Msg::Scroll(d) => s.list.scroll(d),
    }
}

/// Lens keys. `l`/Enter open, `h`/Esc go up, `d` `u` (and `[` `]`) page the output.
pub fn key(k: &KeyEvent) -> Option<RootMsg> {
    if k.modifiers
        .intersects(KeyModifiers::CONTROL | KeyModifiers::ALT)
    {
        return None;
    }
    let a = match k.code {
        KeyCode::Char('j') | KeyCode::Down => Act::Down,
        KeyCode::Char('k') | KeyCode::Up => Act::Up,
        KeyCode::Char('g') | KeyCode::Home => Act::Home,
        KeyCode::Char('G') | KeyCode::End => Act::End,
        KeyCode::PageDown => Act::PageDown,
        KeyCode::PageUp => Act::PageUp,
        KeyCode::Enter | KeyCode::Char('l') => Act::Open,
        KeyCode::Esc | KeyCode::Char('h') => Act::Back,
        KeyCode::Char(']' | 'd') => Act::OutDown,
        KeyCode::Char('[' | 'u') => Act::OutUp,
        KeyCode::Char('r') => Act::Reload,
        _ => return None,
    };
    Some(RootMsg::Lens(super::Msg::Workflows(Msg::Key(a))))
}

/// Click selects (a double click opens); wheel scrolls the list.
pub fn mouse(ev: &MouseIn) -> Option<RootMsg> {
    let t = ev.target.as_ref().filter(|t| t.id == ID)?;
    let m = match (&ev.act, t.item) {
        (MouseAct::Click { count: 2.. }, Some(_)) => Msg::Key(Act::Open),
        (MouseAct::Click { .. }, Some(i)) => Msg::Select(i),
        (MouseAct::Wheel(n), _) => Msg::Scroll(i32::from(*n) * 3),
        _ => return None,
    };
    Some(RootMsg::Lens(super::Msg::Workflows(m)))
}

// ---- rows and detail (the GUI's phrases, from the data alone) ----------------------------

fn ago(t: i64, now: i64) -> String {
    if t <= 0 {
        String::new()
    } else if now - t < 10 {
        "now".into()
    } else {
        age_short(t, now)
    }
}

fn took(from: i64, to: i64) -> String {
    let d = (to - from).max(0);
    match d {
        0..=59 => format!("{d}s"),
        60..=3599 => format!("{}m {:02}s", d / 60, d % 60),
        _ => format!("{}h {:02}m", d / 3600, d % 3600 / 60),
    }
}

fn word(s: &str) -> &str {
    if s.is_empty() { "unknown" } else { s }
}

fn mark(s: &str) -> &'static str {
    match s {
        "ok" | "done" | "success" => "✓",
        "failed" | "error" => "✗",
        "running" => "…",
        _ => "·",
    }
}

fn run_took(r: &Run, now: i64) -> String {
    match r.ended {
        Some(e) => took(r.started, e),
        None if r.status == "running" => took(r.started, now),
        None => String::new(),
    }
}

fn schedule(w: &Workflow) -> String {
    match (w.rule.is_empty(), w.enabled) {
        (true, _) => "manual".into(),
        (false, true) => cron::words(&w.rule),
        (false, false) => format!("{} (off)", cron::words(&w.rule)),
    }
}

fn last_run(w: &Workflow, now: i64) -> String {
    match w.runs.first() {
        None => "never run".into(),
        Some(r) if r.status == "running" => format!("running {}", ago(r.started, now)),
        Some(r) => format!("{} {} ago", word(&r.status), ago(r.started, now)),
    }
}

/// A list row: text, detail, status word for the tone.
struct R(String, String, String);

fn rows(d: &Data, n: &Nav, now: i64) -> Vec<R> {
    match n.level {
        Level::Workflows => d
            .items
            .iter()
            .map(|w| {
                let det = if w.problem.is_empty() {
                    format!("{} · {}", schedule(w), last_run(w, now))
                } else {
                    format!("cannot run · {}", w.problem)
                };
                let st = if w.problem.is_empty() { "" } else { "failed" };
                R(w.name.clone(), det, st.into())
            })
            .collect(),
        Level::Runs => cur_wf(d, n).map_or_else(Vec::new, |w| {
            w.runs
                .iter()
                .map(|r| {
                    let dry = if r.dry_run { " · dry run" } else { "" };
                    R(
                        format!(
                            "{} {} · {} ago",
                            mark(&r.status),
                            word(&r.status),
                            ago(r.started, now)
                        ),
                        format!("{} · {}{dry}", r.trigger, run_took(r, now)),
                        r.status.clone(),
                    )
                })
                .collect()
        }),
        Level::Steps => cur_run(d, n).map_or_else(Vec::new, |r| {
            r.steps
                .iter()
                .flatten()
                .map(|s| {
                    let again = if s.attempt > 1 {
                        format!(" (try {})", s.attempt)
                    } else {
                        String::new()
                    };
                    R(
                        format!("{} {}{again}", mark(&s.status), s.id),
                        format!(
                            "{} · {}",
                            word(&s.status),
                            took(s.started, s.ended.unwrap_or(now.max(s.started)))
                        ),
                        s.status.clone(),
                    )
                })
                .collect()
        }),
    }
}

fn cur_wf<'a>(d: &'a Data, n: &Nav) -> Option<&'a Workflow> {
    d.items.get(n.wf.sel.min(d.items.len().saturating_sub(1)))
}

fn cur_run<'a>(d: &'a Data, n: &Nav) -> Option<&'a Run> {
    let w = cur_wf(d, n)?;
    w.runs.get(n.run.sel.min(w.runs.len().saturating_sub(1)))
}

fn cur_step<'a>(d: &'a Data, n: &Nav) -> Option<&'a Step> {
    let s: Vec<&Step> = cur_run(d, n)?.steps.iter().flatten().collect();
    s.get(n.step.sel.min(s.len().saturating_sub(1))).copied()
}

fn field(v: &mut Vec<Ln>, k: &str, val: impl Into<String>) {
    v.push(Ln {
        segs: vec![(Role::Muted, format!("{k:<10}")), (Role::Fg, val.into())],
        ..Ln::default()
    });
}

fn plain(v: &mut Vec<Ln>, role: Role, s: impl Into<String>) {
    v.push(Ln {
        segs: vec![(role, s.into())],
        ..Ln::default()
    });
}

fn detail(d: &Data, n: &Nav, now: i64) -> Vec<Ln> {
    let mut v = Vec::new();
    let Some(w) = cur_wf(d, n) else { return v };
    match n.level {
        Level::Workflows => {
            if !w.description.is_empty() {
                plain(&mut v, Role::Fg, &w.description);
            }
            field(&mut v, "Schedule", schedule(w));
            if !w.next.is_empty() {
                field(&mut v, "Next", cron::next_words(&w.next));
            }
            if !w.problem.is_empty() {
                field(&mut v, "Cannot run", &w.problem);
            }
            field(&mut v, "Last run", last_run(w, now));
            v.push(Ln::default());
            if w.runs.is_empty() {
                plain(
                    &mut v,
                    Role::Muted,
                    "No runs yet. Start it from the palette, or wait for its schedule.",
                );
            } else {
                plain(
                    &mut v,
                    Role::Accent,
                    format!("Runs (newest {})", w.runs.len()),
                );
                for r in &w.runs {
                    let l = format!(
                        "  {} {} · {} ago · {}",
                        mark(&r.status),
                        word(&r.status),
                        ago(r.started, now),
                        r.trigger
                    );
                    plain(&mut v, tone::class(&r.status), l);
                }
                plain(&mut v, Role::Muted, "Enter opens the runs.");
            }
        }
        Level::Runs => {
            let Some(r) = cur_run(d, n) else { return v };
            field(
                &mut v,
                "Status",
                format!("{} {}", mark(&r.status), word(&r.status)),
            );
            let dry = if r.dry_run { " (dry run)" } else { "" };
            field(&mut v, "Trigger", format!("{}{dry}", r.trigger));
            field(&mut v, "Started", format!("{} ago", ago(r.started, now)));
            field(&mut v, "Took", run_took(r, now));
            if let Some(e) = r.error.as_deref().filter(|e| !e.is_empty()) {
                field(&mut v, "Error", e);
            }
            v.push(Ln::default());
            match &r.steps {
                None => plain(
                    &mut v,
                    Role::Muted,
                    "The steps of this run are not loaded (only the newest runs keep them).",
                ),
                Some(s) if s.is_empty() => {
                    plain(&mut v, Role::Muted, "This run recorded no steps.")
                }
                Some(s) => {
                    plain(&mut v, Role::Accent, format!("Steps ({})", s.len()));
                    for x in s {
                        let t = took(x.started, x.ended.unwrap_or(now.max(x.started)));
                        plain(
                            &mut v,
                            tone::class(&x.status),
                            format!("  {} {} · {t}", mark(&x.status), x.id),
                        );
                    }
                    plain(&mut v, Role::Muted, "Enter opens the steps.");
                }
            }
        }
        Level::Steps => {
            let Some(x) = cur_step(d, n) else { return v };
            field(
                &mut v,
                "Status",
                format!("{} {}", mark(&x.status), word(&x.status)),
            );
            field(
                &mut v,
                "Took",
                took(x.started, x.ended.unwrap_or(now.max(x.started))),
            );
            if let Some(e) = x.error.as_deref().filter(|e| !e.is_empty()) {
                field(&mut v, "Error", e);
            }
            for (k, val) in x.results.iter().take(8) {
                field(&mut v, k, val);
            }
            v.push(Ln::default());
            if x.output.is_empty() {
                plain(&mut v, Role::Muted, "This step wrote no output.");
                return v;
            }
            let top = n.out_top.min(x.output.len() - 1);
            let to = (top + neil_ui::views::workflows::WINDOW).min(x.output.len());
            let cut = x.output_total.saturating_sub(x.output.len());
            plain(
                &mut v,
                Role::Accent,
                format!(
                    "Output, lines {}-{} of {}",
                    cut + top + 1,
                    cut + to,
                    x.output_total
                ),
            );
            for l in &x.output[top..to] {
                plain(&mut v, Role::Fg, format!("  {l}"));
            }
            if to < x.output.len() {
                plain(&mut v, Role::Muted, "] shows the next lines.");
            }
        }
    }
    v
}

fn title(d: &Data, n: &Nav) -> String {
    let Some(w) = cur_wf(d, n) else {
        return "Workflows".into();
    };
    match n.level {
        Level::Workflows => "Workflows".into(),
        Level::Runs => format!("Runs of {}", w.name),
        Level::Steps => cur_run(d, n).map_or_else(
            || w.name.clone(),
            |r| {
                format!(
                    "Steps of {} · run {}",
                    w.name,
                    r.id.chars()
                        .rev()
                        .take(12)
                        .collect::<Vec<_>>()
                        .into_iter()
                        .rev()
                        .collect::<String>()
                )
            },
        ),
    }
}

/// The lens.
pub fn view(app: &App) -> Node<RootMsg> {
    let s = &app.lenses.workflows;
    let msg = |t: &str| {
        let l = Lines {
            id: None,
            rows: vec![Ln {
                segs: vec![(Role::Muted, t.to_string())],
                ..Ln::default()
            }],
            top: 0,
        };
        col("grow border", [Node::leaf("grow", l)]).title("Workflows")
    };
    let Some(d) = s.data.clone() else {
        return msg("Reading the workflows…");
    };
    if d.items.is_empty() {
        return msg(&empty(&d, &s.nav).body);
    }
    let all = Rc::new(rows(&d, &s.nav, s.now));
    let sel = (*match s.nav.level {
        Level::Workflows => &s.nav.wf.sel,
        Level::Runs => &s.nav.run.sel,
        Level::Steps => &s.nav.step.sel,
    })
    .min(all.len().saturating_sub(1));
    let rr = all.clone();
    let painter = Rc::new(
        move |i: usize, a: Rect, b: &mut Buffer, cx: &RenderCx<'_>, on: bool| {
            let R(text, det, st) = &rr[i];
            let base = cx.style();
            let role = if st.is_empty() {
                Role::Muted
            } else {
                tone::class(st)
            };
            let dst = if on {
                base
            } else {
                base.fg(cx.theme.color(role))
            };
            let w = usize::from(a.width);
            let (x, _) = b.set_stringn(a.x + 1, a.y, text, w.saturating_sub(2), base);
            let used = usize::from(x - a.x) + 2;
            if used < w {
                b.set_stringn(x + 2, a.y, det, w - used, dst);
            }
        },
    );
    let list = Node::leaf(
        "grow",
        VList::new(
            ID,
            all.len(),
            sel,
            s.list.clone(),
            painter,
            Rc::new(|i| RootMsg::Lens(super::Msg::Workflows(Msg::Select(i)))),
        ),
    )
    .id(ID);
    let det = Node::leaf(
        "grow",
        Lines {
            id: None,
            rows: detail(&d, &s.nav, s.now),
            top: 0,
        },
    );
    let list_box = col(
        if app.cols >= 100 {
            "w-60 border shrink-0"
        } else {
            "h-9 border shrink-0"
        },
        [list],
    )
    .title(&title(&d, &s.nav));
    let det_box = col("grow border", [det]).title("Detail");
    if app.cols >= 100 {
        row("grow", [list_box, det_box])
    } else {
        col("grow", [list_box, det_box])
    }
}
