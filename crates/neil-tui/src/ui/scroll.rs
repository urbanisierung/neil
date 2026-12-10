//! A scroll view over shared lines (help, memory, logs): paints the window, wheel and keys
//! move it. Plan 0.8.

use super::vlist::ListState;
use super::{RenderCx, Widget};
use crate::rt::hits::{self, Target};
use ratatui::buffer::Buffer;
use ratatui::crossterm::event::{KeyCode, KeyEvent};
use ratatui::layout::{Direction, Rect};
use std::borrow::Cow;
use std::rc::Rc;
use std::sync::Arc;

pub struct ScrollView<M> {
    pub id: Cow<'static, str>,
    pub lines: Arc<[String]>,
    pub state: Rc<ListState>,
    /// The message after a scroll key (the model redraws; the state already moved).
    pub moved: M,
}

impl<M: Clone> Widget<M> for ScrollView<M> {
    fn render(&self, area: Rect, buf: &mut Buffer, cx: &RenderCx<'_>) {
        hits::push(area, Target::new(self.id.clone()));
        let st = cx.style();
        let top = self.state.top();
        let range = self.state.window(self.lines.len(), area.height, top);
        for (y, i) in range.enumerate() {
            buf.set_stringn(
                area.x,
                area.y + y as u16,
                &self.lines[i],
                usize::from(area.width),
                st,
            );
        }
    }
    fn intrinsic(&self, _: Direction) -> u16 {
        0
    }
    fn focusable(&self) -> bool {
        true
    }
    fn on_key(&self, key: &KeyEvent) -> Option<M> {
        let page = i32::from(self.state.rows().max(1));
        let d = match key.code {
            KeyCode::Char('j') | KeyCode::Down => 1,
            KeyCode::Char('k') | KeyCode::Up => -1,
            KeyCode::PageDown | KeyCode::Char(' ') => page,
            KeyCode::PageUp => -page,
            KeyCode::Home | KeyCode::Char('g') => i32::MIN / 2,
            KeyCode::End | KeyCode::Char('G') => i32::MAX / 2,
            _ => return None,
        };
        self.state.scroll(d);
        Some(self.moved.clone())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::rt::test::text_of;
    use crate::ui::{Node, Theme, render};
    use ratatui::crossterm::event::KeyModifiers;

    #[test]
    fn keys_scroll_and_clamp() {
        let lines: Arc<[String]> = (0..50).map(|i| format!("line {i}")).collect();
        let st = ListState::new();
        let v = ScrollView {
            id: "s".into(),
            lines,
            state: st.clone(),
            moved: (),
        };
        let area = Rect::new(0, 0, 10, 5);
        let draw = |v: ScrollView<()>| {
            let mut b = Buffer::empty(area);
            let n: Node<()> = Node::leaf("grow", v);
            render(&n, area, &mut b, &Theme::default(), None).unwrap();
            text_of(&b)
        };
        let k = |c| KeyEvent::new(c, KeyModifiers::NONE);
        assert_eq!(
            <ScrollView<()> as Widget<()>>::on_key(&v, &k(KeyCode::End)),
            Some(())
        );
        let t = draw(v);
        assert!(t.ends_with("line 49\n"), "{t}");
        let v2 = ScrollView {
            id: "s".into(),
            lines: (0..50).map(|i| format!("line {i}")).collect(),
            state: st,
            moved: (),
        };
        <ScrollView<()> as Widget<()>>::on_key(&v2, &k(KeyCode::Home));
        assert!(draw(v2).starts_with("line 0\n"));
    }
}
