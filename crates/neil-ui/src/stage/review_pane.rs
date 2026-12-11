//! The review view of a local session's work (S3, `docs/REVIEW.md`): changed files with
//! `+n −m` on the left, the diff of the selected file on the right (as the pull-request
//! pane's diff, [`PrMain::Diff`]), hunk marks and notes. Pure: the state, its moves and the
//! words; the TUI paints it and runs the reads (`neil_orchestrator::review`) on jobs.
//!
//! No move here writes anywhere: notes stay in this state until the TUI sends them as one
//! prompt and clears them on success.
use super::pr_pane::{DiffKind, DiffLine, PrMain, diff_kind};
use neil_orchestrator::review::{FileDiff, FileStat, MAX_FILE_BYTES, Note, ReviewSet};
use std::collections::{BTreeMap, BTreeSet};

/// Lines of the diff the view model carries from the selected hunk on (the pane is never
/// taller; a 2 MiB file is never copied whole per frame).
pub const WINDOW: usize = 400;
/// Most characters of a note.
pub const MAX_NOTE: usize = 500;

/// A hunk of a diff: its `@@` line's index and the new-file line the note points at.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Hunk {
    pub at: usize,
    pub line: u32,
}

/// The new-file start of a `@@ -a,b +c,d @@` header.
fn new_start(h: &str) -> Option<u32> {
    let plus = h.split_whitespace().find(|w| w.starts_with('+'))?;
    plus[1..].split(',').next()?.parse().ok()
}

/// The hunks of a unified diff. The line of a hunk is its first changed line in the new
/// file (where a deletion sits, for a hunk that only deletes).
pub fn hunks(lines: &[String]) -> Vec<Hunk> {
    let mut out = vec![];
    let mut i = 0;
    while i < lines.len() {
        if !lines[i].starts_with("@@") {
            i += 1;
            continue;
        }
        let at = i;
        let mut n = new_start(&lines[i]).unwrap_or(1);
        i += 1;
        while i < lines.len() && !lines[i].starts_with("@@") {
            let l = &lines[i];
            if l.starts_with('+') || l.starts_with('-') {
                break;
            }
            n += 1;
            i += 1;
        }
        out.push(Hunk { at, line: n.max(1) });
        while i < lines.len() && !lines[i].starts_with("@@") {
            i += 1;
        }
    }
    out
}

/// A read diff and its hunks (found once, on the job that read it).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Loaded {
    pub diff: FileDiff,
    pub hunks: Vec<Hunk>,
}

impl Loaded {
    pub fn new(diff: FileDiff) -> Self {
        let hunks = match &diff {
            FileDiff::Text(l) => hunks(l),
            _ => vec![],
        };
        Self { diff, hunks }
    }
    fn lines(&self) -> &[String] {
        match &self.diff {
            FileDiff::Text(l) => l,
            _ => &[],
        }
    }
}

/// The review of one session.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Review {
    pub title: String,
    /// `None` while the first read runs.
    pub set: Option<ReviewSet>,
    pub error: Option<String>,
    pub file: usize,
    pub hunk: usize,
    /// Read diffs by path (`Err`: why the read failed).
    pub diffs: BTreeMap<String, Result<Loaded, String>>,
    /// Marked hunks: (path, hunk index).
    pub marked: BTreeSet<(String, usize)>,
    pub notes: Vec<Note>,
    /// The note being typed.
    pub field: Option<String>,
    /// A send is under way.
    pub sending: bool,
}

impl Review {
    pub fn new(title: impl Into<String>) -> Self {
        Self {
            title: title.into(),
            ..Self::default()
        }
    }

    pub fn files(&self) -> &[FileStat] {
        self.set.as_ref().map_or(&[], |s| &s.files)
    }

    pub fn current(&self) -> Option<&FileStat> {
        self.files().get(self.file)
    }

    pub fn loaded(&self) -> Option<&Result<Loaded, String>> {
        self.diffs.get(&self.current()?.path)
    }

    fn hunk_list(&self) -> &[Hunk] {
        match self.loaded() {
            Some(Ok(l)) => &l.hunks,
            _ => &[],
        }
    }

    /// A new read of the set: the selection stays on the same path when it is still there,
    /// and diffs of files whose counts changed are read again.
    pub fn set_loaded(&mut self, set: ReviewSet) {
        let path = self.current().map(|f| f.path.clone());
        if let Some(old) = &self.set {
            let keep: BTreeSet<&str> = (set.files.iter())
                .filter(|f| old.files.iter().any(|o| o == *f))
                .map(|f| f.path.as_str())
                .collect();
            self.diffs.retain(|p, _| keep.contains(p.as_str()));
            self.marked.retain(|(p, _)| keep.contains(p.as_str()));
        }
        self.file = path
            .and_then(|p| set.files.iter().position(|f| f.path == p))
            .unwrap_or(0);
        self.hunk = self.hunk.min(self.hunk_list().len().saturating_sub(1));
        self.set = Some(set);
        self.error = None;
    }

    /// `j` / `k`: the next or previous file. Returns whether it moved.
    pub fn move_file(&mut self, by: i32) -> bool {
        let n = self.files().len();
        if n == 0 {
            return false;
        }
        let to = (self.file as i64 + i64::from(by)).clamp(0, n as i64 - 1) as usize;
        let moved = to != self.file;
        self.file = to;
        if moved {
            self.hunk = 0;
        }
        moved
    }

    /// `J` / `K`: the next or previous hunk of the file.
    pub fn move_hunk(&mut self, by: i32) -> bool {
        let n = self.hunk_list().len();
        if n == 0 {
            return false;
        }
        let to = (self.hunk as i64 + i64::from(by)).clamp(0, n as i64 - 1) as usize;
        let moved = to != self.hunk;
        self.hunk = to;
        moved
    }

    /// `Space`: mark the hunk, or unmark it.
    pub fn toggle_mark(&mut self) -> Option<bool> {
        self.hunk_list().get(self.hunk)?;
        let k = (self.current()?.path.clone(), self.hunk);
        Some(if self.marked.remove(&k) {
            false
        } else {
            self.marked.insert(k);
            true
        })
    }

    /// Where a note on the selected hunk points: `path`, new-file line.
    pub fn target(&self) -> Option<(String, u32)> {
        let h = self.hunk_list().get(self.hunk)?;
        Some((self.current()?.path.clone(), h.line))
    }

    /// `c`: open the note field on the selected hunk (`Err`: why not).
    pub fn begin_note(&mut self) -> Result<(), &'static str> {
        if self.target().is_none() {
            return Err("No hunk here to note on: pick a file with a text diff");
        }
        self.field = Some(String::new());
        Ok(())
    }

    /// A key of the note field: a character, or `None` for Backspace.
    pub fn type_char(&mut self, c: Option<char>) {
        let Some(f) = &mut self.field else { return };
        match c {
            Some(c) if !c.is_control() && f.chars().count() < MAX_NOTE => f.push(c),
            Some(_) => {}
            None => {
                f.pop();
            }
        }
    }

    pub fn paste(&mut self, t: &str) {
        let Some(f) = &mut self.field else { return };
        let room = MAX_NOTE.saturating_sub(f.chars().count());
        f.extend(
            t.chars()
                .map(|c| if c.is_control() { ' ' } else { c })
                .take(room),
        );
    }

    /// Enter in the note field: keep the note (an empty one is dropped).
    pub fn save_note(&mut self) -> bool {
        let Some(text) = self.field.take() else {
            return false;
        };
        let Some((path, line)) = self.target() else {
            return false;
        };
        if text.trim().is_empty() {
            return false;
        }
        self.notes.push(Note {
            path,
            line,
            text: text.trim().to_string(),
        });
        true
    }

    /// The selected file's diff as text (`y`), when it has one.
    pub fn diff_text(&self) -> Option<String> {
        match self.loaded()? {
            Ok(l) => match &l.diff {
                FileDiff::Text(v) => Some(v.join("\n")),
                _ => None,
            },
            Err(_) => None,
        }
    }
}

/// One row of the file list.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct FileRow {
    pub text: String,
    pub sel: bool,
    /// Changed since the user last looked at it.
    pub unseen: bool,
}

/// What the review view shows.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ReviewVm {
    pub head: String,
    pub files: Vec<FileRow>,
    /// The file list is capped: how many are not shown.
    pub cap: Option<String>,
    pub main: PrMain,
    pub notes: Vec<String>,
    /// The note field: `Note on path:line`, then the text.
    pub field: Option<(String, String)>,
}

fn file_text(f: &FileStat) -> String {
    if f.untracked {
        format!("new   {}", f.path)
    } else if f.binary {
        format!("bin   {}", f.path)
    } else {
        format!("+{} −{} {}", f.add, f.del, f.path)
    }
}

fn state(text: impl Into<String>, warn: bool) -> PrMain {
    PrMain::State {
        text: text.into(),
        warn,
    }
}

/// The view model of `r`; `seen` holds each path's counts when the user last looked.
pub fn vm(r: &Review, seen: &BTreeMap<String, (u64, u64, bool)>) -> ReviewVm {
    let files: Vec<FileRow> = (r.files().iter().enumerate())
        .map(|(i, f)| {
            let unseen = seen.get(&f.path) != Some(&f.mark());
            FileRow {
                text: format!("{} {}", if unseen { "Δ" } else { " " }, file_text(f)),
                sel: i == r.file,
                unseen,
            }
        })
        .collect();
    let head = match &r.set {
        Some(s) => format!(
            "Review · {} · {} files +{} −{} · base {}",
            r.title,
            s.total,
            s.added(),
            s.deleted(),
            s.base_name
        ),
        None => format!("Review · {}", r.title),
    };
    let cap = (r.set.as_ref()).filter(|s| s.capped()).map(|s| {
        format!(
            "{} of {} files shown · o opens the folder",
            s.files.len(),
            s.total
        )
    });
    let main = main(r);
    let notes = r
        .notes
        .iter()
        .map(|n| format!("{}:{} {}", n.path, n.line, n.text))
        .collect();
    let field = r.field.as_ref().map(|t| {
        let at = r
            .target()
            .map_or_else(String::new, |(p, l)| format!("{p}:{l}"));
        (format!("Note on {at}"), t.clone())
    });
    ReviewVm {
        head,
        files,
        cap,
        main,
        notes,
        field,
    }
}

fn main(r: &Review) -> PrMain {
    if let Some(e) = &r.error {
        return state(format!("The changes could not be read: {e}"), true);
    }
    let Some(set) = &r.set else {
        return state("Reading the changes…", false);
    };
    let Some(f) = r.current() else {
        return state(
            format!("No changes against {} in this folder.", set.base_name),
            false,
        );
    };
    let l = match r.loaded() {
        None => return state("Reading the diff…", false),
        Some(Err(e)) => return state(format!("The diff could not be read: {e}"), true),
        Some(Ok(l)) => l,
    };
    match &l.diff {
        FileDiff::Binary => return state(format!("{}: binary file, named only.", f.path), false),
        FileDiff::TooLarge => {
            return state(
                format!(
                    "{}: the diff is over {} MiB, named only · o opens the folder",
                    f.path,
                    MAX_FILE_BYTES >> 20
                ),
                false,
            );
        }
        FileDiff::Untracked => {
            return state(
                format!("{}: not tracked yet, no diff against the base.", f.path),
                false,
            );
        }
        FileDiff::Text(_) => {}
    }
    let lines = l.lines();
    let from = match r.hunk {
        0 => 0,
        h => l.hunks.get(h).map_or(0, |x| x.at),
    };
    // Only the hunks in the window: a large file has thousands.
    let first = l.hunks.partition_point(|h| h.at < from);
    let marks: BTreeMap<usize, usize> = (l.hunks.iter().enumerate().skip(first))
        .take_while(|(_, h)| h.at < from + WINDOW)
        .map(|(i, h)| (h.at, i))
        .collect();
    let out: Vec<DiffLine> = (lines.iter().enumerate().skip(from).take(WINDOW))
        .map(|(i, t)| {
            let (text, hit) = match marks.get(&i) {
                Some(&h) => {
                    let sel = h == r.hunk;
                    let mark = r.marked.contains(&(f.path.clone(), h));
                    let g = match (sel, mark) {
                        (true, true) => "▸✓",
                        (true, false) => "▸ ",
                        (false, true) => " ✓",
                        (false, false) => "  ",
                    };
                    (format!("{g}{t}"), sel)
                }
                None => (t.clone(), false),
            };
            DiffLine {
                kind: diff_kind(t),
                text,
                hit,
            }
        })
        .collect();
    let n = r.files().len();
    let hk = match l.hunks.len() {
        0 => "no hunks".to_string(),
        k => format!("hunk {} of {k}", r.hunk + 1),
    };
    PrMain::Diff {
        head: format!("file {} of {n}", r.file + 1),
        path: f.path.clone(),
        add: f.add,
        del: f.del,
        lines: out,
        foot: format!("{hk} · J/K hunk · Space mark · c note"),
        find: None,
    }
}

/// `R` on a cloud session with a pull request: its pane, showing the diff (`id`:
/// `owner/name#n`).
pub fn open_pr_diff(st: &mut crate::UiState, id: &str) {
    super::open(st, super::ObjectRef::Pr(id.to_string()));
    if let Some(p) = st.stage_vm.pane_mut() {
        p.pr.diff = true;
        p.pr.file = 0;
        p.pr.file_page = 0;
    }
}

/// Whether a diff line of the view model is a hunk header (tests, painting).
pub fn is_hunk(l: &DiffLine) -> bool {
    l.kind == DiffKind::Hunk
}

/// A demo review (tests, the demo app): acme/widgets data only.
pub fn demo() -> Review {
    let files = vec![
        FileStat {
            path: "src/billing/invoice.rs".into(),
            add: 4,
            del: 1,
            binary: false,
            untracked: false,
        },
        FileStat {
            path: "docs/widgets.md".into(),
            add: 2,
            del: 0,
            binary: false,
            untracked: false,
        },
        FileStat {
            path: "assets/logo.png".into(),
            add: 0,
            del: 0,
            binary: true,
            untracked: false,
        },
    ];
    let mut r = Review::new("Move invoices to the ledger");
    r.set_loaded(ReviewSet {
        base: "0".repeat(40),
        base_name: "origin/main".into(),
        total: files.len(),
        files,
    });
    let diff: Vec<String> = [
        "diff --git a/src/billing/invoice.rs b/src/billing/invoice.rs",
        "--- a/src/billing/invoice.rs",
        "+++ b/src/billing/invoice.rs",
        "@@ -10,4 +10,6 @@ impl Invoice {",
        "     pub fn total(&self) -> u64 {",
        "-        self.lines.iter().sum()",
        "+        let net: u64 = self.lines.iter().sum();",
        "+        net + self.tax()",
        "     }",
        "@@ -40,3 +42,5 @@ impl Invoice {",
        "     pub fn post(&self, ledger: &mut Ledger) {",
        "+        ledger.add(self.id, self.total());",
        "+        // acme/widgets#12",
        "     }",
    ]
    .iter()
    .map(|s| s.to_string())
    .collect();
    r.diffs.insert(
        "src/billing/invoice.rs".into(),
        Ok(Loaded::new(FileDiff::Text(diff))),
    );
    r
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn hunks_point_at_the_first_changed_line() {
        let r = demo();
        let h = &r.diffs["src/billing/invoice.rs"].as_ref().unwrap().hunks;
        assert_eq!(h, &[Hunk { at: 3, line: 11 }, Hunk { at: 9, line: 43 }]);
    }

    #[test]
    fn moves_marks_and_notes() {
        let mut r = demo();
        assert_eq!(r.target(), Some(("src/billing/invoice.rs".into(), 11)));
        assert!(r.move_hunk(1));
        assert!(!r.move_hunk(1));
        assert_eq!(r.toggle_mark(), Some(true));
        r.begin_note().unwrap();
        for c in "check tax".chars() {
            r.type_char(Some(c));
        }
        assert!(r.save_note());
        assert_eq!(r.notes[0].line, 43);
        assert!(r.move_file(1));
        assert_eq!(r.hunk, 0);
        assert!(r.begin_note().is_err(), "no diff read yet");
    }

    #[test]
    fn the_view_marks_the_selected_and_marked_hunks_and_unseen_files() {
        let mut r = demo();
        r.toggle_mark();
        let v = vm(&r, &BTreeMap::new());
        assert!(v.head.contains("3 files +6 −1 · base origin/main"));
        assert!(v.files.iter().all(|f| f.unseen && f.text.starts_with('Δ')));
        let PrMain::Diff { lines, foot, .. } = &v.main else {
            panic!("{:?}", v.main)
        };
        assert!(lines[3].text.starts_with("▸✓@@") && lines[3].hit);
        assert!(lines[9].text.starts_with("  @@") && !lines[9].hit);
        assert!(foot.starts_with("hunk 1 of 2"));
        let seen = r
            .files()
            .iter()
            .map(|f| (f.path.clone(), f.mark()))
            .collect();
        assert!(vm(&r, &seen).files.iter().all(|f| !f.unseen));
    }

    #[test]
    fn a_reload_keeps_the_path_and_drops_changed_diffs() {
        let mut r = demo();
        r.move_file(1);
        let mut s = r.set.clone().unwrap();
        s.files.remove(0);
        s.files[0].add = 9;
        r.set_loaded(s);
        assert_eq!(r.current().unwrap().path, "docs/widgets.md");
        assert!(r.diffs.is_empty());
    }
}
