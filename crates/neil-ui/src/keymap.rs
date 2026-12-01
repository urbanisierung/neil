use crate::model::Mode;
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

    /// In `LineInput`/`Wizard` only enter+esc resolve; all else is text.
    pub fn resolve(&self, c: &KeyChord, mode: &Mode) -> Option<Action> {
        match mode {
            Mode::Normal => self.0.get(c).cloned(),
            _ => match (c.key.as_str(), c.ctrl || c.alt) {
                ("enter", false) => Some(Action::Submit),
                ("esc", _) => Some(Action::Cancel),
                _ => None,
            },
        }
    }
}
