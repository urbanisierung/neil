//! The hardware cursor (plan 0.6). A leaf that edits text asks for the cursor while it
//! renders ([`request`]); the loop places it after the frame, or hides it when nobody asked.
//! Shapes and their DECSCUSR bytes are the kit's ([`cascivo_tui::set_cursor_shape`]); Neil's
//! cursors never blink.

use ratatui::layout::Position;
use std::cell::Cell;

/// Cursor shape (DECSCUSR): the kit's.
pub use cascivo_tui::CursorShape as Shape;

/// Where the cursor goes for this frame.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Cursor {
    pub at: Position,
    pub shape: Shape,
}

thread_local! {
    static REQ: Cell<Option<Cursor>> = const { Cell::new(None) };
}

/// Starts a frame: no cursor until a leaf asks.
pub fn begin_frame() {
    REQ.with(|r| r.set(None));
}

/// Asks for the cursor at a cell for the frame being rendered (the last request wins).
pub fn request(at: Position, shape: Shape) {
    REQ.with(|r| r.set(Some(Cursor { at, shape })));
}

/// The request of the frame just rendered.
pub fn take() -> Option<Cursor> {
    REQ.with(Cell::take)
}

/// Writes the shape (steady, never blinking). The kit flushes `w`: inside a frame `w` is
/// the held writer, so the bytes still go out with the frame.
pub fn write_shape(w: &mut impl std::io::Write, shape: Shape) -> std::io::Result<()> {
    cascivo_tui::set_cursor_shape(w, shape, false)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::rt::test::TestLoop;
    use crate::rt::{Fx, Program};
    use crate::ui::{Node, RenderCx, Widget, col};
    use ratatui::buffer::Buffer;
    use ratatui::layout::Rect;

    struct Field;
    impl<M> Widget<M> for Field {
        fn render(&self, area: Rect, _: &mut Buffer, _: &RenderCx<'_>) {
            request(Position::new(area.x + 3, area.y), Shape::Bar);
        }
    }
    struct App(bool);
    impl Program for App {
        type Msg = bool;
        fn update(&mut self, m: bool, _: &mut Fx) {
            self.0 = m;
        }
        fn view(&self) -> Node<bool> {
            if self.0 {
                col("border", [Node::leaf("h-1", Field)])
            } else {
                col("border", [])
            }
        }
    }

    #[test]
    fn shapes_are_steady_decscusr() {
        for (shape, seq) in [
            (Shape::Bar, "\x1b[6 q"),
            (Shape::Block, "\x1b[2 q"),
            (Shape::Underline, "\x1b[4 q"),
        ] {
            let mut w = Vec::new();
            write_shape(&mut w, shape).unwrap();
            assert_eq!(String::from_utf8(w).unwrap(), seq);
        }
    }

    #[test]
    fn the_request_reaches_the_frame_and_lapses_without_one() {
        let mut t = TestLoop::new(App(true), 20, 4);
        assert_eq!(
            t.core.cursor(),
            Some(Cursor {
                at: Position::new(4, 1),
                shape: Shape::Bar
            })
        );
        t.msg(false);
        assert_eq!(t.core.cursor(), None);
        // a real frame places it
        let mut term = ratatui::Terminal::new(ratatui::backend::TestBackend::new(20, 4)).unwrap();
        t.msg(true);
        crate::rt::loop_::Screen::frame(&mut term, &mut t.core).unwrap();
        assert_eq!(term.get_cursor_position().unwrap(), Position::new(4, 1));
    }
}
