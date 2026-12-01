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
    NextNeedsMe,
    ToggleUnread,
    AnswerYes,
    AnswerNo,
    AnswerEnter,
    LineInput,
    Compact,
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
    /// Pointer pick of the palette hit at this index of the current hits (not bindable).
    PickHit(usize),
    /// One wizard step back (Backspace on an empty wizard input; not bindable).
    WizardBack,
    /// Move the selection by this many rows (fleet "more" markers; not bindable).
    SelectBy(i32),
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
    /// Scroll the terminal back (positive) or forward by this many lines.
    ScrollTerm(i32),
    /// Back to the live tail of the terminal.
    TermLive,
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
            "compact" => Self::Compact,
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
            "open_pr" => Self::OpenPr,
            "toggle_collapse" => Self::ToggleCollapse,
            "toggle_stable_order" => Self::ToggleStable,
            "explain" => Self::ToggleWhy,
            "fold_tree" => Self::FoldTree,
            "unfold_tree" => Self::UnfoldTree,
            "toggle_mark" => Self::ToggleMark,
            "snooze_custom" => Self::SnoozeCustom,
            "notifications" => Self::ToggleNotices,
            "toggle_theme" => Self::ToggleTheme,
            "term_page_up" => Self::ScrollTerm(TERM_PAGE),
            "term_page_down" => Self::ScrollTerm(-TERM_PAGE),
            "term_live" => Self::TermLive,
            _ => {
                if let Some(n) = s.strip_prefix("answer_option:") {
                    return n
                        .parse()
                        .ok()
                        .filter(|n| (1..=9).contains(n))
                        .map(Self::AnswerOption);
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

#[derive(Clone, Debug)]
pub struct Keymap(HashMap<KeyChord, Action>);

fn chord(s: &str) -> KeyChord {
    s.parse().expect("static chord")
}

impl Keymap {
    pub fn defaults() -> Self {
        use Action::*;
        let d = [
            ("ctrl+k", OpenWizard("spawn".into())),
            ("ctrl+o", OpenWizard("spawn".into())),
            ("g", NextNeedsMe),
            ("u", ToggleUnread),
            ("y", AnswerYes),
            ("n", AnswerNo),
            ("enter", AnswerEnter),
            ("i", LineInput),
            ("ctrl+shift+c", Compact),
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
            ("o", OpenPr),
            ("c", ToggleCollapse),
            ("s", ToggleStable),
            ("w", ToggleWhy),
            ("left", FoldTree),
            ("h", FoldTree),
            ("right", UnfoldTree),
            ("l", UnfoldTree),
            ("shift+z", SnoozeCustom),
            ("shift+n", ToggleNotices),
            ("ctrl+t", ToggleTheme),
            ("pageup", ScrollTerm(TERM_PAGE)),
            ("pagedown", ScrollTerm(-TERM_PAGE)),
            ("end", TermLive),
        ];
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

    /// What a key press means in the whole UI state. On top of [`resolve`](Self::resolve):
    /// while the help overlay covers the screen only closing it works, and a key held
    /// down (auto-repeat) only repeats movement — never an answer, a confirm or a command.
    pub fn resolve_in(
        &self,
        c: &KeyChord,
        st: &crate::model::UiState,
        repeat: bool,
    ) -> Option<Action> {
        let a = self.resolve(c, &st.mode)?;
        let moves = matches!(
            a,
            Action::SelectUp
                | Action::SelectDown
                | Action::ChoiceNext
                | Action::ChoicePrev
                | Action::ScrollTerm(_)
        );
        if repeat && !moves {
            return None;
        }
        let covered = st.help && matches!(st.mode, Mode::Normal);
        if covered && !matches!(a, Action::Cancel | Action::ToggleHelp) {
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
            Mode::Confirm(_) => match (c.key.as_str(), c.ctrl || c.alt) {
                ("enter" | "y", false) => Some(Action::Submit),
                ("esc", _) | ("n", false) => Some(Action::Cancel),
                _ => None,
            },
            _ => match (c.key.as_str(), c.ctrl || c.alt) {
                ("enter", false) => Some(Action::Submit),
                ("esc", _) => Some(Action::Cancel),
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
