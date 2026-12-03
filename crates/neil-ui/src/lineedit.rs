//! Renderer-free line editor (hub-plan-3 D18). No selection.
//!
//! Cursor is a byte offset on a grapheme boundary. A grapheme cluster here is a
//! base char plus following combining marks / variation selectors, and
//! `U+200D` joins the next char into the same cluster.
//!
//! Word rule (ctrl+left/right, ctrl+w): a word is a run of alphanumeric chars;
//! everything else (punctuation, spaces, newlines) separates words. Moving right
//! skips separators then a word; moving left skips separators then a word back.

use crate::keymap::KeyChord;

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct LineEdit {
    pub text: String,
    /// Byte offset, always on a grapheme boundary.
    pub cursor: usize,
    pub multiline: bool,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Outcome {
    Edited,
    Moved,
    Commit,
    Cancel,
    Ignored,
}

fn is_extend(c: char) -> bool {
    matches!(c as u32,
        0x300..=0x36F | 0x1AB0..=0x1AFF | 0x1DC0..=0x1DFF | 0x20D0..=0x20FF | 0xFE00..=0xFE0F)
}

/// Start of the grapheme ending at byte `at`.
fn prev_boundary(s: &str, at: usize) -> usize {
    let mut chars = s[..at].char_indices().rev();
    let Some((mut start, _)) = chars.next() else {
        return 0;
    };
    let mut cur = s[start..].chars().next().unwrap_or(' ');
    for (i, c) in chars {
        if is_extend(cur) || c == '\u{200D}' {
            start = i;
            cur = c;
        } else {
            break;
        }
    }
    start
}

/// End of the grapheme starting at byte `at`.
fn next_boundary(s: &str, at: usize) -> usize {
    let mut it = s[at..].char_indices();
    let Some((_, first)) = it.next() else {
        return at;
    };
    let mut end = at + first.len_utf8();
    let mut prev = first;
    for (i, c) in it {
        if is_extend(c) || c == '\u{200D}' || prev == '\u{200D}' {
            end = at + i + c.len_utf8();
            prev = c;
        } else {
            break;
        }
    }
    end
}

fn is_word(c: char) -> bool {
    c.is_alphanumeric()
}

impl LineEdit {
    pub fn new(multiline: bool) -> Self {
        Self {
            multiline,
            ..Self::default()
        }
    }

    pub fn with_text(text: &str, multiline: bool) -> Self {
        Self {
            text: text.to_string(),
            cursor: text.len(),
            multiline,
        }
    }

    fn clamp(&mut self) {
        self.cursor = self.cursor.min(self.text.len());
        while !self.text.is_char_boundary(self.cursor) {
            self.cursor -= 1;
        }
    }

    pub fn handle(&mut self, chord: &KeyChord) -> Outcome {
        self.clamp();
        let key = chord.key.as_str();
        if chord.alt {
            return Outcome::Ignored;
        }
        if chord.ctrl {
            return match key {
                "left" => self.moved(self.word_left()),
                "right" => self.moved(self.word_right()),
                "w" => self.delete_range(self.word_left(), self.cursor),
                "u" => self.delete_range(self.line_start(), self.cursor),
                "enter" if self.multiline => Outcome::Commit,
                _ => Outcome::Ignored,
            };
        }
        match key {
            "left" => self.moved(prev_boundary(&self.text, self.cursor)),
            "right" => self.moved(next_boundary(&self.text, self.cursor)),
            "home" => self.moved(if self.multiline { self.line_start() } else { 0 }),
            "end" => self.moved(if self.multiline {
                self.line_end()
            } else {
                self.text.len()
            }),
            "up" if self.multiline => self.vertical(false),
            "down" if self.multiline => self.vertical(true),
            "backspace" => self.delete_range(prev_boundary(&self.text, self.cursor), self.cursor),
            "delete" => self.delete_range(self.cursor, next_boundary(&self.text, self.cursor)),
            "esc" => Outcome::Cancel,
            "enter" if !self.multiline && !chord.shift => Outcome::Commit,
            "enter" if self.multiline && chord.shift => {
                self.insert_text("\n");
                Outcome::Edited
            }
            k if k.chars().count() == 1 => {
                self.insert_text(k);
                Outcome::Edited
            }
            _ => Outcome::Ignored,
        }
    }

    /// Insert typed text at the cursor, verbatim.
    pub fn insert_text(&mut self, s: &str) {
        self.clamp();
        self.text.insert_str(self.cursor, s);
        self.cursor += s.len();
    }

    /// Insert pasted text. Single-line keeps only the first line; multiline
    /// keeps everything with `\r\n` / `\r` normalised to `\n`.
    pub fn paste(&mut self, s: &str) {
        let norm = s.replace("\r\n", "\n").replace('\r', "\n");
        if self.multiline {
            self.insert_text(&norm);
        } else {
            self.insert_text(norm.split('\n').next().unwrap_or(""));
        }
    }

    fn moved(&mut self, to: usize) -> Outcome {
        if to == self.cursor {
            Outcome::Ignored
        } else {
            self.cursor = to;
            Outcome::Moved
        }
    }

    fn delete_range(&mut self, from: usize, to: usize) -> Outcome {
        if from >= to {
            return Outcome::Ignored;
        }
        self.text.replace_range(from..to, "");
        self.cursor = from;
        Outcome::Edited
    }

    fn word_left(&self) -> usize {
        let mut i = self.cursor;
        let before = &self.text[..i];
        let mut it = before.char_indices().rev().peekable();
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

    fn line_start(&self) -> usize {
        self.text[..self.cursor].rfind('\n').map_or(0, |i| i + 1)
    }

    fn line_end(&self) -> usize {
        self.text[self.cursor..]
            .find('\n')
            .map_or(self.text.len(), |i| self.cursor + i)
    }

    /// Column of the cursor in graphemes within its line.
    fn column(&self) -> usize {
        let (mut at, mut n) = (self.line_start(), 0);
        while at < self.cursor {
            at = next_boundary(&self.text, at);
            n += 1;
        }
        n
    }

    fn vertical(&mut self, down: bool) -> Outcome {
        let col = self.column();
        let target_start = if down {
            match self.text[self.cursor..].find('\n') {
                Some(i) => self.cursor + i + 1,
                None => return Outcome::Ignored,
            }
        } else {
            let start = self.line_start();
            if start == 0 {
                return Outcome::Ignored;
            }
            self.text[..start - 1].rfind('\n').map_or(0, |i| i + 1)
        };
        let mut at = target_start;
        for _ in 0..col {
            if at >= self.text.len() || self.text[at..].starts_with('\n') {
                break;
            }
            at = next_boundary(&self.text, at);
        }
        self.cursor = at;
        Outcome::Moved
    }

    /// Cursor split for rendering: (text before caret, text after caret).
    pub fn split_at_cursor(&self) -> (&str, &str) {
        let c = self.cursor.min(self.text.len());
        self.text.split_at(c)
    }
}
