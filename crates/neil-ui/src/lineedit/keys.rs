//! Key handling for [`LineEdit`].

use super::wrap::{is_word, next_boundary, prev_boundary};
use super::{LineEdit, Outcome, line_of};
use crate::keymap::KeyChord;

impl LineEdit {
    pub fn handle(&mut self, chord: &KeyChord) -> Outcome {
        self.clamp();
        let out = if chord.ctrl && chord.alt {
            Outcome::Ignored
        } else if chord.ctrl {
            self.ctrl_key(&chord.key.to_lowercase(), chord.shift)
        } else if chord.alt {
            match chord.key.as_str() {
                "left" => self.move_to(self.word_left(), chord.shift, false),
                "right" => self.move_to(self.word_right(), chord.shift, false),
                _ => Outcome::Ignored,
            }
        } else {
            self.plain_key(&chord.key, chord.shift)
        };
        self.fix_scroll();
        out
    }

    fn ctrl_key(&mut self, key: &str, shift: bool) -> Outcome {
        let len = self.text.len();
        match key {
            "left" => self.move_to(self.word_left(), shift, false),
            "right" => self.move_to(self.word_right(), shift, false),
            "home" => self.move_to(0, shift, false),
            "end" => self.move_to(len, shift, false),
            "a" => {
                self.select_all();
                Outcome::Moved
            }
            "c" | "insert" => self.copy(),
            "x" => self.cut(),
            "v" => Outcome::Paste,
            "z" if shift => self.redo(),
            "z" => self.undo(),
            "y" => self.redo(),
            "backspace" | "w" => self.delete_or(self.word_left(), self.cursor),
            "delete" => self.delete_or(self.cursor, self.word_right()),
            "u" => self.delete_or(self.line_start(), self.cursor),
            "k" => self.delete_or(self.cursor, self.line_end()),
            "enter" => Outcome::Commit,
            "e" if self.multiline => Outcome::External,
            _ => Outcome::Ignored,
        }
    }

    fn plain_key(&mut self, key: &str, shift: bool) -> Outcome {
        let collapse = self.selection().filter(|_| !shift);
        match key {
            "left" => match collapse {
                Some((a, _)) => self.move_to(a, false, false),
                None => self.move_to(prev_boundary(&self.text, self.cursor), shift, false),
            },
            "right" => match collapse {
                Some((_, b)) => self.move_to(b, false, false),
                None => self.move_to(next_boundary(&self.text, self.cursor), shift, false),
            },
            "up" => self.vertical(false, shift),
            "down" => self.vertical(true, shift),
            "home" => {
                let lines = self.visual_lines();
                let to = lines[line_of(&lines, self.cursor)].0;
                self.move_to(to, shift, false)
            }
            "end" => {
                let lines = self.visual_lines();
                let to = self.max_pos(lines[line_of(&lines, self.cursor)]);
                self.move_to(to, shift, false)
            }
            "backspace" => self.delete_or(prev_boundary(&self.text, self.cursor), self.cursor),
            "delete" if shift => self.cut(),
            "delete" => self.delete_or(self.cursor, next_boundary(&self.text, self.cursor)),
            "insert" if shift => Outcome::Paste,
            "esc" => Outcome::Cancel,
            "enter" if shift && self.multiline => {
                self.insert_step("\n");
                Outcome::Edited
            }
            "enter" => Outcome::Commit,
            k if k.chars().count() == 1 && !k.chars().any(char::is_control) => {
                if self.insert_inner(k) {
                    Outcome::Edited
                } else {
                    Outcome::Ignored
                }
            }
            _ => Outcome::Ignored,
        }
    }

    fn vertical(&mut self, down: bool, shift: bool) -> Outcome {
        let lines = self.visual_lines();
        let i = line_of(&lines, self.cursor);
        let target = if down {
            if i + 1 >= lines.len() {
                return Outcome::Ignored;
            }
            i + 1
        } else if i == 0 {
            return Outcome::Ignored;
        } else {
            i - 1
        };
        let goal = match self.goal_col {
            Some(g) => g,
            None => {
                let g = super::wrap::str_width(&self.text[lines[i].0..self.cursor]);
                self.goal_col = Some(g);
                g
            }
        };
        let to = self.pos_at_col(lines[target], goal);
        self.move_to(to, shift, true)
    }

    fn word_left(&self) -> usize {
        let mut i = self.cursor;
        let mut it = self.text[..i].char_indices().rev().peekable();
        while let Some(&(p, c)) = it.peek() {
            if is_word(c) {
                break;
            }
            i = p;
            it.next();
        }
        while let Some(&(p, c)) = it.peek() {
            if !is_word(c) {
                break;
            }
            i = p;
            it.next();
        }
        i
    }

    fn word_right(&self) -> usize {
        let mut i = self.cursor;
        let mut it = self.text[i..].chars().peekable();
        while let Some(&c) = it.peek() {
            if is_word(c) {
                break;
            }
            i += c.len_utf8();
            it.next();
        }
        while let Some(&c) = it.peek() {
            if !is_word(c) {
                break;
            }
            i += c.len_utf8();
            it.next();
        }
        i
    }

    /// Start of the logical line holding the cursor.
    fn line_start(&self) -> usize {
        self.text[..self.cursor].rfind('\n').map_or(0, |i| i + 1)
    }

    /// End of the logical line holding the cursor.
    fn line_end(&self) -> usize {
        self.text[self.cursor..]
            .find('\n')
            .map_or(self.text.len(), |i| self.cursor + i)
    }
}
