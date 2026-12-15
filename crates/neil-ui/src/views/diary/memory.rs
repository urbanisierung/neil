//! Memory overlay (plan 3 §3.6, D9): the repo's `CLAUDE.md` and a read-only list of Claude's
//! local memory files for it. Nothing is written and nothing is placed in a prompt; file
//! text is shown as plain text after `Redactor`.
use crate::keymap::KeyChord;
use neil_core::diary::memory::{self, MemFile};
use neil_runner::Redactor;
use std::path::{Path, PathBuf};

/// Largest file text shown.
const MAX_BYTES: usize = 64 * 1024;

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct MemoryUi {
    /// The repo as the session names it (title line).
    pub repo: String,
    /// `CLAUDE.md` of the repo path, when it exists.
    pub claude_md: Option<PathBuf>,
    /// Claude's memory folder looked at (shown when empty so the user knows where).
    pub dir: String,
    pub files: Vec<MemFile>,
    /// Row 0 is `CLAUDE.md`, then the files.
    pub cursor: usize,
    /// A file open for reading: name and redacted text.
    pub viewing: Option<(String, String)>,
    pub scroll: usize,
}

/// What a key asks the shell to do.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum MemEvent {
    None,
    Close,
    /// Open `CLAUDE.md` with the OS opener.
    OpenClaudeMd(PathBuf),
    /// Show this memory file.
    View(MemFile),
}

impl MemoryUi {
    pub fn new(repo: &str, repo_dir: Option<&Path>, mem_dir: Option<&Path>) -> Self {
        let files = mem_dir.map(memory::list_memory).unwrap_or_default();
        Self {
            repo: repo.into(),
            claude_md: repo_dir.and_then(memory::claude_md),
            dir: mem_dir.map(|d| d.display().to_string()).unwrap_or_default(),
            files,
            ..Self::default()
        }
    }

    fn rows(&self) -> usize {
        1 + self.files.len()
    }

    /// Rows for drawing: `(text, detail, is cursor)`.
    pub fn lines(&self) -> Vec<(String, String, bool)> {
        let mut v = vec![(
            "CLAUDE.md".to_string(),
            match &self.claude_md {
                Some(_) => "enter opens it".into(),
                None => "no CLAUDE.md".into(),
            },
            self.cursor == 0,
        )];
        if self.files.is_empty() {
            v.push(("No memory files".into(), self.dir.clone(), false));
        }
        for (i, f) in self.files.iter().enumerate() {
            v.push((
                f.name.clone(),
                "enter shows it".into(),
                self.cursor == i + 1,
            ));
        }
        v
    }

    /// A key; moving, opening and closing only.
    pub fn key(&mut self, c: &KeyChord) -> MemEvent {
        if self.viewing.is_some() {
            match c.key.as_str() {
                "esc" | "h" | "left" => self.viewing = None,
                "j" | "down" => self.scroll += 1,
                "k" | "up" => self.scroll = self.scroll.saturating_sub(1),
                _ => {}
            }
            return MemEvent::None;
        }
        match c.key.as_str() {
            "esc" | "q" => MemEvent::Close,
            "j" | "down" => {
                self.cursor = (self.cursor + 1).min(self.rows() - 1);
                MemEvent::None
            }
            "k" | "up" => {
                self.cursor = self.cursor.saturating_sub(1);
                MemEvent::None
            }
            "enter" | "l" if self.cursor == 0 => self
                .claude_md
                .clone()
                .map_or(MemEvent::None, MemEvent::OpenClaudeMd),
            "enter" | "l" => self
                .files
                .get(self.cursor - 1)
                .cloned()
                .map_or(MemEvent::None, MemEvent::View),
            _ => MemEvent::None,
        }
    }

    /// Show a memory file: read-only, capped, redacted.
    pub fn show(&mut self, f: &MemFile) {
        self.viewing = Some((f.name.clone(), text_of(&f.path)));
        self.scroll = 0;
    }
}

/// The text of a file as the overlay shows it (`Redactor` first; plain text only).
pub fn text_of(path: &Path) -> String {
    match memory::read_capped(path, MAX_BYTES) {
        Ok(t) => Redactor::default().redact(&t),
        Err(e) => format!("Cannot read this file: {e}"),
    }
}
