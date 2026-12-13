#![forbid(unsafe_code)]
//! Feature-free UI core: view-model, keymap, wizard, reducer, HTML.
pub mod actions;
pub mod artifacts;
pub mod attach;
pub mod brief;
pub mod bulk;
pub mod capabilities;
pub mod catchup_keep;
pub mod chart;
pub mod chart_src;
pub mod checklist;
pub mod clip;
pub mod cloud_guide;
pub mod configure;
pub mod decision;
pub mod duration;
pub mod feedback;
pub mod groups;
pub mod handle;
pub mod help;
pub mod hints;
pub mod inbox;
pub mod info;
pub mod integrations;
pub mod keymap;
pub mod lineedit;
pub mod model;
pub mod narro;
pub mod needs;
pub mod next_steps;
pub mod open_link;
pub mod organize;
pub mod paging;
pub mod palette;
pub mod perf;
pub mod prefs;
pub mod profiles;
pub mod rail;
pub mod rail_search;
pub mod recents;
pub mod registry;
pub mod render;
pub mod review_queue;
pub mod routines;
pub mod search;
pub mod search_all;
pub mod setup;
pub mod shells;
pub mod slack_thread;
pub mod slash;
pub mod stage;
pub mod table;
pub mod termkeys;
pub mod textfield;
pub mod title_group;
pub mod updates;
pub mod view;
pub mod views;
pub mod wizard;

pub use actions::{
    CloneThen, Cmd, ReduceCtx, anu_previewed, backspace, pr_task_ready, reduce, set_board,
    type_text,
};
pub use keymap::{
    ALT_LETTERS, Action, CAPABILITIES_KEY, ChordFocus, ChordOutcome, ChordScope, GoMod,
    GoModifierChoice, KeyChord, KeyMods, Keymap, LogicalKey, Platform, SETTINGS_KEY,
    TERM_LEAVE_KEY, chord_from_event, default_bindings, resolve_go_modifier,
};
pub use model::{
    AnuAct, AnuLine, BrowserLink, ClaudeLink, Confirm, ConfirmKind, Drag, DropTarget, GroupTarget,
    HeaderBar, IssueLink, Layout, Mode, Notice, PluginCommand, PrInfo, PrLink, RunLink,
    ScheduleLine, ScheduleOp, SessionDetail, SubLine, TermSnap, Toast, ToastKind, ToolLine,
    UiState, Why, header,
};
pub use palette::PaletteItem;
pub use render::{fleet_html, light_class, light_glyph};
pub use view::{
    AnuView, Choice, ConfirmView, DecisionView, EmptyState, FleetRow, HelpSection, Hint, NoticeRow,
    NoticesView, PaletteView, PromptView, TimelineItem, Tone,
};
pub use wizard::{StepView, WizardProgress, WizardRun};
