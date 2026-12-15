//! Safe mode on the stage (stage-spec §17 row 8; PLAN task 15.5): the config did not load,
//! and the stage shows it as a `NEIL` pane (banner, every problem, the keys) in its own
//! frame, not as the classic modal panel.
//!
//! No second copy of the logic: the rows, the banner and the hints are
//! [`crate::view::safe_mode_view`], the same view-model the classic panel draws. This
//! module adds what the stage frame needs: the mode word, the action row, and the rule
//! that no answer key is on (nothing here is a question to answer).
//!
//! Keys: the panel's own keys (`f` `e` `r` `b` `1`–`9` `Enter` `Esc`) keep working as the
//! window handles them while the panel is open; the one registry key of a Neil item, `o`
//! open the fix (§12.1, `NEIL_ITEM`), does the same as `f`. Its chip resolves in the
//! `NeilItem` scope (registry test 9).
//!
//! Pure and feature-free: built when the safe-mode state or the open flag changes, never
//! per frame.
use crate::{
    KeyChord,
    model::UiState,
    stage::{
        keys::{ObjectKind, Scope},
        pane::{self, Chip},
    },
    view::{self, SafeModeView},
};

/// The head word of the pane (§2, §17 row 8).
pub const MODE: &str = "NEIL";

/// The key of the one registry chip: `o` open the fix.
pub const FIX_KEY: &str = "o";

/// The safe-mode pane.
#[derive(Clone, Debug, PartialEq)]
pub struct SafePaneVm {
    /// The head word: `NEIL`.
    pub mode: &'static str,
    /// Banner, rows, the confirm and the key hints of the classic panel.
    pub view: SafeModeView,
    /// The action row: chips that resolve to registry bindings.
    pub chips: Vec<Chip>,
    /// A line of what still works and what is off (as the classic panel says it).
    pub note: &'static str,
    /// The cloud/data-dir note of the config status, when there is one.
    pub data_note: Option<String>,
    /// Answer keys are never on in safe mode: no question waits here.
    pub answer_keys_off: bool,
}

/// What the classic panel says under its banner.
pub const NOTE: &str = "Existing sessions can still be viewed, answered and stopped. New sessions, workflows, bridges, the web page and plugins are off. The file is watched: fix it and Neil notices.";

/// The pane while safe mode is on and the panel is `open` (`Esc` closes it). `None`: the
/// stage shows its usual screen.
pub fn safe_pane(st: &UiState, open: bool, data_note: Option<String>) -> Option<SafePaneVm> {
    let sm = st.safe_mode.as_ref().filter(|_| open)?;
    let chips = FIX_KEY
        .parse::<KeyChord>()
        .ok()
        .and_then(|c| pane::chip_of(Scope::Object(ObjectKind::NeilItem), &c))
        .into_iter()
        .collect();
    Some(SafePaneVm {
        mode: MODE,
        view: view::safe_mode_view(sm),
        chips,
        note: NOTE,
        data_note,
        answer_keys_off: true,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::model::SafeMode;
    use neil_core::{ConfigError, Located};

    fn problem(line: usize, msg: &str) -> Located {
        Located {
            file: Some("/home/u/.config/neil/neil.toml".into()),
            line: Some(line),
            col: Some(1),
            err: ConfigError::invalid("global.default_environment", msg),
        }
    }

    fn state(n: usize) -> UiState {
        UiState {
            safe_mode: Some(SafeMode::new(
                (1..=n).map(|i| problem(i, "unknown environment")).collect(),
            )),
            ..Default::default()
        }
    }

    #[test]
    fn safe_mode_is_a_neil_pane_with_every_problem() {
        let st = state(3);
        let vm = safe_pane(&st, true, None).expect("pane");
        assert_eq!(vm.mode, "NEIL");
        assert_eq!(
            vm.view,
            view::safe_mode_view(st.safe_mode.as_ref().unwrap())
        );
        assert!(vm.view.banner.starts_with("Safe mode"));
        assert_eq!(vm.view.rows.len(), 3);
        assert!(vm.view.hints.iter().any(|h| h.keys == "f"));
    }

    #[test]
    fn safe_mode_has_no_answer_keys_and_chips_resolve() {
        let vm = safe_pane(&state(1), true, None).expect("pane");
        assert!(vm.answer_keys_off);
        let names: Vec<&str> = vm.chips.iter().map(|c| c.action).collect();
        assert_eq!(names, ["open_fix"]);
        for c in &vm.chips {
            let a = Scope::Object(ObjectKind::NeilItem).resolve(&c.chords[0]);
            assert_eq!(a.map(|a| a.name), Some(c.action));
        }
        for bad in ["y", "n", "1", "enter"] {
            let c: KeyChord = bad.parse().unwrap();
            assert!(!vm.chips.iter().any(|x| x.chords.contains(&c)), "{bad}");
        }
    }

    #[test]
    fn closed_or_healthy_gives_no_pane() {
        assert!(safe_pane(&state(1), false, None).is_none());
        assert!(safe_pane(&UiState::default(), true, None).is_none());
    }
}
