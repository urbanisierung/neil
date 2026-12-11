//! "Reset Neil..." (06-setup decision 2): a confirm, then the instruction to run `neil reset`.
//!
//! A running Neil holds the data dir lock, so the TUI moves nothing itself: it explains what
//! `neil reset` does and, on confirm, shows the exact command to run after quitting.

use super::Layer;
use super::help::{Doc, Row as Line, blank, clip, row, seg};
use crate::rt::Fx;
use crate::ui::{Node, Placement, Role, col};
use crate::{App, Msg as RootMsg};
use ratatui::crossterm::event::{KeyCode, KeyEvent, KeyEventKind, KeyModifiers};

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Stage {
    #[default]
    Confirm,
    Instruction,
}

#[derive(Default)]
pub struct State {
    pub stage: Stage,
    /// The instance this process runs as (`--instance NAME`).
    pub instance: Option<String>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Msg {
    Yes,
    Close,
}

fn wrap(m: Msg) -> RootMsg {
    RootMsg::Layer(super::Msg::Reset(m))
}

/// The line that tells what to do next; names the instance when there is one.
pub fn instruction(instance: Option<&str>) -> String {
    match instance {
        Some(n) => format!(
            "Quit Neil (Ctrl+Q), run: neil --instance {n} reset [--with-config], then start neil --instance {n} again."
        ),
        None => {
            "Quit Neil (Ctrl+Q), run: neil reset [--with-config], then start neil again.".into()
        }
    }
}

pub fn opened(app: &mut App, _fx: &mut Fx) {
    app.lu.reset = State {
        stage: Stage::Confirm,
        instance: neil_core::config::instance().map(String::from),
    };
}

pub fn update(app: &mut App, m: Msg, _fx: &mut Fx) {
    match m {
        Msg::Yes => app.lu.reset.stage = Stage::Instruction,
        Msg::Close => app.layers.retain(|l| *l != Layer::Reset),
    }
}

pub fn key(app: &App, k: &KeyEvent) -> Option<RootMsg> {
    if k.kind == KeyEventKind::Release
        || k.modifiers
            .intersects(KeyModifiers::CONTROL | KeyModifiers::ALT | KeyModifiers::SUPER)
    {
        return None;
    }
    let confirm = app.lu.reset.stage == Stage::Confirm;
    match k.code {
        KeyCode::Enter | KeyCode::Char('y') if confirm => Some(wrap(Msg::Yes)),
        KeyCode::Enter | KeyCode::Char('q') if !confirm => Some(wrap(Msg::Close)),
        KeyCode::Char('n') => Some(wrap(Msg::Close)),
        _ => None,
    }
}

pub fn paste(_app: &App, _s: String) -> Option<RootMsg> {
    None
}

fn para(t: &str, w: usize, role: Role, v: &mut Vec<Line>) {
    let mut cur = String::new();
    for word in t.split_whitespace() {
        if !cur.is_empty() && cur.chars().count() + 1 + word.chars().count() > w {
            v.push(row(vec![seg(std::mem::take(&mut cur), role)]));
        }
        if !cur.is_empty() {
            cur.push(' ');
        }
        cur.push_str(word);
    }
    if !cur.is_empty() {
        v.push(row(vec![seg(cur, role)]));
    }
}

pub fn view(app: &App) -> Node<RootMsg> {
    let st = &app.lu.reset;
    let w = usize::from(app.cols.saturating_sub(8).clamp(20, 64));
    let mut v: Vec<Line> = vec![];
    let hint = match st.stage {
        Stage::Confirm => {
            para(
                "This starts Neil from scratch. `neil reset` moves the data folder (sessions, \
                 history, saved choices) to a .bak-<time> folder next to it. Nothing is deleted, \
                 and the config file stays unless you add --with-config.",
                w,
                Role::Fg,
                &mut v,
            );
            v.push(blank());
            para(
                "Neil cannot do this while it runs: it holds the data folder.",
                w,
                Role::Muted,
                &mut v,
            );
            "Enter show how  Esc cancel"
        }
        Stage::Instruction => {
            para(
                &instruction(st.instance.as_deref()),
                w,
                Role::Accent,
                &mut v,
            );
            v.push(blank());
            para(
                "Nothing has been moved yet. `neil reset` only renames the folder, so you can move it back.",
                w,
                Role::Muted,
                &mut v,
            );
            "Enter close  Esc close"
        }
    };
    let h = 10usize.min(usize::from(app.rows.saturating_sub(4)).max(6));
    v.truncate(h - 1);
    while v.len() < h - 1 {
        v.push(blank());
    }
    v.push(row(vec![seg(clip(hint, w), Role::Muted)]));
    col(
        "border rounded bg-surface2 px-1",
        [col(&format!("w-{w} h-{h}"), [Node::leaf("grow", Doc(v))])],
    )
    .title("Reset Neil")
    .overlay(Placement::Center)
    .trap(|k| (k.code == KeyCode::Esc && k.modifiers.is_empty()).then(|| wrap(Msg::Close)))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_instruction_names_the_instance_only_when_there_is_one() {
        assert_eq!(
            instruction(None),
            "Quit Neil (Ctrl+Q), run: neil reset [--with-config], then start neil again."
        );
        let t = instruction(Some("work"));
        assert!(
            t.contains("neil --instance work reset [--with-config]"),
            "{t}"
        );
        assert!(t.ends_with("neil --instance work again."), "{t}");
    }
}
