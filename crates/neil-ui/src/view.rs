//! Feature-free screen view-model: everything the GUI shell renders is computed here.
use crate::{
    actions::Cmd,
    decision,
    keymap::{Action, Keymap},
    model::{ConfirmKind, Mode, PrInfo, SessionDetail, Toast, UiState, Why, fmt_age},
    palette::{self, PaletteItem},
};
use neil_board::{Board, BoardFilter, SessionView, TreeNode};
use neil_core::{Event, Light, SessionId, config::Config};
use neil_orchestrator::OverlayEdit;
use neil_runner::Redactor;
use std::collections::BTreeSet;

/// One line of the fleet rail (group header or session).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct FleetRow {
    /// `None` = group header (not selectable).
    pub id: Option<SessionId>,
    pub depth: u8,
    pub title: String,
    pub light: Light,
    pub state: String,
    pub unread: u32,
    /// Sessions under a group header.
    pub count: usize,
    pub selected: bool,
    pub pinned: bool,
    /// Secondary line (state · age · PR); filled by [`annotate_rows`].
    pub sub: String,
    /// Group key (headers only).
    pub key: String,
    /// Folded group header: its sessions are not listed.
    pub collapsed: bool,
    /// Sessions needing you under a group header (shown while it is folded).
    pub needs: usize,
    /// The row just changed place because its light changed.
    pub moved: bool,
    /// Personal overlay marks: `pinned`, `muted`, `snoozed`, `note`.
    pub marks: Vec<&'static str>,
}

fn count(n: &TreeNode) -> usize {
    1 + n.children.iter().map(count).sum::<usize>()
}

fn needs(n: &TreeNode) -> usize {
    (n.state == "needs_me") as usize + n.children.iter().map(needs).sum::<usize>()
}

pub fn fleet_rows(b: &Board, selected: Option<&SessionId>) -> Vec<FleetRow> {
    fleet_rows_in(b, selected, &BTreeSet::new())
}

/// Fleet rows with folded groups reduced to their header.
pub fn fleet_rows_in(
    b: &Board,
    selected: Option<&SessionId>,
    collapsed: &BTreeSet<String>,
) -> Vec<FleetRow> {
    fn go(n: &TreeNode, depth: u8, sel: Option<&SessionId>, out: &mut Vec<FleetRow>) {
        out.push(FleetRow {
            id: Some(n.id.clone()),
            depth,
            title: n.title.clone(),
            light: n.light,
            state: n.state.clone(),
            unread: n.unread,
            count: 0,
            selected: sel == Some(&n.id),
            pinned: n.pinned,
            sub: String::new(),
            key: String::new(),
            collapsed: false,
            needs: 0,
            moved: false,
            marks: vec![],
        });
        n.children
            .iter()
            .for_each(|c| go(c, depth.saturating_add(1), sel, out));
    }
    let mut out = vec![];
    for g in &b.groups {
        out.push(FleetRow {
            id: None,
            depth: 0,
            title: g.title.clone(),
            light: g.light,
            state: String::new(),
            unread: 0,
            count: g.roots.iter().map(count).sum(),
            selected: false,
            pinned: false,
            sub: String::new(),
            key: g.key.clone(),
            collapsed: collapsed.contains(&g.key),
            needs: g.roots.iter().map(needs).sum(),
            moved: false,
            marks: vec![],
        });
        if !collapsed.contains(&g.key) {
            g.roots.iter().for_each(|r| go(r, 0, selected, &mut out));
        }
    }
    out
}

/// Key of the group a session is listed under.
pub fn group_of(b: &Board, id: &SessionId) -> Option<String> {
    fn has(n: &TreeNode, id: &SessionId) -> bool {
        &n.id == id || n.children.iter().any(|c| has(c, id))
    }
    b.groups
        .iter()
        .find(|g| g.roots.iter().any(|r| has(r, id)))
        .map(|g| g.key.clone())
}

/// Order siblings by pin, then name: a row keeps its place when its light changes.
pub fn sort_stable(b: &mut Board) {
    fn go(v: &mut [TreeNode]) {
        v.sort_by(|a, b| {
            b.pinned
                .cmp(&a.pinned)
                .then_with(|| a.title.to_lowercase().cmp(&b.title.to_lowercase()))
                .then_with(|| a.id.cmp(&b.id))
        });
        v.iter_mut().for_each(|n| go(&mut n.children));
    }
    b.groups.iter_mut().for_each(|g| go(&mut g.roots));
}

/// Session ids the rail lists right now (folded groups excluded), in display order.
pub fn visible_ids(st: &UiState) -> Vec<SessionId> {
    fleet_rows_in(&st.board, None, &st.collapsed)
        .into_iter()
        .filter_map(|r| r.id)
        .collect()
}

/// The part of the rail that fits, plus how many sessions are cut off on either side.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct FleetWindow {
    pub rows: Vec<FleetRow>,
    pub above: usize,
    pub below: usize,
}

const ROW_PX: f32 = 42.0;
const GROUP_PX: f32 = 30.0;
const MORE_PX: f32 = 24.0;

/// Height left for fleet rows in a window `h` logical px tall (bars, section label, padding).
pub fn fleet_px(h: f32) -> f32 {
    h - 40.0 - 28.0 - 36.0 - 8.0
}

/// Keep the selected row on screen without a scroll API: when the rail is taller than
/// `avail` px, it is cut into pages and the page holding the selection is shown. Moving
/// inside a page never shifts the list; "more" markers say what is cut off.
pub fn fleet_window(rows: Vec<FleetRow>, avail: f32) -> FleetWindow {
    let px = |r: &FleetRow| if r.id.is_some() { ROW_PX } else { GROUP_PX };
    if rows.iter().map(px).sum::<f32>() <= avail {
        return FleetWindow {
            rows,
            above: 0,
            below: 0,
        };
    }
    let page_px = (avail - 2.0 * MORE_PX).max(ROW_PX);
    let mut pages: Vec<(usize, usize)> = vec![];
    let (mut start, mut used) = (0, 0.0);
    for (i, r) in rows.iter().enumerate() {
        if used + px(r) > page_px && i > start {
            pages.push((start, i));
            (start, used) = (i, 0.0);
        }
        used += px(r);
    }
    pages.push((start, rows.len()));
    let sel = rows.iter().position(|r| r.selected).unwrap_or(0);
    let (a, b) = pages
        .into_iter()
        .find(|(a, b)| (*a..*b).contains(&sel))
        .unwrap_or((0, rows.len()));
    let count = |v: &[FleetRow]| v.iter().filter(|r| r.id.is_some()).count();
    FleetWindow {
        above: count(&rows[..a]),
        below: count(&rows[b..]),
        rows: rows[a..b].to_vec(),
    }
}

/// Fill each session row's secondary line from the session views: `state · age · #PR stage`.
/// "needs you" is left out (the row already carries the red tag).
pub fn annotate_rows(rows: &mut [FleetRow], views: &[SessionView], now: i64, moved: &[SessionId]) {
    for r in rows.iter_mut() {
        r.moved = r.id.as_ref().is_some_and(|id| moved.contains(id));
        let Some(v) =
            r.id.as_ref()
                .and_then(|id| views.iter().find(|v| &v.facts.id == id))
        else {
            continue;
        };
        let mut parts = vec![];
        // A session that is not running says so (queued, failed, ...) instead of its rule state.
        if v.facts.status != "running" {
            parts.push(v.facts.status.clone());
        } else if v.facts.state != "needs_me" {
            parts.push(state_label(&v.facts.state));
        }
        parts.push(fmt_age(v.facts.age_secs));
        if let Some(p) = v.prs.first() {
            parts.push(format!("#{} {}", p.number, p.stage));
        }
        // Pin is a chip; the quieter overlay flags are words on the second line.
        let asleep = v.overlay.snooze_until.is_some_and(|t| t > now);
        r.marks = [
            (r.pinned, "pinned"),
            (v.overlay.muted, "muted"),
            (asleep, "snoozed"),
            (v.overlay.note.is_some(), "note"),
        ]
        .iter()
        .filter(|m| m.0)
        .map(|m| m.1)
        .collect();
        parts.extend(
            r.marks
                .iter()
                .filter(|m| **m != "pinned")
                .map(|m| m.to_string()),
        );
        r.sub = parts.join(" · ");
    }
}

/// The board narrowed to sessions whose title, repo or state contains `q` (case-insensitive).
/// A matching session keeps its whole subtree; a parent stays when a descendant matches.
pub fn filter_board(b: &Board, q: &str) -> Board {
    let q = q.trim().to_lowercase();
    if q.is_empty() {
        return b.clone();
    }
    fn keep(n: &TreeNode, q: &str) -> Option<TreeNode> {
        let hit = n.title.to_lowercase().contains(q)
            || n.repo
                .as_ref()
                .is_some_and(|r| r.to_lowercase().contains(q))
            || state_label(&n.state).contains(q);
        if hit {
            return Some(n.clone());
        }
        let children: Vec<_> = n.children.iter().filter_map(|c| keep(c, q)).collect();
        (!children.is_empty()).then(|| TreeNode {
            children,
            ..n.clone()
        })
    }
    let groups: Vec<_> = b
        .groups
        .iter()
        .filter_map(|g| {
            let roots: Vec<_> = g.roots.iter().filter_map(|r| keep(r, &q)).collect();
            (!roots.is_empty()).then(|| neil_board::GroupNode { roots, ..g.clone() })
        })
        .collect();
    let mut out = Board {
        groups,
        needs_me: vec![],
    };
    out.needs_me = b
        .needs_me
        .iter()
        .filter(|id| out.find(id).is_some())
        .cloned()
        .collect();
    out
}

/// Session ids in display order.
pub fn flat_ids(b: &Board) -> Vec<SessionId> {
    fleet_rows(b, None)
        .into_iter()
        .filter_map(|r| r.id)
        .collect()
}

/// Keep the selection valid: a vanished selection (or none) falls to the first
/// session needing attention, else the first row. Returns true if it changed.
pub fn ensure_selection(st: &mut UiState) -> bool {
    if st
        .selected
        .as_ref()
        .is_some_and(|s| st.board.find(s).is_some())
    {
        return false;
    }
    let next = st
        .board
        .needs_me
        .first()
        .cloned()
        .or_else(|| flat_ids(&st.board).into_iter().next());
    let changed = next != st.selected;
    st.selected = next;
    changed
}

/// A count shown as a pill in the top bar.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Pill {
    pub light: Option<Light>,
    pub label: String,
    pub active: bool,
    /// What a click does (`None` = not clickable).
    pub action: Option<Action>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct TopBar {
    pub pills: Vec<Pill>,
    pub filters: Vec<Pill>,
}

pub fn top_bar(b: &Board, f: &BoardFilter, query: &str) -> TopBar {
    let rows = fleet_rows(b, None);
    let sessions: Vec<_> = rows.iter().filter(|r| r.id.is_some()).collect();
    let n = |l: Light| sessions.iter().filter(|r| r.light == l).count();
    let mut pills = vec![];
    let mut push = |light, count: usize, label: &str| {
        if count > 0 {
            pills.push(Pill {
                light: Some(light),
                label: format!("{count} {label}"),
                active: light == Light::Red,
                action: Some(match light {
                    Light::Red => Action::NextNeedsMe,
                    l => Action::JumpLight(l),
                }),
            });
        }
    };
    push(Light::Red, b.needs_me.len().max(n(Light::Red)), "need you");
    push(Light::Blue, n(Light::Blue), "review");
    push(Light::Yellow, n(Light::Yellow), "stalled");
    push(Light::Green, n(Light::Green), "working");
    if !sessions.is_empty() {
        pills.push(Pill {
            light: None,
            label: match sessions.len() {
                1 => "1 session".into(),
                n => format!("{n} sessions"),
            },
            active: false,
            action: None,
        });
    }
    let chip = |label: &str, active, action| Pill {
        light: None,
        label: label.into(),
        active,
        action: Some(action),
    };
    let mut filters = vec![];
    if !query.trim().is_empty() {
        // An active text filter is always visible and one click from gone.
        filters.push(chip(
            &format!("filter: {} ✕", clip(query.trim(), 24)),
            true,
            Action::ClearFilter,
        ));
    }
    filters.push(chip("unread only", f.unread_only, Action::ToggleUnread));
    filters.push(chip("archived", f.show_archived, Action::ToggleArchived));
    TopBar { pills, filters }
}

/// Top bar for the whole UI state: the order chip appears while rows are kept by name.
pub fn top_bar_for(st: &UiState) -> TopBar {
    let mut bar = top_bar(&st.all, &st.filter, &st.query);
    if st.stable {
        bar.filters.insert(
            0,
            Pill {
                light: None,
                label: "by name".into(),
                active: true,
                action: Some(Action::ToggleStable),
            },
        );
    }
    bar
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Hint {
    pub keys: String,
    pub label: String,
}

fn hint(km: &Keymap, a: &Action, label: &str) -> Option<Hint> {
    km.key_for(a).map(|keys| Hint {
        keys,
        label: label.into(),
    })
}

fn fixed(keys: &str, label: &str) -> Option<Hint> {
    Some(Hint {
        keys: keys.into(),
        label: label.into(),
    })
}

fn spawn_action(cfg: &Config) -> Action {
    Action::OpenWizard(
        cfg.wizard
            .first()
            .map(|w| w.id.clone())
            .unwrap_or_else(|| "spawn".into()),
    )
}

fn nav_hint(km: &Keymap) -> Option<Hint> {
    let (d, u) = (
        km.key_for(&Action::SelectDown)?,
        km.key_for(&Action::SelectUp)?,
    );
    Some(Hint {
        keys: format!("{d}/{u}"),
        label: "move".into(),
    })
}

/// Context-sensitive footer hints: only what is useful right now.
pub fn footer_hints(
    st: &UiState,
    km: &Keymap,
    cfg: &Config,
    sel: Option<&SessionView>,
    live: bool,
) -> Vec<Hint> {
    let h = match &st.mode {
        Mode::LineInput { .. } => vec![fixed("Enter", "send line"), fixed("Esc", "cancel")],
        Mode::Wizard => {
            let mut v = vec![fixed("↑/↓", "choose"), fixed("Enter", "next")];
            if st.wizard.as_ref().is_some_and(|w| w.step > 0) {
                v.push(fixed("Backspace", "back"));
            }
            v.push(fixed("Esc", "cancel"));
            v
        }
        Mode::Filter => vec![fixed("Enter", "keep filter"), fixed("Esc", "clear")],
        Mode::Palette => vec![
            fixed("↑/↓", "choose"),
            fixed("Enter", "run"),
            fixed("Esc", "close"),
        ],
        Mode::Note { .. } => vec![fixed("Enter", "save note"), fixed("Esc", "cancel")],
        Mode::Confirm(c) => vec![
            fixed(
                "y",
                match c.kind {
                    ConfirmKind::Archive => "archive",
                    ConfirmKind::Terminate => "terminate",
                },
            ),
            fixed("n", "keep it"),
        ],
        Mode::Normal if st.help => vec![fixed("Esc", "close help")],
        Mode::Normal => {
            let mut v = vec![];
            if live && sel.is_some_and(|s| s.facts.state == "needs_me") {
                v.push(hint(km, &Action::AnswerYes, "yes"));
                v.push(hint(km, &Action::AnswerNo, "no"));
                v.push(hint(km, &Action::AnswerEnter, "confirm"));
            }
            if sel.is_some() {
                v.push(nav_hint(km));
            }
            if sel.is_some() && live {
                v.push(hint(km, &Action::LineInput, "send line"));
            }
            if !st.board.needs_me.is_empty() {
                v.push(hint(km, &Action::NextNeedsMe, "next needs-me"));
            }
            if sel.is_some() || !st.query.is_empty() {
                v.push(hint(km, &Action::Filter, "filter"));
            }
            v.push(hint(km, &spawn_action(cfg), "new session"));
            v.push(hint(km, &Action::Palette, "commands"));
            v.push(hint(km, &Action::ToggleHelp, "help"));
            v
        }
    };
    h.into_iter().flatten().collect()
}

pub fn mode_label(st: &UiState) -> &'static str {
    match st.mode {
        Mode::Normal if st.help => "HELP",
        Mode::Normal => "NORMAL",
        Mode::LineInput { .. } => "INPUT",
        Mode::Wizard => "WIZARD",
        Mode::Filter => "FILTER",
        Mode::Palette => "COMMAND",
        Mode::Note { .. } => "NOTE",
        Mode::Confirm(_) => "CONFIRM",
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct HelpSection {
    pub title: String,
    pub hints: Vec<Hint>,
}

/// Full keyboard reference, generated from the live keymap (config overrides included).
pub fn help_sections(km: &Keymap, cfg: &Config) -> Vec<HelpSection> {
    let sec = |title: &str, items: Vec<Option<Hint>>| HelpSection {
        title: title.into(),
        hints: items.into_iter().flatten().collect(),
    };
    let mut spawn: Vec<Option<Hint>> = cfg
        .wizard
        .iter()
        .map(|w| {
            hint(
                km,
                &Action::OpenWizard(w.id.clone()),
                &format!("wizard: {}", w.id),
            )
        })
        .collect();
    if spawn.is_empty() {
        spawn.push(hint(km, &spawn_action(cfg), "new session"));
    }
    vec![
        sec(
            "Navigate",
            vec![
                hint(km, &Action::SelectDown, "next session"),
                hint(km, &Action::SelectUp, "previous session"),
                hint(
                    km,
                    &Action::NextNeedsMe,
                    "jump to next session that needs you",
                ),
                fixed("Click", "select a session"),
            ],
        ),
        sec(
            "Answer (guarded)",
            vec![
                hint(km, &Action::AnswerYes, "answer yes to the pending prompt"),
                hint(km, &Action::AnswerNo, "answer no"),
                hint(km, &Action::AnswerEnter, "confirm the default"),
                fixed("1–9", "pick that option of a numbered prompt"),
                hint(km, &Action::LineInput, "type a line to send"),
                hint(km, &Action::Compact, "send /compact"),
            ],
        ),
        sec("Sessions", {
            spawn.extend([
                hint(km, &Action::TogglePin, "pin / unpin"),
                hint(km, &Action::ToggleMute, "mute / unmute"),
                hint(km, &Action::Snooze, "snooze 1 h / wake"),
                hint(km, &Action::EditNote, "edit note"),
                hint(km, &Action::OpenPr, "open pull request in browser"),
                hint(km, &Action::Archive, "archive (asks first)"),
                hint(km, &Action::Terminate, "terminate (asks first)"),
            ]);
            spawn
        }),
        sec(
            "View",
            vec![
                hint(
                    km,
                    &Action::Palette,
                    "command palette: any action or session",
                ),
                hint(km, &Action::Filter, "filter sessions by text"),
                hint(km, &Action::ToggleCollapse, "fold / unfold group"),
                hint(km, &Action::ToggleStable, "order by name / by urgency"),
                hint(km, &Action::ToggleWhy, "why is it in this state?"),
                hint(km, &Action::ToggleUnread, "unread only"),
                hint(km, &Action::ToggleArchived, "show archived"),
                hint(km, &Action::ToggleHelp, "this help"),
                hint(km, &Action::Cancel, "close / cancel"),
            ],
        ),
    ]
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct EmptyState {
    pub title: String,
    pub body: String,
    pub hints: Vec<Hint>,
}

pub fn empty_fleet(f: &BoardFilter, query: &str, km: &Keymap, cfg: &Config) -> EmptyState {
    if !query.trim().is_empty() {
        return EmptyState {
            title: "No match".into(),
            body: format!("No session matches “{}”.", clip(query.trim(), 40)),
            hints: fixed("Esc", "clear filter").into_iter().collect(),
        };
    }
    if f.unread_only {
        return EmptyState {
            title: "Nothing unread".into(),
            body: "The unread filter is hiding every session.".into(),
            hints: hint(km, &Action::ToggleUnread, "show all")
                .into_iter()
                .collect(),
        };
    }
    EmptyState {
        title: "No sessions yet".into(),
        body: "Spawn a cloud session and it shows up here with a traffic light.".into(),
        hints: hint(km, &spawn_action(cfg), "new session")
            .into_iter()
            .collect(),
    }
}

/// Center pane when nothing is selected.
pub fn empty_center(st: &UiState, km: &Keymap, cfg: &Config) -> EmptyState {
    if flat_ids(&st.board).is_empty() {
        return EmptyState {
            title: "Welcome to Neil".into(),
            body: "Mission control for your cloud coding sessions. Red means a session is \
                   waiting on you; everything else can run unattended."
                .into(),
            hints: [
                hint(km, &spawn_action(cfg), "spawn your first session"),
                hint(km, &Action::NextNeedsMe, "jump to whatever needs you"),
                hint(km, &Action::ToggleHelp, "all keyboard shortcuts"),
            ]
            .into_iter()
            .flatten()
            .collect(),
        };
    }
    EmptyState {
        title: "No session selected".into(),
        body: "Pick a session on the left to see its terminal.".into(),
        hints: [
            nav_hint(km),
            hint(km, &Action::NextNeedsMe, "next needs-me"),
        ]
        .into_iter()
        .flatten()
        .collect(),
    }
}

/// Center pane when the selected session has no terminal frame to show. Says why in words
/// (never "connecting" for a terminal that is not hosted here) and what still works.
pub fn empty_terminal(s: &SessionView, d: &SessionDetail, km: &Keymap, cfg: &Config) -> EmptyState {
    let (title, body) = match (s.facts.status.as_str(), d.live) {
        ("queued", _) => (
            "Queued",
            "Waiting for a free slot; the terminal attaches when the session starts.",
        ),
        ("spawning", _) => ("Starting", "The cloud session is being created."),
        ("running", true) => ("Connecting", "Waiting for the first terminal frame."),
        ("running", false) => (
            "Terminal not attached",
            "This session is running, but its terminal is not hosted by this Neil window, so \
             there is nothing to show or answer here. State, events and pull requests on the \
             right keep updating.",
        ),
        ("failed", _) => (
            "Session failed",
            "The session ended with an error; its terminal is gone. The timeline on the right \
             shows what happened.",
        ),
        _ => (
            "Session ended",
            "The session finished; its terminal is gone. The timeline on the right shows what \
             happened.",
        ),
    };
    let mut body = body.to_string();
    if let Some(last) = timeline(&d.events, d.now, 1).first() {
        body.push_str(&format!(" Last event: {} ({} ago).", last.label, last.ago));
    }
    EmptyState {
        title: title.into(),
        body,
        hints: [
            hint(km, &Action::NextNeedsMe, "next session that needs you"),
            hint(km, &spawn_action(cfg), "new session"),
        ]
        .into_iter()
        .flatten()
        .collect(),
    }
}

/// Bottom prompt bar (line input or wizard step).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct PromptView {
    pub label: String,
    pub step: Option<String>,
    pub buf: String,
    pub choices: Vec<String>,
    /// Index of the highlighted choice (`Enter` takes it).
    pub picked: Option<usize>,
    /// Steps already answered, in order.
    pub done: Vec<(String, String)>,
}

pub fn prompt_view(st: &UiState, cfg: &Config) -> Option<PromptView> {
    match &st.mode {
        Mode::Normal | Mode::Palette | Mode::Confirm(_) => None,
        Mode::Note { buf, id } => Some(PromptView {
            label: match st.all.find(id) {
                Some(n) => format!("note for “{}” ›", clip(&n.title, 40)),
                None => "note ›".into(),
            },
            step: None,
            buf: buf.clone(),
            choices: vec![],
            picked: None,
            done: vec![],
        }),
        Mode::LineInput { buf, guard } => Some(PromptView {
            label: match st.board.find(&guard.session_id) {
                Some(n) => format!("send line to “{}” ›", clip(&n.title, 40)),
                None => "send line ›".into(),
            },
            step: None,
            buf: buf.clone(),
            choices: vec![],
            picked: None,
            done: vec![],
        }),
        Mode::Filter => Some(PromptView {
            label: "filter ›".into(),
            step: None,
            buf: st.query.clone(),
            choices: vec![],
            picked: None,
            done: vec![],
        }),
        Mode::Wizard => {
            let run = st.wizard.as_ref()?;
            let w = cfg.wizard.iter().find(|w| w.id == run.id)?;
            let v = run.current(w, cfg)?;
            let choices = run.matches(w, cfg, &st.input);
            Some(PromptView {
                label: v.prompt,
                step: Some(format!("{}/{}", run.step + 1, w.steps.len())),
                buf: st.input.clone(),
                picked: (!choices.is_empty()).then(|| st.choice.min(choices.len() - 1)),
                choices,
                done: w.steps[..run.step.min(w.steps.len())]
                    .iter()
                    .filter_map(|s| Some((s.ask.clone(), run.answers.get(&s.ask)?.clone())))
                    .collect(),
            })
        }
    }
}

/// Human wording for a rule state (`needs_me` reads as "needs you" from the app's side).
pub fn state_label(state: &str) -> String {
    match state {
        "needs_me" => "needs you".into(),
        s => s.replace('_', " "),
    }
}

/// Label/value facts for the inspector's session card.
pub fn session_details(s: &SessionView, live: bool) -> Vec<(String, String)> {
    let mut v = vec![
        ("State".to_string(), state_label(&s.facts.state)),
        ("Status".into(), s.facts.status.clone()),
    ];
    if let Some(r) = &s.facts.repo {
        v.push(("Repo".into(), r.clone()));
    }
    v.push(("Age".into(), fmt_age(s.facts.age_secs)));
    v.push((
        "Terminal".into(),
        if live { "live" } else { "not attached" }.into(),
    ));
    if let Some(p) = s.facts.context_pct {
        v.push(("Context".into(), format!("{p}%")));
    }
    if s.facts.unread > 0 {
        v.push(("Unread".into(), s.facts.unread.to_string()));
    }
    // Pin / mute / snooze are the toggle chips below the card.
    if s.archived {
        v.push(("Flags".into(), "archived".into()));
    }
    if let Some(n) = &s.overlay.note {
        v.push(("Note".into(), n.clone()));
    }
    v
}

/// Clickable chips under the session card: overlay toggles (only kinds the config allows),
/// the rule trace, and archive or terminate — the same actions as the keys.
pub fn session_actions(
    s: &SessionView,
    cfg: &Config,
    km: &Keymap,
    now: i64,
    why: bool,
) -> Vec<Choice> {
    let allowed = |k: &str| cfg.overlay.allow.iter().any(|a| a == k);
    let asleep = s.overlay.snooze_until.is_some_and(|t| t > now);
    let running = matches!(s.facts.status.as_str(), "queued" | "spawning" | "running");
    let mut v = vec![];
    let mut add = |a: Action, label: &str, on: bool| {
        if let Some(keys) = km.key_for(&a) {
            v.push(Choice {
                keys,
                label: label.into(),
                action: a,
                primary: on,
            });
        }
    };
    if allowed("pin") {
        add(
            Action::TogglePin,
            if s.overlay.pinned { "pinned" } else { "pin" },
            s.overlay.pinned,
        );
    }
    if allowed("mute") {
        add(
            Action::ToggleMute,
            if s.overlay.muted { "muted" } else { "mute" },
            s.overlay.muted,
        );
    }
    if allowed("snooze") {
        let left = s
            .overlay
            .snooze_until
            .map(|t| fmt_age((t - now).max(0) as u64));
        let label = match (asleep, left) {
            (true, Some(l)) => format!("snoozed {l}"),
            _ => "snooze".into(),
        };
        add(Action::Snooze, &label, asleep);
    }
    if allowed("note") {
        add(Action::EditNote, "note", s.overlay.note.is_some());
    }
    add(Action::ToggleWhy, "why", why);
    if running {
        add(Action::Terminate, "terminate", false);
    } else if !s.archived {
        add(Action::Archive, "archive", false);
    }
    v
}

/// Tone of a timeline entry (colours the marker; mirrors the light semantics).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Tone {
    Neutral,
    Good,
    Attention,
    Warn,
    You,
}

impl Tone {
    pub fn class(self) -> &'static str {
        match self {
            Tone::Neutral => "neutral",
            Tone::Good => "good",
            Tone::Attention => "attention",
            Tone::Warn => "warn",
            Tone::You => "you",
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct TimelineItem {
    pub ago: String,
    pub label: String,
    pub detail: String,
    pub tone: Tone,
}

fn clip(s: &str, max: usize) -> String {
    if s.chars().count() <= max {
        return s.to_string();
    }
    let mut t: String = s.chars().take(max.saturating_sub(1)).collect();
    t.push('…');
    t
}

/// Newest-first, human wording for the event log. Free text from events is redacted.
pub fn timeline(events: &[Event], now: i64, max: usize) -> Vec<TimelineItem> {
    let red = Redactor::default();
    let text = |e: &Event, k: &str| {
        e.data
            .get(k)
            .and_then(|v| v.as_str())
            .map(|s| clip(&red.redact(s), 120))
            .unwrap_or_default()
    };
    let num = |e: &Event, k: &str| e.data.get(k).and_then(|v| v.as_i64());
    events
        .iter()
        .rev()
        .take(max)
        .map(|e| {
            let (label, detail, tone) = match e.kind.as_str() {
                "session.spawned" => ("Started".to_string(), String::new(), Tone::Good),
                "session.failed" => ("Failed to start".into(), text(e, "error"), Tone::Attention),
                "session.exited" => (
                    match num(e, "code") {
                        Some(0) => "Finished".into(),
                        Some(c) => format!("Exited with code {c}"),
                        None => "Exited".into(),
                    },
                    String::new(),
                    if num(e, "code") == Some(0) {
                        Tone::Neutral
                    } else {
                        Tone::Attention
                    },
                ),
                "session.archived" => ("Archived".into(), String::new(), Tone::Neutral),
                "session.terminated" => ("Terminated".into(), String::new(), Tone::Neutral),
                "user.overlay" => {
                    let on = e.data.get("on").and_then(|v| v.as_bool()).unwrap_or(false);
                    let what = match (text(e, "kind").as_str(), on) {
                        ("pin", true) => "pinned it",
                        ("pin", false) => "unpinned it",
                        ("mute", true) => "muted it",
                        ("mute", false) => "unmuted it",
                        ("snooze", true) => "snoozed it",
                        ("snooze", false) => "woke it",
                        ("note", true) => "saved a note",
                        ("note", false) => "cleared the note",
                        _ => "changed a flag",
                    };
                    (format!("You {what}"), String::new(), Tone::You)
                }
                "session.lost" => ("Lost contact".into(), String::new(), Tone::Warn),
                // The question when it was recorded; else the probe line (not a bare menu row).
                "vt.decision" => (
                    "Asked you".into(),
                    match text(e, "question") {
                        q if q.is_empty() => decision::tidy(&text(e, "line")),
                        q => q,
                    },
                    Tone::Attention,
                ),
                "vt.decision_cleared" => ("Prompt cleared".into(), String::new(), Tone::Neutral),
                "vt.stall" => (
                    "Stalled".into(),
                    num(e, "secs")
                        .map(|s| format!("no output for {}", fmt_age(s.max(0) as u64)))
                        .unwrap_or_default(),
                    Tone::Warn,
                ),
                "vt.resumed" => ("Resumed".into(), String::new(), Tone::Good),
                "vt.activity" => ("Working".into(), String::new(), Tone::Good),
                "vt.context_high" => (
                    "Context high".into(),
                    num(e, "pct").map(|p| format!("{p}%")).unwrap_or_default(),
                    Tone::Warn,
                ),
                "user.answered" => (
                    format!("You answered {}", text(e, "answer").to_lowercase()),
                    match text(e, "via").as_str() {
                        "" | "Local" => String::new(),
                        v => format!("via {}", v.to_lowercase()),
                    },
                    Tone::You,
                ),
                "user.line" => (
                    "You sent a line".into(),
                    num(e, "len")
                        .map(|n| format!("{n} chars"))
                        .unwrap_or_default(),
                    Tone::You,
                ),
                "user.compact" => ("You sent /compact".into(), String::new(), Tone::You),
                k => (k.replace(['.', '_'], " "), String::new(), Tone::Neutral),
            };
            TimelineItem {
                ago: fmt_age(now.saturating_sub(e.ts.unix_timestamp()).max(0) as u64),
                label,
                detail,
                tone,
            }
        })
        .collect()
}

/// One step of the PR flow stepper.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Step {
    pub name: String,
    pub done: bool,
    pub current: bool,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct PrCard {
    pub number: u64,
    pub url: String,
    pub stage: String,
    pub light: Light,
    /// Configured flow stages; empty when the stage is not part of the flow.
    pub steps: Vec<Step>,
    pub problems: Vec<String>,
    pub updated: String,
    /// Checks / review / auto-merge / mergeability, as far as the last snapshot knows.
    pub indicators: Vec<Indicator>,
}

/// One small status chip on a PR card.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Indicator {
    pub label: String,
    pub tone: Tone,
}

fn indicators(p: &PrInfo) -> Vec<Indicator> {
    let mut v = vec![];
    let mut add = |label: &str, tone| {
        v.push(Indicator {
            label: label.into(),
            tone,
        })
    };
    match p.checks.as_deref() {
        Some("success") => add("checks passed", Tone::Good),
        Some("failure") => add("checks failed", Tone::Attention),
        Some("pending") => add("checks running", Tone::Warn),
        Some("none") | Some("") | None => {}
        Some(_) => add("checks unknown", Tone::Neutral),
    }
    match (p.approved, p.review_requested) {
        (Some(true), _) => add("approved", Tone::Good),
        (_, Some(true)) => add("review requested", Tone::You),
        _ => {}
    }
    match p.auto_merge {
        Some(true) => add("auto-merge on", Tone::Good),
        Some(false) => add("auto-merge off", Tone::Neutral),
        None => {}
    }
    match p.mergeable.as_deref() {
        Some("CONFLICTING") => add("conflicts", Tone::Attention),
        Some("MERGEABLE") => add("mergeable", Tone::Neutral),
        _ => {}
    }
    if p.draft == Some(true) {
        add("draft", Tone::Neutral);
    }
    v
}

/// PR cards with the stage placed on the configured `flow.pr.stages` track.
pub fn pr_cards(prs: &[PrInfo], cfg: &Config, now: i64) -> Vec<PrCard> {
    let stages = cfg
        .flow
        .get("pr")
        .map(|f| f.stages.as_slice())
        .unwrap_or(&[]);
    prs.iter()
        .map(|p| {
            let at = stages.iter().position(|s| s == &p.stage);
            PrCard {
                number: p.number,
                url: format!("github.com/{}/pull/{}", p.repo, p.number),
                stage: p.stage.clone(),
                light: p.light,
                steps: at
                    .map(|at| {
                        stages
                            .iter()
                            .enumerate()
                            .map(|(i, s)| Step {
                                name: s.clone(),
                                done: i < at,
                                current: i == at,
                            })
                            .collect()
                    })
                    .unwrap_or_default(),
                problems: p.problems.iter().map(|s| s.replace('_', " ")).collect(),
                updated: fmt_age(now.saturating_sub(p.updated_at).max(0) as u64),
                indicators: indicators(p),
            }
        })
        .collect()
}

/// A button on the decision card: the key that triggers it, its meaning, the action.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Choice {
    pub keys: String,
    pub label: String,
    pub action: Action,
    pub primary: bool,
}

/// One option of a numbered prompt; clickable (and keyed) when it can be answered here.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct OptionView {
    pub label: String,
    /// The option the terminal cursor is on; `Enter` confirms it.
    pub current: bool,
    pub keys: Option<String>,
    pub action: Option<Action>,
}

/// The pending question of a needs-you session, lifted out of the terminal.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct DecisionView {
    pub question: String,
    pub options: Vec<OptionView>,
    /// Empty when the terminal is not hosted here (nothing can be answered).
    pub choices: Vec<Choice>,
    pub note: Option<String>,
}

/// Card above the terminal for a session that needs you. `screen` is the terminal text.
/// A numbered menu is answered by its numbers (`1`–`9`); a yes / no prompt by `y` / `n`.
pub fn decision_view(
    s: &SessionView,
    screen: Option<&str>,
    live: bool,
    km: &Keymap,
) -> Option<DecisionView> {
    if s.facts.state != "needs_me" {
        return None;
    }
    let d = screen.and_then(decision::extract);
    let anchored = d.as_ref().is_some_and(|d| d.anchored);
    let (question, opts) = match d {
        Some(d) if !d.question.is_empty() => (d.question, d.options),
        Some(d) => ("This session is waiting for your answer.".into(), d.options),
        None => ("This session is waiting for your answer.".into(), vec![]),
    };
    let confirm = match opts.iter().find(|o| o.current) {
        Some(o) => format!("confirm “{}”", clip(&o.label, 40)),
        None => "confirm default".into(),
    };
    let options: Vec<OptionView> = opts
        .iter()
        .map(|o| {
            // Clickable only when the menu is unmistakably the active prompt.
            let action = (live && anchored && (1..=9).contains(&o.number))
                .then_some(Action::AnswerOption(o.number));
            OptionView {
                label: o.label.clone(),
                current: o.current,
                keys: action.as_ref().and_then(|a| km.key_for(a)),
                action,
            }
        })
        .collect();
    let menu = !options.is_empty();
    let choice = |a: Action, label: String, primary| {
        km.key_for(&a).map(|keys| Choice {
            keys,
            label,
            action: a,
            primary,
        })
    };
    let choices = match (live, menu) {
        (false, _) => vec![],
        // The numbers are the answers; yes / no would be a guess about the menu.
        (true, true) => vec![
            choice(Action::AnswerEnter, confirm, true),
            choice(Action::LineInput, "reply…".into(), false),
        ],
        (true, false) => vec![
            choice(Action::AnswerYes, "yes".into(), true),
            choice(Action::AnswerNo, "no".into(), false),
            choice(Action::AnswerEnter, confirm, false),
            choice(Action::LineInput, "reply…".into(), false),
        ],
    };
    Some(DecisionView {
        question,
        options,
        choices: choices.into_iter().flatten().collect(),
        note: (!live).then(|| "Terminal not attached here — answer where it is hosted.".into()),
    })
}

/// The open command palette: the hits around the highlighted one.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct PaletteView {
    pub query: String,
    pub items: Vec<PaletteItem>,
    /// Index of the highlighted hit inside `items`.
    pub picked: usize,
    /// Index of `items[0]` among all hits.
    pub start: usize,
    /// All hits (the list shows a window of them).
    pub total: usize,
}

pub const PALETTE_ROWS: usize = 9;

pub fn palette_view(st: &UiState, km: &Keymap) -> Option<PaletteView> {
    if !matches!(st.mode, Mode::Palette) {
        return None;
    }
    let mut hits = palette::search(&st.palette, &st.input);
    hits.iter_mut().for_each(|h| h.keys = km.key_for(&h.action));
    let total = hits.len();
    let at = st.choice.min(total.saturating_sub(1));
    let start = at.saturating_sub(PALETTE_ROWS - 1);
    Some(PaletteView {
        query: st.input.clone(),
        items: hits.into_iter().skip(start).take(PALETTE_ROWS).collect(),
        picked: at - start,
        start,
        total,
    })
}

/// The yes / no question in front of archive and terminate.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ConfirmView {
    pub title: String,
    pub body: String,
    pub yes: String,
    /// Terminate stops work in progress: the confirm button is red.
    pub danger: bool,
}

pub fn confirm_view(st: &UiState) -> Option<ConfirmView> {
    let Mode::Confirm(c) = &st.mode else {
        return None;
    };
    let name = st
        .all
        .find(&c.id)
        .map(|n| clip(&n.title, 48))
        .unwrap_or_else(|| "this session".into());
    Some(match c.kind {
        ConfirmKind::Archive => ConfirmView {
            title: format!("Archive “{name}”?"),
            body: "It leaves the fleet together with its child sessions. Nothing is deleted: \
                   show archived sessions to see it again."
                .into(),
            yes: "archive".into(),
            danger: false,
        },
        ConfirmKind::Terminate => ConfirmView {
            title: format!("Terminate “{name}”?"),
            body: "The cloud session is stopped and its terminal closes. Work that was not \
                   pushed is lost. This cannot be undone."
                .into(),
            yes: "terminate".into(),
            danger: true,
        },
    })
}

/// "Why is it in this state?" — the rule engine's trace in words.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct WhyView {
    /// Newest first: `from → to`, the rule that fired.
    pub trace: Vec<(String, String)>,
    /// Rules looked at for the last event: name + expression, and whether it held.
    pub considered: Vec<(String, Tone)>,
    pub queues: Vec<String>,
}

pub fn why_view(w: &Why, max: usize) -> WhyView {
    let red = Redactor::default();
    WhyView {
        trace: w
            .trace
            .iter()
            .rev()
            .take(max)
            .map(|(from, to, rule, expr)| {
                (
                    format!("{} → {}", state_label(from), state_label(to)),
                    clip(&red.redact(&format!("{rule}: {expr}")), 90),
                )
            })
            .collect(),
        considered: w
            .considered
            .iter()
            .take(max)
            .map(|(rule, expr, res)| {
                let (mark, tone) = match res {
                    Ok(true) => ("held", Tone::Good),
                    Ok(false) => ("no", Tone::Neutral),
                    Err(_) => ("error", Tone::Attention),
                };
                (
                    clip(&red.redact(&format!("{rule} = {mark} · {expr}")), 90),
                    tone,
                )
            })
            .collect(),
        queues: w.queues.clone(),
    }
}

/// Class of the context-usage pill: quiet until the configured warning threshold.
pub fn context_class(pct: u8, cfg: &Config) -> &'static str {
    if pct >= cfg.thresholds.context_warn_pct {
        "tag tag-warn"
    } else {
        "tag"
    }
}

/// What fits at a logical window width. Decided here and rendered conditionally: hiding a
/// pane with a CSS media query leaves it in the DOM, and blitz mis-tracks layout children
/// of `display: none` subtrees that keep changing (selection change at a narrow width).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Fit {
    pub inspector: bool,
    /// Narrow rail, no header meta, footer hints as keys only.
    pub compact: bool,
}

pub fn fit(w: f32) -> Fit {
    use crate::model::Layout as L;
    Fit {
        inspector: w > L::HIDE_RIGHT_BELOW_PX as f32,
        compact: w <= L::NARROW_BELOW_PX as f32,
    }
}

/// Terminal grid (rows, cols) that fills the center pane of a `w`×`h` logical-px window.
/// Mirrors the layout constants in `neil.css` (bars, rail widths, padding, mono cell size).
pub fn term_grid(w: f32, h: f32) -> (u16, u16) {
    use crate::model::Layout as L;
    const CELL_W: f32 = 7.83; // 13px mono, 0.602em advance
    const CELL_H: f32 = 17.55; // 13px * 1.35 line-height
    let f = fit(w);
    let left = if f.compact { 200.0 } else { L::LEFT_PX as f32 };
    let right = if f.inspector { L::RIGHT_PX as f32 } else { 0.0 };
    let pane_w = w - left - right - 2.0 - 2.0 * 16.0;
    let pane_h = h - 40.0 - 40.0 - 28.0 - 2.0 * 12.0;
    (
        (pane_h / CELL_H).floor().clamp(8.0, 200.0) as u16,
        (pane_w / CELL_W).floor().clamp(20.0, 400.0) as u16,
    )
}

/// What a command will have done once it succeeds, e.g. `Sent yes to “Rotate auth tokens”`.
pub fn cmd_label(c: &Cmd, b: &Board) -> Option<String> {
    let title = |id: &SessionId| {
        b.find(id)
            .map(|n| format!(" to “{}”", clip(&n.title, 40)))
            .unwrap_or_default()
    };
    let name = |id: &SessionId| {
        b.find(id)
            .map(|n| format!(" “{}”", clip(&n.title, 40)))
            .unwrap_or_default()
    };
    Some(match c {
        Cmd::Answer { guard, a } => format!(
            "Sent {}{}",
            match a {
                neil_runner::Answer::Yes => "yes".to_string(),
                neil_runner::Answer::No => "no".into(),
                neil_runner::Answer::Enter => "Enter".into(),
                neil_runner::Answer::Option(d) => format!("option {}", d.get()),
            },
            title(&guard.session_id)
        ),
        Cmd::Archive(id) => format!("Archived{}", name(id)),
        Cmd::Terminate(id) => format!("Terminating{}", name(id)),
        Cmd::Overlay { id, edit } => format!(
            "{}{}",
            match edit {
                OverlayEdit::Pin(true) => "Pinned".to_string(),
                OverlayEdit::Pin(false) => "Unpinned".into(),
                OverlayEdit::Mute(true) => "Muted".into(),
                OverlayEdit::Mute(false) => "Unmuted".into(),
                OverlayEdit::Snooze(Some(s)) => format!("Snoozed for {}:", fmt_age(u64::from(*s))),
                OverlayEdit::Snooze(None) => "Woke".into(),
                OverlayEdit::Note(Some(n)) if !n.trim().is_empty() => "Note saved for".into(),
                OverlayEdit::Note(_) => "Note cleared for".into(),
            },
            name(id)
        ),
        Cmd::OpenPr(l) => format!("Opened {} in the browser", l.label()),
        Cmd::SendLine { guard, .. } => format!("Line sent{}", title(&guard.session_id)),
        Cmd::Compact { guard } => format!("Sent /compact{}", title(&guard.session_id)),
        Cmd::Spawn(r) => format!(
            "Session queued{}",
            r.repo
                .as_ref()
                .map(|r| format!(" for {r}"))
                .unwrap_or_default()
        ),
        Cmd::Refresh => return None,
    })
}

/// Whether a command types into a terminal (its refusal reads "Not sent").
pub fn cmd_types(c: &Cmd) -> bool {
    matches!(
        c,
        Cmd::Answer { .. } | Cmd::SendLine { .. } | Cmd::Compact { .. }
    )
}

/// Toast for a finished command. Errors are redacted and say plainly that nothing was sent.
pub fn cmd_feedback(label: &str, res: Result<(), String>) -> Toast {
    cmd_feedback_for(label, true, res)
}

/// As [`cmd_feedback`]; commands that type nothing fail with "Not done".
pub fn cmd_feedback_for(label: &str, types: bool, res: Result<(), String>) -> Toast {
    match res {
        Ok(()) => Toast::ok(format!("{label} ✓")),
        Err(e) => Toast::error(format!(
            "{} — {}",
            if types { "Not sent" } else { "Not done" },
            clip(&Redactor::default().redact(&e), 140)
        )),
    }
}
