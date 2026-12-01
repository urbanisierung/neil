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
    /// Pointer pick of a wizard choice (not bindable).
    PickChoice(String),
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
            _ => {
                return s
                    .strip_prefix("open_wizard:")
                    .map(|w| Self::OpenWizard(w.into()));
            }
        })
    }
}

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
        ];
        Self(d.into_iter().map(|(k, a)| (chord(k), a)).collect())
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

    /// In `LineInput`/`Wizard` only enter+esc resolve; all else is text.
    pub fn resolve(&self, c: &KeyChord, mode: &Mode) -> Option<Action> {
        match mode {
            Mode::Normal => self.0.get(c).cloned(),
            _ => match (c.key.as_str(), c.ctrl || c.alt) {
                ("enter", false) => Some(Action::Submit),
                ("esc", _) => Some(Action::Cancel),
                ("down" | "tab", false) if matches!(mode, Mode::Wizard) => Some(Action::ChoiceNext),
                ("up", false) if matches!(mode, Mode::Wizard) => Some(Action::ChoicePrev),
                _ => None,
            },
        }
    }
}
