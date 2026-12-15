//! Ledger view (plan 3 §3.5): tokens per day / session / model / profile / repo for a period,
//! with the USD estimate as a labelled, toggleable extra. The numbers come from [`model`]
//! (shared with `neil ledger`); this file turns them into rows, panes and keys.
//!
//! S8 adds the Learnings list mode: raise [`MODES`] and answer it in [`rows`].
pub mod date;
pub mod limits;
pub mod model;
pub mod period;

use super::list::{self, Row};
use crate::actions::{Cmd, ReduceCtx};
use crate::keymap::{Action, KeyChord, Keymap};
use crate::model::UiState;
use crate::registry::{ActionSpec, Scope, ViewId};
use crate::view::{EmptyState, Hint};
use model::{By, Data as ModelData, Line, Report, fmt_tokens, show_tokens, show_usd};
use period::Period;
use std::collections::BTreeMap;

pub use model::Data;

pub const VIEW: ViewId = ViewId::Ledger;

/// This view's actions (D15), carried by `Action::Ledger`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Act {
    PeriodPrev,
    PeriodNext,
    SizeLarger,
    SizeSmaller,
    ToggleUsd,
    /// Learnings mode: `y` accept, `n` reject, `e` edit, `ctrl+y` copy, `shift+a` apply,
    /// `shift+l` capture a new one.
    LearnAccept,
    LearnReject,
    LearnEdit,
    LearnCopy,
    LearnApply,
    LearnAdd,
}

macro_rules! lsp {
    ($a:expr, $name:expr, $label:expr, $chords:expr) => {
        crate::action_spec!(
            Action::Ledger($a),
            $name,
            $label,
            $chords,
            Scope::View(VIEW),
            true,
            Some("Ledger"),
            None,
            None
        )
    };
}

/// This view's action specs; the registry appends them to its table. A chord here is in
/// `Scope::View(VIEW)` and may not shadow a global one.
pub const SPECS: &[ActionSpec] = &[
    lsp!(
        Act::PeriodPrev,
        "ledger.prev",
        "ledger: previous period",
        &[","]
    ),
    lsp!(
        Act::PeriodNext,
        "ledger.next",
        "ledger: next period",
        &["."]
    ),
    lsp!(
        Act::SizeLarger,
        "ledger.larger",
        "ledger: longer period (day, week, month, all)",
        &["shift+."]
    ),
    lsp!(
        Act::SizeSmaller,
        "ledger.smaller",
        "ledger: shorter period",
        &["shift+,"]
    ),
    lsp!(
        Act::ToggleUsd,
        "ledger.usd",
        "ledger: show or hide the USD estimate",
        &["$"]
    ),
    lsp!(
        Act::LearnAccept,
        "ledger.learning_accept",
        "ledger: accept the learning",
        &["y"]
    ),
    lsp!(
        Act::LearnReject,
        "ledger.learning_reject",
        "ledger: reject the learning",
        &["n"]
    ),
    lsp!(
        Act::LearnEdit,
        "ledger.learning_edit",
        "ledger: edit the learning",
        &["e"]
    ),
    lsp!(
        Act::LearnCopy,
        "ledger.learning_copy",
        "ledger: copy the learning",
        &["ctrl+y"]
    ),
    lsp!(
        Act::LearnApply,
        "ledger.learning_apply",
        "ledger: apply the learning to a profile prompt",
        &["shift+a"]
    ),
    lsp!(
        Act::LearnAdd,
        "ledger.learning_add",
        "ledger: add a learning",
        &["shift+l"]
    ),
];

/// What this view keeps for the life of the process.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct State {
    pub list: list::ListState,
    pub period: Period,
    /// `$` pressed: overrides `[ledger] show_usd` for the process.
    pub usd: Option<bool>,
}

/// How many list modes `v` cycles through: days, sessions, models, profiles, repos, and the
/// learnings (plan 3 D8: the same rows as the Diary inspector shows per topic).
pub const MODES: usize = 6;

/// The index of the Learnings list mode.
pub const LEARNINGS_MODE: usize = 5;

fn learnings_mode(ui: &UiState) -> bool {
    ui.hub.ledger.list.mode == LEARNINGS_MODE
}

const BY: [By; 5] = [By::Day, By::Session, By::Model, By::Profile, By::Repo];

fn by_of(ui: &UiState) -> By {
    BY[ui.hub.ledger.list.mode.min(BY.len() - 1)]
}

/// Whether USD columns show: the process toggle, else `[ledger] show_usd`.
pub fn usd_on(ui: &UiState) -> bool {
    ui.hub.ledger.usd.unwrap_or(ui.hub.data.ledger.show_usd)
}

/// The report of the current period and list mode.
pub fn current(ui: &UiState) -> Report {
    let d = &ui.hub.data.ledger;
    model::report(d, &ui.hub.ledger.period.range(&d.today), by_of(ui))
}

fn row_of(l: &Line, usd: bool, group: Option<&str>) -> (Row, Vec<String>) {
    let (text, detail) = line_cells(l, usd);
    let mut r = Row::new(l.key.clone(), text);
    r.detail = detail;
    r.group = group.map(Into::into);
    r.session = l.session.clone();
    (r, line_detail(l, usd))
}

fn line_cells(l: &Line, usd: bool) -> (String, String) {
    let mut parts: Vec<String> = vec![];
    if l.no_data {
        parts.push("no cost data".into());
    } else {
        parts.push(show_tokens(&l.tokens, l.partial));
        if usd {
            let u = show_usd(l.usd);
            if !u.is_empty() {
                parts.push(u);
            }
        }
    }
    if usd && let Some(a) = l.actual {
        // What the run reported, kept apart from the estimate.
        parts.push(format!("{} ✓", model::fmt_usd(a)));
    }
    if !l.result.label().is_empty() {
        parts.push(l.result.label().into());
    }
    (l.label.clone(), parts.join("  "))
}

fn line_detail(l: &Line, usd: bool) -> Vec<String> {
    let mut v = vec![l.label.clone()];
    if l.no_data {
        v.push("Cost data: none (cloud and opencode sessions are not measured)".into());
    } else {
        let t = &l.tokens;
        v.push(format!(
            "{}input {} · output {}",
            if l.partial { "≥ " } else { "" },
            fmt_tokens(t.input),
            fmt_tokens(t.output)
        ));
        v.push(format!(
            "cache: read {} · write {}",
            fmt_tokens(t.cache_read),
            fmt_tokens(t.cache_write_5m + t.cache_write_1h)
        ));
        v.push(format!("messages {}", l.messages));
        if usd {
            match l.usd {
                model::Usd::Unknown => v.push("estimate: unknown (a model has no price)".into()),
                model::Usd::Partial(_) => v.push(format!(
                    "estimate: {} (some models have no price)",
                    show_usd(l.usd)
                )),
                model::Usd::Known(_) => v.push(format!("estimate: {}", show_usd(l.usd))),
                model::Usd::None => {}
            }
        }
        if l.partial {
            v.push("coverage: partial (teleported: only part of the transcript is local)".into());
        }
    }
    if usd && let Some(a) = l.actual {
        v.push(format!(
            "reported by Claude: {} ✓ (not part of the estimate)",
            model::fmt_usd(a)
        ));
    }
    if let Some(s) = &l.sub {
        v.push(format!(
            "sub-agents: {} messages · {}{}",
            s.messages,
            show_tokens(&s.tokens, false),
            if usd && !show_usd(s.usd).is_empty() {
                format!(" · {}", show_usd(s.usd))
            } else {
                String::new()
            }
        ));
    }
    if !l.result.label().is_empty() {
        v.push(format!("result: {}", l.result.label()));
    }
    for (m, t) in l.models.iter().take(4) {
        v.push(format!(
            "model {}: {}",
            if m.is_empty() { "(unknown)" } else { m },
            fmt_tokens(model::total(t))
        ));
    }
    v
}

fn total_line(rep: &Report, usd: bool) -> String {
    let t = &rep.tokens;
    let cache = t.cache_read + t.cache_write_5m + t.cache_write_1h;
    let mut s = format!(
        "{}{} in · {} out · {} cache",
        if rep.partial { "≥ " } else { "" },
        fmt_tokens(t.input),
        fmt_tokens(t.output),
        fmt_tokens(cache)
    );
    if usd {
        if rep.est > 0.0 || rep.est_incomplete {
            s.push_str(&format!(
                "  ~{} est.{}",
                model::fmt_usd(rep.est),
                if rep.est_incomplete {
                    " (some models unpriced)"
                } else {
                    ""
                }
            ));
        }
        if let Some(a) = rep.actual {
            s.push_str(&format!(" + {} actual", model::fmt_usd(a)));
        }
    }
    if rep.without_cost > 0 {
        s.push_str(&format!(
            "  ·  {} session{} without cost data",
            rep.without_cost,
            if rep.without_cost == 1 { "" } else { "s" }
        ));
    }
    s
}

struct Built {
    rows: Vec<Row>,
    details: BTreeMap<String, Vec<String>>,
    report: Report,
}

fn learning_rows(ui: &UiState) -> (Vec<Row>, BTreeMap<String, Vec<String>>) {
    let d = &ui.hub.data.diary;
    let mut rows = vec![];
    let mut details = BTreeMap::new();
    for l in &d.learnings {
        let key = format!("l:{}", l.id);
        let mut r = Row::new(
            key.clone(),
            format!("{} {}", super::diary::learning_mark(l), l.text),
        );
        let topic = l
            .topic_id
            .and_then(|t| neil_core::diary::topic_path(&d.topics, t))
            .unwrap_or_default();
        r.detail = [l.kind.as_str(), l.origin.as_str(), topic.as_str()]
            .into_iter()
            .filter(|s| !s.is_empty())
            .collect::<Vec<_>>()
            .join(" · ");
        r.session = l.session_id.as_deref().and_then(|s| s.parse().ok());
        details.insert(
            key,
            vec![
                l.text.clone(),
                format!(
                    "kind {} · status {} · origin {}",
                    l.kind, l.status, l.origin
                ),
                if topic.is_empty() {
                    "no topic".to_string()
                } else {
                    format!("topic {topic}")
                },
            ],
        );
        rows.push(r);
    }
    (rows, details)
}

fn build(ui: &UiState) -> Built {
    let usd = usd_on(ui);
    let report = current(ui);
    if learnings_mode(ui) {
        let (rows, details) = learning_rows(ui);
        return Built {
            rows,
            details,
            report,
        };
    }
    let mut rows = vec![];
    let mut details = BTreeMap::new();
    for l in &report.lines {
        if by_of(ui) == By::Day {
            let mut h = Row::new(l.key.clone(), day_title(&l.key));
            h.header = true;
            let mut parts = vec![fmt_tokens(model::total(&l.tokens))];
            if usd && !show_usd(l.usd).is_empty() {
                parts.push(show_usd(l.usd));
            }
            h.detail = parts.join(" · ");
            details.insert(h.key.clone(), line_detail(l, usd));
            rows.push(h);
            for c in &l.children {
                let (r, d) = row_of(c, usd, Some(&l.key));
                details.insert(r.key.clone(), d);
                rows.push(r);
            }
        } else {
            let (r, d) = row_of(l, usd, None);
            details.insert(r.key.clone(), d);
            let sub = l.sub.clone();
            rows.push(r);
            if let (Some(s), true) = (sub, by_of(ui) == By::Session) {
                let mut sr = Row::new(
                    format!("{}#sub", l.key),
                    format!("  └ sub-agents ({})", s.messages),
                );
                sr.detail = format!(
                    "{}{}",
                    show_tokens(&s.tokens, false),
                    if usd && !show_usd(s.usd).is_empty() {
                        format!("  {}", show_usd(s.usd))
                    } else {
                        String::new()
                    }
                );
                sr.session = l.session.clone();
                rows.push(sr);
            }
        }
    }
    if !rows.is_empty() {
        let mut t = Row::new("total", "TOTAL");
        t.detail = total_line(&report, usd);
        rows.push(t);
    }
    Built {
        rows,
        details,
        report,
    }
}

fn day_title(key: &str) -> String {
    date::parse(key).map_or_else(|| key.to_string(), date::short)
}

pub fn rows(ui: &UiState) -> Vec<Row> {
    build(ui).rows
}

/// `None`: not this view's action (the shell goes on with it).
pub fn reduce(ui: &mut UiState, a: &Action, _ctx: &ReduceCtx) -> Option<Vec<Cmd>> {
    let today = ui.hub.data.ledger.today.clone();
    let st = &mut ui.hub.ledger;
    match a {
        Action::Ledger(
            act @ (Act::LearnAccept
            | Act::LearnReject
            | Act::LearnEdit
            | Act::LearnCopy
            | Act::LearnApply
            | Act::LearnAdd),
        ) => Some(learning_act(ui, *act)),
        Action::Ledger(act) => {
            match act {
                Act::PeriodPrev => st.period = st.period.prev(&today),
                Act::PeriodNext => st.period = st.period.next(&today),
                Act::SizeLarger => st.period = st.period.with_size(st.period.size.larger()),
                Act::SizeSmaller => st.period = st.period.with_size(st.period.size.smaller()),
                Act::ToggleUsd => {
                    let on = st.usd.unwrap_or(ui.hub.data.ledger.show_usd);
                    st.usd = Some(!on);
                }
                _ => {}
            }
            ui.hub.ledger.list.sel = 0;
            Some(vec![])
        }
        _ => super::list_reduce(ui, VIEW, &rows(ui), a, MODES),
    }
}

/// The learning under the cursor.
fn selected_learning(ui: &UiState) -> Option<neil_core::diary::Learning> {
    let rows = rows(ui);
    let r = list::selected(&rows, &ui.hub.ledger.list)?;
    let id: i64 = r.key.strip_prefix("l:")?.parse().ok()?;
    ui.hub
        .data
        .diary
        .learnings
        .iter()
        .find(|l| l.id == id)
        .cloned()
}

/// `y n e ctrl+y shift+a shift+l`: only meaningful in the Learnings list mode.
fn learning_act(ui: &mut UiState, act: Act) -> Vec<Cmd> {
    use crate::views::diary::DiaryCmd;
    if !learnings_mode(ui) {
        ui.toast = Some(crate::model::Toast::warn(
            "Learnings keys work in the Learnings list mode (press v)",
        ));
        return vec![];
    }
    if act == Act::LearnAdd {
        ui.mode = crate::model::Mode::Diary {
            kind: crate::model::DiaryInput::Learning,
            buf: String::new().into(),
            id: None,
        };
        return vec![];
    }
    let Some(l) = selected_learning(ui) else {
        return vec![];
    };
    match act {
        Act::LearnAccept => vec![Cmd::Diary(DiaryCmd::DecideLearning {
            id: l.id,
            status: "accepted",
        })],
        Act::LearnReject => vec![Cmd::Diary(DiaryCmd::DecideLearning {
            id: l.id,
            status: "rejected",
        })],
        Act::LearnEdit => {
            ui.mode = crate::model::Mode::Diary {
                kind: crate::model::DiaryInput::EditLearning(l.id),
                buf: l.text.into(),
                id: None,
            };
            vec![]
        }
        Act::LearnCopy => vec![Cmd::CopyText(l.text)],
        // Apply opens a Settings draft that appends the text to `profiles.<p>.prompt`. The
        // draft API of the Settings view is not reachable from outside it, so this copies
        // the text instead (plan 3 S8 step 2 fallback).
        _ => {
            ui.toast = Some(crate::model::Toast::ok(
                "Copied — paste it into profiles.<name>.prompt in Settings",
            ));
            vec![Cmd::CopyText(l.text)]
        }
    }
}

/// A key while a field of this view is in edit; `true` when the edit ended.
pub fn edit_key(ui: &mut UiState, c: &KeyChord, typed: Option<&str>) -> bool {
    list::edit_key(&mut ui.hub.ledger.list, c, typed)
}

pub fn title(ui: &UiState) -> String {
    let d: &ModelData = &ui.hub.data.ledger;
    if learnings_mode(ui) {
        return "Ledger · learnings".into();
    }
    format!(
        "Ledger · {} · by {} · {}",
        ui.hub.ledger.period.label(&d.today),
        by_of(ui).name(),
        d.limits.pill()
    )
}

pub fn detail(ui: &UiState) -> Vec<String> {
    let b = build(ui);
    let usd = usd_on(ui);
    let mut v = vec![];
    if !learnings_mode(ui) {
        v.extend(ui.hub.data.ledger.limits.text());
        v.push(String::new());
    }
    if learnings_mode(ui) {
        if let Some(r) = list::selected(&b.rows, &ui.hub.ledger.list)
            && let Some(d) = b.details.get(&r.key)
        {
            v.extend(d.iter().cloned());
        }
        return v;
    }
    if usd {
        v.push(format!(
            "API-equivalent estimate (~), prices as of {}",
            neil_core::ledger::prices::AS_OF
        ));
    } else {
        v.push("USD estimate hidden (toggle it from the footer hint)".into());
    }
    if let Some(r) = list::selected(&b.rows, &ui.hub.ledger.list) {
        match b.details.get(&r.key) {
            Some(d) => v.extend(d.iter().cloned()),
            None if r.key == "total" => v.push(total_line(&b.report, usd)),
            None => {}
        }
    }
    v
}

pub fn inspector(ui: &UiState) -> Vec<(String, String)> {
    if learnings_mode(ui) {
        let ls = &ui.hub.data.diary.learnings;
        let n = |s: &str| ls.iter().filter(|l| l.status == s).count().to_string();
        return vec![
            ("proposed".into(), n("proposed")),
            ("accepted".into(), n("accepted")),
            ("rejected".into(), n("rejected")),
        ];
    }
    let b = build(ui);
    let usd = usd_on(ui);
    let rep = &b.report;
    let mut v = vec![];
    // Share by model: of the estimate when it is shown and known, else of the tokens.
    let use_usd = usd && rep.est > 0.0;
    let denom = if use_usd {
        rep.est
    } else {
        model::total(&rep.tokens) as f64
    };
    for (m, t, u) in rep.by_model.iter().take(5) {
        let num = if use_usd {
            u.value()
        } else {
            model::total(t) as f64
        };
        let pct = if denom > 0.0 {
            (num / denom * 100.0).round() as u64
        } else {
            0
        };
        let name = if m.is_empty() { "(unknown)" } else { m };
        v.push((format!("model {name}"), format!("{pct}%")));
    }
    if usd && rep.merged > 0 {
        v.push((
            "$/merged PR".into(),
            match rep.cost_per_merged() {
                Some(c) => format!("~{}", model::fmt_usd(c)),
                None => "n/a (no cost data)".into(),
            },
        ));
    }
    if rep.ended > 0 {
        v.push((
            "no-PR share".into(),
            format!(
                "{}%",
                (rep.no_pr as f64 / rep.ended as f64 * 100.0).round() as u64
            ),
        ));
    }
    v.push((
        "transcript lines skipped".into(),
        ui.hub.data.ledger.skipped.to_string(),
    ));
    if rep.without_cost > 0 {
        v.push((
            "without cost data".into(),
            format!(
                "{} session{}",
                rep.without_cost,
                if rep.without_cost == 1 { "" } else { "s" }
            ),
        ));
    }
    v
}

pub fn error(ui: &UiState) -> Option<String> {
    if learnings_mode(ui) {
        return None;
    }
    let d = &ui.hub.data.ledger;
    d.unreadable
        .first()
        .map(|(p, d)| format!("Cannot read transcripts of profile {p}: {d}"))
        .or_else(|| d.limits.alert())
}

pub fn empty(ui: &UiState, km: &Keymap) -> EmptyState {
    if learnings_mode(ui) {
        return EmptyState {
            title: "No learnings".into(),
            body: "No learnings yet. Press shift+l to add one.".into(),
            hints: vec![],
        };
    }
    let d = &ui.hub.data.ledger;
    let (title, body) = if d.rows.is_empty() && d.sessions.iter().all(|s| !s.unmeasured()) {
        (
            "No usage".to_string(),
            "No usage recorded yet. Usage is read from local Claude transcripts after a session's first turn.".to_string(),
        )
    } else {
        (
            "No usage here".to_string(),
            format!("No usage in {}.", ui.hub.ledger.period.label(&d.today)),
        )
    };
    let hints = [
        (Action::Ledger(Act::PeriodPrev), "previous period"),
        (Action::Refresh, "refresh"),
    ]
    .into_iter()
    .filter_map(|(a, l)| {
        km.key_for(&a).map(|keys| Hint {
            keys,
            label: l.into(),
        })
    })
    .collect();
    EmptyState { title, body, hints }
}

pub fn footer(ui: &UiState, km: &Keymap) -> Vec<Hint> {
    let mut h = super::list_hints(km, "open session");
    if learnings_mode(ui) {
        for (a, l) in [
            (Act::LearnAccept, "accept"),
            (Act::LearnReject, "reject"),
            (Act::LearnEdit, "edit"),
            (Act::LearnCopy, "copy"),
            (Act::LearnApply, "apply"),
            (Act::LearnAdd, "add"),
        ] {
            if let Some(keys) = km.key_for(&Action::Ledger(a)) {
                h.push(Hint {
                    keys,
                    label: l.into(),
                });
            }
        }
        return super::footer_with(km, h);
    }
    for (a, l) in [
        (Action::Ledger(Act::PeriodPrev), "earlier"),
        (Action::Ledger(Act::PeriodNext), "later"),
        (Action::Ledger(Act::SizeLarger), "period size"),
        (Action::Ledger(Act::ToggleUsd), "USD"),
    ] {
        if let Some(keys) = km.key_for(&a) {
            h.push(Hint {
                keys,
                label: l.into(),
            });
        }
    }
    super::footer_with(km, h)
}

pub fn badge(_ui: &UiState) -> Option<String> {
    None
}

/// Extra palette entries of this view (listed in every view).
pub fn palette(_ui: &UiState) -> Vec<(String, Action)> {
    [
        ("Ledger: previous period", Act::PeriodPrev),
        ("Ledger: next period", Act::PeriodNext),
        (
            "Ledger: longer period (day, week, month, all)",
            Act::SizeLarger,
        ),
        ("Ledger: shorter period", Act::SizeSmaller),
        ("Ledger: show or hide the USD estimate", Act::ToggleUsd),
    ]
    .into_iter()
    .map(|(l, a)| (l.to_string(), Action::Ledger(a)))
    .collect()
}
