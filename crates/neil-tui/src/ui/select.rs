//! One-of-n picker with type-to-filter, over [`super::vlist`]. Phase 4 (4.3).
//!
//! The model side ([`Select`]) owns the items, the filter text, the highlight and the scroll
//! state; `key` turns a legacy-terminal key into a [`Pick`]. The leaf side ([`Select::paint`]
//! / [`Select::node`]) draws the filtered rows through a `VList`, so a long list costs
//! O(viewport). Used for the profile list and the group picker of the new-session wizard.

use super::vlist::{ListState, RowFn, VList, nav};
use super::{Node, RenderCx, Role, Widget};
use ratatui::buffer::Buffer;
use ratatui::crossterm::event::{KeyCode, KeyEvent, KeyModifiers};
use ratatui::layout::{Direction, Rect};
use std::rc::Rc;

/// One choice: what is shown and filtered on, and a dim tag after it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Item {
    pub label: String,
    pub tag: String,
}

impl Item {
    pub fn new(label: impl Into<String>, tag: impl Into<String>) -> Self {
        Self {
            label: label.into(),
            tag: tag.into(),
        }
    }
}

/// What a key did to the picker.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Pick {
    /// Not a picker key.
    Ignored,
    /// The highlight moved.
    Moved,
    /// The filter text changed.
    Filtered,
    /// Enter: the chosen item (index into the items given to [`Select::new`]).
    Chosen(usize),
    /// Esc.
    Cancel,
}

/// The picker's model (cloning shares the scroll state).
#[derive(Clone, Debug)]
pub struct Select {
    items: Rc<Vec<Item>>,
    filter: String,
    /// Indices into `items` that match `filter`, in item order.
    shown: Vec<usize>,
    /// Highlight: index into `shown`.
    sel: usize,
    state: Rc<ListState>,
}

impl Default for Select {
    fn default() -> Self {
        Self::new(Vec::new())
    }
}

impl Select {
    pub fn new(items: Vec<Item>) -> Self {
        let shown = (0..items.len()).collect();
        Self {
            items: Rc::new(items),
            filter: String::new(),
            shown,
            sel: 0,
            state: ListState::new(),
        }
    }

    /// Items that are just labels.
    pub fn labels<S: Into<String>>(it: impl IntoIterator<Item = S>) -> Self {
        Self::new(it.into_iter().map(|s| Item::new(s, "")).collect())
    }

    pub fn filter(&self) -> &str {
        &self.filter
    }
    /// Rows matching the filter.
    pub fn len(&self) -> usize {
        self.shown.len()
    }
    pub fn is_empty(&self) -> bool {
        self.shown.is_empty()
    }
    /// The highlighted row (index into the filtered rows).
    pub fn highlight(&self) -> usize {
        self.sel
    }
    /// Labels of the rows shown, in order.
    pub fn shown_labels(&self) -> Vec<&str> {
        self.shown
            .iter()
            .map(|&i| self.items[i].label.as_str())
            .collect()
    }
    /// The highlighted item and its index among all items.
    pub fn current(&self) -> Option<(usize, &Item)> {
        let &i = self.shown.get(self.sel)?;
        Some((i, &self.items[i]))
    }

    /// Highlights filtered row `i` (a click); out of range is ignored.
    pub fn highlight_row(&mut self, i: usize) {
        if i < self.shown.len() {
            self.sel = i;
            self.state.follow();
        }
    }

    /// Scrolls the list by `d` rows (the wheel); the highlight stays.
    pub fn scroll(&self, d: i32) {
        self.state.scroll(d);
    }

    /// Sets the filter text and re-filters; the highlight stays on the same item if it
    /// still matches, else goes to the first row.
    pub fn set_filter(&mut self, s: &str) {
        let keep = self.shown.get(self.sel).copied();
        self.filter = s.to_string();
        let needle = s.trim().to_lowercase();
        self.shown = (0..self.items.len())
            .filter(|&i| needle.is_empty() || self.items[i].label.to_lowercase().contains(&needle))
            .collect();
        self.sel = keep
            .and_then(|k| self.shown.iter().position(|&i| i == k))
            .unwrap_or(0);
        self.state.follow();
    }

    /// Handles a legacy-terminal key: Up/Down/PageUp/PageDown/Home/End move; printable
    /// characters and Backspace edit the filter; Enter chooses; Esc cancels. (`j`/`k` are
    /// text here: a filter must be typeable.)
    pub fn key(&mut self, k: &KeyEvent) -> Pick {
        let mods = k.modifiers;
        if mods.intersects(KeyModifiers::CONTROL | KeyModifiers::ALT | KeyModifiers::SUPER) {
            return Pick::Ignored;
        }
        match k.code {
            KeyCode::Esc => Pick::Cancel,
            KeyCode::Enter => self
                .current()
                .map_or(Pick::Ignored, |(i, _)| Pick::Chosen(i)),
            KeyCode::Backspace => {
                let mut f = self.filter.clone();
                if f.pop().is_none() {
                    return Pick::Ignored;
                }
                self.set_filter(&f);
                Pick::Filtered
            }
            KeyCode::Char(c) => {
                let mut f = self.filter.clone();
                f.push(c);
                self.set_filter(&f);
                Pick::Filtered
            }
            KeyCode::Up
            | KeyCode::Down
            | KeyCode::PageUp
            | KeyCode::PageDown
            | KeyCode::Home
            | KeyCode::End => match nav(k, self.sel, self.shown.len(), self.state.rows()) {
                Some(n) => {
                    self.sel = n;
                    self.state.follow();
                    Pick::Moved
                }
                None => Pick::Ignored,
            },
            _ => Pick::Ignored,
        }
    }

    /// Paints the filtered rows into `area` (hit id `id`, items carry their filtered row).
    pub fn paint(&self, id: &'static str, area: Rect, buf: &mut Buffer, cx: &RenderCx<'_>) {
        let (items, shown) = (self.items.clone(), Rc::new(self.shown.clone()));
        let row: Rc<RowFn> = Rc::new(
            move |i, a: Rect, b: &mut Buffer, cx: &RenderCx<'_>, sel: bool| {
                let it = &items[shown[i]];
                let base = cx.style();
                let w = usize::from(a.width);
                let st = if sel {
                    base.bg(cx.theme.color(Role::Selection))
                } else {
                    base
                };
                let marker = if sel { "› " } else { "  " };
                let (x, _) = b.set_stringn(a.x, a.y, marker, w, st);
                let used = usize::from(x - a.x);
                let (x, _) = b.set_stringn(x, a.y, &it.label, w.saturating_sub(used), st);
                if !it.tag.is_empty() {
                    let used = usize::from(x - a.x) + 2;
                    b.set_stringn(
                        x + 2,
                        a.y,
                        &it.tag,
                        w.saturating_sub(used),
                        st.fg(cx.theme.color(Role::Muted)),
                    );
                }
            },
        );
        let list: VList<usize> = VList::new(
            id,
            self.shown.len(),
            self.sel,
            self.state.clone(),
            row,
            Rc::new(|i| i),
        );
        // `VList::on_key` is not used (its `j`/`k` would eat filter text), only its painter.
        Widget::<usize>::render(&list, area, buf, cx);
    }

    /// The picker as a leaf node (grows into the space it is given).
    pub fn node<M: Clone + 'static>(&self, id: &'static str) -> Node<M> {
        Node::leaf(
            "grow",
            Leaf {
                id,
                sel: self.clone(),
            },
        )
    }
}

struct Leaf {
    id: &'static str,
    sel: Select,
}

impl<M> Widget<M> for Leaf {
    fn render(&self, area: Rect, buf: &mut Buffer, cx: &RenderCx<'_>) {
        self.sel.paint(self.id, area, buf, cx);
    }
    fn intrinsic(&self, _: Direction) -> u16 {
        0
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn key(c: KeyCode) -> KeyEvent {
        KeyEvent::new(c, KeyModifiers::NONE)
    }

    fn demo() -> Select {
        Select::new(vec![
            Item::new("work", "Work"),
            Item::new("personal", ""),
            Item::new("oss", ""),
        ])
    }

    #[test]
    fn filter_narrows_and_keeps_highlight_item() {
        let mut s = demo();
        s.key(&key(KeyCode::Down));
        assert_eq!(s.current().unwrap().1.label, "personal");
        assert_eq!(s.key(&key(KeyCode::Char('o'))), Pick::Filtered);
        assert_eq!(s.shown_labels(), ["work", "personal", "oss"]);
        s.key(&key(KeyCode::Backspace));
        s.key(&key(KeyCode::Char('r')));
        assert_eq!(s.shown_labels(), ["work", "personal"]);
        assert_eq!(s.current().unwrap().1.label, "personal");
        s.key(&key(KeyCode::Backspace));
        assert_eq!(s.len(), 3);
        assert_eq!(s.key(&key(KeyCode::Backspace)), Pick::Ignored);
    }

    #[test]
    fn enter_chooses_original_index_and_esc_cancels() {
        let mut s = demo();
        s.key(&key(KeyCode::Char('o')));
        s.key(&key(KeyCode::Char('s')));
        assert_eq!(s.shown_labels(), ["oss"]);
        assert_eq!(s.key(&key(KeyCode::Enter)), Pick::Chosen(2));
        assert_eq!(s.key(&key(KeyCode::Esc)), Pick::Cancel);
    }

    #[test]
    fn nothing_matches_chooses_nothing_and_jk_are_text() {
        let mut s = demo();
        s.key(&key(KeyCode::Char('j')));
        assert_eq!(s.filter(), "j");
        assert!(s.is_empty());
        assert_eq!(s.key(&key(KeyCode::Enter)), Pick::Ignored);
        assert_eq!(s.key(&key(KeyCode::Down)), Pick::Moved);
    }

    #[test]
    fn navigation_clamps() {
        let mut s = demo();
        s.key(&key(KeyCode::Up));
        assert_eq!(s.highlight(), 0);
        s.key(&key(KeyCode::End));
        assert_eq!(s.highlight(), 2);
        s.key(&key(KeyCode::Down));
        assert_eq!(s.highlight(), 2);
        s.key(&key(KeyCode::Home));
        assert_eq!(s.highlight(), 0);
        let ctrl = KeyEvent::new(KeyCode::Char('n'), KeyModifiers::CONTROL);
        assert_eq!(s.key(&ctrl), Pick::Ignored);
    }
}
