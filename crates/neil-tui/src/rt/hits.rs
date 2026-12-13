//! The hit map and the mouse (plan 0.5).
//!
//! Widgets record what their regions mean while they render ([`push`]); the loop keeps the
//! map of the last frame and turns crossterm mouse events into [`MouseIn`] values against it
//! ([`Mouse::feed`]): click (with double and triple counts), right click, wheel, drag with
//! capture, and hover when motion is asked for. Regions on a higher layer win; inside a
//! layer the last pushed wins. A [`Target::block`] region swallows the pointer (a modal).

use cascivo_tui::events::ClickCounter;
use ratatui::crossterm::event::{KeyModifiers, MouseButton, MouseEvent, MouseEventKind};
use ratatui::layout::{Position, Rect};
use std::borrow::Cow;
use std::cell::RefCell;
use std::time::{Duration, Instant};

/// Two clicks on the same target within this time count as a double click.
pub const MULTI_CLICK: Duration = Duration::from_millis(400);

/// What a screen region means to the mouse.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Target {
    /// The area or node: `"stage.list"`, `"left"`, a cascivo focus id.
    pub id: Cow<'static, str>,
    /// The row or item inside it.
    pub item: Option<usize>,
    /// Pressing here starts a drag that captures the pointer until release (borders,
    /// scroll bars, terminal selection).
    pub drag: bool,
}

impl Target {
    pub fn new(id: impl Into<Cow<'static, str>>) -> Self {
        Self {
            id: id.into(),
            item: None,
            drag: false,
        }
    }
    pub fn item(mut self, i: usize) -> Self {
        self.item = Some(i);
        self
    }
    pub fn draggable(mut self) -> Self {
        self.drag = true;
        self
    }
    /// A region that swallows the pointer (the area of a modal layer).
    pub fn block() -> Self {
        Self::new("")
    }
    pub fn is_block(&self) -> bool {
        self.id.is_empty()
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
struct Region {
    rect: Rect,
    layer: u8,
    target: Target,
}

/// The regions of one frame.
#[derive(Clone, Debug, Default)]
pub struct HitMap {
    regions: Vec<Region>,
}

impl HitMap {
    /// The topmost region at a cell: highest layer, then the last pushed.
    pub fn at(&self, x: u16, y: u16) -> Option<&Target> {
        let p = Position::new(x, y);
        self.regions
            .iter()
            .enumerate()
            .filter(|(_, r)| r.rect.contains(p))
            .max_by_key(|(i, r)| (r.layer, *i))
            .map(|(_, r)| &r.target)
    }
    /// The layer of the topmost region at a cell (0 where nothing is).
    pub fn layer_at(&self, x: u16, y: u16) -> u8 {
        let p = Position::new(x, y);
        self.regions
            .iter()
            .filter(|r| r.rect.contains(p))
            .map(|r| r.layer)
            .max()
            .unwrap_or(0)
    }
    pub fn len(&self) -> usize {
        self.regions.len()
    }
    pub fn is_empty(&self) -> bool {
        self.regions.is_empty()
    }
}

#[derive(Default)]
struct Recorder {
    map: HitMap,
    layer: u8,
}

thread_local! {
    static FRAME: RefCell<Recorder> = RefCell::new(Recorder::default());
}

/// Starts recording a frame (the loop calls it before rendering).
pub fn begin_frame() {
    FRAME.with(|f| *f.borrow_mut() = Recorder::default());
}

/// Ends the frame and hands its map to the loop.
pub fn end_frame() -> HitMap {
    FRAME.with(|f| std::mem::take(&mut *f.borrow_mut()).map)
}

/// Records a region of the frame being rendered, on the current layer.
pub fn push(rect: Rect, target: Target) {
    if rect.is_empty() {
        return;
    }
    FRAME.with(|f| {
        let mut f = f.borrow_mut();
        let layer = f.layer;
        f.map.regions.push(Region {
            rect,
            layer,
            target,
        });
    });
}

/// Sets the layer later [`push`]es use; returns the previous one. Overlays render on a
/// higher layer and restore the old one when done.
pub fn set_layer(layer: u8) -> u8 {
    FRAME.with(|f| std::mem::replace(&mut f.borrow_mut().layer, layer))
}

/// What the pointer did, resolved against the last frame.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum MouseAct {
    /// Left press; `count` 1, 2 or 3 (double, triple click).
    Click {
        count: u8,
    },
    Right,
    /// Wheel notches: positive down.
    Wheel(i16),
    /// A press on a draggable target; the target is captured until [`MouseAct::DragEnd`].
    DragStart,
    /// The captured drag moved; `from` is where it started.
    Drag {
        from: (u16, u16),
    },
    DragEnd {
        from: (u16, u16),
    },
    /// Motion without a button (only when asked for, see [`Mouse::motion`]).
    Hover,
}

/// A pointer event for the app: what happened, where, on what.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct MouseIn {
    pub act: MouseAct,
    pub x: u16,
    pub y: u16,
    /// The target under the pointer, or the captured one during a drag. `None` on empty
    /// space and on a blocking region.
    pub target: Option<Target>,
    pub mods: KeyModifiers,
}

/// The pointer state between events.
#[derive(Debug)]
pub struct Mouse {
    /// Multi-click counting is the kit's; `None` on empty space never chains.
    clicks: ClickCounter<Target>,
    /// The clock origin for `clicks` (the first press).
    epoch: Option<Instant>,
    capture: Option<(Target, (u16, u16))>,
    /// Report motion without a button as [`MouseAct::Hover`].
    pub motion: bool,
}

impl Default for Mouse {
    fn default() -> Self {
        Self {
            clicks: ClickCounter::with_interval(MULTI_CLICK),
            epoch: None,
            capture: None,
            motion: false,
        }
    }
}

impl Mouse {
    /// Whether a drag holds the pointer.
    pub fn captured(&self) -> bool {
        self.capture.is_some()
    }

    /// Resolves one crossterm mouse event against `map`; `None` when it means nothing.
    pub fn feed(&mut self, ev: MouseEvent, map: &HitMap, now: Instant) -> Option<MouseIn> {
        let (x, y) = (ev.column, ev.row);
        let under = map.at(x, y).filter(|t| !t.is_block()).cloned();
        let out = |act, target| {
            Some(MouseIn {
                act,
                x,
                y,
                target,
                mods: ev.modifiers,
            })
        };
        match ev.kind {
            MouseEventKind::Down(MouseButton::Left) => {
                if let Some(t) = under.as_ref().filter(|t| t.drag) {
                    self.capture = Some((t.clone(), (x, y)));
                    self.clicks.reset();
                    return out(MouseAct::DragStart, under);
                }
                let count = match &under {
                    Some(u) => {
                        let epoch = *self.epoch.get_or_insert(now);
                        let at = now.saturating_duration_since(epoch);
                        self.clicks.count(ev.kind, u.clone(), at)
                    }
                    None => {
                        self.clicks.reset();
                        1
                    }
                };
                out(MouseAct::Click { count }, under)
            }
            MouseEventKind::Drag(MouseButton::Left) => {
                let (t, from) = self.capture.clone()?;
                out(MouseAct::Drag { from }, Some(t))
            }
            MouseEventKind::Up(MouseButton::Left) => {
                let (t, from) = self.capture.take()?;
                out(MouseAct::DragEnd { from }, Some(t))
            }
            MouseEventKind::Down(MouseButton::Right) => out(MouseAct::Right, under),
            MouseEventKind::ScrollDown => out(MouseAct::Wheel(1), under),
            MouseEventKind::ScrollUp => out(MouseAct::Wheel(-1), under),
            MouseEventKind::Moved if self.motion && self.capture.is_none() => {
                out(MouseAct::Hover, under)
            }
            _ => None,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn ev(kind: MouseEventKind, x: u16, y: u16) -> MouseEvent {
        MouseEvent {
            kind,
            column: x,
            row: y,
            modifiers: KeyModifiers::NONE,
        }
    }
    fn map() -> HitMap {
        begin_frame();
        push(Rect::new(0, 0, 40, 20), Target::new("list"));
        for i in 0..20 {
            push(Rect::new(0, i, 40, 1), Target::new("list").item(i as usize));
        }
        push(Rect::new(40, 0, 1, 20), Target::new("border").draggable());
        let old = set_layer(1);
        push(Rect::new(10, 5, 10, 5), Target::block());
        push(Rect::new(12, 6, 6, 1), Target::new("popup.ok"));
        set_layer(old);
        // Pushed later but on the lower layer: never above the popup.
        push(Rect::new(0, 0, 40, 20), Target::new("late"));
        end_frame()
    }

    #[test]
    fn topmost_layer_wins_then_last_pushed() {
        let m = map();
        assert_eq!(m.at(13, 6).unwrap().id, "popup.ok");
        assert!(m.at(11, 8).unwrap().is_block());
        assert_eq!(m.at(2, 15).unwrap().id, "late");
        assert_eq!(m.layer_at(11, 8), 1);
        assert_eq!(m.at(60, 1), None);
    }

    #[test]
    fn click_double_click_and_blocked_click() {
        let m = map();
        let mut mouse = Mouse::default();
        let t0 = Instant::now();
        // the `late` region covers rows; use the popup and blocked region instead
        let a = mouse
            .feed(ev(MouseEventKind::Down(MouseButton::Left), 13, 6), &m, t0)
            .unwrap();
        assert_eq!(a.act, MouseAct::Click { count: 1 });
        let b = mouse
            .feed(
                ev(MouseEventKind::Down(MouseButton::Left), 14, 6),
                &m,
                t0 + Duration::from_millis(200),
            )
            .unwrap();
        assert_eq!(b.act, MouseAct::Click { count: 2 });
        let c = mouse
            .feed(
                ev(MouseEventKind::Down(MouseButton::Left), 14, 6),
                &m,
                t0 + Duration::from_millis(2000),
            )
            .unwrap();
        assert_eq!(c.act, MouseAct::Click { count: 1 });
        let blocked = mouse
            .feed(ev(MouseEventKind::Down(MouseButton::Left), 11, 8), &m, t0)
            .unwrap();
        assert_eq!(blocked.target, None);
    }

    #[test]
    fn triple_click_then_starts_over_and_empty_space_never_chains() {
        let m = map();
        let mut mouse = Mouse::default();
        let t0 = Instant::now();
        let ms = Duration::from_millis;
        let down = |mouse: &mut Mouse, x, y, t| {
            mouse
                .feed(ev(MouseEventKind::Down(MouseButton::Left), x, y), &m, t)
                .unwrap()
                .act
        };
        let counts: Vec<_> = (0..4)
            .map(|i| down(&mut mouse, 13, 6, t0 + ms(100 * i)))
            .collect();
        let c = |count| MouseAct::Click { count };
        assert_eq!(counts, [c(1), c(2), c(3), c(1)]);
        // a press on nothing, then on nothing again: never a double click
        assert_eq!(down(&mut mouse, 60, 1, t0 + ms(500)), c(1));
        assert_eq!(down(&mut mouse, 60, 1, t0 + ms(550)), c(1));
        // a drag start forgets the last press
        down(&mut mouse, 13, 6, t0 + ms(600));
        assert_eq!(down(&mut mouse, 40, 3, t0 + ms(650)), MouseAct::DragStart);
        mouse.feed(
            ev(MouseEventKind::Up(MouseButton::Left), 40, 3),
            &m,
            t0 + ms(660),
        );
        assert_eq!(down(&mut mouse, 13, 6, t0 + ms(700)), c(1));
    }

    #[test]
    fn drag_captures_until_release() {
        let m = map();
        let mut mouse = Mouse::default();
        let t = Instant::now();
        let s = mouse
            .feed(ev(MouseEventKind::Down(MouseButton::Left), 40, 3), &m, t)
            .unwrap();
        assert_eq!(s.act, MouseAct::DragStart);
        // far outside the border: still the border's drag
        let d = mouse
            .feed(ev(MouseEventKind::Drag(MouseButton::Left), 70, 3), &m, t)
            .unwrap();
        assert_eq!(d.act, MouseAct::Drag { from: (40, 3) });
        assert_eq!(d.target.unwrap().id, "border");
        let e = mouse
            .feed(ev(MouseEventKind::Up(MouseButton::Left), 70, 3), &m, t)
            .unwrap();
        assert_eq!(e.act, MouseAct::DragEnd { from: (40, 3) });
        assert!(!mouse.captured());
        assert_eq!(
            mouse.feed(ev(MouseEventKind::Drag(MouseButton::Left), 71, 3), &m, t),
            None
        );
    }

    #[test]
    fn wheel_right_and_motion() {
        let m = map();
        let mut mouse = Mouse::default();
        let t = Instant::now();
        let w = mouse
            .feed(ev(MouseEventKind::ScrollDown, 2, 3), &m, t)
            .unwrap();
        assert_eq!(w.act, MouseAct::Wheel(1));
        let r = mouse
            .feed(ev(MouseEventKind::Down(MouseButton::Right), 13, 6), &m, t)
            .unwrap();
        assert_eq!(
            (r.act, r.target.unwrap().id),
            (MouseAct::Right, "popup.ok".into())
        );
        assert_eq!(mouse.feed(ev(MouseEventKind::Moved, 2, 3), &m, t), None);
        mouse.motion = true;
        assert_eq!(
            mouse
                .feed(ev(MouseEventKind::Moved, 2, 3), &m, t)
                .unwrap()
                .act,
            MouseAct::Hover
        );
    }
}
