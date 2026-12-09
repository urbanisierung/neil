//! The old chords of the stage layout (stage-spec §9.7; PLAN task 9.4). A chord of the
//! classic layout that is free in Stage does the new act, and the notice names the new key
//! the first [`HINTS`] times for each chord. One table says each mapping ([`OLD_CHORDS`]).
//!
//! Readings (the choices that keep the invariants):
//! - **Not rows of the registry.** The old chords are no binding of [`super::keys`]: the
//!   class rules, "one chord one action per scope" and the golden listing do not see them.
//!   The reducer asks this table only for a chord that the scope leaves free ([`free_in`]).
//! - **Where a chord is free.** Normal, an object, a visit and a lens. A locked pane keeps
//!   its rule (T5): only chords act there, never a text key. Terminal focus sends every
//!   chord that is not reserved to the PTY (§12.2), and a field, a confirm, the menu and a
//!   `.` list have their own keys. None of them takes an old chord.
//! - **`` ` `` and the `Shift` letters are text keys.** They act like any free key: `` ` ``
//!   does `Esc`'s back, `Shift+U` opens the Workflows lens (`Alt+O`, the Scheduled group; D3)
//!   and `Shift+N` `Shift+W` open the menu. Presetting the find
//!   field with the name needs `stage/menu.rs`, which this task does not change, so the
//!   name is written in the notice ("then “updates”") and the panel opens empty.
//! - **The count is in memory** (`StageVm::old_hints`, per chord). `ui-stage.toml` is not
//!   changed, so a restart shows the first three again. Keeping it across restarts would
//!   add a line to the stage prefs file (`prefs.rs`).
//! - **§12.1 says `Ctrl+1`–`6` are "hint only".** §9.7 says they do the new act and show the
//!   notice. This table follows §9.7 (the table with the "Now" column), as the task says.
use super::keys::{Scope, StageAction, act};
use crate::keymap::KeyChord;

/// The notice names the new key this many times for each old chord (§9.7).
pub const HINTS: u8 = 3;

/// One old chord: its registry text, the new act and the words of the new key.
pub struct OldKey {
    /// The chord as the registry writes it (`ctrl+1`).
    pub chord: &'static str,
    pub action: &'static StageAction,
    /// The new key, as the notice writes it after "is now".
    pub now: &'static str,
}

/// §9.7, the "Old key | It was | Now" table: the old chords that are free in Stage.
pub const OLD_CHORDS: &[OldKey] = &[
    OldKey {
        chord: "ctrl+1",
        action: &act::LENS_SESSIONS,
        now: "`Alt+S`",
    },
    OldKey {
        chord: "ctrl+2",
        action: &act::LENS_PRS,
        now: "`Alt+R`",
    },
    OldKey {
        chord: "ctrl+3",
        action: &act::LENS_FEED,
        now: "`Alt+F`",
    },
    OldKey {
        chord: "ctrl+4",
        action: &act::LENS_LEDGER,
        now: "`Alt+L`",
    },
    OldKey {
        chord: "ctrl+5",
        action: &act::LENS_DIARY,
        now: "`Alt+D`",
    },
    OldKey {
        chord: "ctrl+6",
        action: &act::SETTINGS,
        now: "`Ctrl+,`",
    },
    OldKey {
        chord: "shift+i",
        action: &act::LENS_QUEUE,
        now: "`Alt+G`",
    },
    OldKey {
        chord: "shift+u",
        action: &act::LENS_WORKFLOWS,
        now: "`Alt+O`, Scheduled (routine runs)",
    },
    OldKey {
        chord: "shift+n",
        action: &act::MENU,
        now: "`,` then “notices”",
    },
    OldKey {
        chord: "shift+w",
        action: &act::MENU,
        now: "`,` then “artifacts”",
    },
    OldKey {
        chord: "`",
        action: &act::BACK,
        now: "`Esc`",
    },
];

/// Whether an old chord is free in `scope`, so it may do its new act (see the module note).
pub fn free_in(scope: Scope, chord: &KeyChord) -> bool {
    match scope {
        Scope::Normal | Scope::Object(_) | Scope::Visit(_) | Scope::Lens { .. } => true,
        Scope::Locked => !super::keys::is_text_key(chord),
        _ => false,
    }
}

/// The old chord entry of `chord`, if it is one.
pub fn of(chord: &KeyChord) -> Option<&'static OldKey> {
    OLD_CHORDS
        .iter()
        .find(|o| o.chord.parse::<KeyChord>().is_ok_and(|c| c == *chord))
}
