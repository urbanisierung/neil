//! Find in scrollback (plan 2.4): the find field's state and keys, and the matches of a
//! row to highlight. The search itself is `neil_vt::search::search_lines` (off the loop).

use neil_vt::grid::{GridRow, WIDE};
use ratatui::crossterm::event::{KeyCode, KeyEvent, KeyEventKind, KeyModifiers};
use std::sync::Arc;

/// Case-insensitive matches of `query` (trimmed, as `search_lines` does) in `row`, as cell
/// column ranges `c0..c1` (a wide glyph counts two columns), left to right, not overlapping.
pub fn matches_in_row(row: &GridRow, query: &str) -> Vec<(u16, u16)> {
    let q: Vec<char> = query.trim().chars().flat_map(char::to_lowercase).collect();
    let (t, at) = row.text();
    let (mut lt, mut lat) = (vec![], vec![]);
    for (ch, c) in t.into_iter().zip(at) {
        for l in ch.to_lowercase() {
            lt.push(l);
            lat.push(c);
        }
    }
    let end = |c: u16| {
        let w = row
            .cells
            .get(usize::from(c))
            .is_some_and(|x| x.flags & WIDE != 0);
        c + 1 + u16::from(w)
    };
    let (mut out, mut i) = (vec![], 0);
    while !q.is_empty() && i + q.len() <= lt.len() {
        if lt[i..i + q.len()] == q[..] {
            out.push((lat[i], end(lat[i + q.len() - 1])));
            i += q.len();
        } else {
            i += 1;
        }
    }
    out
}

/// The find field of a terminal pane.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Find {
    pub query: String,
    /// `back` offsets of the matching lines, newest first (`search_lines` order).
    pub hits: Arc<[usize]>,
    /// The shown hit (index into `hits`).
    pub at: usize,
    /// The field has the keyboard.
    pub editing: bool,
}

impl Find {
    /// The next older match; past the oldest it wraps to the newest.
    pub fn next(&mut self) {
        let n = self.hits.len();
        if n > 0 {
            self.at = (self.at + 1) % n;
        }
    }

    /// The next newer match; past the newest it wraps to the oldest.
    pub fn prev(&mut self) {
        let n = self.hits.len();
        if n > 0 {
            self.at = (self.at + n - 1) % n;
        }
    }

    /// The `back` offset of the view to show.
    pub fn current(&self) -> Option<usize> {
        self.hits.get(self.at).copied()
    }

    /// New results: stays on the shown match or the next older one (else the oldest);
    /// without a shown match, starts at the newest.
    pub fn set_hits(&mut self, hits: impl Into<Arc<[usize]>>) {
        let old = self.current();
        self.hits = hits.into();
        let n = self.hits.len();
        self.at = old.map_or(0, |o| {
            self.hits
                .iter()
                .position(|&b| b >= o)
                .unwrap_or(n.saturating_sub(1))
        });
    }
}

/// What a key did in the find field.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum FindKey {
    /// The query changed: run the search again (then [`Find::set_hits`]).
    Edit,
    /// `Enter` before there are hits: run the search.
    Run,
    /// The shown hit moved (`Enter` older, `Shift+Enter` newer): scroll to `current()`.
    Older,
    Newer,
    /// `Esc`: the find is cleared (the field is reset); close it.
    Close,
    /// `Down`: the field lets go of the keyboard and keeps the search.
    Leave,
    /// Not a key of the field (or a key release).
    Ignore,
}

/// A key in the find field (docs/UX.md): typing and `Backspace` edit, `Enter` /
/// `Shift+Enter` go to an older / newer match, `Down` leaves, `Esc` clears.
pub fn key(f: &mut Find, k: &KeyEvent) -> FindKey {
    let m = k.modifiers;
    if k.kind == KeyEventKind::Release {
        return FindKey::Ignore;
    }
    match k.code {
        KeyCode::Char(c)
            if !m.intersects(KeyModifiers::CONTROL | KeyModifiers::ALT | KeyModifiers::SUPER) =>
        {
            f.query.push(c);
            f.editing = true;
            FindKey::Edit
        }
        KeyCode::Backspace if f.query.pop().is_some() => FindKey::Edit,
        KeyCode::Enter if f.hits.is_empty() => FindKey::Run,
        KeyCode::Enter if m.contains(KeyModifiers::SHIFT) => {
            f.prev();
            FindKey::Newer
        }
        KeyCode::Enter => {
            f.next();
            FindKey::Older
        }
        KeyCode::Down => {
            f.editing = false;
            FindKey::Leave
        }
        KeyCode::Esc => {
            *f = Find::default();
            FindKey::Close
        }
        _ => FindKey::Ignore,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use ratatui::crossterm::event::{KeyCode, KeyEventKind, KeyModifiers};

    fn row(s: &str) -> GridRow {
        crate::term::select::tests::grid(&[s], 20).rows.remove(0)
    }

    #[test]
    fn matches_fold_case_without_overlap() {
        assert_eq!(
            matches_in_row(&row("Foo foo FOO"), "fOo"),
            [(0, 3), (4, 7), (8, 11)]
        );
        assert_eq!(matches_in_row(&row("aaaa"), "aa"), [(0, 2), (2, 4)]);
        assert_eq!(matches_in_row(&row("ÉTÉ"), "été"), [(0, 3)]);
        assert!(matches_in_row(&row("abc"), "").is_empty());
        assert!(matches_in_row(&row("abc"), "x").is_empty());
    }

    #[test]
    fn matches_count_wide_glyphs_as_two_columns() {
        // 漢=0-1, 字=2-3, A=4, b=5, 漢=6-7
        let r = row("漢字Ab漢");
        assert_eq!(matches_in_row(&r, "字a"), [(2, 5)]);
        assert_eq!(matches_in_row(&r, "b漢"), [(5, 8)]);
        assert_eq!(matches_in_row(&r, "漢"), [(0, 2), (6, 8)]);
    }

    fn find(hits: &[usize]) -> Find {
        let mut f = Find::default();
        f.set_hits(hits.to_vec());
        f
    }

    #[test]
    fn next_and_prev_wrap() {
        let mut f = find(&[0, 5, 9]);
        assert_eq!(f.current(), Some(0));
        f.next();
        assert_eq!(f.current(), Some(5));
        f.next();
        f.next();
        assert_eq!(
            f.current(),
            Some(0),
            "older past the oldest wraps to the newest"
        );
        f.prev();
        assert_eq!(
            f.current(),
            Some(9),
            "newer past the newest wraps to the oldest"
        );
        let mut e = Find::default();
        e.next();
        e.prev();
        assert_eq!(e.current(), None);
    }

    #[test]
    fn set_hits_keeps_the_place() {
        let mut f = find(&[0, 5, 9]);
        f.next();
        f.set_hits(vec![1, 6, 10]);
        assert_eq!(f.current(), Some(6), "the same match or the next older one");
        f.set_hits(vec![1, 2]);
        assert_eq!(f.current(), Some(2), "else the oldest");
        f.set_hits(Vec::new());
        assert_eq!(f.current(), None);
        f.set_hits(vec![3, 4]);
        assert_eq!(f.current(), Some(3));
    }

    fn press(f: &mut Find, code: KeyCode, m: KeyModifiers) -> FindKey {
        key(f, &KeyEvent::new(code, m))
    }

    #[test]
    fn keys() {
        let n = KeyModifiers::NONE;
        let mut f = Find {
            editing: true,
            ..Find::default()
        };
        assert_eq!(press(&mut f, KeyCode::Char('a'), n), FindKey::Edit);
        assert_eq!(
            press(&mut f, KeyCode::Char('B'), KeyModifiers::SHIFT),
            FindKey::Edit
        );
        assert_eq!(
            press(&mut f, KeyCode::Char('c'), KeyModifiers::CONTROL),
            FindKey::Ignore
        );
        assert_eq!(f.query, "aB");
        assert_eq!(press(&mut f, KeyCode::Backspace, n), FindKey::Edit);
        assert_eq!(f.query, "a");
        assert_eq!(
            press(&mut f, KeyCode::Enter, n),
            FindKey::Run,
            "no hits yet"
        );
        f.set_hits(vec![0, 4, 8]);
        assert_eq!(press(&mut f, KeyCode::Enter, n), FindKey::Older);
        assert_eq!(f.current(), Some(4));
        assert_eq!(
            press(&mut f, KeyCode::Enter, KeyModifiers::SHIFT),
            FindKey::Newer
        );
        assert_eq!(f.current(), Some(0));
        let mut rel = KeyEvent::new(KeyCode::Enter, n);
        rel.kind = KeyEventKind::Release;
        assert_eq!(key(&mut f, &rel), FindKey::Ignore);
        assert_eq!(f.current(), Some(0));
        assert_eq!(press(&mut f, KeyCode::Down, n), FindKey::Leave);
        assert!(!f.editing);
        assert_eq!(f.query, "a", "Down keeps the search");
        assert_eq!(press(&mut f, KeyCode::Esc, n), FindKey::Close);
        assert_eq!(f, Find::default());
        assert_eq!(press(&mut f, KeyCode::Backspace, n), FindKey::Ignore);
    }
}
