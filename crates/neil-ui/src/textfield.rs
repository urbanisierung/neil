//! One key entry point for every text field of the window (the new-session form, palette,
//! line input, note / diary / snooze / narro / anu prompts, fleet filter, terminal search, help
//! search). The field is a [`LineEdit`]; [`edit_key`] finds the focused one for the current
//! mode, feeds it the key and applies the mode's side effects (highlight reset, board
//! re-filter, search restart). The shell calls it *before* the keymap, so an editing chord
//! (arrows, home / end, ctrl+a/c/x/v/z/y/w/u/k, word moves, shift+insert …) never reaches a
//! global shortcut while a field is open.
//!
//! The wrap width of a field comes from the window width ([`cols`]); [`sync`] applies it (and
//! each field's limits) after every reduce and every resize.

use crate::actions::ANU_MAX_TEXT;
use crate::keymap::{Action, KeyChord};
use crate::lineedit::{LineEdit, Outcome};
use crate::model::{Mode, UiState};
use neil_core::config::Config;

/// Visible rows of a multi-line field (the new-session prompt, the anu compose box).
pub const PROMPT_ROWS: usize = 8;

/// What the shell does after [`edit_key`].
#[derive(Debug, Clone, PartialEq)]
pub enum EditResult {
    /// Not an editing key (or no field is open): carry on with the keymap.
    Pass,
    /// The field took the key.
    Handled,
    /// The field wants this action run (`Submit`, `Cancel`, `WizardBack` …).
    Do(Action),
    /// Read the clipboard and call [`paste`] with it.
    Paste,
}

/// A field is open for typing in this state (the help overlay's search counts).
pub fn is_active(st: &UiState) -> bool {
    if st.help && matches!(st.mode, Mode::Normal) {
        return true;
    }
    matches!(
        st.mode,
        Mode::Wizard
            | Mode::Palette
            | Mode::LineInput { .. }
            | Mode::Note { .. }
            | Mode::GroupName { .. }
            | Mode::Diary { .. }
            | Mode::Narro { .. }
            | Mode::Snooze { .. }
            | Mode::CloudSend { .. }
            | Mode::AnuCompose { .. }
            | Mode::Filter
            | Mode::Search
    )
}

/// The focused field of the current mode.
pub fn focused(st: &mut UiState) -> Option<&mut LineEdit> {
    if st.help && matches!(st.mode, Mode::Normal) {
        return Some(&mut st.help_query);
    }
    match &mut st.mode {
        Mode::Wizard | Mode::Palette => Some(&mut st.input),
        Mode::LineInput { buf, .. }
        | Mode::Note { buf, .. }
        | Mode::GroupName { buf, .. }
        | Mode::Diary { buf, .. }
        | Mode::Narro { buf, .. }
        | Mode::Snooze { buf, .. }
        | Mode::CloudSend { buf, .. }
        | Mode::AnuCompose { buf } => Some(buf),
        Mode::Filter => Some(&mut st.query),
        Mode::Search => Some(&mut st.search),
        _ => None,
    }
}

/// Mono advance in em (JetBrains Mono is 0.6; a little more keeps a line inside its box).
const ADVANCE_EM: f32 = 0.62;
const FS: f32 = 13.0;

/// Text columns that fit the field of the current mode in a window `win_w` px wide (logical).
/// Conservative: a few columns under what the CSS gives, never over.
pub fn cols_for(mode: &Mode, win_w: f32) -> usize {
    // New session: `.modal.newsession` = min(640, 90 %) wide, 2 × 24 padding, 2 border; the
    // value column loses the 96 px label, 12 px gap, 2 × 8 padding and 2 border of its row.
    // Anu compose lives in `.palette` (620, max 92 %) with 16 px padding each side.
    let px = match mode {
        Mode::Wizard => (win_w * 0.9).min(640.0) - 50.0 - 126.0,
        Mode::AnuCompose { .. } => (win_w * 0.92).min(620.0) - 2.0 - 32.0,
        _ => pane_px(win_w) - 32.0 - 150.0,
    };
    ((px.max(80.0) / (FS * ADVANCE_EM)).floor() as usize)
        .saturating_sub(1)
        .max(8)
}

/// Columns that fit `px` logical px of a mono line (see [`cols_for`]).
pub fn cols_px(px: f32) -> usize {
    ((px.max(40.0) / (FS * ADVANCE_EM)).floor() as usize)
        .saturating_sub(1)
        .max(4)
}

/// Width of the center pane (prompt bar, notes) of a `win_w` px wide window.
pub fn pane_px(win_w: f32) -> f32 {
    let f = crate::view::fit(win_w);
    win_w - f.left as f32 - f.right as f32 - 2.0
}

/// Columns of the focused field now.
pub fn cols(st: &UiState) -> usize {
    cols_for(&st.mode, st.win_w)
}

/// Apply every field's limits, shape and wrap width. `cfg` tells whether the wizard step is
/// free text (a multi-line prompt) or a choice (one line). Cheap; called after each reduce.
pub fn sync(st: &mut UiState, cfg: &Config) {
    let c = cols(st);
    let text_step = matches!(st.mode, Mode::Wizard)
        && st
            .wizard
            .as_ref()
            .and_then(|r| Some((r, cfg.wizard.iter().find(|w| w.id == r.id)?)))
            .and_then(|(r, w)| r.current(w, cfg))
            .is_some_and(|v| v.kind != "choice");
    match &mut st.mode {
        Mode::Wizard => {
            st.input.multiline = text_step;
            st.input
                .set_layout(c, if text_step { PROMPT_ROWS } else { 1 });
        }
        Mode::Palette => st.input.multiline = false,
        Mode::Narro { buf, .. } => buf.max_chars = Some(neil_narro::target::MAX_URL),
        Mode::Snooze { buf, .. } => buf.max_chars = Some(12),
        Mode::CloudSend { buf, .. } => buf.max_chars = Some(16 * 1024),
        Mode::AnuCompose { buf } => {
            buf.multiline = true;
            buf.max_chars = Some(ANU_MAX_TEXT);
            buf.set_layout(c, PROMPT_ROWS);
        }
        Mode::Search => st.search.max_chars = Some(crate::search::MAX_QUERY),
        _ => {}
    }
    st.help_query.max_chars = Some(crate::help::MAX_QUERY);
}

/// A Cmd (Super) chord in a text field as the editing chord it stands for (macOS):
/// Cmd+a/c/x/v/z (+shift redo) as ctrl; Cmd+left/right home/end; Cmd+up/down the start /
/// end of the text; Cmd+backspace delete to the line start. Alt+left/right stay words.
pub fn cmd_chord(key: &str, shift: bool, alt: bool) -> Option<KeyChord> {
    let mk = |ctrl: bool, shift: bool, alt: bool, key: &str| KeyChord {
        ctrl,
        shift,
        alt,
        meta: false,
        key: key.to_string(),
    };
    match key.to_lowercase().as_str() {
        k @ ("a" | "c" | "x" | "v" | "z") if !alt => Some(mk(true, shift, false, k)),
        "left" if !alt => Some(mk(false, shift, false, "home")),
        "right" if !alt => Some(mk(false, shift, false, "end")),
        "up" if !alt => Some(mk(true, shift, false, "home")),
        "down" if !alt => Some(mk(true, shift, false, "end")),
        "backspace" if !alt => Some(mk(true, false, false, "u")),
        _ => None,
    }
}

/// The chord is one a [`LineEdit`] acts on (so it must not reach a global shortcut).
pub fn is_edit_chord(c: &KeyChord) -> bool {
    let k = c.key.to_lowercase();
    if c.ctrl && !c.alt {
        return matches!(
            k.as_str(),
            "a" | "c"
                | "x"
                | "v"
                | "z"
                | "y"
                | "w"
                | "u"
                | "k"
                | "e"
                | "left"
                | "right"
                | "home"
                | "end"
                | "backspace"
                | "delete"
                | "insert"
                | "enter"
        );
    }
    if c.alt && !c.ctrl {
        return matches!(k.as_str(), "left" | "right");
    }
    !c.ctrl && !c.alt
}

/// Never waits (B9): `clip::copy` hands the helper to its own thread.
fn spawn_copy(text: String) {
    let _ = crate::clip::copy(&text);
}

/// Run the key through the focused field. `typed` is the text the window system produced for
/// it (layouts, IME): printable text is inserted as a whole, replacing a selection.
pub fn edit_key(st: &mut UiState, c: &KeyChord, typed: Option<&str>) -> EditResult {
    if !is_active(st) {
        return EditResult::Pass;
    }
    let wizard = matches!(st.mode, Mode::Wizard);
    let search = matches!(st.mode, Mode::Search);
    let help = st.help && matches!(st.mode, Mode::Normal);
    let plain = !c.ctrl && !c.alt;
    // Search: next / previous match and copy-the-match are the keymap's (whitelisted there).
    if search && c.ctrl && !c.alt && matches!(c.key.as_str(), "g" | "y") {
        return EditResult::Pass;
    }
    // The commit key (E1; `Ctrl+Enter` an alias) starts the wizard, Alt+P switches
    // profile: the form's own chords.
    let commit = crate::stage::keys::commit::is(&c.clone().normalized());
    if wizard && (commit || (c.ctrl && !c.alt && c.key == "enter")) {
        return EditResult::Do(Action::WizardStart);
    }
    // Behind the help overlay only text keys are the search's; the rest is its own.
    if help
        && plain
        && !typed_text(c, typed)
        && !matches!(
            c.key.as_str(),
            "backspace" | "delete" | "left" | "right" | "home" | "end"
        )
    {
        return EditResult::Pass;
    }
    let empty_wizard = wizard && st.input.is_empty();
    let Some(edit) = focused(st) else {
        return EditResult::Pass;
    };
    let out = match typed.filter(|_| typed_text(c, typed)) {
        Some(t) => {
            edit.insert_text(t);
            Outcome::Edited
        }
        None => {
            // A single-line wizard step: Shift+Enter is a no-op, not a commit.
            if wizard && c.shift && plain && c.key == "enter" && !edit.multiline {
                return EditResult::Handled;
            }
            // Backspace on an empty wizard field steps back.
            if empty_wizard && plain && !c.shift && c.key == "backspace" {
                return EditResult::Do(Action::WizardBack);
            }
            edit.handle(c)
        }
    };
    let yank = edit.yank.take();
    if let Some(y) = yank {
        spawn_copy(y);
    }
    match out {
        Outcome::Edited => {
            after_edit(st);
            EditResult::Handled
        }
        Outcome::Moved | Outcome::Copied | Outcome::External => EditResult::Handled,
        Outcome::Paste => EditResult::Paste,
        Outcome::Commit if help => EditResult::Pass,
        Outcome::Commit => EditResult::Do(Action::Submit),
        Outcome::Cancel if help => EditResult::Pass,
        Outcome::Cancel => EditResult::Do(Action::Cancel),
        // An editing chord with nothing to do (copy without a selection, undo at the start)
        // is still the field's: it must not fall to a global shortcut.
        Outcome::Ignored if (c.ctrl || c.alt) && is_edit_chord(c) => EditResult::Handled,
        Outcome::Ignored
            if matches!(
                c.key.as_str(),
                "left" | "home" | "end" | "delete" | "backspace"
            ) =>
        {
            EditResult::Handled
        }
        Outcome::Ignored => EditResult::Pass,
    }
}

/// `typed` is real text for this key (no chord modifiers, no control characters).
fn typed_text(c: &KeyChord, typed: Option<&str>) -> bool {
    !c.ctrl && !c.alt && typed.is_some_and(|t| !t.is_empty() && !t.chars().any(char::is_control))
}

/// Pasted text into the focused field (its limits apply; a single line keeps its first line).
pub fn paste(st: &mut UiState, text: &str) {
    if let Some(e) = focused(st) {
        e.paste(text);
        after_edit(st);
    }
}

/// Text typed (or inserted) into the focused field: the old `type_text` entry.
pub fn type_text(st: &mut UiState, text: &str) {
    if let Some(e) = focused(st) {
        e.insert_text(text);
        after_edit(st);
    }
}

/// A backspace in the focused field: the old `backspace` entry.
pub fn backspace(st: &mut UiState) {
    if let Some(e) = focused(st) {
        e.handle(&KeyChord::plain("backspace"));
        after_edit(st);
    }
}

/// What the mode does when its text changed.
fn after_edit(st: &mut UiState) {
    if st.help && matches!(st.mode, Mode::Normal) {
        st.help_page = 0;
        return;
    }
    match st.mode {
        Mode::Wizard | Mode::Palette => st.choice = 0,
        Mode::Filter => crate::actions::refilter(st),
        Mode::Search => {
            st.search_hit = 0;
            st.search_jump = true;
            // No query, no matches (the shell only re-reads matches for a query).
            if st.search.is_empty() {
                st.search_matches.clear();
                st.search_jump = false;
            }
        }
        _ => {}
    }
}

/// Click in the focused field: visible row `row`, display column `col` (`extend`: shift-click).
pub fn click(st: &mut UiState, row: usize, col: usize, extend: bool) {
    if let Some(e) = focused(st) {
        e.click(row, col, extend);
    }
}

// ---------------------------------------------------------------------------------------
// What a renderer draws

use crate::lineedit::VisLine;

/// One run of a drawn line: plain text, selected text, or the caret between two runs.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Piece {
    Text(String),
    Sel(String),
    Caret,
}

/// A visual line as runs: text before / inside / after the selection with the caret placed at
/// its byte. An empty line whose newline is selected shows one selected space.
pub fn pieces(line: &VisLine) -> Vec<Piece> {
    let len = line.text.len();
    let mut cuts = vec![0, len];
    if let Some((a, b)) = line.sel {
        cuts.extend([a.min(len), b.min(len)]);
    }
    if let Some(c) = line.caret {
        cuts.push(c.min(len));
    }
    cuts.sort_unstable();
    cuts.dedup();
    let mut out = vec![];
    let caret = line.caret.map(|c| c.min(len));
    for (i, &at) in cuts.iter().enumerate() {
        if caret == Some(at) {
            out.push(Piece::Caret);
        }
        let Some(&end) = cuts.get(i + 1) else { break };
        let t = line.text[at..end].to_string();
        match line.sel {
            Some((a, b)) if a <= at && end <= b => out.push(Piece::Sel(t)),
            _ => out.push(Piece::Text(t)),
        }
    }
    if line.text.is_empty() && matches!(line.sel, Some((0, 0))) {
        out.push(Piece::Sel(" ".into()));
    }
    out
}

/// The line with every char replaced by `•` (a secret): caret and selection stay on the same
/// chars.
pub fn mask_line(line: &VisLine) -> VisLine {
    let at = |b: usize| line.text[..b.min(line.text.len())].chars().count() * '•'.len_utf8();
    VisLine {
        text: "•".repeat(line.text.chars().count()),
        sel: line.sel.map(|(a, b)| (at(a), at(b))),
        caret: line.caret.map(at),
    }
}

/// A one-line field wider than `cols` shows the part around the caret: from the start while
/// the caret is within `cols`, else the `cols` chars that end at the caret.
pub fn crop_line(line: &VisLine, cols: usize) -> VisLine {
    let n = line.text.chars().count();
    if cols == 0 || n <= cols {
        return line.clone();
    }
    let char_of = |b: usize| line.text[..b.min(line.text.len())].chars().count();
    let caret = line.caret.map_or(0, char_of);
    let start = caret.saturating_sub(cols);
    let end = (start + cols).min(n);
    let byte = |c: usize| {
        line.text
            .char_indices()
            .nth(c)
            .map_or(line.text.len(), |(i, _)| i)
    };
    let (bs, be) = (byte(start), byte(end));
    let rel = |b: usize| b.clamp(bs, be) - bs;
    VisLine {
        text: line.text[bs..be].to_string(),
        sel: line
            .sel
            .map(|(a, b)| (rel(a), rel(b)))
            .filter(|(a, b)| a != b),
        caret: line.caret.map(rel),
    }
}
