//! The loop Neil owns (plan E1, 0.3-0.7): wake channel, input routing, hit map, cursor,
//! suspend and the headless test driver.

pub mod cursor;
pub mod hits;
pub mod input;
pub mod loop_;
pub mod suspend;
pub mod test;
pub mod wake;

pub use hits::{MouseAct, MouseIn, Target};
pub use input::Input;
pub use loop_::{Core, Fx, Program, Stats};

/// The loop's own messages and the app's plumbing (board reads, layers, quit).
#[derive(Clone, Debug)]
pub enum RtMsg {
    Quit,
    /// A fresh board read (made off the loop by a job).
    Board(std::sync::Arc<neil_board::Board>),
    /// `Esc`: close the topmost layer.
    CloseLayer,
    /// Open a layer on top of the stack.
    OpenLayer(crate::views::layers::Layer),
    /// The frame size changed.
    Resized(u16, u16),
    /// Notices, toasts and the perf overlay (4.8).
    Row(crate::views::toasts::Msg),
    /// Deep links taken from the data dir's inbox (`neil open`); empty: try the waiting ones again.
    Links(Vec<neil_core::deeplink::Link>),
}
