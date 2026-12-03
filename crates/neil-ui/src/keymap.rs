use crate::model::Mode;
use neil_core::SessionId;
use neil_core::{
    ConfigError,
    config::{Bind, Wizard},
};
use std::{collections::HashMap, str::FromStr};

#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub struct KeyChord {
    pub ctrl: bool,
    pub shift: bool,
    pub alt: bool,
    pub key: String,
}

impl KeyChord {
    pub fn plain(key: &str) -> Self {
        Self {
            ctrl: false,
            shift: false,
            alt: false,
            key: key.into(),
        }
    }
}

impl KeyChord {
    /// Chord for a platform key name (`Enter`, `ArrowUp`, `j`, `?`, ...) plus modifiers.
    pub fn from_key_name(name: &str, ctrl: bool, shift: bool, alt: bool) -> Self {
        let key = match name {
            "Enter" => "enter",
            "Escape" => "esc",
            "ArrowUp" => "up",
            "ArrowDown" => "down",
            "ArrowLeft" => "left",
            "ArrowRight" => "right",
            "Tab" => "tab",
            "Backspace" => "backspace",
            "Space" => " ",
            k => k,
        };
        Self {
            ctrl,
            shift,
            alt,
            key: key.into(),
        }
        .normalized()
    }

    /// Canonical form of a raw key event: symbol keys already encode shift
    /// (`?` is shift+`/`), so shift is dropped for them; letters are lowercased.
    pub fn normalized(mut self) -> Self {
        let mut it = self.key.chars();
        if let (Some(c), None) = (it.next(), it.next()) {
            if !c.is_alphanumeric() {
                self.shift = false;
            }
            self.key = c.to_lowercase().collect();
        } else {
            self.key = self.key.to_lowercase();
        }
        self
    }

    /// Human label, e.g. `Ctrl+Shift+C`, `Esc`, `j`.
    pub fn label(&self) -> String {
        let key = match self.key.as_str() {
            "enter" => "Enter".to_string(),
            "esc" => "Esc".into(),
            "up" => "Up".into(),
            "down" => "Down".into(),
            "left" => "←".into(),
            "right" => "→".into(),
            " " => "Space".into(),
            "pageup" => "PgUp".into(),
            "pagedown" => "PgDn".into(),
            "end" => "End".into(),
            k if self.ctrl || self.alt || self.shift => k.to_uppercase(),
            k => k.into(),
        };
        let mods = [
            (self.ctrl, "Ctrl+"),
            (self.alt, "Alt+"),
            (self.shift, "Shift+"),
        ];
        let mut s: String = mods.iter().filter(|m| m.0).map(|m| m.1).collect();
        s.push_str(&key);
        s
    }
}

impl FromStr for KeyChord {
    type Err = ConfigError;
    fn from_str(s: &str) -> Result<Self, ConfigError> {
        let mut c = Self::plain("");
        for part in s.split('+') {
            match part.to_ascii_lowercase().as_str() {
                "ctrl" => c.ctrl = true,
                "shift" => c.shift = true,
                "alt" => c.alt = true,
                "" => return Err(ConfigError::invalid("key", format!("bad chord {s:?}"))),
                k if c.key.is_empty() => c.key = k.into(),
                _ => return Err(ConfigError::invalid("key", format!("bad chord {s:?}"))),
            }
        }
        if c.key.is_empty() {
            return Err(ConfigError::invalid("key", format!("bad chord {s:?}")));
        }
        Ok(c)
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Action {
    OpenWizard(String),
    /// Resume a session left by a restart (palette; not bindable).
    ResumeSession(SessionId),
    /// Re-attach to the selected cloud session with `claude --cloud <id>` (palette).
    CloudAttach,
    /// Continue the selected cloud session here with `claude --teleport <id>` (palette).
    CloudTeleport,
    /// Start a workflow by name (palette; not bindable).
    RunWorkflow(String),
    /// Run now / enable / disable a workflow's schedule (palette; not bindable).
    Schedule(String, crate::model::ScheduleOp),
    /// Pause (`true`) or resume a subscription (palette; not bindable).
    SubPause(String, bool),
    /// Workflow log overlay.
    ToggleWfLog,
    NextNeedsMe,
    ToggleUnread,
    AnswerYes,
    AnswerNo,
    AnswerEnter,
    LineInput,
    /// Type straight into the selected session's terminal (terminal focus).
    TermFocus,
    /// Leave terminal focus (the one key that is not sent to the terminal).
    TermLeave,
    Compact,
    /// Send `/context` so the info panel breakdown fills in.
    RefreshContext,
    ToggleArchived,
    SelectUp,
    SelectDown,
    Cancel,
    /// Enter inside `LineInput` / `Wizard`.
    Submit,
    ToggleHelp,
    /// Pointer selection of a fleet row (not bindable).
    Select(SessionId),
    /// Cycle through sessions showing this light (top-bar pill click; not bindable).
    JumpLight(neil_core::Light),
    /// Start typing a fleet filter.
    Filter,
    /// Drop the fleet filter.
    ClearFilter,
    /// Move the wizard's highlighted choice (arrows / Tab while in the wizard).
    ChoiceNext,
    ChoicePrev,
    /// Pointer pick of a wizard choice or palette hit (not bindable).
    PickChoice(String),
    /// Command palette over every action and session.
    Palette,
    /// Archive / terminate the selected session (both ask first).
    Archive,
    Terminate,
    /// Personal overlay of the selected session.
    TogglePin,
    ToggleMute,
    /// Snooze for an hour, or wake a snoozed session.
    Snooze,
    /// Snooze for this many seconds (palette; not bindable).
    SnoozeFor(u32),
    EditNote,
    /// Pick option `n` (1–9) of a numbered prompt.
    AnswerOption(u8),
    /// Open the session's pull request in the browser.
    OpenPr,
    /// Fold / unfold the selected session's group.
    ToggleCollapse,
    /// Fold / unfold a group by key (pointer; not bindable).
    ToggleGroup(String),
    /// Fleet order by name instead of by urgency.
    ToggleStable,
    /// Rule trace in the inspector.
    ToggleWhy,
    /// Session info panel (environment, context, connectors, pull request).
    ToggleInfo,
    /// Pointer pick of the palette hit at this index of the current hits (not bindable).
    PickHit(usize),
    /// One wizard step back (Backspace on an empty wizard input; not bindable).
    WizardBack,
    /// Shift+Enter in the new-session form's prompt: a line break (not bindable).
    WizardNewline,
    /// Right arrow on the directory field: enter the highlighted folder (not bindable).
    WizardDescend,
    /// Alt+P in the new-session form: run as the next profile (not bindable).
    WizardProfile,
    /// Ctrl+Enter in the new-session form: take the default of every field still open and
    /// start (not bindable).
    WizardStart,
    /// Move the selection by this many rows (fleet "more" markers; not bindable).
    SelectBy(i32),
    /// Run a plugin's palette command (from the palette only; not bindable).
    RunPlugin {
        plugin: String,
        command: String,
    },
    /// Fold the selected session's children away (or step to its parent).
    FoldTree,
    /// Unfold them (or step to the first child).
    UnfoldTree,
    /// Mark / unmark the selected session for a bulk action.
    ToggleMark,
    /// Type a snooze duration.
    SnoozeCustom,
    /// Notification trace overlay.
    ToggleNotices,
    /// Light / dark theme.
    ToggleTheme,
    /// Inbox overlay: what needs you, longest waiting first (`inbox.rs`).
    ToggleInbox,
    /// Move the inbox highlight (= the selection) by this many rows (not bindable).
    InboxMove(i32),
    /// After an answer, go on to the next session that needs you.
    ToggleAdvance,
    /// Mute / unmute native notifications until restart (config stays as it is).
    ToggleNotifyMute,
    /// Ended session: spawn wizard prefilled with its repository (`next_steps.rs`).
    FollowUp,
    /// Open this tracked pull request of the selected session (pointer; not bindable).
    OpenPrNum(String, u64),
    /// Mark the selected row and extend the marks downwards / upwards while moving.
    MarkDown,
    MarkUp,
    /// Undo the last archive while its toast is alive.
    Undo,
    /// The second answer of a two-way question (`t`: "this one only").
    SubmitAlt,
    /// Scroll the terminal back (positive) or forward by this many lines.
    ScrollTerm(i32),
    /// Back to the live tail of the terminal.
    TermLive,
    /// Zoom (`zoom.rs`). Driven by the physical `Ctrl+=` / `Ctrl+-` / `Ctrl+0` in the shell,
    /// because the renderer zooms by itself on those keys; never in the palette.
    ZoomIn,
    ZoomOut,
    ZoomReset,
    /// Page the inspector by this many blocks (negative = up).
    InspScroll(i32),
    /// Search the terminal history (a text prompt; `Enter` keeps the highlight).
    SearchOpen,
    /// Next (older) / previous (newer) match. Never a bare key: `n` answers prompts.
    SearchNext,
    SearchPrev,
    /// Copy the visible terminal page to the system clipboard as plain text.
    CopyTerm,
    /// Inbox: move the highlight to the next waiting session without answering (wraps).
    /// Only resolved while the inbox is open (the stable-order key there); not bindable.
    InboxSkip,
    /// Inbox: snooze the highlighted session for an hour, then go on (not bindable).
    InboxSnooze,
    /// Inbox: copy the highlighted question, as displayed (redacted), to the clipboard.
    CopyQuestion,
    /// History search: copy only the matched line the view sits on.
    CopyMatch,
    /// New sessions run under this profile (`[[bind]] action = "switch_profile:<name>"`).
    SwitchProfile(String),
    /// Profile picker: the palette, narrowed to the profiles.
    ProfilePicker,
    /// Fleet: only sessions of the active profile.
    ToggleProfileFilter,
    /// Open the selected session's page on claude.ai (once it printed its link).
    OpenClaude,
    /// Open claude.ai (the session list of the browser's signed-in account).
    OpenClaudeHome,
    /// Browser check (Narro) of the selected session: type / confirm the URL, Enter runs it.
    NarroTest,
    NarroShot,
    /// A registered CLI tool picked in the palette: show its summary (not bindable).
    ToolInfo(String),
    /// Write a post for anu.network (palette "Post to anu"; not bindable).
    AnuComposeOpen,
    /// Make this anu identity the active one (palette; not bindable).
    AnuUse(String),
    /// Line break in the anu compose box (`Shift+Enter`).
    AnuNewline,
    /// Open setup: at this step, or where it left off (`[[bind]] action = "open_setup"`;
    /// `open_setup:<step>` names a step).
    OpenSetup(Option<neil_core::onboard::Step>),
    /// Open setup on this page (safe mode's "Fix in setup", palette; not bindable).
    OpenSetupPage(neil_core::onboard::Page),
    /// Open the config file in the editor (palette only; not bindable).
    OpenConfigFile,
    /// Ask which setting to explain (palette only).
    ExplainSetting,
    /// Check the config again and report (palette only).
    CheckConfig,
    /// Show where the config file and the log file are (palette only).
    ShowPaths,
    /// Hide the setup badge and checklist (palette only).
    DismissSetup,
    /// Integrations hub: the list, or one integration's card (`open_integrations` /
    /// `open_integrations:<id>`).
    OpenIntegrations(Option<neil_core::integrations::Id>),
    /// The hub's "Add a tool" form: the steps of `neil tools add` (`add_tool`).
    AddTool,
    /// "What can I do": every capability with its status and one action (`open_capabilities`).
    OpenCapabilities,
    /// The `?` overlay on its "Keys" tab (the other tab of the "What can I do" overlay).
    OpenHelp,
    /// "Configure with Claude" for one capability (its id) or globally (`None`). Palette /
    /// overlay only; not bindable.
    ConfigureWithClaude(Option<&'static str>),
    /// Show where a capability is documented (a path from the repository root; overlay only).
    OpenDocs(&'static str),
    /// Safe mode: ask about quick fix `n` (1-9; the row's number key, not bindable).
    QuickFix(u8),
    /// Safe mode: apply the fix that was asked about.
    ConfirmFix,
}

impl Action {
    pub fn parse(s: &str) -> Option<Self> {
        Some(match s {
            "next_needs_me" => Self::NextNeedsMe,
            "toggle_unread" => Self::ToggleUnread,
            "answer_yes" => Self::AnswerYes,
            "answer_no" => Self::AnswerNo,
            "answer_enter" => Self::AnswerEnter,
            "line_input" => Self::LineInput,
            "term_focus" => Self::TermFocus,
            "term_leave" => Self::TermLeave,
            "compact" => Self::Compact,
            "refresh_context" => Self::RefreshContext,
            "toggle_archived" => Self::ToggleArchived,
            "select_up" => Self::SelectUp,
            "select_down" => Self::SelectDown,
            "cancel" => Self::Cancel,
            "toggle_help" => Self::ToggleHelp,
            "filter" => Self::Filter,
            "clear_filter" => Self::ClearFilter,
            "palette" => Self::Palette,
            "archive" => Self::Archive,
            "terminate" => Self::Terminate,
            "toggle_pin" => Self::TogglePin,
            "toggle_mute" => Self::ToggleMute,
            "snooze" => Self::Snooze,
            "edit_note" => Self::EditNote,
            "ui_test" => Self::NarroTest,
            "screenshot" => Self::NarroShot,
            "open_pr" => Self::OpenPr,
            "toggle_collapse" => Self::ToggleCollapse,
            "toggle_stable_order" => Self::ToggleStable,
            "explain" => Self::ToggleWhy,
            "session_info" => Self::ToggleInfo,
            "fold_tree" => Self::FoldTree,
            "unfold_tree" => Self::UnfoldTree,
            "toggle_mark" => Self::ToggleMark,
            "snooze_custom" => Self::SnoozeCustom,
            "notifications" => Self::ToggleNotices,
            "toggle_theme" => Self::ToggleTheme,
            "inbox" => Self::ToggleInbox,
            "toggle_advance" => Self::ToggleAdvance,
            "notify_mute" => Self::ToggleNotifyMute,
            "follow_up" => Self::FollowUp,
            "mark_down" => Self::MarkDown,
            "mark_up" => Self::MarkUp,
            "undo" => Self::Undo,
            "term_page_up" => Self::ScrollTerm(TERM_PAGE),
            "term_page_down" => Self::ScrollTerm(-TERM_PAGE),
            "term_live" => Self::TermLive,
            "copy_match" => Self::CopyMatch,
            "profile_picker" => Self::ProfilePicker,
            "toggle_profile_filter" => Self::ToggleProfileFilter,
            "open_claude" => Self::OpenClaude,
            "open_claude_home" => Self::OpenClaudeHome,
            "open_setup" => Self::OpenSetup(None),
            "open_integrations" => Self::OpenIntegrations(None),
            "add_tool" => Self::AddTool,
            "open_capabilities" => Self::OpenCapabilities,
            _ => {
                if let Some(n) = s.strip_prefix("open_integrations:") {
                    return neil_core::integrations::Id::parse(n)
                        .map(|id| Self::OpenIntegrations(Some(id)));
                }
                if let Some(n) = s.strip_prefix("open_setup:") {
                    return neil_core::onboard::state::ALL_STEPS
                        .iter()
                        .find(|st| neil_core::onboard::state::step_name(**st) == n)
                        .map(|st| Self::OpenSetup(Some(*st)));
                }
                if let Some(n) = s.strip_prefix("answer_option:") {
                    return n
                        .parse()
                        .ok()
                        .filter(|n| (1..=9).contains(n))
                        .map(Self::AnswerOption);
                }
                if let Some(p) = s.strip_prefix("switch_profile:") {
                    // The name must be one a profile can have; config validation checks
                    // that it exists, the orchestrator checks again on the switch.
                    return neil_core::config::valid_profile_name(p)
                        .then(|| Self::SwitchProfile(p.into()));
                }
                return s
                    .strip_prefix("open_wizard:")
                    .map(|w| Self::OpenWizard(w.into()));
            }
        })
    }
}

/// Lines one PgUp / PgDn moves the terminal.
pub const TERM_PAGE: i32 = 20;
/// Blocks one `[` / `]` moves the inspector.
pub const INSP_PAGE: i32 = 3;

#[derive(Clone, Debug)]
pub struct Keymap(HashMap<KeyChord, Action>);

fn chord(s: &str) -> KeyChord {
    s.parse().expect("static chord")
}

/// The chord of the integrations hub. Ctrl is held so no plain letter is taken, and a comma
/// is a control code in no terminal or shell (readline, Emacs-style keys, copy / paste and
/// Alt+b/f/d are all other keys); it is the usual "preferences" chord in other apps.
/// Alt is avoided on purpose: Option on a Mac types another character, so the chord would
/// never arrive. `Shift+C` held this place before.
pub const INTEGRATIONS_KEY: &str = "ctrl+,";
/// "What can I do" (`open_capabilities`).
pub const CAPABILITIES_KEY: &str = "ctrl+shift+h";

/// Leaves terminal focus. A `Ctrl+Shift` chord: a terminal sends the same byte for
/// `Ctrl+Shift+T` as for `Ctrl+T`, so applications never need the Shift form (terminal
/// emulators keep `Ctrl+Shift` chords for themselves, like copy / paste).
pub const TERM_LEAVE_KEY: &str = "ctrl+shift+t";

/// The built-in bindings, in one list so a test can see a chord used twice (a map would
/// silently keep the last).
pub fn default_bindings() -> Vec<(&'static str, Action)> {
    use Action::*;
    vec![
        ("ctrl+k", OpenWizard("spawn".into())),
        ("ctrl+o", OpenWizard("spawn".into())),
        ("g", NextNeedsMe),
        ("u", ToggleUnread),
        ("y", AnswerYes),
        ("n", AnswerNo),
        ("enter", AnswerEnter),
        ("i", LineInput),
        ("t", TermFocus),
        (TERM_LEAVE_KEY, TermLeave),
        ("ctrl+shift+m", Compact),
        ("ctrl+shift+a", ToggleArchived),
        ("j", SelectDown),
        ("down", SelectDown),
        ("k", SelectUp),
        ("up", SelectUp),
        ("esc", Cancel),
        ("?", ToggleHelp),
        ("/", Filter),
        ("ctrl+p", Palette),
        ("a", Archive),
        ("x", Terminate),
        ("p", TogglePin),
        ("m", ToggleMute),
        ("z", Snooze),
        ("e", EditNote),
        ("b", NarroTest),
        ("shift+b", NarroShot),
        ("o", OpenPr),
        ("shift+o", OpenClaude),
        ("shift+p", ProfilePicker),
        ("ctrl+shift+p", ToggleProfileFilter),
        ("c", ToggleCollapse),
        ("s", ToggleStable),
        ("w", ToggleWhy),
        ("shift+s", ToggleInfo),
        ("left", FoldTree),
        ("h", FoldTree),
        ("right", UnfoldTree),
        ("l", UnfoldTree),
        ("shift+z", SnoozeCustom),
        ("shift+n", ToggleNotices),
        ("ctrl+t", ToggleTheme),
        ("shift+i", ToggleInbox),
        (INTEGRATIONS_KEY, OpenIntegrations(None)),
        (CAPABILITIES_KEY, OpenCapabilities),
        ("shift+a", ToggleAdvance),
        ("f", FollowUp),
        ("shift+j", MarkDown),
        ("shift+k", MarkUp),
        ("ctrl+z", Undo),
        ("pageup", ScrollTerm(TERM_PAGE)),
        ("pagedown", ScrollTerm(-TERM_PAGE)),
        ("end", TermLive),
        ("ctrl+=", ZoomIn),
        ("ctrl+-", ZoomOut),
        ("ctrl+0", ZoomReset),
        ("ctrl+f", SearchOpen),
        ("ctrl+g", SearchNext),
        ("ctrl+shift+g", SearchPrev),
        ("ctrl+y", CopyTerm),
        ("ctrl+shift+y", CopyMatch),
        ("[", InspScroll(-INSP_PAGE)),
        ("]", InspScroll(INSP_PAGE)),
    ]
}

/// `[[bind]]` entries whose chord takes a built-in binding's place (setup's Keys page): the
/// index of the entry and one line saying what it replaces. A chord that does not parse, an
/// entry that binds the default's own action, or a chord no default uses is no conflict.
pub fn conflicting(binds: &[Bind]) -> Vec<(usize, String)> {
    let mut defaults: Vec<(KeyChord, String, Action)> = default_bindings()
        .into_iter()
        .map(|(k, a)| (chord(k), k.to_string(), a))
        .collect();
    for n in 1..=9u8 {
        defaults.push((
            KeyChord::plain(&n.to_string()),
            n.to_string(),
            Action::AnswerOption(n),
        ));
    }
    defaults.push((KeyChord::plain(" "), "space".into(), Action::ToggleMark));
    binds
        .iter()
        .enumerate()
        .filter_map(|(i, b)| {
            let c: KeyChord = b.key.parse().ok()?;
            let (_, name, a) = defaults.iter().find(|(d, _, _)| *d == c)?;
            if Action::parse(&b.action).as_ref() == Some(a) {
                return None;
            }
            Some((
                i,
                format!(
                    "{} = {} replaces the built-in {} ({})",
                    b.key,
                    b.action,
                    c.label(),
                    action_name(a).unwrap_or(name)
                ),
            ))
        })
        .collect()
}

/// One line per `[[bind]]` that shadows a default binding (see [`conflicting`]).
pub fn conflicts(binds: &[Bind]) -> Vec<String> {
    conflicting(binds).into_iter().map(|(_, s)| s).collect()
}

/// The config name of a bindable action (`palette`, `open_wizard:spawn`), when it has one.
fn action_name(a: &Action) -> Option<&'static str> {
    const NAMES: &[&str] = &[
        "next_needs_me",
        "toggle_unread",
        "answer_yes",
        "answer_no",
        "answer_enter",
        "line_input",
        "compact",
        "refresh_context",
        "toggle_archived",
        "select_up",
        "select_down",
        "cancel",
        "toggle_help",
        "filter",
        "clear_filter",
        "palette",
        "archive",
        "terminate",
        "toggle_pin",
        "toggle_mute",
        "snooze",
        "edit_note",
        "ui_test",
        "screenshot",
        "open_pr",
        "toggle_collapse",
        "toggle_stable_order",
        "explain",
        "session_info",
        "fold_tree",
        "unfold_tree",
        "toggle_mark",
        "snooze_custom",
        "notifications",
        "toggle_theme",
        "inbox",
        "toggle_advance",
        "notify_mute",
        "follow_up",
        "mark_down",
        "mark_up",
        "undo",
        "term_page_up",
        "term_page_down",
        "term_live",
        "copy_match",
        "profile_picker",
        "toggle_profile_filter",
        "open_claude",
        "open_claude_home",
        "open_setup",
        "open_integrations",
        "add_tool",
    ];
    if let Action::OpenWizard(w) = a {
        return (w == "spawn").then_some("open_wizard:spawn");
    }
    NAMES
        .iter()
        .find(|n| Action::parse(n).as_ref() == Some(a))
        .copied()
}

impl Keymap {
    pub fn defaults() -> Self {
        use Action::{AnswerOption, ToggleMark};
        let d = default_bindings();
        let mut m: HashMap<_, _> = d.into_iter().map(|(k, a)| (chord(k), a)).collect();
        for n in 1..=9u8 {
            m.insert(KeyChord::plain(&n.to_string()), AnswerOption(n));
        }
        m.insert(KeyChord::plain(" "), ToggleMark);
        Self(m)
    }

    /// Config entries override defaults; duplicates among config entries are errors.
    pub fn with_config(mut self, binds: &[Bind], wizards: &[Wizard]) -> Result<Self, ConfigError> {
        let mut seen = std::collections::HashSet::new();
        let entries = binds
            .iter()
            .map(|b| (&b.key, Action::parse(&b.action), &b.action))
            .chain(
                wizards
                    .iter()
                    .map(|w| (&w.key, Some(Action::OpenWizard(w.id.clone())), &w.id)),
            );
        for (key, action, name) in entries {
            let c: KeyChord = key.parse()?;
            let a = action.ok_or_else(|| {
                ConfigError::invalid(
                    format!("bind[{key}].action"),
                    format!("unknown action {name:?}"),
                )
            })?;
            if !seen.insert(c.clone()) {
                return Err(ConfigError::invalid(
                    format!("bind[{key}]"),
                    "duplicate chord",
                ));
            }
            self.0.insert(c, a);
        }
        Ok(self)
    }

    /// Display label of the preferred chord bound to `a` (fewest modifiers, then shortest).
    pub fn key_for(&self, a: &Action) -> Option<String> {
        self.0
            .iter()
            .filter(|(_, v)| *v == a)
            .map(|(c, _)| c)
            .min_by_key(|c| {
                let mods = c.ctrl as usize + c.alt as usize + c.shift as usize;
                (mods, c.key.chars().count(), c.key.clone())
            })
            .map(KeyChord::label)
    }

    /// [`resolve_in`](Self::resolve_in), but a chord with the Super / Cmd key held means
    /// nothing here (zoom is handled by the shell on the physical keys before this).
    pub fn resolve_meta(
        &self,
        c: &KeyChord,
        st: &crate::model::UiState,
        repeat: bool,
        meta: bool,
    ) -> Option<Action> {
        if meta {
            return None;
        }
        self.resolve_in(c, st, repeat)
    }

    /// What a key press means in the whole UI state. On top of [`resolve`](Self::resolve):
    /// while the help overlay covers the screen only closing it works, and a key held
    /// down (auto-repeat) only repeats movement — never an answer, a confirm or a command.
    pub fn resolve_in(
        &self,
        c: &KeyChord,
        st: &crate::model::UiState,
        repeat: bool,
    ) -> Option<Action> {
        // Behind the help overlay Tab switches to its "What can I do" tab.
        if st.help
            && matches!(st.mode, Mode::Normal)
            && c.key == "tab"
            && !c.ctrl
            && !c.alt
            && !c.shift
        {
            return (!repeat).then_some(Action::OpenCapabilities);
        }
        let a = self.resolve(c, &st.mode)?;
        let moves = matches!(
            a,
            Action::SelectUp
                | Action::SelectDown
                | Action::ChoiceNext
                | Action::ChoicePrev
                | Action::ScrollTerm(_)
                | Action::InboxMove(_)
                | Action::InspScroll(_)
        );
        // Behind the help overlay only closing it and paging it work (the page keys are the
        // inspector / terminal page keys); every other key is search text for the shell.
        let covered = st.help && matches!(st.mode, Mode::Normal);
        if covered {
            return match a {
                Action::Cancel | Action::ToggleHelp if !repeat => Some(a),
                Action::InspScroll(_) | Action::ScrollTerm(_) => Some(a),
                _ => None,
            };
        }
        if repeat && !moves {
            return None;
        }
        Some(a)
    }

    /// In the text modes only enter+esc (and list movement) resolve; all else is text.
    /// A confirm question takes `y` / Enter and `n` / Esc, nothing else.
    pub fn resolve(&self, c: &KeyChord, mode: &Mode) -> Option<Action> {
        let list = matches!(
            mode,
            Mode::Wizard | Mode::Palette | Mode::Snooze { .. } | Mode::Notices
        );
        match mode {
            Mode::Normal => self.0.get(c).cloned(),
            // Terminal focus: everything is the terminal's but the leave key.
            Mode::Terminal { .. } => self
                .0
                .get(c)
                .filter(|a| matches!(a, Action::TermLeave))
                .cloned(),
            // The inbox is a list over the selected session's card: the answer keys of the
            // card, movement, close. Nothing else of the keymap works behind it.
            Mode::Inbox => match self.0.get(c)? {
                a @ (Action::AnswerYes
                | Action::AnswerNo
                | Action::AnswerEnter
                | Action::AnswerOption(_)) => Some(a.clone()),
                Action::SelectDown | Action::NextNeedsMe => Some(Action::InboxMove(1)),
                Action::SelectUp => Some(Action::InboxMove(-1)),
                Action::ToggleInbox | Action::Cancel => Some(Action::Cancel),
                // Skip / snooze / copy never answer: they move on, or only read.
                Action::ToggleStable => Some(Action::InboxSkip),
                Action::Snooze => Some(Action::InboxSnooze),
                Action::CopyTerm => Some(Action::CopyQuestion),
                _ => None,
            },
            Mode::Confirm(q) => match (c.key.as_str(), c.ctrl || c.alt) {
                ("enter" | "y", false) => Some(Action::Submit),
                ("t", false) if q.kind == crate::model::ConfirmKind::Unarchive => {
                    Some(Action::SubmitAlt)
                }
                ("esc", _) | ("n", false) => Some(Action::Cancel),
                _ => None,
            },
            _ => match (c.key.as_str(), c.ctrl || c.alt) {
                // The anu compose box is multi-line: Shift+Enter breaks the line, Enter
                // asks for the preview. In the preview only a plain Enter posts.
                ("enter", false) if c.shift && matches!(mode, Mode::AnuCompose { .. }) => {
                    Some(Action::AnuNewline)
                }
                ("enter", false) if c.shift && matches!(mode, Mode::AnuPreview { .. }) => None,
                ("enter", false) if c.shift && matches!(mode, Mode::Wizard) => {
                    Some(Action::WizardNewline)
                }
                ("enter", true) if c.ctrl && !c.alt && matches!(mode, Mode::Wizard) => {
                    Some(Action::WizardStart)
                }
                ("p", true) if c.alt && !c.ctrl && matches!(mode, Mode::Wizard) => {
                    Some(Action::WizardProfile)
                }
                ("right", false) if matches!(mode, Mode::Wizard) => Some(Action::WizardDescend),
                ("enter", false) => Some(Action::Submit),
                ("esc", _) => Some(Action::Cancel),
                // Search: next / previous match on chords only; every plain key is text.
                // Whitelist: a custom [[bind]] on the chord can never smuggle an answer in.
                _ if matches!(mode, Mode::Search) && c.ctrl && !c.alt && c.key == "g" => self
                    .0
                    .get(c)
                    .filter(|a| matches!(a, Action::SearchNext | Action::SearchPrev))
                    .cloned(),
                // Same whitelist for copying the matched line (read-only).
                _ if matches!(mode, Mode::Search) && c.ctrl && !c.alt && c.key == "y" => self
                    .0
                    .get(c)
                    .filter(|a| matches!(a, Action::CopyMatch))
                    .cloned(),
                ("down" | "tab", false) if list => Some(Action::ChoiceNext),
                ("up", false) if list => Some(Action::ChoicePrev),
                // The trace is a list, not a text field: letters move too.
                ("j", false) if matches!(mode, Mode::Notices) => Some(Action::ChoiceNext),
                ("k", false) if matches!(mode, Mode::Notices) => Some(Action::ChoicePrev),
                _ if matches!(mode, Mode::Notices)
                    && self.0.get(c) == Some(&Action::ToggleNotices) =>
                {
                    Some(Action::Cancel)
                }
                // The palette key closes the palette again.
                _ if matches!(mode, Mode::Palette) && self.0.get(c) == Some(&Action::Palette) => {
                    Some(Action::Cancel)
                }
                _ => None,
            },
        }
    }
}
