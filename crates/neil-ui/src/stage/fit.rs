//! Stage width classes and the measures of docs/design/redesign/stage-spec.md §4
//! (§4.1 width classes and lens columns, §4.2 measures).
//!
//! Next to [`crate::view::fit`]: the input is the same logical window width (CSS px). It is
//! already divided by the zoom factor, so 200% zoom at a 1440 px window arrives as 720 and
//! is `Compact`. Pure; computed from the width, never per frame.

/// Window width class of the stage.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum StageClass {
    /// Under 900.
    Compact,
    /// 900 to 1099.
    Narrow,
    /// 1100 to 1599.
    Mid,
    /// 1600 and up.
    Wide,
}

impl StageClass {
    pub const NARROW_FROM_PX: f32 = 900.0;
    pub const MID_FROM_PX: f32 = 1100.0;
    pub const WIDE_FROM_PX: f32 = 1600.0;

    pub fn of(w: f32) -> Self {
        match () {
            _ if w < Self::NARROW_FROM_PX => Self::Compact,
            _ if w < Self::MID_FROM_PX => Self::Narrow,
            _ if w < Self::WIDE_FROM_PX => Self::Mid,
            _ => Self::Wide,
        }
    }

    /// Most panes shown at once.
    pub fn panes_max(self) -> u8 {
        match self {
            Self::Compact | Self::Narrow => 1,
            Self::Mid => 2,
            Self::Wide => 3,
        }
    }

    /// Triage right column in px; `None` stacks it under the body (compact).
    pub fn right_col(self) -> Option<u32> {
        match self {
            Self::Compact => None,
            Self::Narrow => Some(340),
            Self::Mid => Some(400),
            Self::Wide => Some(440),
        }
    }

    /// Whether the peek strip shows (never in compact).
    pub fn peek(self) -> bool {
        self != Self::Compact
    }

    pub fn css(self) -> &'static str {
        match self {
            Self::Compact => "sw-compact",
            Self::Narrow => "sw-narrow",
            Self::Mid => "sw-mid",
            Self::Wide => "sw-wide",
        }
    }
}

// Measures in logical px (stage-spec.md §4.2).
pub const LINE_H: u32 = 32;
pub const PANE_HEAD_TRIAGE: u32 = 44;
pub const PANE_HEAD_FOCUS: u32 = 28;
pub const TAB_STRIP: u32 = 26;
pub const STRIP: u32 = 26;
pub const STATE_BLOCK: u32 = 52;
pub const LENS_HEAD: u32 = 36;
pub const ACTION_ROW: u32 = 36;
pub const ROW: u32 = 24;
pub const OPTION_H: u32 = 34;
pub const OPTION_H_SMALL: u32 = 28;
pub const UP_NEXT_COL: u32 = 400;
pub const FACTS_COL: u32 = 280;
pub const WATCH_SIDE_COL: u32 = 270;
pub const LENS_COL: u32 = 330;
pub const MENU: (u32, u32) = (860, 320);
pub const RESULTS_W: u32 = 720;
pub const RESULTS_ROWS: u32 = 12;
pub const NOTICE: (u32, u32) = (400, 36);
pub const MARK: u32 = 10;
pub const KIND_TAG_H: u32 = 18;
pub const PROSE_MAX: u32 = 620;
pub const CARD_PROSE_MAX: u32 = 560;

/// Width the lens columns leave for the peek (stage-spec.md §4.1).
const LENS_BASE: f32 = 360.0;
/// Least width the peek gets.
const LENS_PEEK_MIN: u32 = 360;
/// Height the lens does not give to lines (stage-spec.md §4.1).
const LENS_LINES_TOP: f32 = 104.0;

/// Columns of the sessions lens list: floor((width − 360) / 330), at least 1.
pub fn lens_cols(width: f32) -> u32 {
    let n = ((width - LENS_BASE) / LENS_COL as f32).floor();
    if n < 1.0 { 1 } else { n as u32 }
}

/// Width the peek takes beside the lens columns: the rest, at least 360.
pub fn lens_peek_w(width: f32) -> u32 {
    let rest = width - lens_cols(width) as f32 * LENS_COL as f32;
    (rest.max(0.0) as u32).max(LENS_PEEK_MIN)
}

/// Lines per lens column: floor((height − 104) / 24).
pub fn lens_lines(height: f32) -> u32 {
    let n = ((height - LENS_LINES_TOP) / ROW as f32).floor();
    if n < 0.0 { 0 } else { n as u32 }
}

/// What fits at a logical window width, for the stage.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct StageFit {
    pub class: StageClass,
    pub panes_max: u8,
    pub right_col: Option<u32>,
    /// Columns of the sessions lens list (see [`lens_cols`]).
    pub list_cols: u32,
    pub peek: bool,
    /// The width class on the stage root (`sw-*`).
    pub css: &'static str,
}

pub fn stage_fit(w: f32) -> StageFit {
    let class = StageClass::of(w);
    StageFit {
        class,
        panes_max: class.panes_max(),
        right_col: class.right_col(),
        list_cols: lens_cols(w),
        peek: class.peek(),
        css: class.css(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn boundaries() {
        use StageClass::*;
        for (w, c) in [
            (0.0, Compact),
            (899.0, Compact),
            (899.9, Compact),
            (900.0, Narrow),
            (1099.0, Narrow),
            (1099.9, Narrow),
            (1100.0, Mid),
            (1599.0, Mid),
            (1599.9, Mid),
            (1600.0, Wide),
            (3000.0, Wide),
        ] {
            assert_eq!(stage_fit(w).class, c, "{w}");
        }
    }

    #[test]
    fn per_class_values() {
        let f = |w| stage_fit(w);
        // Compact: stacked triage, one lens column, no peek.
        assert_eq!(
            (
                f(700.0).panes_max,
                f(700.0).right_col,
                f(700.0).list_cols,
                f(700.0).peek
            ),
            (1, None, 1, false)
        );
        assert_eq!(
            (
                f(899.9).panes_max,
                f(899.9).right_col,
                f(899.9).list_cols,
                f(899.9).peek
            ),
            (1, None, 1, false)
        );
        // Narrow: right column 340, columns plus peek.
        assert_eq!(
            (
                f(900.0).panes_max,
                f(900.0).right_col,
                f(900.0).list_cols,
                f(900.0).peek
            ),
            (1, Some(340), 1, true)
        );
        assert_eq!(
            (
                f(1024.0).panes_max,
                f(1024.0).right_col,
                f(1024.0).list_cols,
                f(1024.0).peek
            ),
            (1, Some(340), 2, true)
        );
        // Mid: two panes, right column 400.
        assert_eq!(
            (
                f(1200.0).panes_max,
                f(1200.0).right_col,
                f(1200.0).list_cols
            ),
            (2, Some(400), 2)
        );
        assert_eq!(
            (
                f(1440.0).panes_max,
                f(1440.0).right_col,
                f(1440.0).list_cols
            ),
            (2, Some(400), 3)
        );
        // Wide: three panes, right column 440.
        assert_eq!(
            (
                f(1700.0).panes_max,
                f(1700.0).right_col,
                f(1700.0).list_cols
            ),
            (3, Some(440), 4)
        );
        assert_eq!(
            (
                f(1920.0).panes_max,
                f(1920.0).right_col,
                f(1920.0).list_cols
            ),
            (3, Some(440), 4)
        );
    }

    #[test]
    fn lens_columns_and_peek() {
        assert_eq!((lens_cols(1024.0), lens_peek_w(1024.0)), (2, 364));
        assert_eq!((lens_cols(1440.0), lens_peek_w(1440.0)), (3, 450));
        assert_eq!((lens_cols(1920.0), lens_peek_w(1920.0)), (4, 600));
        // Compact stays at one column; the peek minimum holds.
        assert_eq!(lens_cols(400.0), 1);
        assert_eq!(lens_peek_w(400.0), 360);
    }

    #[test]
    fn lens_lines_examples() {
        assert_eq!(lens_lines(900.0), 33);
        assert_eq!(lens_lines(1080.0), 40);
    }

    #[test]
    fn zoomed_logical_width() {
        // 1440 px window at 200% zoom is 720 logical px: compact.
        assert_eq!(stage_fit(1440.0 / 2.0).class, StageClass::Compact);
    }
}
