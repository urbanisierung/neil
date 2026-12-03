//! Help overlay (`?`): the keyboard reference in titled sections, paged to the window
//! height and searchable. Generated from the live keymap; a pure view-model, the shell only
//! maps it. Labels are cut here (blitz paints no ellipsis) and every line has one fixed
//! height, so the page size is plain arithmetic (no scroll containers in blitz).
use crate::{
    keymap::{Action, INSP_PAGE, Keymap, TERM_PAGE},
    view::{HelpSection, Hint},
};
use neil_core::config::Config;

/// Longest search text.
pub const MAX_QUERY: usize = 24;
/// Label cut (a column is ~300 px at the narrowest window).
const LABEL_CHARS: usize = 36;
/// Height of one line (`.help-line`), and of everything else in the modal plus the margin
/// that keeps it clear of the window edges: title, search line, page marker, paddings.
pub const LINE_PX: f32 = 24.0;
const CHROME_PX: f32 = 190.0;
pub const COLS: usize = 2;

/// The two tabs of the overlay: the shortcuts, and the "What can I do" overview
/// ([`crate::capabilities`], the same rows as Ctrl+Shift+H shows).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum HelpTab {
    Keys,
    Capabilities,
}

#[derive(Clone, Debug, PartialEq)]
pub struct TabView {
    pub label: &'static str,
    pub active: bool,
    /// What clicking it does.
    pub action: Action,
}

/// The tab strip both halves draw; Tab switches between them.
pub fn tabs(active: HelpTab) -> Vec<TabView> {
    vec![
        TabView {
            label: "Keys",
            active: active == HelpTab::Keys,
            action: Action::OpenHelp,
        },
        TabView {
            label: "What can I do",
            active: active == HelpTab::Capabilities,
            action: Action::OpenCapabilities,
        },
    ]
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum HelpLine {
    Title(String),
    Key(Hint),
    /// Keeps a column's lines aligned when a title would be its last line.
    Blank,
}

#[derive(Clone, Debug, PartialEq)]
pub struct HelpView {
    pub tabs: Vec<TabView>,
    pub query: String,
    /// The page shown (0-based, clamped) and the number of pages (≥ 1).
    pub page: usize,
    pub pages: usize,
    /// "page 1/2", only with more than one page.
    pub marker: Option<String>,
    pub cols: Vec<Vec<HelpLine>>,
    /// Shortcuts matching the query / all shortcuts.
    pub matches: usize,
    pub total: usize,
    /// Said instead of the list when nothing matches.
    pub empty: Option<String>,
    /// Footer of the overlay: what the keys do here.
    pub hints: Vec<Hint>,
}

fn clip(s: &str, max: usize) -> String {
    if s.chars().count() <= max {
        return s.to_string();
    }
    let mut t: String = s.chars().take(max.saturating_sub(1)).collect();
    t.push('…');
    t
}

/// Lines per column for a window `height` logical px high (at 100 % zoom).
pub fn rows(height: f32) -> usize {
    (((height - CHROME_PX) / LINE_PX).floor().max(0.0) as usize).clamp(4, 40)
}

/// Every shortcut in titled sections, from the live keymap. Anything `view::help_sections`
/// lists that is not placed here lands in "More", so a new binding can not go missing.
pub fn sections(km: &Keymap, cfg: &Config) -> Vec<HelpSection> {
    let h = |a: Action, label: &str| {
        km.key_for(&a).map(|keys| Hint {
            keys,
            label: label.into(),
        })
    };
    let fixed = |keys: &str, label: &str| {
        Some(Hint {
            keys: keys.into(),
            label: label.into(),
        })
    };
    let key = |a: Action| km.key_for(&a).unwrap_or_default();
    let sec = |title: &str, items: Vec<Option<Hint>>| HelpSection {
        title: title.into(),
        hints: items.into_iter().flatten().collect(),
    };
    let mut session: Vec<Option<Hint>> = cfg
        .wizard
        .iter()
        .map(|w| {
            h(
                Action::OpenWizard(w.id.clone()),
                &format!("wizard: {}", w.id),
            )
        })
        .collect();
    if session.is_empty() {
        session.push(h(Action::OpenWizard("spawn".into()), "new session"));
    }
    session.extend([
        h(Action::FollowUp, "ended: follow-up in the same repo"),
        h(Action::OpenPr, "open pull request in browser"),
        h(Action::OpenClaude, "open session on claude.ai"),
        h(Action::EditNote, "edit note"),
        h(Action::NarroTest, "browser UI test of a URL (Narro)"),
        h(Action::NarroShot, "screenshot of a URL (Narro)"),
        h(Action::TogglePin, "pin / unpin (marked: all)"),
        h(Action::ToggleMute, "mute / unmute (marked: all)"),
        h(Action::Snooze, "snooze 1 h / wake (marked: all)"),
        h(Action::SnoozeCustom, "snooze for… (45m, 2h, 3d)"),
        h(Action::Archive, "archive / unarchive (marked: all)"),
        h(Action::Undo, "undo archive (while its toast shows)"),
        h(Action::Terminate, "terminate (asks first)"),
    ]);
    let mut out = vec![
        sec(
            "Triage",
            vec![
                h(Action::NextNeedsMe, "next session that needs you"),
                h(Action::ToggleInbox, "inbox: all that needs you"),
                h(Action::ToggleAdvance, "after an answer, go to the next"),
                h(Action::AnswerYes, "answer yes (guarded)"),
                h(Action::AnswerNo, "answer no"),
                h(Action::AnswerEnter, "confirm the default"),
                fixed("1–9", "pick option of a numbered prompt"),
                h(Action::LineInput, "type a line to send"),
                h(Action::TermFocus, "type straight into the terminal"),
                h(Action::TermLeave, "leave the terminal (typing in it)"),
                h(Action::Compact, "send /compact"),
            ],
        ),
        sec("Session", session),
        sec(
            "Sessions",
            vec![
                h(Action::SelectDown, "next session"),
                h(Action::SelectUp, "previous session"),
                fixed("Click", "select a session"),
                h(Action::Filter, "filter sessions by text"),
                h(Action::ToggleCollapse, "fold / unfold group"),
                h(Action::FoldTree, "fold children / go to parent"),
                h(Action::UnfoldTree, "unfold / go to first child"),
                h(Action::ToggleMark, "mark for a bulk action"),
                h(Action::MarkDown, "mark and extend down"),
                h(Action::MarkUp, "mark and extend up"),
                h(Action::ToggleStable, "order by name / by urgency"),
                h(Action::ToggleUnread, "unread only"),
                h(Action::ToggleArchived, "archived drawer"),
            ],
        ),
        sec(
            "View",
            vec![
                h(Action::Palette, "command palette"),
                h(Action::ToggleWhy, "why is it in this state?"),
                h(Action::ToggleInfo, "session info panel"),
                h(
                    Action::InspScroll(INSP_PAGE),
                    &format!(
                        "inspector: page down ({} up)",
                        key(Action::InspScroll(-INSP_PAGE))
                    ),
                ),
                h(Action::ToggleNotices, "notification trace"),
                h(
                    Action::OpenIntegrations(None),
                    "integrations: connect and test",
                ),
                h(Action::AddTool, "add a CLI tool (in the integrations hub)"),
                h(Action::ToggleTheme, "light / dark theme"),
                h(
                    Action::ZoomIn,
                    &format!(
                        "zoom in ({} out, {} reset)",
                        key(Action::ZoomOut),
                        key(Action::ZoomReset)
                    ),
                ),
                h(Action::ToggleHelp, "this help"),
                h(Action::Cancel, "close / cancel"),
            ],
        ),
        sec(
            "Terminal",
            vec![
                h(Action::ScrollTerm(TERM_PAGE), "scroll back"),
                h(Action::ScrollTerm(-TERM_PAGE), "scroll forward"),
                h(Action::TermLive, "back to live"),
                h(Action::SearchOpen, "search history"),
                h(Action::SearchNext, "search: older match"),
                h(Action::SearchPrev, "search: newer match"),
                h(Action::CopyTerm, "copy the visible page"),
            ],
        ),
        sec(
            "New session dialog",
            vec![
                fixed("Enter", "take the field, go on (prompt: start)"),
                fixed("Ctrl+Enter", "start with the defaults of open fields"),
                fixed("Shift+Enter", "new line in the prompt"),
                fixed("↑ ↓ Tab", "move through the choices"),
                fixed("→", "directory: open the highlighted folder"),
                fixed("Backspace", "empty field: back one field"),
                fixed("Alt+P", "run as the next profile"),
                fixed("Esc", "close, nothing is started"),
            ],
        ),
        sec(
            "Profiles",
            vec![
                h(Action::ProfilePicker, "switch profile for new sessions"),
                h(Action::ToggleProfileFilter, "fleet: this profile only"),
                h(Action::OpenClaudeHome, "open claude.ai"),
            ],
        ),
    ];
    let more: Vec<Hint> = crate::view::help_sections(km, cfg)
        .into_iter()
        .flat_map(|s| s.hints)
        .filter(|x| !out.iter().any(|s| s.hints.iter().any(|y| y.keys == x.keys)))
        .collect();
    if !more.is_empty() {
        out.push(HelpSection {
            title: "More".into(),
            hints: more,
        });
    }
    out
}

/// Sections narrowed to the entries whose key or label contains `query` (case-insensitive).
pub fn filter(sections: Vec<HelpSection>, query: &str) -> Vec<HelpSection> {
    let q = query.trim().to_lowercase();
    if q.is_empty() {
        return sections;
    }
    sections
        .into_iter()
        .filter_map(|mut s| {
            s.hints.retain(|h| {
                h.keys.to_lowercase().contains(&q) || h.label.to_lowercase().contains(&q)
            });
            (!s.hints.is_empty()).then_some(s)
        })
        .collect()
}

/// Lay the sections out in columns of `rows` lines. A title is never the last line of a
/// column, and a section that continues in the next column gets its title again.
fn columns(sections: &[HelpSection], rows: usize) -> Vec<Vec<HelpLine>> {
    let rows = rows.max(2);
    let mut cols: Vec<Vec<HelpLine>> = vec![vec![]];
    for s in sections {
        for (i, h) in s.hints.iter().enumerate() {
            let cur = cols.last_mut().expect("one column");
            let need = if i == 0 || cur.is_empty() { 2 } else { 1 };
            if cur.len() + need > rows {
                while cur.len() < rows && !cur.is_empty() {
                    cur.push(HelpLine::Blank);
                }
                cols.push(vec![]);
            }
            let cur = cols.last_mut().expect("one column");
            if cur.is_empty() && i > 0 {
                cur.push(HelpLine::Title(format!("{} (continued)", s.title)));
            } else if i == 0 {
                cur.push(HelpLine::Title(s.title.clone()));
            }
            cur.push(HelpLine::Key(Hint {
                keys: h.keys.clone(),
                label: clip(&h.label, LABEL_CHARS),
            }));
        }
    }
    if cols.last().is_some_and(Vec::is_empty) && cols.len() > 1 {
        cols.pop();
    }
    cols
}

/// The overlay as shown: `query` typed so far, `page` asked for (clamped here), `height`
/// of the window in logical px at 100 % zoom.
pub fn view(km: &Keymap, cfg: &Config, query: &str, page: usize, height: f32) -> HelpView {
    let all = sections(km, cfg);
    let total = all.iter().map(|s| s.hints.len()).sum();
    let hit = filter(all, query);
    let matches = hit.iter().map(|s| s.hints.len()).sum();
    let cols = columns(&hit, rows(height));
    let pages = cols.len().div_ceil(COLS).max(1);
    let page = page.min(pages - 1);
    let mut shown: Vec<Vec<HelpLine>> = cols.into_iter().skip(page * COLS).take(COLS).collect();
    shown.resize(COLS, vec![]);
    let q = clip(query.trim(), MAX_QUERY);
    let mut hints = vec![];
    if pages > 1 {
        hints.push(Hint {
            keys: "] / [".into(),
            label: "next / previous page".into(),
        });
    }
    hints.push(Hint {
        keys: "Tab".into(),
        label: "What can I do".into(),
    });
    hints.push(Hint {
        keys: "type".into(),
        label: "search".into(),
    });
    // A link to the overview of everything Neil can do.
    if let Some(keys) = km.key_for(&Action::OpenCapabilities) {
        hints.push(Hint {
            keys,
            label: "what can I do".into(),
        });
    }
    hints.push(Hint {
        keys: "Esc".into(),
        label: if query.is_empty() {
            "close"
        } else {
            "clear search"
        }
        .into(),
    });
    HelpView {
        tabs: tabs(HelpTab::Keys),
        query: query.to_string(),
        page,
        pages,
        marker: (pages > 1).then(|| format!("page {}/{}", page + 1, pages)),
        cols: shown,
        matches,
        total,
        empty: (matches == 0).then(|| format!("no shortcut matches '{q}'")),
        hints,
    }
}

/// Text typed while the overlay is open: it only ever edits the search text.
pub fn type_text(query: &mut String, text: &str) -> bool {
    if text.chars().any(char::is_control)
        || query.chars().count() + text.chars().count() > MAX_QUERY
    {
        return false;
    }
    query.push_str(text);
    true
}
