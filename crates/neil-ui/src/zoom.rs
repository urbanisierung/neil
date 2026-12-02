//! Zoom: one scale for the whole window. blitz's shell zooms the document itself on
//! `Ctrl+=` / `Ctrl+-` / `Ctrl+0` (±0.1 per press, physical keys) and offers no way to read
//! or set that value, so this module replays the same arithmetic in whole percent and the
//! model holds the result (`UiState::zoom`). Every px-based layout decision (`view::fit`,
//! `term_grid`, rail paging, footer fitting, wheel routing by x) is then made in *logical
//! units at 100 %*: the window size is divided by the zoom (`logical`) and the constants stay
//! the CSS ones. There is no second scale constant anywhere.

/// Zoom in percent. Default 100.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub struct Zoom(pub u16);

impl Default for Zoom {
    fn default() -> Self {
        Self(100)
    }
}

/// Step per key press, as in blitz (0.1).
pub const STEP: u16 = 10;
/// Supported range. blitz itself has no limit, so a press past the range is still applied
/// by the renderer; the layout maths clamp to [`MIN_MATH`, `MAX_MATH`] and the toast says so.
pub const MIN: u16 = 80;
pub const MAX: u16 = 200;
const MIN_MATH: u16 = 30;
const MAX_MATH: u16 = 500;

impl Zoom {
    pub fn percent(self) -> u16 {
        self.0
    }
    pub fn factor(self) -> f32 {
        f32::from(self.0.clamp(MIN_MATH, MAX_MATH)) / 100.0
    }
    pub fn zoom_in(self) -> Self {
        Self((self.0 + STEP).min(MAX_MATH + STEP))
    }
    pub fn zoom_out(self) -> Self {
        Self(self.0.saturating_sub(STEP).max(MIN_MATH - STEP))
    }
    pub fn reset(self) -> Self {
        Self::default()
    }
    pub fn in_range(self) -> bool {
        (MIN..=MAX).contains(&self.0)
    }
    /// Toast text for the new level.
    pub fn label(self) -> String {
        if self.in_range() {
            format!("Zoom {}%", self.0)
        } else {
            format!("Zoom {}% — outside {MIN}–{MAX}%, Ctrl+0 resets", self.0)
        }
    }
}

/// A window's physical size in logical px at 100 %: what every layout decision uses.
pub fn logical(w: f32, h: f32, z: Zoom) -> (f32, f32) {
    (w / z.factor(), h / z.factor())
}

/// A pointer x in window logical px to the same position at 100 % zoom.
pub fn unzoom(x: f32, z: Zoom) -> f32 {
    x / z.factor()
}
