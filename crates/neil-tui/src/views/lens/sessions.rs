//! Sessions lens (3.1): Needs you, the stale fold, groups, title rows, marks and bulk acts.
//! All of it is the reducer's (`neil_ui::stage::lens`, `LensId::Sessions`).

use super::host;
use crate::ui::Node;
use crate::{App, Msg as RootMsg};

pub use super::host::In as Msg;

pub fn view(app: &App) -> Node<RootMsg> {
    host::view(app, "Sessions")
}
