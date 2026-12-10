//! Capabilities dialog. Phase 4 (4.2); lane S4a. Stub.
use crate::rt::Fx;
use crate::ui::{Node, col, modal};
use crate::{App, Msg as RootMsg};

pub fn opened(_app: &mut App, _fx: &mut Fx) {}
pub fn view(_app: &App) -> Node<RootMsg> {
    modal(
        "Capabilities",
        col("w-44 py-1", []),
        RootMsg::Rt(crate::rt::RtMsg::CloseLayer),
    )
}
