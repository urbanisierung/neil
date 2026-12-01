//! Feature-free screen view-model: everything the GUI shell renders is computed here.
use crate::{
    keymap::{Action, Keymap},
    model::{Mode, UiState},
};
use neil_board::{Board, BoardFilter, SessionView, TreeNode};
use neil_core::{Light, SessionId, config::Config};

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
}

fn count(n: &TreeNode) -> usize {
    1 + n.children.iter().map(count).sum::<usize>()
}

pub fn fleet_rows(b: &Board, selected: Option<&SessionId>) -> Vec<FleetRow> {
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
        });
        g.roots.iter().for_each(|r| go(r, 0, selected, &mut out));
    }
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
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct TopBar {
    pub pills: Vec<Pill>,
    pub filters: Vec<Pill>,
}

pub fn top_bar(b: &Board, f: &BoardFilter) -> TopBar {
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
        });
    }
    let chip = |label: &str, active| Pill {
        light: None,
        label: label.into(),
        active,
    };
    TopBar {
        pills,
        filters: vec![
            chip("unread only", f.unread_only),
            chip("archived", f.show_archived),
        ],
    }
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
) -> Vec<Hint> {
    let h = match &st.mode {
        Mode::LineInput { .. } => vec![fixed("Enter", "send line"), fixed("Esc", "cancel")],
        Mode::Wizard => vec![fixed("Enter", "next"), fixed("Esc", "cancel")],
        Mode::Normal if st.help => vec![fixed("Esc", "close help")],
        Mode::Normal => {
            let mut v = vec![];
            if sel.is_some_and(|s| s.facts.state == "needs_me") {
                v.push(hint(km, &Action::AnswerYes, "yes"));
                v.push(hint(km, &Action::AnswerNo, "no"));
                v.push(hint(km, &Action::AnswerEnter, "confirm"));
            }
            if sel.is_some() {
                v.push(nav_hint(km));
                v.push(hint(km, &Action::LineInput, "send line"));
            }
            if !st.board.needs_me.is_empty() {
                v.push(hint(km, &Action::NextNeedsMe, "next needs-me"));
            }
            v.push(hint(km, &spawn_action(cfg), "new session"));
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
                hint(km, &Action::LineInput, "type a line to send"),
                hint(km, &Action::Compact, "send /compact"),
            ],
        ),
        sec("Sessions", spawn),
        sec(
            "View",
            vec![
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

pub fn empty_fleet(f: &BoardFilter, km: &Keymap, cfg: &Config) -> EmptyState {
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

/// Center pane when the selected session has no live terminal.
pub fn empty_terminal(s: &SessionView) -> EmptyState {
    let (title, body) = match s.facts.status.as_str() {
        "queued" => (
            "Queued",
            "Waiting for a free slot; the terminal attaches when it starts.",
        ),
        "spawning" => ("Starting", "The cloud session is being created."),
        "running" => ("Connecting", "Waiting for the first terminal frame."),
        "failed" => (
            "Session failed",
            "There is no live terminal for this session.",
        ),
        _ => (
            "Session ended",
            "There is no live terminal for this session.",
        ),
    };
    EmptyState {
        title: title.into(),
        body: body.into(),
        hints: vec![],
    }
}

/// Bottom prompt bar (line input or wizard step).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct PromptView {
    pub label: String,
    pub step: Option<String>,
    pub buf: String,
    pub choices: Vec<String>,
}

pub fn prompt_view(st: &UiState, cfg: &Config) -> Option<PromptView> {
    match &st.mode {
        Mode::Normal => None,
        Mode::LineInput { buf, .. } => Some(PromptView {
            label: "send line".into(),
            step: None,
            buf: buf.clone(),
            choices: vec![],
        }),
        Mode::Wizard => {
            let run = st.wizard.as_ref()?;
            let w = cfg.wizard.iter().find(|w| w.id == run.id)?;
            let v = run.current(w, cfg)?;
            let needle = st.input.trim();
            Some(PromptView {
                label: v.prompt,
                step: Some(format!("{}/{}", run.step + 1, w.steps.len())),
                buf: st.input.clone(),
                choices: v
                    .choices
                    .into_iter()
                    .filter(|c| c.contains(needle))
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
pub fn session_details(s: &SessionView) -> Vec<(String, String)> {
    let mut v = vec![
        ("State".to_string(), state_label(&s.facts.state)),
        ("Status".into(), s.facts.status.clone()),
    ];
    if let Some(r) = &s.facts.repo {
        v.push(("Repo".into(), r.clone()));
    }
    v.push(("Age".into(), crate::model::fmt_age(s.facts.age_secs)));
    if let Some(p) = s.facts.context_pct {
        v.push(("Context".into(), format!("{p}%")));
    }
    if s.facts.unread > 0 {
        v.push(("Unread".into(), s.facts.unread.to_string()));
    }
    if !s.attention.is_empty() {
        let names: Vec<_> = s.attention.iter().map(|a| a.name.as_str()).collect();
        v.push(("Attention".into(), names.join(", ")));
    }
    if let Some(n) = &s.overlay.note {
        v.push(("Note".into(), n.clone()));
    }
    v
}
