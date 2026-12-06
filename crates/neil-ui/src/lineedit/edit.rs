//! Editing operations and undo for [`LineEdit`].

use super::{LineEdit, Outcome, Snap, UNDO_CAP};

/// Pasted text: `\r\n` / `\r` become `\n`; single-line joins lines with a space; tabs become
/// one space; other control chars are dropped.
fn sanitise(s: &str, multiline: bool) -> String {
    let norm = s.replace("\r\n", "\n").replace('\r', "\n");
    norm.chars()
        .filter_map(|c| match c {
            '\n' if multiline => Some('\n'),
            '\n' | '\t' => Some(' '),
            c if c.is_control() => None,
            c => Some(c),
        })
        .collect()
}

impl LineEdit {
    fn snap(&self) -> Snap {
        Snap {
            text: self.text.clone(),
            cursor: self.cursor,
            anchor: self.anchor,
        }
    }

    pub(super) fn push_undo(&mut self) {
        let s = self.snap();
        self.undo.push(s);
        if self.undo.len() > UNDO_CAP {
            self.undo.remove(0);
        }
        self.redo.clear();
    }

    fn restore(&mut self, s: Snap) {
        self.text = s.text;
        self.cursor = s.cursor;
        self.anchor = s.anchor;
        self.typing = false;
        self.goal_col = None;
        self.clamp();
    }

    pub(super) fn undo(&mut self) -> Outcome {
        let Some(prev) = self.undo.pop() else {
            return Outcome::Ignored;
        };
        let now = self.snap();
        self.redo.push(now);
        self.restore(prev);
        Outcome::Edited
    }

    pub(super) fn redo(&mut self) -> Outcome {
        let Some(next) = self.redo.pop() else {
            return Outcome::Ignored;
        };
        let now = self.snap();
        self.undo.push(now);
        self.restore(next);
        Outcome::Edited
    }

    fn splice(&mut self, from: usize, to: usize, s: &str) {
        self.text.replace_range(from..to, s);
        self.cursor = from + s.len();
        self.anchor = None;
        self.goal_col = None;
    }

    /// `s` cut to the chars `max_chars` leaves room for once `replaced` bytes go.
    fn fit(&self, s: &str, replaced: &str) -> String {
        match self.max_chars {
            Some(m) => {
                let kept = self.text.chars().count() - replaced.chars().count();
                s.chars().take(m.saturating_sub(kept)).collect()
            }
            None => s.to_string(),
        }
    }

    /// Insert at the cursor over the selection. Returns false when nothing changed.
    pub(super) fn insert_inner(&mut self, s: &str) -> bool {
        self.clamp();
        let (from, to) = self.selection().unwrap_or((self.cursor, self.cursor));
        let s = self.fit(s, &self.text[from..to]);
        if s.is_empty() && from == to {
            return false;
        }
        let plain = !s.is_empty() && !s.chars().any(char::is_whitespace);
        if !(plain && from == to && self.typing) {
            self.push_undo();
        }
        self.splice(from, to, &s);
        self.typing = plain;
        true
    }

    /// Insert as its own undo step.
    pub(super) fn insert_step(&mut self, s: &str) -> bool {
        self.typing = false;
        let done = self.insert_inner(s);
        self.typing = false;
        done
    }

    /// Insert typed text at the cursor, verbatim, replacing the selection.
    pub fn insert_text(&mut self, s: &str) {
        self.insert_inner(s);
        self.fix_scroll();
    }

    /// Insert pasted text (see [`sanitise`]) over the selection as one undo step.
    pub fn paste(&mut self, s: &str) {
        let clean = sanitise(s, self.multiline);
        if !clean.is_empty() {
            self.insert_step(&clean);
        }
        self.fix_scroll();
    }

    pub(super) fn delete_range(&mut self, from: usize, to: usize) -> Outcome {
        if from >= to {
            return Outcome::Ignored;
        }
        self.push_undo();
        self.splice(from, to, "");
        self.typing = false;
        Outcome::Edited
    }

    /// Delete the selection if any, else `from..to`.
    pub(super) fn delete_or(&mut self, from: usize, to: usize) -> Outcome {
        match self.selection() {
            Some((a, b)) => self.delete_range(a, b),
            None => self.delete_range(from, to),
        }
    }

    pub(super) fn copy(&mut self) -> Outcome {
        match self.selected_text() {
            Some(t) => {
                self.yank = Some(t.to_string());
                Outcome::Copied
            }
            None => Outcome::Ignored,
        }
    }

    pub(super) fn cut(&mut self) -> Outcome {
        let Some((a, b)) = self.selection() else {
            return Outcome::Ignored;
        };
        self.yank = Some(self.text[a..b].to_string());
        self.delete_range(a, b)
    }
}
