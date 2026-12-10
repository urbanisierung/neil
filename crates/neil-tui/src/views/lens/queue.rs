//! Queue lens (3.1): the queue in rank order, one line a row, then Handled. All of it is the
//! reducer's (`neil_ui::stage::lens`, `LensId::Queue`); this file names the lens for the Stage.

use super::host;
use crate::ui::Node;
use crate::{App, Msg as RootMsg};

pub use super::host::In as Msg;

pub fn view(app: &App) -> Node<RootMsg> {
    host::view(app, "Queue")
}
