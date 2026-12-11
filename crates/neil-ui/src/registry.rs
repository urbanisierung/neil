//! The action registry: one table that says, for every [`Action`], what it is called in
//! config, which chords it has by default, where it works (its scope) and how the palette and
//! the help overlay present it. The hand-kept lists (default bindings, `Action::parse`, the
//! name table, the palette's availability check, both help references) are derived from it,
//! so a new action is one entry here and a test fails when one is missing.
//!
//! Scope: a chord resolves in the current view first, then in `Global`. Only the Sessions
//! view exists today, so every chord resolves exactly as before.
use crate::keymap::{Action, CAPABILITIES_KEY, INSP_PAGE, SETTINGS_KEY, TERM_LEAVE_KEY, TERM_PAGE};

/// The views of the hub window (plan 3 §3.1), in tab order.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub enum ViewId {
    #[default]
    Sessions,
    Prs,
    Feed,
    Ledger,
    Diary,
    Settings,
}

impl ViewId {
    /// Tab order; the digit of a view is its place here plus one.
    pub const ALL: [ViewId; 6] = [
        ViewId::Sessions,
        ViewId::Prs,
        ViewId::Feed,
        ViewId::Ledger,
        ViewId::Diary,
        ViewId::Settings,
    ];

    /// Config name (`[[bind]] view = "prs"`, `ui.last_view`, `view.go:<name>`).
    pub fn name(self) -> &'static str {
        match self {
            ViewId::Sessions => "sessions",
            ViewId::Prs => "prs",
            ViewId::Feed => "feed",
            ViewId::Ledger => "ledger",
            ViewId::Diary => "diary",
            ViewId::Settings => "settings",
        }
    }

    /// Tab label.
    pub fn label(self) -> &'static str {
        match self {
            ViewId::Sessions => "Sessions",
            ViewId::Prs => "PRs",
            ViewId::Feed => "Feed",
            ViewId::Ledger => "Ledger",
            ViewId::Diary => "Diary",
            ViewId::Settings => "Settings",
        }
    }

    /// Tab label below 1100 px.
    pub fn short(self) -> &'static str {
        match self {
            ViewId::Sessions => "Ses",
            ViewId::Prs => "PRs",
            ViewId::Feed => "Feed",
            ViewId::Ledger => "Led",
            ViewId::Diary => "Dia",
            ViewId::Settings => "Set",
        }
    }

    /// The key hint of the tab (`ctrl+<digit>`).
    pub fn digit(self) -> u8 {
        Self::ALL.iter().position(|v| *v == self).unwrap_or(0) as u8 + 1
    }

    pub fn parse(s: &str) -> Option<Self> {
        Self::ALL.into_iter().find(|v| v.name() == s)
    }

    /// The next view in tab order (wraps).
    pub fn next(self) -> Self {
        Self::ALL[self.digit() as usize % Self::ALL.len()]
    }

    /// The previous view in tab order (wraps).
    pub fn prev(self) -> Self {
        Self::ALL[(self.digit() as usize + Self::ALL.len() - 2) % Self::ALL.len()]
    }
}

/// Where a chord works: in every view, or only in one.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Scope {
    Global,
    View(ViewId),
}

/// Everything the UI knows about one action. Parameterised variants appear once, by a
/// representative value (`action`); the parameter is parsed from the config name's suffix.
#[derive(Clone, Copy)]
pub struct ActionSpec {
    /// The representative value.
    pub action: fn() -> Action,
    /// Config name (`[[bind]] action = "…"`). Empty: not bindable by name.
    pub name: &'static str,
    /// What the help overlay says. `{insp_up}`, `{zoom_out}`, `{zoom_reset}`, `{search_next}`
    /// and `{search_prev}` stand for the live key of that action.
    pub label: &'static str,
    /// Built-in chords, in the config chord syntax.
    pub default_chords: &'static [&'static str],
    pub scope: Scope,
    /// Offered by the command palette (when the state allows it).
    pub palette: bool,
    /// Section of the help overlay, if listed there.
    pub help_section: Option<&'static str>,
    /// (section, label) of the older flat reference (`view::help_sections`), if listed there.
    pub legacy: Option<(&'static str, &'static str)>,
    /// Why the palette does not offer it. Required when `palette` is false.
    pub why_hidden: Option<&'static str>,
}

use crate::action_spec as sp;

const SESSIONS: Scope = Scope::View(ViewId::Sessions);
const G: Scope = Scope::Global;

/// Builds an [`ActionSpec`] (also used by the view modules for their `SPECS`).
#[macro_export]
macro_rules! action_spec {
    ($a:expr, $name:expr, $label:expr, $chords:expr, $scope:expr, $pal:expr, $sec:expr, $legacy:expr, $hidden:expr) => {
        $crate::registry::ActionSpec {
            action: || $a,
            name: $name,
            label: $label,
            default_chords: $chords,
            scope: $scope,
            palette: $pal,
            help_section: $sec,
            legacy: $legacy,
            why_hidden: $hidden,
        }
    };
}

const NO: Option<&str> = None;
const NOL: Option<(&str, &str)> = None;
const PTR: Option<&str> = Some("pointer or mode-internal; it has no command to run");
const OVERLAY: Option<&str> = Some("a row inside an overlay, not a command");
const KEYONLY: Option<&str> = Some("only meaningful as a key in its mode");

/// The shell's own actions. [`SPECS`] is this table followed by each view's `SPECS`.
const CORE: &[ActionSpec] = &[
    // --- Triage
    sp!(
        Action::NextNeedsMe,
        "next_needs_me",
        "next session that needs you",
        &["g"],
        G,
        true,
        Some("Triage"),
        Some(("Navigate", "jump to next session that needs you")),
        NO
    ),
    sp!(
        Action::ToggleInbox,
        "inbox",
        "inbox: all that needs you",
        &["shift+i"],
        SESSIONS,
        true,
        Some("Triage"),
        Some((
            "Navigate",
            "inbox: everything that needs you, longest waiting first"
        )),
        NO
    ),
    sp!(
        Action::ToggleAdvance,
        "toggle_advance",
        "after an answer, go to the next",
        &["shift+a"],
        SESSIONS,
        true,
        Some("Triage"),
        Some(("Navigate", "after an answer, go on to the next one")),
        NO
    ),
    sp!(
        Action::AnswerYes,
        "answer_yes",
        "answer yes (guarded)",
        &["y"],
        SESSIONS,
        false,
        Some("Triage"),
        Some(("Answer (guarded)", "answer yes to the pending prompt")),
        Some("answers are given on the card, where the question is in view")
    ),
    sp!(
        Action::AnswerNo,
        "answer_no",
        "answer no",
        &["n"],
        SESSIONS,
        false,
        Some("Triage"),
        Some(("Answer (guarded)", "answer no")),
        Some("answers are given on the card, where the question is in view")
    ),
    sp!(
        Action::AnswerEnter,
        "answer_enter",
        "primary action; on a question: select, then send",
        &["enter"],
        G,
        false,
        Some("Triage"),
        Some((
            "Answer (guarded)",
            "select the default, a second Enter sends"
        )),
        Some("answers are given on the card, where the question is in view")
    ),
    sp!(
        Action::LineInput,
        "line_input",
        "type a line to send",
        &["i"],
        SESSIONS,
        true,
        Some("Triage"),
        Some(("Answer (guarded)", "type a line to send")),
        NO
    ),
    sp!(
        Action::TermFocus,
        "term_focus",
        "type straight into the terminal",
        &["t"],
        SESSIONS,
        false,
        Some("Triage"),
        Some(("Answer (guarded)", "type straight into the terminal")),
        Some("a mode switch: the key is the way in")
    ),
    sp!(
        Action::TermLeave,
        "term_leave",
        "leave the terminal (typing in it)",
        &[TERM_LEAVE_KEY],
        SESSIONS,
        false,
        Some("Triage"),
        Some((
            "Answer (guarded)",
            "leave the terminal (while typing in it)"
        )),
        KEYONLY
    ),
    sp!(
        Action::ShellNew,
        "shell_new",
        "open a plain shell for the session",
        &["alt+t"],
        SESSIONS,
        true,
        Some("Session"),
        Some(("Shells", "open a plain shell tab (4 per session)")),
        NO
    ),
    sp!(
        Action::ShellClose,
        "shell_close",
        "close the selected shell tab",
        &["alt+w"],
        SESSIONS,
        true,
        Some("Session"),
        Some(("Shells", "close the selected shell tab")),
        NO
    ),
    sp!(
        Action::ShellTab(1),
        "",
        "select a terminal tab (1 = agent, 2.. = shells)",
        &[],
        SESSIONS,
        false,
        NO,
        Some(("Shells", "alt+1 agent, alt+2..alt+5 shells")),
        KEYONLY
    ),
    sp!(
        Action::ShellHistoryAct(crate::shells::HistoryAct::Clear),
        "",
        "act on a row of the shell history",
        &[],
        SESSIONS,
        false,
        NO,
        NOL,
        PTR
    ),
    sp!(
        Action::ShellHistory,
        "shell_history",
        "show the session's shell command history",
        &["alt+h"],
        SESSIONS,
        true,
        Some("Session"),
        Some(("Shells", "command history of the session's shells")),
        NO
    ),
    sp!(
        Action::Compact,
        "compact",
        "send /compact",
        &["ctrl+shift+m"],
        SESSIONS,
        true,
        Some("Triage"),
        Some(("Answer (guarded)", "send /compact")),
        NO
    ),
    // --- Session
    sp!(
        Action::OpenWizard("spawn".into()),
        "open_wizard:spawn",
        "new session",
        &["ctrl+k", "ctrl+o"],
        G,
        true,
        Some("Session"),
        Some(("Sessions", "new session")),
        NO
    ),
    sp!(
        Action::FollowUp,
        "follow_up",
        "ended: follow-up in the same repo",
        &["f"],
        SESSIONS,
        true,
        Some("Session"),
        Some(("Sessions", "ended session: follow-up in same repo")),
        NO
    ),
    sp!(
        Action::OpenPr,
        "open_pr",
        "open pull request in browser",
        &["o"],
        G,
        true,
        Some("Session"),
        Some(("Sessions", "open pull request in browser")),
        NO
    ),
    sp!(
        Action::OpenClaude,
        "open_claude",
        "open session on claude.ai",
        &["shift+o"],
        SESSIONS,
        true,
        Some("Session"),
        Some(("Sessions", "open session on claude.ai")),
        NO
    ),
    sp!(
        Action::EditNote,
        "edit_note",
        "edit note",
        &["e"],
        SESSIONS,
        true,
        Some("Session"),
        Some(("Sessions", "edit note")),
        NO
    ),
    sp!(
        Action::AssignTopic,
        "assign_topic",
        "assign a topic (area / topic)",
        &["shift+t"],
        SESSIONS,
        true,
        Some("Session"),
        Some(("Sessions", "assign a topic")),
        NO
    ),
    sp!(
        Action::AddLearning,
        "add_learning",
        "add a learning (rule: … for a rule)",
        &["shift+l"],
        SESSIONS,
        true,
        Some("Session"),
        Some(("Sessions", "add a learning")),
        NO
    ),
    sp!(
        Action::OpenMemory,
        "open_memory",
        "memory: CLAUDE.md and Claude's memory files of this repo",
        &["shift+m"],
        SESSIONS,
        true,
        Some("Session"),
        Some(("Sessions", "memory files of the repo")),
        NO
    ),
    sp!(
        Action::NarroTest,
        "ui_test",
        "browser UI test of a URL (Narro)",
        &["b"],
        SESSIONS,
        true,
        Some("Session"),
        NOL,
        NO
    ),
    sp!(
        Action::NarroShot,
        "screenshot",
        "screenshot of a URL (Narro)",
        &["shift+b"],
        SESSIONS,
        true,
        Some("Session"),
        NOL,
        NO
    ),
    sp!(
        Action::TogglePin,
        "toggle_pin",
        "pin / unpin (marked: all)",
        &["p"],
        SESSIONS,
        true,
        Some("Session"),
        Some(("Sessions", "pin / unpin (marked: all of them)")),
        NO
    ),
    sp!(
        Action::ToggleMute,
        "toggle_mute",
        "mute / unmute (marked: all)",
        &["m"],
        SESSIONS,
        true,
        Some("Session"),
        Some(("Sessions", "mute / unmute (marked: all)")),
        NO
    ),
    sp!(
        Action::Snooze,
        "snooze",
        "snooze 1 h / wake (marked: all)",
        &["z"],
        SESSIONS,
        true,
        Some("Session"),
        Some(("Sessions", "snooze 1 h / wake (marked: all)")),
        NO
    ),
    sp!(
        Action::SnoozeCustom,
        "snooze_custom",
        "snooze for… (45m, 2h, 3d)",
        &["shift+z"],
        SESSIONS,
        true,
        Some("Session"),
        Some(("Sessions", "snooze for… (45m, 2h, 3d)")),
        NO
    ),
    sp!(
        Action::Archive,
        "archive",
        "archive / unarchive (marked: all)",
        &["a"],
        SESSIONS,
        true,
        Some("Session"),
        Some(("Sessions", "archive / unarchive (marked: all of them)")),
        NO
    ),
    sp!(
        Action::Undo,
        "undo",
        "undo archive (while its toast shows)",
        &["ctrl+z"],
        SESSIONS,
        false,
        Some("Session"),
        Some(("Sessions", "undo the last archive (while its toast shows)")),
        Some("only possible while the archive toast is alive")
    ),
    sp!(
        Action::Terminate,
        "terminate",
        "terminate (asks first)",
        &["x"],
        SESSIONS,
        true,
        Some("Session"),
        Some(("Sessions", "terminate (asks first)")),
        NO
    ),
    // --- Sessions
    sp!(
        Action::SelectDown,
        "select_down",
        "next session",
        &["j", "down"],
        G,
        false,
        Some("Sessions"),
        Some(("Navigate", "next session")),
        Some("movement is on the arrow keys")
    ),
    sp!(
        Action::SelectUp,
        "select_up",
        "previous session",
        &["k", "up"],
        G,
        false,
        Some("Sessions"),
        Some(("Navigate", "previous session")),
        Some("movement is on the arrow keys")
    ),
    sp!(
        Action::Filter,
        "filter",
        "filter sessions by text",
        &["/"],
        G,
        true,
        Some("Sessions"),
        Some(("View", "filter sessions by text")),
        NO
    ),
    sp!(
        Action::ToggleCollapse,
        "toggle_collapse",
        "fold / unfold group",
        &["c"],
        SESSIONS,
        true,
        Some("Sessions"),
        Some(("View", "fold / unfold group")),
        NO
    ),
    sp!(
        Action::FoldTree,
        "fold_tree",
        "fold children / parent / group",
        &["left", "h"],
        G,
        true,
        Some("Sessions"),
        Some(("View", "fold children / parent / group")),
        NO
    ),
    sp!(
        Action::UnfoldTree,
        "unfold_tree",
        "unfold group / children / first child",
        &["right", "l"],
        G,
        true,
        Some("Sessions"),
        Some(("View", "unfold group / children / first child")),
        NO
    ),
    sp!(
        Action::ToggleMark,
        "toggle_mark",
        "mark for a bulk action",
        &[],
        SESSIONS,
        true,
        Some("Sessions"),
        Some(("Sessions", "mark for a bulk action")),
        NO
    ),
    sp!(
        Action::MarkDown,
        "mark_down",
        "mark and extend down",
        &["shift+j"],
        SESSIONS,
        false,
        Some("Sessions"),
        Some(("Sessions", "mark and extend down (range)")),
        KEYONLY
    ),
    sp!(
        Action::MarkUp,
        "mark_up",
        "mark and extend up",
        &["shift+k"],
        SESSIONS,
        false,
        Some("Sessions"),
        Some(("Sessions", "mark and extend up (range)")),
        KEYONLY
    ),
    sp!(
        Action::ToggleStable,
        "toggle_stable_order",
        "order by name / by urgency",
        &["s"],
        SESSIONS,
        true,
        Some("Sessions"),
        Some(("View", "order by name / by urgency")),
        NO
    ),
    sp!(
        Action::ToggleUnread,
        "toggle_unread",
        "unread only",
        &["u"],
        SESSIONS,
        true,
        Some("Sessions"),
        Some(("View", "unread only")),
        NO
    ),
    sp!(
        Action::ToggleArchived,
        "toggle_archived",
        "archived drawer",
        &["ctrl+shift+a"],
        SESSIONS,
        true,
        Some("Sessions"),
        Some(("View", "archived drawer")),
        NO
    ),
    sp!(
        Action::CycleWhere,
        "cycle_where",
        "show all / local / cloud sessions",
        &[],
        SESSIONS,
        true,
        Some("Sessions"),
        Some(("View", "all / local / cloud")),
        NO
    ),
    sp!(
        Action::CycleGroupBy,
        "cycle_group_by",
        "sidebar: group by repo / status",
        &[],
        SESSIONS,
        true,
        Some("Sessions"),
        Some(("View", "sidebar group by repo / status")),
        NO
    ),
    // --- View
    sp!(
        Action::Palette,
        "palette",
        "command palette",
        &["ctrl+p"],
        G,
        false,
        Some("View"),
        Some(("View", "command palette: any action or session")),
        Some("it is the palette itself")
    ),
    sp!(
        Action::ToggleWhy,
        "explain",
        "why is it in this state?",
        &["w"],
        SESSIONS,
        true,
        Some("View"),
        Some(("View", "why is it in this state?")),
        NO
    ),
    sp!(
        Action::ToggleInfo,
        "session_info",
        "session info panel",
        &["shift+s"],
        SESSIONS,
        true,
        Some("View"),
        NOL,
        NO
    ),
    sp!(
        Action::InspScroll(INSP_PAGE),
        "",
        "inspector: page down ({insp_up} up)",
        &["]"],
        G,
        false,
        Some("View"),
        Some(("View", "inspector: page down ({insp_up} up)")),
        KEYONLY
    ),
    sp!(
        Action::ToggleNotices,
        "notifications",
        "notification trace",
        &["shift+n"],
        SESSIONS,
        true,
        Some("View"),
        Some(("View", "notification trace")),
        NO
    ),
    sp!(
        Action::ToggleUpdates,
        "updates",
        "updates: workflow results and subscription events",
        &["shift+u"],
        G,
        true,
        Some("View"),
        Some(("View", "updates drawer")),
        NO
    ),
    sp!(
        Action::ToggleArtifacts,
        "artifacts",
        "artifacts: claude.ai pages your sessions published or linked",
        &["shift+w"],
        G,
        true,
        Some("View"),
        Some(("View", "artifacts drawer")),
        NO
    ),
    sp!(
        Action::OpenIntegrations(None),
        "open_integrations",
        "integrations: connect and test",
        &[],
        G,
        true,
        Some("View"),
        NOL,
        NO
    ),
    sp!(
        Action::OpenCloudGuide,
        "open_cloud_guide",
        "try cloud discovery (guide)",
        &[],
        G,
        true,
        Some("View"),
        NOL,
        NO
    ),
    sp!(
        Action::SpawnWithPrompt(String::new()),
        "",
        "",
        &[],
        G,
        false,
        NO,
        NOL,
        OVERLAY
    ),
    sp!(
        Action::AddTool,
        "add_tool",
        "add a CLI tool (in the integrations hub)",
        &[],
        G,
        true,
        Some("View"),
        NOL,
        NO
    ),
    sp!(
        Action::ToggleTheme,
        "toggle_theme",
        "light / dark theme",
        &["ctrl+t"],
        G,
        true,
        Some("View"),
        Some(("View", "light / dark theme")),
        NO
    ),
    sp!(
        Action::ZoomIn,
        "",
        "zoom in ({zoom_out} out, {zoom_reset} reset)",
        &["ctrl+="],
        G,
        false,
        Some("View"),
        Some(("View", "zoom in ({zoom_out} out, {zoom_reset} reset)")),
        Some("the shell zooms on the physical keys")
    ),
    sp!(
        Action::ToggleHelp,
        "toggle_help",
        "this help",
        &["?"],
        G,
        true,
        Some("View"),
        Some(("View", "this help")),
        NO
    ),
    sp!(
        Action::Cancel,
        "cancel",
        "close / cancel",
        &["esc"],
        G,
        false,
        Some("View"),
        Some(("View", "close / cancel")),
        KEYONLY
    ),
    // --- Terminal
    sp!(
        Action::ScrollTerm(TERM_PAGE),
        "term_page_up",
        "scroll back",
        &["pageup"],
        SESSIONS,
        false,
        Some("Terminal"),
        Some(("View", "terminal: scroll back")),
        KEYONLY
    ),
    sp!(
        Action::ScrollTerm(-TERM_PAGE),
        "term_page_down",
        "scroll forward",
        &["pagedown"],
        SESSIONS,
        false,
        Some("Terminal"),
        NOL,
        KEYONLY
    ),
    sp!(
        Action::TermLive,
        "term_live",
        "back to live",
        &["end"],
        SESSIONS,
        false,
        Some("Terminal"),
        Some(("View", "terminal: back to live")),
        KEYONLY
    ),
    sp!(
        Action::SearchOpen,
        "",
        "search history",
        &["ctrl+f"],
        SESSIONS,
        true,
        Some("Terminal"),
        Some((
            "View",
            "search history (older / newer match: {search_next} / {search_prev})"
        )),
        NO
    ),
    sp!(
        Action::SearchNext,
        "",
        "search: older match",
        &["ctrl+g"],
        SESSIONS,
        false,
        Some("Terminal"),
        NOL,
        KEYONLY
    ),
    sp!(
        Action::SearchPrev,
        "",
        "search: newer match",
        &["ctrl+shift+g"],
        SESSIONS,
        false,
        Some("Terminal"),
        NOL,
        KEYONLY
    ),
    sp!(
        Action::CopyTerm,
        "",
        "copy the visible page",
        &["ctrl+y"],
        SESSIONS,
        true,
        Some("Terminal"),
        Some(("View", "copy the visible terminal page")),
        NO
    ),
    sp!(
        Action::AttachFiles,
        "",
        "attach files to the next message",
        &[],
        SESSIONS,
        true,
        Some("Terminal"),
        NOL,
        NO
    ),
    sp!(
        Action::AttachClipboard,
        "",
        "attach the clipboard image",
        &[],
        SESSIONS,
        true,
        Some("Terminal"),
        NOL,
        NO
    ),
    // --- Profiles
    sp!(
        Action::ProfilePicker,
        "profile_picker",
        "switch profile for new sessions",
        &["shift+p"],
        SESSIONS,
        false,
        Some("Profiles"),
        Some(("Sessions", "switch profile for new sessions")),
        Some("the palette lists the profiles themselves")
    ),
    sp!(
        Action::ToggleProfileFilter,
        "toggle_profile_filter",
        "fleet: this profile only",
        &["ctrl+shift+p"],
        SESSIONS,
        true,
        Some("Profiles"),
        Some(("View", "this profile only")),
        NO
    ),
    sp!(
        Action::OpenClaudeHome,
        "open_claude_home",
        "open claude.ai",
        &[],
        SESSIONS,
        true,
        Some("Profiles"),
        NOL,
        NO
    ),
    // --- Bound or named, not in the help overlay
    sp!(
        Action::InspScroll(-INSP_PAGE),
        "",
        "inspector: page up",
        &["["],
        G,
        false,
        NO,
        NOL,
        KEYONLY
    ),
    sp!(
        Action::ZoomOut,
        "",
        "zoom out",
        &["ctrl+-"],
        G,
        false,
        NO,
        NOL,
        Some("the shell zooms on the physical keys")
    ),
    sp!(
        Action::ZoomReset,
        "",
        "zoom reset",
        &["ctrl+0"],
        G,
        false,
        NO,
        NOL,
        Some("the shell zooms on the physical keys")
    ),
    sp!(
        Action::CopyMatch,
        "copy_match",
        "copy the matched line of a search",
        &["ctrl+shift+y"],
        SESSIONS,
        false,
        NO,
        Some(("View", "copy the matched line of a search")),
        KEYONLY
    ),
    sp!(
        Action::SlashPicker,
        "slash_picker",
        "Claude slash commands",
        &["ctrl+/"],
        SESSIONS,
        true,
        Some("Triage"),
        Some(("Answer (guarded)", "Claude slash commands")),
        NO
    ),
    sp!(
        Action::Slash(String::new()),
        "",
        "send a Claude slash command",
        &[],
        SESSIONS,
        true,
        NO,
        NOL,
        NO
    ),
    sp!(
        Action::SlashLine(String::new()),
        "",
        "send a typed slash line",
        &[],
        SESSIONS,
        true,
        NO,
        NOL,
        NO
    ),
    sp!(
        Action::RefreshContext,
        "refresh_context",
        "refresh /context",
        &[],
        SESSIONS,
        true,
        NO,
        NOL,
        NO
    ),
    sp!(
        Action::ClearFilter,
        "clear_filter",
        "drop the filter",
        &[],
        SESSIONS,
        true,
        NO,
        NOL,
        NO
    ),
    sp!(
        Action::TogglePerf,
        "perf_overlay",
        "performance overlay: frame time, memory, wakeups",
        &["ctrl+shift+d"],
        G,
        true,
        Some("View"),
        Some(("View", "performance overlay (frame time, memory, wakeups)")),
        NO
    ),
    sp!(
        Action::ToggleNotifyMute,
        "notify_mute",
        "mute desktop notifications",
        &[],
        SESSIONS,
        true,
        NO,
        NOL,
        NO
    ),
    sp!(
        Action::OpenSetup(None),
        "open_setup",
        "setup",
        &[],
        G,
        true,
        NO,
        NOL,
        NO
    ),
    sp!(
        Action::OpenCharts,
        "open_charts",
        "charts: every chart of PRs, Feed, Ledger and plugins",
        &[],
        G,
        true,
        NO,
        NOL,
        NO
    ),
    sp!(
        Action::OpenSlackThread,
        "open_slack_thread",
        "post to Slack thread: a root message and its first reply",
        &[],
        G,
        true,
        NO,
        NOL,
        NO
    ),
    sp!(
        Action::OpenOrganize,
        "open_organize",
        "organize sessions: accept or dismiss grouping suggestions",
        &[],
        G,
        true,
        NO,
        NOL,
        NO
    ),
    sp!(
        Action::CopyAgentGuide,
        "copy_agent_config_guide",
        "copy agent config guide",
        &[],
        G,
        true,
        NO,
        NOL,
        NO
    ),
    sp!(
        Action::OpenCapabilities,
        "open_capabilities",
        "what can I do",
        &[CAPABILITIES_KEY],
        G,
        true,
        NO,
        NOL,
        NO
    ),
    sp!(
        Action::SendFeedback,
        "send_feedback",
        "send feedback to Neil (a bug, a feature, an idea)",
        &[],
        G,
        true,
        NO,
        NOL,
        NO
    ),
    sp!(
        Action::OpenHelp,
        "",
        "keys tab of the help overlay",
        &[],
        G,
        false,
        NO,
        NOL,
        OVERLAY
    ),
    sp!(
        Action::ToggleWfLog,
        "",
        "workflow log",
        &[],
        SESSIONS,
        true,
        NO,
        NOL,
        NO
    ),
    sp!(
        Action::CloudAttach,
        "attach_cloud",
        "attach to a cloud session",
        &["shift+d"],
        SESSIONS,
        true,
        Some("Session"),
        Some(("Sessions", "attach to cloud session (claude --cloud)")),
        NO
    ),
    sp!(
        Action::LocalRun,
        "local_run",
        "run what a cloud session asks in a local terminal",
        &["shift+r"],
        SESSIONS,
        false,
        Some("Session"),
        Some((
            "Sessions",
            "cloud asks to run locally: open a local terminal with it (Enter too)"
        )),
        Some("on the cloud request card and the local terminal tab")
    ),
    sp!(
        Action::LocalSkip,
        "local_skip",
        "skip a cloud session's local request",
        &["shift+x"],
        SESSIONS,
        false,
        Some("Session"),
        Some(("Sessions", "skip the cloud session's local request")),
        Some("on the cloud request card and the local terminal tab")
    ),
    sp!(
        Action::LocalResult,
        "local_result",
        "preview the local terminal's output as the result",
        &["ctrl+enter"],
        SESSIONS,
        false,
        Some("Session"),
        Some((
            "Sessions",
            "local terminal: preview its output as the result"
        )),
        Some("on the cloud request card and the local terminal tab")
    ),
    sp!(
        Action::LocalReturn,
        "",
        "copy the result and open claude.ai",
        &[],
        SESSIONS,
        false,
        NO,
        NOL,
        Some("on the cloud request card and the local terminal tab")
    ),
    sp!(
        Action::LocalPreviewClose,
        "",
        "close the result preview",
        &[],
        SESSIONS,
        false,
        NO,
        NOL,
        Some("on the cloud request card and the local terminal tab")
    ),
    sp!(
        Action::LocalClose,
        "",
        "close the local terminal",
        &[],
        SESSIONS,
        false,
        NO,
        NOL,
        Some("on the cloud request card and the local terminal tab")
    ),
    sp!(
        Action::CloudTeleport,
        "",
        "teleport a cloud session",
        &[],
        SESSIONS,
        true,
        NO,
        NOL,
        NO
    ),
    sp!(
        Action::SnoozeFor(3600),
        "",
        "snooze for a fixed time",
        &[],
        SESSIONS,
        true,
        NO,
        NOL,
        NO
    ),
    sp!(
        Action::OpenLink(crate::ClaudeLink::home()),
        "",
        "open on claude.ai",
        &[],
        SESSIONS,
        false,
        NO,
        NOL,
        Some("opened from the Updates drawer (a routine or a run)")
    ),
    sp!(
        Action::SwitchProfile(String::new()),
        "",
        "switch profile",
        &[],
        SESSIONS,
        true,
        NO,
        NOL,
        NO
    ),
    sp!(
        Action::RunPlugin {
            plugin: String::new(),
            command: String::new()
        },
        "",
        "plugin command",
        &[],
        SESSIONS,
        true,
        NO,
        NOL,
        NO
    ),
    sp!(
        Action::ResumeSession("resume".parse().expect("id")),
        "",
        "resume a session",
        &[],
        SESSIONS,
        true,
        NO,
        NOL,
        NO
    ),
    sp!(
        Action::RunWorkflow(String::new()),
        "",
        "run a workflow",
        &[],
        SESSIONS,
        true,
        NO,
        NOL,
        NO
    ),
    sp!(
        Action::Schedule(String::new(), crate::model::ScheduleOp::RunNow),
        "",
        "schedule",
        &[],
        SESSIONS,
        true,
        NO,
        NOL,
        NO
    ),
    sp!(
        Action::SubPause(String::new(), true),
        "",
        "pause a subscription",
        &[],
        SESSIONS,
        true,
        NO,
        NOL,
        NO
    ),
    sp!(
        Action::ToolInfo(String::new()),
        "",
        "a CLI tool",
        &[],
        SESSIONS,
        true,
        NO,
        NOL,
        NO
    ),
    sp!(
        Action::AnuComposeOpen,
        "",
        "post to anu",
        &[],
        SESSIONS,
        true,
        NO,
        NOL,
        NO
    ),
    sp!(
        Action::AnuUse(String::new()),
        "",
        "use an anu identity",
        &[],
        SESSIONS,
        true,
        NO,
        NOL,
        NO
    ),
    sp!(
        Action::OpenSetupPage(neil_core::onboard::Page::Config),
        "",
        "setup page",
        &[],
        G,
        true,
        NO,
        NOL,
        NO
    ),
    sp!(
        Action::OpenConfigFile,
        "",
        "open the config file",
        &[],
        G,
        true,
        NO,
        NOL,
        NO
    ),
    sp!(
        Action::ExplainSetting,
        "",
        "explain a setting",
        &[],
        G,
        true,
        NO,
        NOL,
        NO
    ),
    sp!(
        Action::CheckConfig,
        "",
        "check the config",
        &[],
        G,
        true,
        NO,
        NOL,
        NO
    ),
    sp!(
        Action::ShowPaths,
        "",
        "show config and log paths",
        &[],
        G,
        true,
        NO,
        NOL,
        NO
    ),
    sp!(
        Action::DismissSetup,
        "",
        "hide the setup reminder",
        &[],
        G,
        true,
        NO,
        NOL,
        NO
    ),
    sp!(
        Action::Select("select".parse().expect("id")),
        "",
        "select a session",
        &[],
        SESSIONS,
        true,
        NO,
        NOL,
        NO
    ),
    sp!(
        Action::RailStop(crate::rail::Stop::Ready),
        "",
        "select a rail line",
        &[],
        SESSIONS,
        false,
        NO,
        NOL,
        PTR
    ),
    // --- Not commands
    sp!(
        Action::Submit,
        "",
        "",
        &[],
        SESSIONS,
        false,
        NO,
        NOL,
        KEYONLY
    ),
    sp!(
        Action::JumpLight(neil_core::Light::Red),
        "",
        "",
        &[],
        SESSIONS,
        false,
        NO,
        NOL,
        PTR
    ),
    sp!(
        Action::ChoiceNext,
        "",
        "",
        &[],
        SESSIONS,
        false,
        NO,
        NOL,
        KEYONLY
    ),
    sp!(
        Action::ChoicePrev,
        "",
        "",
        &[],
        SESSIONS,
        false,
        NO,
        NOL,
        KEYONLY
    ),
    sp!(
        Action::PickChoice(String::new()),
        "",
        "",
        &[],
        SESSIONS,
        false,
        NO,
        NOL,
        PTR
    ),
    sp!(
        Action::AnswerOption(1),
        "",
        "select an option of a numbered prompt (Enter sends)",
        &[],
        SESSIONS,
        false,
        NO,
        NOL,
        KEYONLY
    ),
    // --- Groups
    sp!(
        Action::GroupNew,
        "group_new",
        "new group from selection (marked: all)",
        &["ctrl+n"],
        SESSIONS,
        true,
        Some("Groups"),
        Some(("Sessions", "new group from selection")),
        NO
    ),
    sp!(
        Action::GroupMoveTo,
        "group_move_to",
        "move to group… (marked: all)",
        &["shift+g"],
        SESSIONS,
        true,
        Some("Groups"),
        Some(("Sessions", "move to group")),
        NO
    ),
    sp!(
        Action::GroupRename,
        "group_rename",
        "rename the group of the session",
        &["f2"],
        SESSIONS,
        true,
        Some("Groups"),
        Some(("Sessions", "rename group")),
        NO
    ),
    sp!(
        Action::GroupDelete,
        "group_delete",
        "delete the group of the session (sessions stay)",
        &[],
        SESSIONS,
        true,
        Some("Groups"),
        NOL,
        NO
    ),
    sp!(
        Action::MoveUp,
        "move_up",
        "move session / group up one place",
        &["alt+up", "alt+k"],
        SESSIONS,
        true,
        Some("Groups"),
        Some(("Sessions", "move up in its group")),
        NO
    ),
    sp!(
        Action::MoveDown,
        "move_down",
        "move session / group down one place",
        &["alt+down", "alt+j"],
        SESSIONS,
        true,
        Some("Groups"),
        Some(("Sessions", "move down in its group")),
        NO
    ),
    sp!(
        Action::DragArm(neil_core::SessionId::new()),
        "",
        "",
        &[],
        SESSIONS,
        false,
        NO,
        NOL,
        PTR
    ),
    sp!(
        Action::DragArmGroup(String::new()),
        "",
        "",
        &[],
        SESSIONS,
        false,
        NO,
        NOL,
        PTR
    ),
    sp!(
        Action::DragOver(crate::model::DropTarget::Header(String::new())),
        "",
        "",
        &[],
        SESSIONS,
        false,
        NO,
        NOL,
        PTR
    ),
    sp!(Action::DragDrop, "", "", &[], SESSIONS, false, NO, NOL, PTR),
    sp!(
        Action::DragCancel,
        "",
        "",
        &[],
        SESSIONS,
        false,
        NO,
        NOL,
        PTR
    ),
    sp!(
        Action::ToggleGroup(String::new()),
        "",
        "",
        &[],
        SESSIONS,
        false,
        NO,
        NOL,
        PTR
    ),
    sp!(
        Action::PickHit(0),
        "",
        "",
        &[],
        SESSIONS,
        false,
        NO,
        NOL,
        PTR
    ),
    sp!(
        Action::WizardBack,
        "",
        "",
        &[],
        SESSIONS,
        false,
        NO,
        NOL,
        KEYONLY
    ),
    sp!(
        Action::WizardNewline,
        "",
        "",
        &[],
        SESSIONS,
        false,
        NO,
        NOL,
        KEYONLY
    ),
    sp!(
        Action::WizardDescend,
        "",
        "",
        &[],
        SESSIONS,
        false,
        NO,
        NOL,
        KEYONLY
    ),
    sp!(
        Action::WizardProfile,
        "",
        "",
        &[],
        SESSIONS,
        false,
        NO,
        NOL,
        KEYONLY
    ),
    sp!(
        Action::WizardStart,
        "",
        "",
        &[],
        SESSIONS,
        false,
        NO,
        NOL,
        KEYONLY
    ),
    sp!(
        Action::SelectBy(0),
        "",
        "",
        &[],
        SESSIONS,
        false,
        NO,
        NOL,
        PTR
    ),
    sp!(
        Action::InboxMove(0),
        "",
        "",
        &[],
        SESSIONS,
        false,
        NO,
        NOL,
        KEYONLY
    ),
    sp!(
        Action::OpenFeedbackDraft(String::new()),
        "",
        "",
        &[],
        SESSIONS,
        false,
        NO,
        NOL,
        KEYONLY
    ),
    sp!(
        Action::OpenPrNum(String::new(), 0),
        "",
        "",
        &[],
        SESSIONS,
        false,
        NO,
        NOL,
        PTR
    ),
    sp!(
        Action::OpenArtifact(String::new()),
        "",
        "",
        &[],
        G,
        false,
        NO,
        NOL,
        PTR
    ),
    sp!(
        Action::SubmitAlt,
        "",
        "",
        &[],
        SESSIONS,
        false,
        NO,
        NOL,
        KEYONLY
    ),
    sp!(
        Action::InboxSkip,
        "",
        "",
        &[],
        SESSIONS,
        false,
        NO,
        NOL,
        KEYONLY
    ),
    sp!(
        Action::InboxSnooze,
        "",
        "",
        &[],
        SESSIONS,
        false,
        NO,
        NOL,
        KEYONLY
    ),
    sp!(
        Action::CopyQuestion,
        "",
        "",
        &[],
        SESSIONS,
        false,
        NO,
        NOL,
        KEYONLY
    ),
    sp!(
        Action::AnuNewline,
        "",
        "",
        &[],
        SESSIONS,
        false,
        NO,
        NOL,
        KEYONLY
    ),
    sp!(
        Action::ConfigureWithAgent,
        "configure_with_agent",
        "configure with agent",
        &[],
        G,
        true,
        NO,
        NOL,
        NO
    ),
    sp!(
        Action::ConfigureWithClaude(None),
        "",
        "",
        &[],
        G,
        false,
        NO,
        NOL,
        OVERLAY
    ),
    sp!(
        Action::OpenDocs(""),
        "",
        "",
        &[],
        G,
        false,
        NO,
        NOL,
        OVERLAY
    ),
    sp!(
        Action::OpenHit(ViewId::Prs, String::new()),
        "",
        "",
        &[],
        G,
        false,
        NO,
        NOL,
        OVERLAY
    ),
    sp!(Action::QuickFix(1), "", "", &[], G, false, NO, NOL, OVERLAY),
    sp!(Action::ConfirmFix, "", "", &[], G, false, NO, NOL, OVERLAY),
    // --- Views (plan 3 §3.1)
    sp!(
        Action::GoView(ViewId::Sessions),
        "view.go:sessions",
        "go to Sessions",
        &["ctrl+1"],
        G,
        true,
        Some("Views"),
        NOL,
        NO
    ),
    sp!(
        Action::GoView(ViewId::Prs),
        "view.go:prs",
        "go to PRs",
        &["ctrl+2"],
        G,
        true,
        Some("Views"),
        NOL,
        NO
    ),
    sp!(
        Action::GoView(ViewId::Feed),
        "view.go:feed",
        "go to Feed",
        &["ctrl+3"],
        G,
        true,
        Some("Views"),
        NOL,
        NO
    ),
    sp!(
        Action::GoView(ViewId::Ledger),
        "view.go:ledger",
        "go to Ledger",
        &["ctrl+4"],
        G,
        true,
        Some("Views"),
        NOL,
        NO
    ),
    sp!(
        Action::GoView(ViewId::Diary),
        "view.go:diary",
        "go to Diary",
        &["ctrl+5"],
        G,
        true,
        Some("Views"),
        NOL,
        NO
    ),
    sp!(
        Action::GoView(ViewId::Settings),
        "view.go:settings",
        "go to Settings",
        &["ctrl+6", SETTINGS_KEY],
        G,
        true,
        Some("Views"),
        NOL,
        NO
    ),
    sp!(
        Action::ViewNext,
        "view.next",
        "next view",
        &["tab"],
        G,
        false,
        Some("Views"),
        NOL,
        Some("a key for stepping through the views; the palette has \"Go to\" entries")
    ),
    sp!(
        Action::ViewPrev,
        "view.prev",
        "previous view",
        &["shift+tab"],
        G,
        false,
        Some("Views"),
        NOL,
        Some("a key for stepping through the views; the palette has \"Go to\" entries")
    ),
    sp!(
        Action::ViewBack,
        "view.back",
        "back to the previous view",
        &["`"],
        G,
        false,
        Some("Views"),
        NOL,
        Some("a key for returning; the palette has \"Go to\" entries")
    ),
    sp!(
        Action::ListMode,
        "list_mode",
        "cycle the list mode of a view",
        &["v"],
        G,
        false,
        Some("Views"),
        NOL,
        KEYONLY
    ),
    sp!(
        Action::Refresh,
        "refresh",
        "refresh the view",
        &["r"],
        G,
        false,
        Some("Views"),
        NOL,
        KEYONLY
    ),
    // Home pages: no default chord (Alt+H is the shell history of a session); the menu
    // (Ctrl+K) lists them by name.
    sp!(
        Action::OpenHome,
        "open_home",
        "home: projects",
        &[],
        G,
        true,
        Some("Views"),
        NOL,
        NO
    ),
    sp!(
        Action::NewProject,
        "new_project",
        "home: new project (plan)",
        &[],
        G,
        true,
        Some("Views"),
        NOL,
        NO
    ),
    sp!(
        Action::OpenAccounts,
        "open_accounts",
        "home: accounts",
        &[],
        G,
        true,
        Some("Views"),
        NOL,
        NO
    ),
    sp!(
        Action::OpenPrompts,
        "open_prompts",
        "home: prompts",
        &[],
        G,
        true,
        Some("Views"),
        NOL,
        NO
    ),
];

const fn concat<const N: usize>(parts: &[&[ActionSpec]]) -> [ActionSpec; N] {
    let mut out = [parts[0][0]; N];
    let (mut i, mut n) = (0, 0);
    while i < parts.len() {
        let mut j = 0;
        while j < parts[i].len() {
            out[n] = parts[i][j];
            n += 1;
            j += 1;
        }
        i += 1;
    }
    assert!(n == N, "SPECS length");
    out
}

const PARTS: &[&[ActionSpec]] = &[
    CORE,
    crate::views::prs::SPECS,
    crate::views::feed::SPECS,
    crate::views::ledger::SPECS,
    crate::views::diary::SPECS,
    crate::views::settings::SPECS,
];

const fn total(parts: &[&[ActionSpec]]) -> usize {
    let (mut i, mut n) = (0, 0);
    while i < parts.len() {
        n += parts[i].len();
        i += 1;
    }
    n
}

static ALL: [ActionSpec; total(PARTS)] = concat(PARTS);

/// Every action: the shell's, then each view's. The order is the order of the help overlay
/// (section by section).
pub static SPECS: &[ActionSpec] = &ALL;

/// One name per [`Action`] variant. The `match` has no wildcard, so a new variant does not
/// compile until it is listed here, and [`KINDS`] (generated from the same list) is what the
/// registry test checks the table against.
macro_rules! kinds {
    ($($pat:pat => $name:literal),* $(,)?) => {
        /// The variant of an action, ignoring its parameters.
        pub fn kind(a: &Action) -> &'static str {
            #[allow(unused_variables)]
            match a { $($pat => $name),* }
        }
        /// Every variant name.
        pub const KINDS: &[&str] = &[$($name),*];
    };
}

kinds! {
    Action::OpenWizard(_) => "OpenWizard",
    Action::ResumeSession(_) => "ResumeSession",
    Action::CloudAttach => "CloudAttach",
    Action::CloudTeleport => "CloudTeleport",
    Action::LocalRun => "LocalRun",
    Action::LocalSkip => "LocalSkip",
    Action::LocalResult => "LocalResult",
    Action::LocalReturn => "LocalReturn",
    Action::LocalPreviewClose => "LocalPreviewClose",
    Action::LocalClose => "LocalClose",
    Action::RunWorkflow(_) => "RunWorkflow",
    Action::Schedule(..) => "Schedule",
    Action::SubPause(..) => "SubPause",
    Action::ToggleWfLog => "ToggleWfLog",
    Action::NextNeedsMe => "NextNeedsMe",
    Action::ToggleUnread => "ToggleUnread",
    Action::AnswerYes => "AnswerYes",
    Action::AnswerNo => "AnswerNo",
    Action::AnswerEnter => "AnswerEnter",
    Action::LineInput => "LineInput",
    Action::TermFocus => "TermFocus",
    Action::TermLeave => "TermLeave",
    Action::ShellNew => "ShellNew",
    Action::ShellClose => "ShellClose",
    Action::ShellTab(_) => "ShellTab",
    Action::ShellHistory => "ShellHistory",
    Action::ShellHistoryAct(_) => "ShellHistoryAct",
    Action::Compact => "Compact",
    Action::Slash(_) => "Slash",
    Action::SlashLine(_) => "SlashLine",
    Action::SlashPicker => "SlashPicker",
    Action::RefreshContext => "RefreshContext",
    Action::ToggleArchived => "ToggleArchived",
    Action::CycleWhere => "CycleWhere",
    Action::CycleGroupBy => "CycleGroupBy",
    Action::SelectUp => "SelectUp",
    Action::SelectDown => "SelectDown",
    Action::Cancel => "Cancel",
    Action::Submit => "Submit",
    Action::ToggleHelp => "ToggleHelp",
    Action::Select(_) => "Select",
    Action::RailStop(_) => "RailStop",
    Action::JumpLight(_) => "JumpLight",
    Action::Filter => "Filter",
    Action::ClearFilter => "ClearFilter",
    Action::ChoiceNext => "ChoiceNext",
    Action::ChoicePrev => "ChoicePrev",
    Action::PickChoice(_) => "PickChoice",
    Action::Palette => "Palette",
    Action::Archive => "Archive",
    Action::Terminate => "Terminate",
    Action::TogglePin => "TogglePin",
    Action::ToggleMute => "ToggleMute",
    Action::Snooze => "Snooze",
    Action::SnoozeFor(_) => "SnoozeFor",
    Action::EditNote => "EditNote",
    Action::AssignTopic => "AssignTopic",
    Action::AddLearning => "AddLearning",
    Action::OpenMemory => "OpenMemory",
    Action::OpenCharts => "OpenCharts",
    Action::OpenOrganize => "OpenOrganize",
    Action::OpenSlackThread => "OpenSlackThread",
    Action::AnswerOption(_) => "AnswerOption",
    Action::OpenPr => "OpenPr",
    Action::ToggleCollapse => "ToggleCollapse",
    Action::ToggleGroup(_) => "ToggleGroup",
    Action::GroupNew => "GroupNew",
    Action::GroupRename => "GroupRename",
    Action::GroupDelete => "GroupDelete",
    Action::GroupMoveTo => "GroupMoveTo",
    Action::MoveUp => "MoveUp",
    Action::MoveDown => "MoveDown",
    Action::DragArm(_) => "DragArm",
    Action::DragArmGroup(_) => "DragArmGroup",
    Action::DragOver(_) => "DragOver",
    Action::DragDrop => "DragDrop",
    Action::DragCancel => "DragCancel",
    Action::ToggleStable => "ToggleStable",
    Action::ToggleWhy => "ToggleWhy",
    Action::ToggleInfo => "ToggleInfo",
    Action::PickHit(_) => "PickHit",
    Action::WizardBack => "WizardBack",
    Action::WizardNewline => "WizardNewline",
    Action::WizardDescend => "WizardDescend",
    Action::WizardProfile => "WizardProfile",
    Action::WizardStart => "WizardStart",
    Action::SelectBy(_) => "SelectBy",
    Action::RunPlugin { .. } => "RunPlugin",
    Action::FoldTree => "FoldTree",
    Action::UnfoldTree => "UnfoldTree",
    Action::ToggleMark => "ToggleMark",
    Action::SnoozeCustom => "SnoozeCustom",
    Action::ToggleNotices => "ToggleNotices",
    Action::ToggleUpdates => "ToggleUpdates",
    Action::ToggleArtifacts => "ToggleArtifacts",
    Action::OpenArtifact(_) => "OpenArtifact",
    Action::ToggleTheme => "ToggleTheme",
    Action::ToggleInbox => "ToggleInbox",
    Action::InboxMove(_) => "InboxMove",
    Action::ToggleAdvance => "ToggleAdvance",
    Action::ToggleNotifyMute => "ToggleNotifyMute",
    Action::TogglePerf => "TogglePerf",
    Action::FollowUp => "FollowUp",
    Action::OpenPrNum(..) => "OpenPrNum",
    Action::OpenFeedbackDraft(_) => "OpenFeedbackDraft",
    Action::MarkDown => "MarkDown",
    Action::MarkUp => "MarkUp",
    Action::Undo => "Undo",
    Action::SubmitAlt => "SubmitAlt",
    Action::ScrollTerm(_) => "ScrollTerm",
    Action::TermLive => "TermLive",
    Action::ZoomIn => "ZoomIn",
    Action::ZoomOut => "ZoomOut",
    Action::ZoomReset => "ZoomReset",
    Action::InspScroll(_) => "InspScroll",
    Action::SearchOpen => "SearchOpen",
    Action::SearchNext => "SearchNext",
    Action::SearchPrev => "SearchPrev",
    Action::CopyTerm => "CopyTerm",
    Action::AttachFiles => "AttachFiles",
    Action::AttachClipboard => "AttachClipboard",
    Action::InboxSkip => "InboxSkip",
    Action::InboxSnooze => "InboxSnooze",
    Action::CopyQuestion => "CopyQuestion",
    Action::CopyMatch => "CopyMatch",
    Action::SwitchProfile(_) => "SwitchProfile",
    Action::ProfilePicker => "ProfilePicker",
    Action::ToggleProfileFilter => "ToggleProfileFilter",
    Action::OpenClaude => "OpenClaude",
    Action::OpenClaudeHome => "OpenClaudeHome",
    Action::OpenLink(_) => "OpenLink",
    Action::NarroTest => "NarroTest",
    Action::NarroShot => "NarroShot",
    Action::ToolInfo(_) => "ToolInfo",
    Action::AnuComposeOpen => "AnuComposeOpen",
    Action::AnuUse(_) => "AnuUse",
    Action::AnuNewline => "AnuNewline",
    Action::OpenSetup(_) => "OpenSetup",
    Action::OpenSetupPage(_) => "OpenSetupPage",
    Action::OpenConfigFile => "OpenConfigFile",
    Action::ExplainSetting => "ExplainSetting",
    Action::CheckConfig => "CheckConfig",
    Action::ShowPaths => "ShowPaths",
    Action::DismissSetup => "DismissSetup",
    Action::OpenIntegrations(_) => "OpenIntegrations",
    Action::AddTool => "AddTool",
    Action::OpenCapabilities => "OpenCapabilities",
    Action::SendFeedback => "SendFeedback",
    Action::OpenCloudGuide => "OpenCloudGuide",
    Action::SpawnWithPrompt(_) => "SpawnWithPrompt",
    Action::CopyAgentGuide => "CopyAgentGuide",
    Action::OpenHelp => "OpenHelp",
    Action::ConfigureWithClaude(_) => "ConfigureWithClaude",
    Action::ConfigureWithAgent => "ConfigureWithAgent",
    Action::OpenDocs(_) => "OpenDocs",
    Action::QuickFix(_) => "QuickFix",
    Action::ConfirmFix => "ConfirmFix",
    Action::GoView(_) => "GoView",
    Action::OpenHit(..) => "OpenHit",
    Action::ViewNext => "ViewNext",
    Action::ViewPrev => "ViewPrev",
    Action::ViewBack => "ViewBack",
    Action::ListMode => "ListMode",
    Action::Refresh => "Refresh",
    Action::Prs(_) => "Prs",
    Action::Feed(_) => "Feed",
    Action::Ledger(_) => "Ledger",
    Action::Diary(_) => "Diary",
    Action::Settings(_) => "Settings",
    Action::OpenHome => "OpenHome",
    Action::NewProject => "NewProject",
    Action::OpenAccounts => "OpenAccounts",
    Action::OpenPrompts => "OpenPrompts",
}

/// The spec of an action: the one whose representative is equal, else the first of its
/// variant (a parameterised action stands for its representative).
pub fn spec_of(a: &Action) -> Option<&'static ActionSpec> {
    let k = kind(a);
    SPECS
        .iter()
        .find(|s| (s.action)() == *a)
        .or_else(|| SPECS.iter().find(|s| kind(&(s.action)()) == k))
}

/// The spec a config name belongs to (exact names only; `name:param` forms are parsed by
/// [`crate::keymap::Action::parse`]).
pub fn parse(name: &str) -> Option<Action> {
    if name.is_empty() {
        return None;
    }
    SPECS.iter().find(|s| s.name == name).map(|s| (s.action)())
}

/// The config name of an action that has one.
pub fn name_of(a: &Action) -> Option<&'static str> {
    SPECS
        .iter()
        .find(|s| !s.name.is_empty() && (s.action)() == *a)
        .map(|s| s.name)
}

/// The built-in chords with their actions.
pub fn default_bindings() -> Vec<(&'static str, Action)> {
    SPECS
        .iter()
        .flat_map(|s| s.default_chords.iter().map(|c| (*c, (s.action)())))
        .collect()
}

/// The scope of an action (`Global` for one the registry does not know).
pub fn scope_of(a: &Action) -> Scope {
    spec_of(a).map_or(Scope::Global, |s| s.scope)
}

/// Whether the palette may list this action.
pub fn palette_allows(a: &Action) -> bool {
    spec_of(a).is_none_or(|s| s.palette)
}

fn expand(label: &str, km: &crate::keymap::Keymap) -> String {
    let key = |a: Action| km.key_for(&a).unwrap_or_default();
    label
        .replace("{insp_up}", &key(Action::InspScroll(-INSP_PAGE)))
        .replace("{zoom_out}", &key(Action::ZoomOut))
        .replace("{zoom_reset}", &key(Action::ZoomReset))
        .replace("{search_next}", &key(Action::SearchNext))
        .replace("{search_prev}", &key(Action::SearchPrev))
}

/// The keyboard reference, from the live keymap and the registry: `legacy` selects the older
/// flat reference (`view::help_sections`), else the grouped overlay (`help::sections`, without
/// its "More" catch-all). Keys that are not actions (a click, the digits, the dialog's keys)
/// are the fixed rows below.
pub fn help_sections(
    km: &crate::keymap::Keymap,
    cfg: &neil_core::config::Config,
    legacy: bool,
) -> Vec<crate::view::HelpSection> {
    use crate::view::{HelpSection, Hint};
    let fixed = |keys: &str, label: &str| Hint {
        keys: keys.into(),
        label: label.into(),
    };
    let titles: &[&str] = if legacy {
        &["Navigate", "Answer (guarded)", "Sessions", "View"]
    } else {
        &[
            "Triage",
            "Session",
            "Sessions",
            "View",
            "Terminal",
            "Groups",
            "New session dialog",
            "Profiles",
            "Views",
            "PRs",
            "Feed",
            "Ledger",
            "Diary",
            "Settings",
        ]
    };
    let spawn = Action::OpenWizard("spawn".into());
    titles
        .iter()
        .map(|title| {
            let mut hints: Vec<Option<Hint>> = vec![];
            let is_spawn_section =
                matches!(*title, "Session" | "Sessions") && (legacy == (*title == "Sessions"));
            if is_spawn_section {
                hints.extend(cfg.wizard.iter().map(|w| {
                    km.key_for(&Action::OpenWizard(w.id.clone()))
                        .map(|keys| Hint {
                            keys,
                            label: format!("wizard: {}", w.id),
                        })
                }));
            }
            let specs = SPECS.iter().filter_map(|s| {
                let (sec, label) = if legacy {
                    s.legacy?
                } else {
                    (s.help_section?, s.label)
                };
                (sec == *title).then_some((s, label))
            });
            let mut n = 0;
            for (s, label) in specs {
                let a = (s.action)();
                if a == spawn && !cfg.wizard.is_empty() {
                    continue;
                }
                // Fixed rows sit at a given position among the registry rows.
                match (*title, n, legacy) {
                    ("Triage", 6, false) => {
                        hints.push(Some(fixed("1–9", "pick option of a numbered prompt")))
                    }
                    ("Sessions", 2, false) => hints.push(Some(fixed("Click", "select a session"))),
                    ("Answer (guarded)", 3, true) => {
                        hints.push(Some(fixed("1–9", "pick that option of a numbered prompt")))
                    }
                    _ => {}
                }
                n += 1;
                hints.push(km.key_for(&a).map(|keys| Hint {
                    keys,
                    label: expand(label, km),
                }));
            }
            match (*title, legacy) {
                ("Navigate", true) => hints.push(Some(fixed("Click", "select a session"))),
                ("New session dialog", false) => hints.extend(
                    [
                        ("Enter", "take the field, go on (prompt: start)"),
                        ("Ctrl+Enter", "start with the defaults of open fields"),
                        ("Shift+Enter", "new line in the prompt"),
                        ("↑ ↓ Tab", "move through the choices"),
                        ("→", "directory: open the highlighted folder"),
                        ("Backspace", "empty field: back one field"),
                        ("Alt+P", "run as the next profile"),
                        ("Esc", "close, nothing is started"),
                    ]
                    .map(|(k, l)| Some(fixed(k, l))),
                ),
                _ => {}
            }
            HelpSection {
                title: (*title).into(),
                hints: hints.into_iter().flatten().collect(),
            }
        })
        // A view section is listed once the view has keys of its own.
        .filter(|s| !s.hints.is_empty() || ViewId::ALL.iter().all(|v| v.label() != s.title))
        .collect()
}
