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

/// The stage in a terminal (TUI plan 0.9, E3/E5): the width class and the column measures
/// in cells, next to the px entry above. Classes: compact under 100 columns, narrow 100 to
/// 139, mid 140 to 199, wide from 200. Neil needs at least [`MIN_COLS`] x [`MIN_ROWS`].
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Fit {
    pub class: StageClass,
    /// The Left column in cells; `None`: an overlay (compact).
    pub left: Option<u16>,
    /// The Facts column in cells; `None`: an overlay (compact, narrow).
    pub facts: Option<u16>,
    /// Most focus panes side by side.
    pub panes_max: u8,
    /// Narrower than [`MIN_COLS`]: the frame says so instead of squeezing.
    pub too_small: bool,
}

pub const MIN_COLS: u16 = 80;
pub const MIN_ROWS: u16 = 24;
pub const NARROW_FROM_COLS: u16 = 100;
pub const MID_FROM_COLS: u16 = 140;
pub const WIDE_FROM_COLS: u16 = 200;

/// [`Fit`] for a terminal `cols` wide.
pub fn fit_cols(cols: u16) -> Fit {
    let class = match cols {
        c if c < NARROW_FROM_COLS => StageClass::Compact,
        c if c < MID_FROM_COLS => StageClass::Narrow,
        c if c < WIDE_FROM_COLS => StageClass::Mid,
        _ => StageClass::Wide,
    };
    let (left, facts, panes_max) = match class {
        StageClass::Compact => (None, None, 1),
        StageClass::Narrow => (Some(26), None, 2),
        StageClass::Mid => (Some(30), Some(36), 2),
        StageClass::Wide => (Some(30), Some(44), 3),
    };
    Fit {
        class,
        left,
        facts,
        panes_max,
        too_small: cols < MIN_COLS,
    }
}

#[cfg(test)]
mod fit_cols_tests {
    use super::*;

    #[test]
    fn class_table() {
        use StageClass::*;
        for (cols, class, small) in [
            (79, Compact, true),
            (80, Compact, false),
            (99, Compact, false),
            (100, Narrow, false),
            (139, Narrow, false),
            (140, Mid, false),
            (199, Mid, false),
            (200, Wide, false),
        ] {
            let f = fit_cols(cols);
            assert_eq!((f.class, f.too_small), (class, small), "{cols} cols");
        }
        assert_eq!(fit_cols(80).left, None);
        assert_eq!(fit_cols(120).facts, None);
        assert_eq!(fit_cols(160).facts, Some(36));
        assert_eq!(fit_cols(200).panes_max, 3);
    }
}

// Measures in logical px (stage-spec.md §4.2).
/// The facts column of a pane in Focus (§4.2; the watch pane's side is 270).
pub const FOCUS_SIDE_PX: u32 = 280;
/// A pane of a stage with several panes has room for the facts column from this width.
pub const FOCUS_SIDE_MIN_PANE_PX: f32 = 560.0;
/// What the facts column of a hosted session adds to its width: `.stage-side` in
/// `neil.css` is content-box, so its padding (16 left, 20 right) and its 1 px left border
/// come on top of the column width. A terminal sized without them is wider than the room
/// it is drawn in, and its last columns are cut off.
pub const SIDE_CHROME_PX: f32 = 16.0 + 20.0 + 1.0;
/// The pane head: Triage 44, Focus 28 (§4.2).
pub const HEAD_TRIAGE_PX: f32 = 44.0;
pub const HEAD_FOCUS_PX: f32 = 28.0;
/// The strip under the head of a session pane in Focus (§4.2, §8.2).
pub const STRIP_PX: f32 = 26.0;

/// The width of the facts column of a pane `w` px wide. Triage: the column of the width
/// class. Focus: 280; one pane keeps the class rule (no column in compact), several panes
/// need [`FOCUS_SIDE_MIN_PANE_PX`]. `None`: one column.
pub fn facts_col(w: f32, focus: bool, multi: bool) -> Option<u32> {
    let class = StageClass::of(w);
    if !focus {
        return class.right_col();
    }
    let room = if multi {
        w >= FOCUS_SIDE_MIN_PANE_PX
    } else {
        class.right_col().is_some()
    };
    room.then_some(FOCUS_SIDE_PX)
}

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

/// Least width of the peek beside the columns (stage-spec.md §4.1).
const PEEK_MIN: u32 = 360;
/// Most width the peek takes from a third of the window.
const PEEK_MAX: u32 = 640;
/// Least width of a lens column when two sit beside the peek.
const COL_MIN: u32 = 440;
/// Most width of one column when it is alone.
const COL_ONE_MAX: u32 = 640;
/// Most width of a column of two.
const COL_TWO_MAX: u32 = 720;
/// Height of the foot peek (four lines) of a compact window or a lens in a pane.
pub const PEEK_FOOT: u32 = 96;
/// Height the lens does not give to lines (stage-spec.md §4.1).
const LENS_LINES_TOP: f32 = 104.0;

/// Where the peek of a lens is.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Peek {
    /// A column beside the list, this wide.
    Side(u32),
    /// A foot under the list, [`PEEK_FOOT`] high.
    #[default]
    Foot,
}

/// The page of the Queue lens (§9.2, mockup 11): one list column over the room, the peek
/// the narrow right column (28 % of the window, 360 to 440). A compact window has the foot.
pub fn queue_page(width: f32, height: f32, foot: bool) -> LensPage {
    let w = width.max(0.0) as u32;
    let foot = foot || w < StageClass::NARROW_FROM_PX as u32;
    let top = LENS_LINES_TOP + if foot { PEEK_FOOT as f32 } else { 0.0 };
    let lines = (((height - top) / ROW as f32).floor().max(0.0)) as u32;
    if foot {
        return LensPage {
            cols: 1,
            col_w: w,
            peek: Peek::Foot,
            lines,
        };
    }
    let peek = (w * 28 / 100).clamp(PEEK_MIN, 440);
    LensPage {
        cols: 1,
        col_w: w - peek,
        peek: Peek::Side(peek),
        lines,
    }
}

/// The measures of a lens page (stage-spec.md §4.1): at most 2 columns, ever.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct LensPage {
    /// 1 or 2.
    pub cols: usize,
    /// Width of one column in px.
    pub col_w: u32,
    pub peek: Peek,
    /// Lines per column.
    pub lines: u32,
}

/// The page of a lens in a window `width` x `height` logical px. `foot`: compact, or a lens
/// in a Focus pane: one column and the peek as a foot. `list_lines`: the lines of the
/// whole list; a list that fits in one column takes one, and the peek the room of the other.
/// Pure; for a resize or a change of pane, never per frame.
pub fn lens_page(width: f32, height: f32, foot: bool, list_lines: u32) -> LensPage {
    let w = width.max(0.0) as u32;
    let foot = foot || w < StageClass::NARROW_FROM_PX as u32;
    let top = LENS_LINES_TOP + if foot { PEEK_FOOT as f32 } else { 0.0 };
    let lines = (((height - top) / ROW as f32).floor().max(0.0)) as u32;
    if foot {
        return LensPage {
            cols: 1,
            col_w: w,
            peek: Peek::Foot,
            lines,
        };
    }
    let peek = (w / 3).clamp(PEEK_MIN, PEEK_MAX);
    let two = w.saturating_sub(peek) / 2;
    if two >= COL_MIN && list_lines > lines {
        let col_w = two.min(COL_TWO_MAX);
        return LensPage {
            cols: 2,
            col_w,
            peek: Peek::Side(w - 2 * col_w),
            lines,
        };
    }
    let col_w = if two >= COL_MIN {
        // Two would fit but one is enough: the column of two, the peek the rest.
        two.min(COL_TWO_MAX)
    } else {
        w.saturating_sub(PEEK_MIN).min(COL_ONE_MAX)
    };
    LensPage {
        cols: 1,
        col_w,
        peek: Peek::Side(w - col_w),
        lines,
    }
}

/// What fits at a logical window width, for the stage.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct StageFit {
    pub class: StageClass,
    pub panes_max: u8,
    pub right_col: Option<u32>,
    /// Columns of the sessions lens list at this width, for a long list.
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
        list_cols: lens_page(w, 4000.0, false, u32::MAX).cols as u32,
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
            (1, Some(340), 1, true)
        );
        // Mid: two panes, right column 400.
        assert_eq!(
            (
                f(1200.0).panes_max,
                f(1200.0).right_col,
                f(1200.0).list_cols
            ),
            (2, Some(400), 1)
        );
        assert_eq!(
            (
                f(1440.0).panes_max,
                f(1440.0).right_col,
                f(1440.0).list_cols
            ),
            (2, Some(400), 2)
        );
        // Wide: three panes, right column 440.
        assert_eq!(
            (
                f(1700.0).panes_max,
                f(1700.0).right_col,
                f(1700.0).list_cols
            ),
            (3, Some(440), 2)
        );
        assert_eq!(
            (
                f(1920.0).panes_max,
                f(1920.0).right_col,
                f(1920.0).list_cols
            ),
            (3, Some(440), 2)
        );
    }

    #[test]
    fn lens_page_examples() {
        let p = |w: f32, list: u32| lens_page(w, 1080.0, false, list);
        let long = u32::MAX;
        let a = lens_page(760.0, 900.0, false, long);
        assert_eq!((a.cols, a.col_w, a.peek), (1, 760, Peek::Foot));
        let a = p(1024.0, long);
        assert_eq!((a.cols, a.col_w, a.peek), (1, 640, Peek::Side(384)));
        let a = p(1280.0, long);
        assert_eq!((a.cols, a.col_w, a.peek), (1, 640, Peek::Side(640)));
        let a = p(1440.0, long);
        assert_eq!((a.cols, a.col_w, a.peek), (2, 480, Peek::Side(480)));
        let a = p(1320.0, long);
        assert_eq!((a.cols, a.col_w, a.peek), (2, 440, Peek::Side(440)));
        let a = p(1920.0, long);
        assert_eq!((a.cols, a.col_w, a.peek), (2, 640, Peek::Side(640)));
        let a = p(2080.0, long);
        assert_eq!((a.cols, a.col_w, a.peek), (2, 720, Peek::Side(640)));
        let a = p(2400.0, long);
        assert_eq!((a.cols, a.col_w, a.peek), (2, 720, Peek::Side(960)));
    }

    #[test]
    fn a_short_list_takes_one_column() {
        let a = lens_page(1920.0, 1080.0, false, 10);
        assert_eq!((a.cols, a.col_w, a.peek), (1, 640, Peek::Side(1280)));
        assert_eq!(lens_page(1440.0, 1080.0, false, 40).cols, 1);
        assert_eq!(lens_page(1440.0, 1080.0, false, 41).cols, 2);
    }

    #[test]
    fn lens_lines_examples() {
        let l = |h: f32, foot: bool| lens_page(1440.0, h, foot, 999).lines;
        assert_eq!((l(900.0, false), l(1080.0, false)), (33, 40));
        // Compact or in a pane: one column, the foot, floor((h - 200) / 24).
        assert_eq!(l(900.0, true), 29);
        let c = lens_page(1440.0, 900.0, true, 999);
        assert_eq!((c.cols, c.col_w, c.peek), (1, 1440, Peek::Foot));
        assert_eq!(lens_page(400.0, 900.0, false, 999).peek, Peek::Foot);
    }

    #[test]
    fn zoomed_logical_width() {
        // 1440 px window at 200% zoom is 720 logical px: compact.
        assert_eq!(stage_fit(1440.0 / 2.0).class, StageClass::Compact);
    }
}
