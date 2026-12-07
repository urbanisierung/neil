//! Stage width classes and the round 3 §2.2 measures (docs/design/redesign/round3.md).
//!
//! Next to [`crate::view::fit`]: the input is the same logical window width (CSS px). It is
//! already divided by the zoom factor, so 200% zoom at a 1440 px window arrives as 720 and
//! is `Compact`. Pure; computed from the width, never per frame.

/// Window width class of the stage.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum StageClass {
    /// Under 760.
    Compact,
    /// 760 to 1099.
    Narrow,
    /// 1100 to 1599.
    Mid,
    /// 1600 and up.
    Wide,
}

impl StageClass {
    pub const NARROW_FROM_PX: f32 = 760.0;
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

    /// Triage right column in px; `None` stacks it under the body.
    pub fn right_col(self) -> Option<u32> {
        match self {
            Self::Compact | Self::Narrow => None,
            Self::Mid => Some(400),
            Self::Wide => Some(440),
        }
    }

    /// Columns of the sessions lens list.
    pub fn list_cols(self) -> u8 {
        match self {
            Self::Compact | Self::Narrow => 1,
            Self::Mid => 2,
            Self::Wide => 3,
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

// Measures in logical px (round 3 §2.2).
pub const LINE_H: u32 = 32;
pub const PANE_HEAD_TRIAGE: u32 = 44;
pub const PANE_HEAD_FOCUS: u32 = 28;
pub const KIND_BANNER: u32 = 26;
pub const STRIP: u32 = 26;
pub const TAB_STRIP: u32 = 26;
pub const LENS_HEAD: u32 = 36;
pub const ACTION_ROW: u32 = 36;
pub const ROW: u32 = 24;
pub const ROW_ATTN: u32 = 40;
pub const FACTS_COL: u32 = 280;
pub const LENS_COL: u32 = 330;
pub const PEEK_STRIP: u32 = 150;
pub const MENU: (u32, u32) = (860, 320);
pub const RESULTS_W: u32 = 720;
pub const RESULTS_ROWS: u32 = 12;
pub const TOAST_W: u32 = 360;

/// What fits at a logical window width, for the stage.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct StageFit {
    pub class: StageClass,
    pub panes_max: u8,
    pub right_col: Option<u32>,
    pub list_cols: u8,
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
        list_cols: class.list_cols(),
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
            (759.0, Compact),
            (759.9, Compact),
            (760.0, Narrow),
            (1099.0, Narrow),
            (1100.0, Mid),
            (1599.0, Mid),
            (1600.0, Wide),
            (3000.0, Wide),
        ] {
            assert_eq!(stage_fit(w).class, c, "{w}");
        }
    }

    #[test]
    fn per_class_values() {
        let f = |w| stage_fit(w);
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
                f(900.0).panes_max,
                f(900.0).right_col,
                f(900.0).list_cols,
                f(900.0).peek
            ),
            (1, None, 1, true)
        );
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
                f(1700.0).panes_max,
                f(1700.0).right_col,
                f(1700.0).list_cols
            ),
            (3, Some(440), 3)
        );
    }

    #[test]
    fn zoomed_logical_width() {
        // 1440 px window at 200% zoom is 720 logical px.
        assert_eq!(stage_fit(1440.0 / 2.0).class, StageClass::Compact);
    }
}
