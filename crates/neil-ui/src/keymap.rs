use crate::{
    model::Mode,
    registry::{Scope, ViewId, scope_of},
};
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
            // `shift+space` stays a chord of its own (Space types no other symbol).
            if !c.is_alphanumeric() && c != ' ' {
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
            "tab" => "Tab".into(),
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
                "space" if c.key.is_empty() => c.key = " ".into(),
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
    /// Cloud hand-off (roadmap-next 4.2): open the local terminal of the selected cloud
    /// session with the command it asks for pre-filled. Never run: the user presses Enter.
    LocalRun,
    /// Hide the selected cloud session's request to run something locally.
    LocalSkip,
    /// Preview the local terminal's output as the result: the exact text that may leave.
    LocalResult,
    /// Copy the previewed result and open the session on claude.ai (route R3).
    LocalReturn,
    /// Close the result preview without sending anything.
    LocalPreviewClose,
    /// Close the local terminal (stops its shell).
    LocalClose,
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
    /// Open a plain shell for the selected session (a tab beside the agent's terminal).
    ShellNew,
    /// Close the selected shell tab.
    ShellClose,
    /// Select terminal tab `n`: 1 = the agent, 2.. = the shells in tab order.
    ShellTab(u8),
    /// Show the selected session's shell command history.
    ShellHistory,
    /// A click in the history view (pointer only).
    ShellHistoryAct(crate::shells::HistoryAct),
    Compact,
    /// Send the Claude slash command `name` of the selected live session (palette; not
    /// bindable).
    Slash(String),
    /// Send this whole line, as typed after `/` in the palette (not bindable).
    SlashLine(String),
    /// Open the palette with `/` typed: the Claude commands of the selected session.
    SlashPicker,
    /// Send `/context` so the info panel breakdown fills in.
    RefreshContext,
    ToggleArchived,
    /// Rail head (round 3 §3.2): show all sessions, local only, cloud only (cycles).
    CycleWhere,
    /// Sidebar: group the collapsed sessions by repo or by status (no default key).
    CycleGroupBy,
    SelectUp,
    SelectDown,
    Cancel,
    /// Enter inside `LineInput` / `Wizard`.
    Submit,
    ToggleHelp,
    /// Pointer selection of a fleet row (not bindable).
    Select(SessionId),
    /// Pointer selection of a rail line that is not a session: section head, more line,
    /// ready line, quiet fold, group head (round 3; not bindable).
    RailStop(crate::rail::Stop),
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
    /// `shift+t`: assign the selected session a topic (`area / topic`).
    AssignTopic,
    /// `shift+l`: capture a learning from the selected session.
    AddLearning,
    /// `shift+m`: the memory overlay of the selected session's repo.
    OpenMemory,
    /// The charts overlay (palette).
    OpenCharts,
    /// "Organize sessions": grouping suggestions to accept or dismiss (palette).
    OpenOrganize,
    /// "Post to Slack thread": a root message and its first thread reply (palette).
    OpenSlackThread,
    /// Pick option `n` (1–9) of a numbered prompt.
    AnswerOption(u8),
    /// Open the session's pull request in the browser.
    OpenPr,
    /// Fold / unfold the selected session's group.
    ToggleCollapse,
    /// Fold / unfold a group by key (pointer; not bindable).
    ToggleGroup(String),
    /// New user group from the marked sessions (or the selected one), asking its title.
    GroupNew,
    /// Rename the user group of the selected session.
    GroupRename,
    /// Delete the user group of the selected session (its sessions stay).
    GroupDelete,
    /// "Move to group…" for the marked sessions (or the selected one).
    GroupMoveTo,
    /// Move the selected session (or a folded group) one place up / down in its group.
    MoveUp,
    MoveDown,
    /// Rail drag with the pointer (not bindable): press on a session row, move over a
    /// target, drop, cancel.
    DragArm(SessionId),
    DragArmGroup(String),
    DragOver(crate::model::DropTarget),
    DragDrop,
    DragCancel,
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
    /// Open / close the Updates drawer (workflow results, subscription events).
    ToggleUpdates,
    /// Open / close the Artifacts drawer (claude.ai artifacts of your sessions).
    ToggleArtifacts,
    /// Open this loaded artifact in the profile's browser (drawer, inspector; not bindable).
    OpenArtifact(String),
    /// Light / dark theme.
    ToggleTheme,
    /// Inbox overlay: what needs you, longest waiting first (`inbox.rs`).
    ToggleInbox,
    /// Move the inbox highlight (= the selection) by this many rows (not bindable).
    InboxMove(i32),
    /// After an answer, go on to the next session that needs you.
    ToggleAdvance,
    /// Show or hide the performance overlay (frame time, RSS, wakeups).
    TogglePerf,
    /// Mute / unmute native notifications until restart (config stays as it is).
    ToggleNotifyMute,
    /// Ended session: spawn wizard prefilled with its repository (`next_steps.rs`).
    FollowUp,
    /// Open this tracked pull request of the selected session (pointer; not bindable).
    OpenPrNum(String, u64),
    /// Open the dialog on the feedback draft with this id (needs-me row).
    OpenFeedbackDraft(String),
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
    /// Pick files to attach to the selected session's next message (`attach.rs`).
    AttachFiles,
    /// Attach the image on the clipboard to the selected session's next message.
    AttachClipboard,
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
    /// Open this claude.ai page (a routine, or a session Neil has no row for).
    OpenLink(crate::ClaudeLink),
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
    /// "Send feedback to Neil…": the dialog that prepares a GitHub issue (palette, no chord).
    SendFeedback,
    /// The "Try cloud discovery" guide (`open_cloud_guide`).
    OpenCloudGuide,
    /// The new-session wizard with this text waiting in its task step (the guide's test prompt).
    SpawnWithPrompt(String),
    /// Copy docs/AGENTS-CONFIG.md (how an agent edits Neil's config) to the clipboard
    /// (`copy_agent_config_guide`).
    CopyAgentGuide,
    /// The `?` overlay on its "Keys" tab (the other tab of the "What can I do" overlay).
    OpenHelp,
    /// "Configure with Claude" for one capability (its id) or globally (`None`). Palette /
    /// overlay only; not bindable.
    ConfigureWithClaude(Option<&'static str>),
    /// "Configure with agent": a local session in the config dir with the agent guide loaded
    /// (palette only; not bindable).
    ConfigureWithAgent,
    /// Show where a capability is documented (a path from the repository root; overlay only).
    OpenDocs(&'static str),
    /// Safe mode: ask about quick fix `n` (1-9; the row's number key, not bindable).
    QuickFix(u8),
    /// Safe mode: apply the fix that was asked about.
    ConfirmFix,
    /// Show this view (`view.go:<name>`; `ctrl+1..6`, `ctrl+,` for Settings). Works in
    /// every mode, terminal focus included.
    GoView(crate::registry::ViewId),
    /// A search hit of the palette: show the view with its list filtered to the hit's key.
    /// Navigation only; never starts, stops or sends anything (overlay only).
    OpenHit(crate::registry::ViewId, String),
    /// Next / previous view in tab order (`tab` / `shift+tab`, Normal mode only).
    ViewNext,
    ViewPrev,
    /// Back to the view shown before this one (`` ` ``).
    ViewBack,
    /// Cycle the list mode of the current view (`v`; Sessions has one mode).
    ListMode,
    /// Reload the current view's data (`r`).
    Refresh,
    /// View-local actions (hub plan 3, D15): each view owns its `Act` enum and `SPECS`.
    Prs(crate::views::prs::Act),
    Feed(crate::views::feed::Act),
    Ledger(crate::views::ledger::Act),
    Diary(crate::views::diary::Act),
    Settings(crate::views::settings::Act),
}

impl Action {
    pub fn parse(s: &str) -> Option<Self> {
        if let Some(a) = crate::registry::parse(s) {
            return Some(a);
        }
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
        if let Some(n) = s.strip_prefix("shell_tab:") {
            return n
                .parse()
                .ok()
                .filter(|n| (1..=SHELL_TABS).contains(n))
                .map(Self::ShellTab);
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
            return neil_core::config::valid_profile_name(p).then(|| Self::SwitchProfile(p.into()));
        }
        s.strip_prefix("open_wizard:")
            .map(|w| Self::OpenWizard(w.into()))
    }
}

/// Terminal tabs with a default chord (`alt+1` the agent, `alt+2`.. the shells).
pub const SHELL_TABS: u8 = 5;

/// Lines one PgUp / PgDn moves the terminal.
pub const TERM_PAGE: i32 = 20;
/// Blocks one `[` / `]` moves the inspector.
pub const INSP_PAGE: i32 = 3;

#[derive(Clone, Debug)]
pub struct Keymap {
    global: HashMap<KeyChord, Action>,
    views: HashMap<(ViewId, KeyChord), Action>,
}

fn chord(s: &str) -> KeyChord {
    s.parse().expect("static chord")
}

/// The chord of the Settings view (plan 3 §3.1; it opened the integrations hub before the
/// views, and Settings → Integrations reaches the hub now). Ctrl is held so no plain letter
/// is taken, and a comma is a control code in no terminal or shell (readline, Emacs-style
/// keys, copy / paste and Alt+b/f/d are all other keys); it is the usual "preferences" chord
/// in other apps. Alt is avoided on purpose: Option on a Mac types another character, so the
/// chord would never arrive.
pub const SETTINGS_KEY: &str = "ctrl+,";
/// "What can I do" (`open_capabilities`).
pub const CAPABILITIES_KEY: &str = "ctrl+shift+h";

/// Leaves terminal focus. A `Ctrl+Shift` chord: a terminal sends the same byte for
/// `Ctrl+Shift+T` as for `Ctrl+T`, so applications never need the Shift form (terminal
/// emulators keep `Ctrl+Shift` chords for themselves, like copy / paste).
pub const TERM_LEAVE_KEY: &str = "ctrl+shift+t";

/// The built-in bindings, in one list so a test can see a chord used twice (a map would
/// silently keep the last).
pub fn default_bindings() -> Vec<(&'static str, Action)> {
    crate::registry::default_bindings()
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
    for n in 1..=SHELL_TABS {
        let k = format!("alt+{n}");
        defaults.push((chord(&k), k, Action::ShellTab(n)));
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
    crate::registry::name_of(a)
}

impl Keymap {
    pub fn defaults() -> Self {
        use Action::{AnswerOption, ToggleMark};
        let mut m = Self {
            global: HashMap::new(),
            views: HashMap::new(),
        };
        for (k, a) in default_bindings() {
            m.insert_default(chord(k), a);
        }
        for n in 1..=9u8 {
            m.insert_default(KeyChord::plain(&n.to_string()), AnswerOption(n));
        }
        for n in 1..=SHELL_TABS {
            m.insert_default(chord(&format!("alt+{n}")), Action::ShellTab(n));
        }
        m.insert_default(KeyChord::plain(" "), ToggleMark);
        // Sessions marked with shift+space before it was a chord of its own.
        m.insert_default(chord("shift+space"), ToggleMark);
        m
    }

    /// A built-in chord, in the scope of its action. Views may share a chord (each view's
    /// own keys), so nothing else is replaced.
    fn insert_default(&mut self, c: KeyChord, a: Action) {
        match scope_of(&a) {
            Scope::Global => {
                self.global.insert(c, a);
            }
            Scope::View(v) => {
                self.views.insert((v, c), a);
            }
        }
    }

    /// Bind a chord in the scope of its action, replacing whatever the chord meant in any
    /// scope (a config bind wins over every built-in meaning of its chord).
    fn insert(&mut self, c: KeyChord, a: Action) {
        self.global.remove(&c);
        self.views.retain(|(_, k), _| *k != c);
        match scope_of(&a) {
            Scope::Global => {
                self.global.insert(c, a);
            }
            Scope::View(v) => {
                self.views.insert((v, c), a);
            }
        }
    }

    /// What a chord means in a view: the view's own chords first, then the global ones.
    fn get(&self, c: &KeyChord, view: ViewId) -> Option<&Action> {
        self.views
            .get(&(view, c.clone()))
            .or_else(|| self.global.get(c))
    }

    /// Config entries override defaults; duplicates among config entries are errors.
    pub fn with_config(mut self, binds: &[Bind], wizards: &[Wizard]) -> Result<Self, ConfigError> {
        let mut seen = std::collections::HashSet::new();
        let entries = binds
            .iter()
            .map(|b| {
                (
                    &b.key,
                    Action::parse(&b.action),
                    &b.action,
                    b.view.as_deref(),
                )
            })
            .chain(
                wizards
                    .iter()
                    .map(|w| (&w.key, Some(Action::OpenWizard(w.id.clone())), &w.id, None)),
            );
        for (key, action, name, view) in entries {
            let c: KeyChord = key.parse()?;
            let a = action.ok_or_else(|| {
                ConfigError::invalid(
                    format!("bind[{key}].action"),
                    format!("unknown action {name:?}"),
                )
            })?;
            if !seen.insert((c.clone(), view.map(str::to_string))) {
                return Err(ConfigError::invalid(
                    format!("bind[{key}]"),
                    "duplicate chord",
                ));
            }
            match view {
                None => self.insert(c, a),
                // Only in that view: its own meaning of the chord is replaced, every other
                // view keeps its own. A global chord cannot be shadowed by one view.
                Some(v) => {
                    let v = ViewId::parse(v).ok_or_else(|| {
                        ConfigError::invalid(
                            format!("bind[{key}].view"),
                            format!(
                                "unknown view {v:?} (one of {})",
                                neil_core::config::VIEWS.join(", ")
                            ),
                        )
                    })?;
                    if let Some(g) = self.global.get(&c) {
                        return Err(ConfigError::invalid(
                            format!("bind[{key}].view"),
                            format!(
                                "{key} is a global chord ({}); a view cannot shadow it",
                                action_name(g).unwrap_or("built-in")
                            ),
                        ));
                    }
                    self.views.insert((v, c), a);
                }
            }
        }
        Ok(self)
    }

    /// Display label of the preferred chord bound to `a` (fewest modifiers, then shortest).
    pub fn key_for(&self, a: &Action) -> Option<String> {
        self.global
            .iter()
            .chain(self.views.iter().map(|((_, c), v)| (c, v)))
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
        let a = self.resolve_for(c, &st.mode, st.view)?;
        // The go-to-view chords work behind every overlay.
        if matches!(a, Action::GoView(_)) {
            return (!repeat).then_some(a);
        }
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
        self.resolve_for(c, mode, ViewId::Sessions)
    }

    /// [`resolve`](Self::resolve) in a view: its chords first, then the global ones.
    pub fn resolve_for(&self, c: &KeyChord, mode: &Mode, view: ViewId) -> Option<Action> {
        // Go to a view: in every mode (terminal focus, text fields, overlays). Only chords
        // with Ctrl or Alt held, so typing never switches.
        if let Some(a @ Action::GoView(_)) = self.global.get(c)
            && (c.ctrl || c.alt)
        {
            return Some(a.clone());
        }
        let list = matches!(
            mode,
            Mode::Wizard
                | Mode::Palette
                | Mode::Snooze { .. }
                | Mode::Notices
                | Mode::MoveTo { .. }
        );
        match mode {
            Mode::Normal => self.get(c, view).cloned(),
            // Terminal focus: everything is the terminal's but the leave key.
            Mode::Terminal { .. } => self
                .get(c, view)
                .filter(|a| matches!(a, Action::TermLeave))
                .cloned(),
            // The inbox is a list over the selected session's card: the answer keys of the
            // card, movement, close. Nothing else of the keymap works behind it.
            Mode::Inbox => match self.get(c, view)? {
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
                    .get(c, view)
                    .filter(|a| matches!(a, Action::SearchNext | Action::SearchPrev))
                    .cloned(),
                // Same whitelist for copying the matched line (read-only).
                _ if matches!(mode, Mode::Search) && c.ctrl && !c.alt && c.key == "y" => self
                    .get(c, view)
                    .filter(|a| matches!(a, Action::CopyMatch))
                    .cloned(),
                ("down" | "tab", false) if list => Some(Action::ChoiceNext),
                ("up", false) if list => Some(Action::ChoicePrev),
                // The trace is a list, not a text field: letters move too.
                ("j", false) if matches!(mode, Mode::Notices | Mode::MoveTo { .. }) => {
                    Some(Action::ChoiceNext)
                }
                ("k", false) if matches!(mode, Mode::Notices | Mode::MoveTo { .. }) => {
                    Some(Action::ChoicePrev)
                }
                _ if matches!(mode, Mode::Notices)
                    && self.get(c, view) == Some(&Action::ToggleNotices) =>
                {
                    Some(Action::Cancel)
                }
                // The palette key closes the palette again.
                _ if matches!(mode, Mode::Palette)
                    && self.get(c, view) == Some(&Action::Palette) =>
                {
                    Some(Action::Cancel)
                }
                _ => None,
            },
        }
    }
}
