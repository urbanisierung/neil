//! Diary view (plan 3 §3.6): sessions as a history, by time (ISO weeks → days) or by topic
//! (area → topic), searchable across every session (archived too). An entry is a session.
//! The model lives in `neil_core::diary`; this file turns it into rows, panes and keys.
//!
//! Learnings are the same rows as the Ledger "Learnings" mode; here the selected topic's
//! learnings sit in the inspector. Writes leave as [`DiaryCmd`]; the app redacts and stores
//! them (`apps/neil-desktop/src/hub/diary.rs`).
pub mod memory;
pub mod sessions;

use super::list::{self, Row};
use super::{DetailLine, LineStyle};
use crate::actions::{Cmd, ReduceCtx};
use crate::keymap::{Action, KeyChord, Keymap};
use crate::model::{DiaryInput, Mode, Toast, UiState};
use crate::registry::{ActionSpec, Scope, ViewId};
use crate::view::{EmptyState, Hint};
use neil_core::SessionId;
use neil_core::diary::{self, Entry};
use std::collections::BTreeMap;

pub use neil_core::diary::Data;

pub const VIEW: ViewId = ViewId::Diary;

/// This view's actions (D15), carried by `Action::Diary`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Act {
    /// `shift+t`: assign a topic to the session in focus.
    Topic,
    /// `shift+l`: capture a learning.
    Learning,
    /// `shift+m`: memory overlay of the session's repo.
    Memory,
    /// `y`: accept a proposed topic or summary.
    Accept,
    /// `n`: reject a proposed topic or summary.
    Reject,
    /// `e`: edit the note.
    Note,
    /// `shift+s`: summarise the session now (needs `profiles.<p>.summarise`).
    Summarise,
}

/// A diary write. Text arrives unredacted; the app redacts it before it is stored.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum DiaryCmd {
    /// `path` is `area` or `area / topic`; missing parts are created.
    AssignTopic {
        id: SessionId,
        path: String,
    },
    AcceptTopic(SessionId),
    RejectTopic(SessionId),
    AcceptSummary(SessionId),
    RejectSummary(SessionId),
    /// One line; a `rule:` / `todo:` prefix sets the kind. `id`: the session it came from.
    AddLearning {
        id: Option<SessionId>,
        text: String,
    },
    /// `status`: `accepted` | `rejected`.
    DecideLearning {
        id: i64,
        status: &'static str,
    },
    EditLearning {
        id: i64,
        text: String,
    },
    /// Run the summariser for this session now (no write; the app queues it).
    Summarise(SessionId),
}

macro_rules! dsp {
    ($a:expr, $name:expr, $label:expr, $chords:expr) => {
        crate::action_spec!(
            Action::Diary($a),
            $name,
            $label,
            $chords,
            Scope::View(VIEW),
            true,
            Some("Diary"),
            None,
            None
        )
    };
}

/// This view's action specs; the registry appends them to its table. A chord here is in
/// `Scope::View(VIEW)` and may not shadow a global one.
pub const SPECS: &[ActionSpec] = &[
    dsp!(
        Act::Topic,
        "diary.topic",
        "diary: assign a topic (area / topic)",
        &["shift+t"]
    ),
    dsp!(
        Act::Learning,
        "diary.learning",
        "diary: add a learning (rule: … for a rule)",
        &["shift+l"]
    ),
    dsp!(
        Act::Memory,
        "diary.memory",
        "diary: memory files of the repo",
        &["shift+m"]
    ),
    dsp!(
        Act::Accept,
        "diary.accept",
        "diary: accept a proposed topic or summary",
        &["y"]
    ),
    dsp!(
        Act::Reject,
        "diary.reject",
        "diary: reject a proposed topic or summary",
        &["n"]
    ),
    dsp!(Act::Note, "diary.note", "diary: edit the note", &["e"]),
    dsp!(
        Act::Summarise,
        "diary.summarise",
        "diary: summarise session now",
        &["shift+s"]
    ),
];

/// What this view keeps for the life of the process.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct State {
    pub list: list::ListState,
    /// `l` / `enter` moved the focus into the detail: `detail_sel` is a session.
    pub focus: bool,
    pub detail_sel: usize,
}

/// How many list modes `v` cycles through: timeline, topics.
pub const MODES: usize = 2;

fn topics_mode(ui: &UiState) -> bool {
    ui.hub.diary.list.mode % MODES == 1
}

fn searching(ui: &UiState) -> bool {
    !ui.hub.diary.list.filter.text.trim().is_empty()
}

fn data(ui: &UiState) -> &Data {
    &ui.hub.data.diary
}

/// Rows plus, per row key, the entries (indices into `Data::entries`) it stands for.
struct Built {
    rows: Vec<Row>,
    members: BTreeMap<String, Vec<usize>>,
}

fn fmt_dur(secs: i64) -> String {
    let m = (secs.max(0) + 30) / 60;
    match (m / 60, m % 60) {
        (0, m) => format!("{m}m"),
        (h, 0) => format!("{h}h"),
        (h, m) => format!("{h}h {m:02}m"),
    }
}

/// The text a search matches on, shown beside a result.
fn search_text(e: &Entry, d: &Data) -> String {
    let mut p: Vec<String> = vec![];
    if let Some(r) = &e.repo {
        p.push(r.clone());
    }
    if let Some(t) = e.topic.and_then(|t| diary::topic_path(&d.topics, t)) {
        p.push(t);
    }
    p.extend(e.pr_titles.iter().cloned());
    p.extend(e.note.iter().map(|n| format!("note: {n}")));
    p.extend(e.summary.iter().cloned());
    p.join(" · ")
}

fn build(ui: &UiState) -> Built {
    let d = data(ui);
    let mut rows = vec![];
    let mut members: BTreeMap<String, Vec<usize>> = BTreeMap::new();
    if searching(ui) {
        let q = ui.hub.diary.list.filter.text.trim().to_string();
        let mut idx: Vec<usize> = (0..d.entries.len())
            .filter(|&i| diary::matches_entry(&d.entries[i], &d.topics, &q))
            .collect();
        neil_core::sort::by_key(&mut *idx, |&i| std::cmp::Reverse(d.entries[i].created_at));
        for i in idx {
            let e = &d.entries[i];
            let mut r = Row::new(format!("e:{}", e.id), e.title.clone());
            r.detail = search_text(e, d);
            r.session = e.id.parse().ok();
            members.insert(r.key.clone(), vec![i]);
            rows.push(r);
        }
        return Built { rows, members };
    }
    if topics_mode(ui) {
        let (areas, none) = diary::topics_tree(&d.topics, &d.entries);
        for a in areas {
            let key = format!("a:{}", a.topic.id);
            let mut all: Vec<usize> = a.entries.clone();
            for c in &a.children {
                all.extend(&c.entries);
            }
            let mut h = Row::new(key.clone(), a.topic.title.clone());
            h.header = true;
            h.detail = format!("({})", all.len());
            rows.push(h);
            for c in a.children {
                let mut r = Row::new(format!("t:{}", c.topic.id), c.topic.title.clone());
                r.group = Some(key.clone());
                r.detail = format!("({})", c.entries.len());
                members.insert(r.key.clone(), c.entries);
                rows.push(r);
            }
            members.insert(key, all);
        }
        if !none.is_empty() {
            let total: usize = none.iter().map(|(_, v)| v.len()).sum();
            let mut h = Row::new("n:", "No topic");
            h.header = true;
            h.detail = format!("({total})");
            rows.push(h);
            members.insert(
                "n:".into(),
                none.iter().flat_map(|(_, v)| v.clone()).collect(),
            );
            for (repo, v) in none {
                let mut r = Row::new(format!("r:{repo}"), repo.clone());
                r.group = Some("n:".into());
                r.detail = format!("({})", v.len());
                members.insert(r.key.clone(), v);
                rows.push(r);
            }
        }
    } else {
        for w in diary::timeline(&d.entries, d.offset) {
            let wkey = format!("w:{}", w.key);
            let mut all = vec![];
            let mut h = Row::new(wkey.clone(), w.label.clone());
            h.header = true;
            rows.push(h);
            for day in w.days {
                let mut r = Row::new(format!("d:{}", day.key), day.label.clone());
                r.group = Some(wkey.clone());
                r.detail = if day.key == d.today {
                    format!("today ({})", day.entries.len())
                } else {
                    format!("({})", day.entries.len())
                };
                all.extend(&day.entries);
                members.insert(r.key.clone(), day.entries);
                rows.push(r);
            }
            if let Some(h) = rows.iter_mut().find(|r| r.key == wkey) {
                h.detail = format!("({})", all.len());
            }
            members.insert(wkey, all);
        }
    }
    Built { rows, members }
}

pub fn rows(ui: &UiState) -> Vec<Row> {
    build(ui).rows
}

/// The entries in the order the detail shows them: a session's children follow it.
fn ordered(d: &Data, idx: &[usize]) -> Vec<(usize, usize)> {
    let ids: Vec<&str> = idx.iter().map(|&i| d.entries[i].id.as_str()).collect();
    let in_set = |p: &Option<String>| p.as_deref().is_some_and(|p| ids.contains(&p));
    let mut out = vec![];
    fn walk(d: &Data, idx: &[usize], at: usize, depth: usize, out: &mut Vec<(usize, usize)>) {
        out.push((at, depth));
        for &c in idx {
            if d.entries[c].parent_id.as_deref() == Some(d.entries[at].id.as_str()) {
                walk(d, idx, c, depth + 1, out);
            }
        }
    }
    for &i in idx {
        if !in_set(&d.entries[i].parent_id) {
            walk(d, idx, i, 0, &mut out);
        }
    }
    out
}

fn selected_members(ui: &UiState, b: &Built) -> (Option<Row>, Vec<(usize, usize)>) {
    let row = list::selected(&b.rows, &ui.hub.diary.list);
    let idx = row
        .as_ref()
        .and_then(|r| b.members.get(&r.key))
        .cloned()
        .unwrap_or_default();
    (row, ordered(data(ui), &idx))
}

/// The entry `shift+t`, `e`, ... act on: the one picked in the detail, or the search hit.
fn current(ui: &UiState, b: &Built) -> Option<usize> {
    let (row, ord) = selected_members(ui, b);
    if searching(ui) {
        return ord.first().map(|(i, _)| *i);
    }
    row?;
    if ui.hub.diary.focus {
        return ord.get(ui.hub.diary.detail_sel).map(|(i, _)| *i);
    }
    None
}

/// ` (guessed)` while the topic or summary is only proposed by the summariser.
fn mark(o: &Option<String>) -> &'static str {
    match o.as_deref() {
        Some("proposed") => " (guessed)",
        _ => "",
    }
}

fn entry_lines(d: &Data, e: &Entry, depth: usize, sel: bool) -> Vec<DetailLine> {
    let ind = depth.min(3) as u8;
    let mut v = vec![
        DetailLine::new(
            LineStyle::Title,
            format!(
                "{}{}{}",
                if sel { "▸ " } else { "" },
                if depth > 0 { "└ " } else { "" },
                e.title
            ),
        )
        .indent(ind),
    ];
    let mut m: Vec<String> = vec![];
    m.push(
        e.topic
            .and_then(|t| diary::topic_path(&d.topics, t))
            .map(|p| format!("{p}{}", mark(&e.topic_origin)))
            .unwrap_or_else(|| "(no topic)".into()),
    );
    if let Some(r) = &e.repo {
        m.push(r.clone());
    }
    if e.updated_at > e.created_at {
        m.push(fmt_dur(e.updated_at - e.created_at));
    }
    m.push(if e.outcome.is_empty() {
        "active".into()
    } else {
        e.outcome.clone()
    });
    if !e.cost.is_empty() {
        m.push(e.cost.clone());
    }
    if e.archived {
        m.push("archived".into());
    }
    v.push(DetailLine::new(LineStyle::Meta, m.join(" · ")).indent(ind));
    if let Some(s) = &e.summary {
        v.push(
            DetailLine::new(
                LineStyle::Quote,
                format!("“{s}”{}", mark(&e.summary_origin)),
            )
            .indent(ind),
        );
    }
    if let Some(n) = &e.note {
        v.push(DetailLine::new(LineStyle::Note, format!("note: {n}")).indent(ind));
    }
    v
}

/// `None`: not this view's action (the shell goes on with it).
pub fn reduce(ui: &mut UiState, a: &Action, ctx: &ReduceCtx) -> Option<Vec<Cmd>> {
    let _ = ctx;
    let b = build(ui);
    if let Action::Diary(act) = a {
        return Some(act_reduce(ui, &b, *act));
    }
    // Focus in the detail: j/k pick a session, enter goes to it, esc / h leave.
    if ui.hub.diary.focus && !searching(ui) {
        let (_, ord) = selected_members(ui, &b);
        let n = ord.len();
        let st = &mut ui.hub.diary;
        match a {
            Action::SelectDown | Action::SelectUp | Action::SelectBy(_) => {
                let d = match a {
                    Action::SelectDown => 1,
                    Action::SelectUp => -1,
                    Action::SelectBy(d) => i64::from(*d),
                    _ => 0,
                };
                st.detail_sel =
                    (st.detail_sel as i64 + d).clamp(0, n.saturating_sub(1) as i64) as usize;
                return Some(vec![]);
            }
            Action::Cancel | Action::FoldTree => {
                st.focus = false;
                return Some(vec![]);
            }
            Action::AnswerEnter | Action::Submit => {
                let id = ord
                    .get(st.detail_sel)
                    .and_then(|(i, _)| data(ui).entries[*i].id.parse::<SessionId>().ok());
                if let Some(id) = id {
                    crate::actions::select_session(ui, id);
                    super::switch(ui, ViewId::Sessions);
                }
                return Some(vec![]);
            }
            _ => {}
        }
    }
    // `l` / `enter` on a group of sessions: move into the detail.
    if !searching(ui) && matches!(a, Action::UnfoldTree | Action::AnswerEnter | Action::Submit) {
        let (row, ord) = selected_members(ui, &b);
        let leaf = row.as_ref().is_some_and(|r| !r.header);
        if !ord.is_empty() && leaf {
            let st = &mut ui.hub.diary;
            st.focus = true;
            st.detail_sel = 0;
            return Some(vec![]);
        }
    }
    let before = list::selected(&b.rows, &ui.hub.diary.list).map(|r| r.key);
    let out = super::list_reduce(ui, VIEW, &b.rows, a, MODES);
    let after = list::selected(&build(ui).rows, &ui.hub.diary.list).map(|r| r.key);
    if before != after {
        ui.hub.diary.focus = false;
        ui.hub.diary.detail_sel = 0;
    }
    out
}

fn warn(ui: &mut UiState, m: &str) -> Vec<Cmd> {
    ui.toast = Some(Toast::warn(m));
    vec![]
}

fn act_reduce(ui: &mut UiState, b: &Built, act: Act) -> Vec<Cmd> {
    let Some(i) = current(ui, b) else {
        return warn(
            ui,
            "Pick a session first: l or enter moves into the day or topic",
        );
    };
    let e = data(ui).entries[i].clone();
    let Ok(id) = e.id.parse::<SessionId>() else {
        return warn(ui, "This entry has no usable session id");
    };
    match act {
        Act::Topic => {
            let cur = e
                .topic
                .and_then(|t| diary::topic_path(&data(ui).topics, t))
                .unwrap_or_default();
            ui.mode = Mode::Diary {
                kind: DiaryInput::Topic,
                buf: cur.into(),
                id: Some(id),
            };
            vec![]
        }
        Act::Learning => {
            ui.mode = Mode::Diary {
                kind: DiaryInput::Learning,
                buf: String::new().into(),
                id: Some(id),
            };
            vec![]
        }
        Act::Memory => vec![Cmd::OpenMemory(id)],
        Act::Summarise => vec![Cmd::Diary(DiaryCmd::Summarise(id))],
        Act::Note => {
            ui.mode = Mode::Note {
                buf: e.note.unwrap_or_default().into(),
                id,
            };
            vec![]
        }
        Act::Accept | Act::Reject => {
            let yes = act == Act::Accept;
            if e.topic_origin.as_deref().is_some_and(|o| o != "user") {
                vec![Cmd::Diary(if yes {
                    DiaryCmd::AcceptTopic(id)
                } else {
                    DiaryCmd::RejectTopic(id)
                })]
            } else if e.summary_origin.as_deref() == Some("proposed") {
                vec![Cmd::Diary(if yes {
                    DiaryCmd::AcceptSummary(id)
                } else {
                    DiaryCmd::RejectSummary(id)
                })]
            } else {
                warn(ui, "Nothing proposed here")
            }
        }
    }
}

/// Submit of a [`Mode::Diary`] prompt (Enter).
pub fn submit(ui: &mut UiState, kind: DiaryInput, buf: String, id: Option<SessionId>) -> Vec<Cmd> {
    let text = buf.trim().to_string();
    if text.is_empty() {
        ui.mode = Mode::Diary {
            kind,
            buf: buf.into(),
            id,
        };
        return warn(ui, "Type something first (Esc cancels)");
    }
    match kind {
        DiaryInput::Topic => {
            if let Err(e) = diary::parse_topic_path(&text) {
                ui.mode = Mode::Diary {
                    kind,
                    buf: buf.into(),
                    id,
                };
                return warn(
                    ui,
                    &match e {
                        diary::PathError::TooDeep => {
                            "Topics are two levels: area / topic".to_string()
                        }
                        diary::PathError::Empty => "A part of the path is empty".to_string(),
                    },
                );
            }
            id.map(|id| vec![Cmd::Diary(DiaryCmd::AssignTopic { id, path: text })])
                .unwrap_or_default()
        }
        DiaryInput::Learning => vec![Cmd::Diary(DiaryCmd::AddLearning { id, text })],
        DiaryInput::EditLearning(l) => vec![Cmd::Diary(DiaryCmd::EditLearning { id: l, text })],
    }
}

/// Existing topic paths that match what is typed (the prompt's type-ahead).
pub fn topic_choices(ui: &UiState, typed: &str) -> Vec<String> {
    let d = data(ui);
    let q = typed.to_lowercase();
    d.topics
        .iter()
        .filter(|t| !t.archived)
        .filter_map(|t| diary::topic_path(&d.topics, t.id))
        .filter(|p| p.to_lowercase().contains(q.trim()))
        .take(6)
        .collect()
}

/// A key while a field of this view is in edit; `true` when the edit ended.
pub fn edit_key(ui: &mut UiState, c: &KeyChord, typed: Option<&str>) -> bool {
    list::edit_key(&mut ui.hub.diary.list, c, typed)
}

pub fn title(ui: &UiState) -> String {
    if searching(ui) {
        return "Diary · search".into();
    }
    format!(
        "Diary · {}",
        if topics_mode(ui) {
            "topics"
        } else {
            "timeline"
        }
    )
}

pub fn detail(ui: &UiState) -> Vec<String> {
    lines(ui).iter().map(DetailLine::plain).collect()
}

pub fn lines(ui: &UiState) -> Vec<DetailLine> {
    let b = build(ui);
    let d = data(ui);
    let (row, ord) = selected_members(ui, &b);
    let mut v = vec![];
    if let Some(r) = &row {
        v.push(DetailLine::new(LineStyle::Title, r.text.clone()));
    }
    let focus = ui.hub.diary.focus && !searching(ui);
    for (n, (i, depth)) in ord.iter().enumerate() {
        v.extend(entry_lines(
            d,
            &d.entries[*i],
            *depth,
            focus && n == ui.hub.diary.detail_sel,
        ));
    }
    v
}

fn topic_ctx(ui: &UiState, b: &Built) -> Option<i64> {
    let (row, _) = selected_members(ui, b);
    if let Some(r) = &row
        && let Some(id) = r
            .key
            .strip_prefix("t:")
            .or_else(|| r.key.strip_prefix("a:"))
    {
        return id.parse().ok();
    }
    current(ui, b)
        .and_then(|i| data(ui).entries[i].topic)
        .or_else(|| {
            let (_, ord) = selected_members(ui, b);
            let t: Vec<Option<i64>> = ord
                .iter()
                .map(|(i, _)| data(ui).entries[*i].topic)
                .collect();
            t.first()
                .copied()
                .flatten()
                .filter(|f| t.iter().all(|x| x == &Some(*f)))
        })
}

fn money(v: f64) -> String {
    format!("~${v:.2}")
}

/// The learnings shown for a topic (an area includes its topics).
pub fn learnings_of(d: &Data, topic: i64) -> Vec<&diary::Learning> {
    d.learnings
        .iter()
        .filter(|l| {
            l.topic_id.is_some_and(|t| {
                t == topic
                    || d.topics
                        .iter()
                        .any(|x| x.id == t && x.parent == Some(topic))
            })
        })
        .collect()
}

pub fn learning_mark(l: &diary::Learning) -> &'static str {
    match l.status.as_str() {
        "accepted" => "✓",
        "rejected" => "✗",
        _ => "?",
    }
}

pub fn inspector(ui: &UiState) -> Vec<(String, String)> {
    let b = build(ui);
    let d = data(ui);
    let mut v = vec![];
    let topic = topic_ctx(ui, &b);
    let (_, ord) = selected_members(ui, &b);
    let set: Vec<&Entry> = match topic {
        Some(t) => d
            .entries
            .iter()
            .filter(|e| {
                e.topic == Some(t)
                    || e.topic
                        .is_some_and(|x| d.topics.iter().any(|y| y.id == x && y.parent == Some(t)))
            })
            .collect(),
        None => ord.iter().map(|(i, _)| &d.entries[*i]).collect(),
    };
    if let Some(t) = topic.and_then(|t| diary::topic_path(&d.topics, t)) {
        v.push(("topic".into(), t));
    }
    if !set.is_empty() {
        let since = set.iter().map(|e| e.created_at).min().unwrap_or(0);
        let day = crate::views::ledger::date::format(
            since.div_euclid(86_400) + i64::from(d.offset) / 86_400,
        );
        v.push(("sessions".into(), format!("{} · since {day}", set.len())));
        let merged = set
            .iter()
            .filter(|e| e.outcome.starts_with("merged"))
            .count();
        v.push(("merged".into(), format!("{merged} PRs")));
        let cost: f64 = set.iter().filter_map(|e| e.cost_usd).sum();
        if cost > 0.0 {
            v.push(("cost".into(), money(cost)));
        }
    }
    if let Some(t) = topic {
        let ls = learnings_of(d, t);
        v.push(("learnings".into(), format!("({})", ls.len())));
        for l in ls {
            v.push((format!("{} {}", learning_mark(l), l.kind), l.text.clone()));
        }
    }
    v
}

pub fn error(_ui: &UiState) -> Option<String> {
    None
}

pub fn empty(ui: &UiState, km: &Keymap) -> EmptyState {
    let (title, body) = if topics_mode(ui) && !data(ui).entries.is_empty() {
        (
            "No topics",
            "No topics. Select a session and press shift+t.",
        )
    } else {
        ("No diary", "No sessions yet.")
    };
    EmptyState {
        title: title.into(),
        body: body.into(),
        hints: km
            .key_for(&Action::GoView(ViewId::Sessions))
            .map(|keys| Hint {
                keys,
                label: "sessions".into(),
            })
            .into_iter()
            .collect(),
    }
}

pub fn footer(_ui: &UiState, km: &Keymap) -> Vec<Hint> {
    let mut h = super::list_hints(km, "open");
    for (a, l) in [
        (Act::Topic, "topic"),
        (Act::Learning, "learning"),
        (Act::Memory, "memory"),
        (Act::Note, "note"),
    ] {
        if let Some(keys) = km.key_for(&Action::Diary(a)) {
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
        ("Diary: assign a topic", Act::Topic),
        ("Diary: add a learning", Act::Learning),
        ("Diary: memory files of the repo", Act::Memory),
        ("Diary: edit the note", Act::Note),
        ("Summarise session now", Act::Summarise),
    ]
    .into_iter()
    .map(|(l, a)| (l.to_string(), Action::Diary(a)))
    .collect()
}
