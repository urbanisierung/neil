//! Parity audit of the Stage layout (PLAN task 16.1; stage-spec §9.6 "every action is
//! reachable by name", §12 the keymap, §21 what the earlier redesign gave): every action of
//! the registry (`neil_ui::registry::SPECS`, the `Action`s of `actions.rs` and `keymap.rs`)
//! has a route in Stage, and the reducer (`neil_ui::stage::event`, `global.layout = stage`)
//! does something observable on it.
//!
//! - **The table is read from the registry.** [`ids`] walks `SPECS`; [`ROUTES`] and
//!   [`GAPS`] are keyed by that id. A new action fails `every_action_has_one_stage_route`
//!   until it has a route here, and a route of an action that is gone fails the same test.
//! - **A route** is a chord on an object or a lens ([`Via::Keys`]), a name typed in the menu
//!   ([`Via::Menu`]), or the reply field ([`Via::Reply`]). `every_route_does_something_in_stage`
//!   drives it on fixture F or F2 and compares the stage before and after: panes, lens,
//!   layer, field, confirm, mode, notice, toast, the lens' view state and the commands.
//!   A route that does nothing, or says "use the classic layout", fails.
//! - **Plumbing** ([`Route::Plumbing`]) is a message of the classic window that no person
//!   presses (a drag step, a wizard step, a pointer pick): no config name, no chord, not in
//!   the palette. The test checks that, so a real command cannot hide there.
//! - **Gaps** ([`GAPS`]) are parity gaps that need a whole screen or a field of their own.
//!   Each has its reason; the list is explicit so a gap is never silent, and
//!   `no_gap_is_also_a_route` keeps the two lists apart.
#[path = "support/stage_fixture.rs"]
mod stage_fixture;

use neil_core::{
    SessionId,
    config::{Config, load_str},
};
use neil_runner::PtyGuard;
use neil_ui::{
    Cmd, KeyChord, ReduceCtx, UiState,
    registry::{self, SPECS},
    stage::{
        Click, Input, Layer, ObjectRef, event,
        keys::{Scope, StageAction, act},
        queue::ItemKind,
    },
};
use stage_fixture::*;
use std::{collections::BTreeSet, time::Instant};

/// Positions in F and F2 (as `stage_safety.rs`): asks 0..40 by age (2 is the hosted yes /
/// no, 5 the hosted numbered), stuck 42.., moving 65.., review 273.. (watched in F2).
const ASK_AWAY: usize = 0;
const ASK_AWAY_2: usize = 1;
const ASK_YES_NO: usize = 2;
const ASK_NUMBERED: usize = 5;
const STUCK: usize = 42;
const WATCHED_IN_F2: usize = 273;

// ---------------------------------------------------------------------------------------
// The registry's ids
// ---------------------------------------------------------------------------------------

/// The id of a registry row: its config name, else the debug text of its representative
/// action (a row with no name is not bindable by name).
fn id_of(s: &registry::ActionSpec) -> String {
    if s.name.is_empty() {
        let d = format!("{:?}", (s.action)());
        // `DragArm` carries a fresh session id on every run.
        if d.starts_with("DragArm(Session") {
            return "DragArm".into();
        }
        d
    } else {
        s.name.to_string()
    }
}

/// Every id of the registry, in table order.
fn ids() -> Vec<String> {
    SPECS.iter().map(id_of).collect()
}

// ---------------------------------------------------------------------------------------
// Where a route starts, and how it is driven
// ---------------------------------------------------------------------------------------

/// The state a route starts on.
#[derive(Clone, Copy, Debug)]
enum At {
    /// Fixture F, nothing in the pane.
    Home,
    /// A hosted yes / no ask in the pane.
    Ask,
    /// A hosted numbered ask.
    AskNumbered,
    /// A hosted session that is no ask (stuck).
    Hosted,
    /// A watched session (F2).
    Watched,
    /// A watched ask with a run-locally request.
    RunLocally,
    Pr,
    /// A lens, opened by its chord.
    Lens(&'static str),
}

/// How the route is reached after `At` and the keys before it.
#[derive(Clone, Copy, Debug)]
enum Via {
    /// The keys of `pre` set the scene; the last chord is the act that is measured.
    Keys(&'static str),
    /// The menu (`Ctrl+Shift+Space`), `text` typed, `Down`, `Enter` (§9.6).
    Menu(&'static str),
    /// The reply field of the ask (`i`), `text` typed, `Ctrl+Enter`: the line is sent.
    Reply(&'static str),
}

struct Step {
    at: At,
    pre: &'static str,
    via: Via,
}

#[derive(Clone, Copy, Debug)]
enum Route {
    /// An act with a chord or a name in Stage.
    Step(&'static str, At, &'static str, Via),
    /// As `Step`, and the act is the window's: the registry binds the chord.
    Window(&'static str, At, &'static StageAction),
    /// A message of the classic window that no person presses.
    Plumbing(&'static str),
}

use At::*;
use Route::{Plumbing as P, Step as S, Window as W};
use Via::{Keys as K, Menu as M, Reply as R};

/// Every action that has a Stage route, by registry id. `pre` is the keys that set the scene
/// (the last one is measured, in `Via::Keys`); the comment says what the Stage calls it.
#[rustfmt::skip]
const ROUTES: &[Route] = &[
    // --- Triage
    S("next_needs_me", Ask, "", K("down")),                       // Down is next (§21 row 50)
    S("inbox", Home, "", K("alt+g")),                              // Alt+G the queue
    S("toggle_advance", Home, "", K("ctrl+,")),                    // `ui.advance` in Settings
    S("answer_yes", Ask, "", K("y")),
    S("answer_no", Ask, "", K("n")),
    S("answer_enter", Ask, "y", K("enter")),
    S("line_input", Ask, "", K("i")),                              // reply field
    S("term_focus", Ask, "", K("alt+enter")),                      // Alt+Enter type in it
    S("term_leave", Ask, "alt+enter", K("ctrl+shift+t")),
    S("shell_new", Hosted, "", K("alt+t")),
    S("shell_close", Hosted, "alt+t ctrl+shift+t", K("alt+x")),
    S("ShellTab(1)", Hosted, "alt+t ctrl+shift+t", K("alt+1")),
    S("shell_history", Hosted, "", K("alt+h")),
    S("compact", Ask, "", R("/compact")),                          // typed into the reply
    S("Slash(\"\")", Ask, "", R("/status")),
    S("SlashLine(\"\")", Ask, "", R("/model opus")),
    S("refresh_context", Ask, "", R("/context")),
    S("open_wizard:spawn", Home, "", K("ctrl+k")),
    S("follow_up", Hosted, "", K("f")),
    S("open_pr", Pr, "", K("o")),
    S("open_claude", Watched, "", K("alt+enter")),
    S("edit_note", Hosted, "", K("e")),
    S("ui_test", Hosted, "", K("b")),
    S("toggle_pin", Hosted, "", K("shift+up")),
    S("toggle_mute", Hosted, "", K("shift+right")),
    S("snooze", Hosted, "", K("shift+down")),
    S("SnoozeFor(3600)", Hosted, "", K("shift+down")),
    S("archive", Hosted, "", K("a")),
    S("undo", Hosted, "a", K("ctrl+z")),
    S("terminate", Hosted, "", K("shift+x")),
    S("select_down", Lens("alt+s"), "", K("j")),
    S("select_up", Lens("alt+s"), "j", K("k")),
    S("filter", Lens("alt+s"), "", K("/")),
    S("clear_filter", Lens("alt+s"), "/ y enter", K("ctrl+shift+p")),
    S("toggle_collapse", Lens("alt+s"), "j j j j j j j j j j j j j j j j j j", K("l")),
    S("fold_tree", Lens("alt+s"), "", K("h")),
    S("unfold_tree", Lens("alt+s"), "", K("l")),
    S("toggle_mark", Lens("alt+s"), "", K("space")),
    S("mark_down", Lens("alt+s"), "", K("shift+j")),
    S("mark_up", Lens("alt+s"), "j", K("shift+k")),
    S("toggle_stable_order", Lens("alt+s"), "", K("s")),
    S("toggle_unread", Lens("alt+s"), "/ u n r e a d", K("enter")),
    S("cycle_group_by", Lens("alt+s"), "", K("v")),
    S("palette", Home, "", K("ctrl+p")),
    S("explain", Hosted, "", K("w")),
    S("session_info", Hosted, "", K("alt+b")),
    S("InspScroll(3)", Hosted, "", K("]")),
    S("InspScroll(-3)", Hosted, "]", K("[")),
    S("notifications", Home, "", M("notices")),
    S("updates", Home, "", K("alt+f")),                            // updates are in the feed
    S("artifacts", Home, "", M("artifacts")),
    W("copy_match", Hosted, &act::COPY),
    W("CopyTerm", Hosted, &act::COPY),
    S("toggle_theme", Home, "", K("ctrl+t")),
    W("ZoomIn", Home, &act::ZOOM_IN),
    W("ZoomOut", Home, &act::ZOOM_OUT),
    W("ZoomReset", Home, &act::ZOOM_RESET),
    S("toggle_help", Home, "", K("?")),
    S("OpenHelp", Home, "", K("f1")),
    S("cancel", Ask, "alt+s", K("esc")),
    S("LocalReturn", RunLocally, "i o k", K("ctrl+enter")),
    S("LocalPreviewClose", RunLocally, "i", K("esc")),
    S("LocalClose", RunLocally, "shift+s", K("alt+x")),
    S("toggle_archived", Lens("alt+s"), "/ a r c h i v e d", K("enter")),
    S("cycle_where", Lens("alt+s"), "/ l o c a l", K("enter")),
    S("SwitchProfile(\"\")", Home, "shift+p down", K("enter")),
    S("profile_picker", Home, "", K("shift+p")),
    S("toggle_profile_filter", Home, "", K("ctrl+shift+p")),
    S("open_capabilities", Home, "", M("what can i do")),
    S("configure_with_agent", Home, "", M("edit config with claude")),
    S("ResumeSession(SessionId(\"resume\"))", Home, "", M("resume session")),
    S("RunWorkflow(\"\")", Home, "", M("run workflow")),
    S("ToggleWfLog", Lens("alt+o"), "", K("l")),
    S("attach_cloud", Watched, "", K("shift+d")),
    S("local_run", RunLocally, "", K("shift+s")),                  // open a shell with it…
    S("local_skip", RunLocally, "", K("shift+x")),
    S("local_result", RunLocally, "", K("i")),
    S("AnswerOption(1)", AskNumbered, "", K("1")),
    S("Select(SessionId(\"select\"))", Home, "", K("alt+s")),      // a click on a row of the lens
    // --- Views
    S("view.go:sessions", Home, "", K("ctrl+1")),
    S("view.go:prs", Home, "", K("alt+r")),
    S("view.go:feed", Home, "", K("alt+f")),
    S("view.go:ledger", Home, "", K("alt+l")),
    S("view.go:diary", Home, "", K("alt+d")),
    S("view.go:settings", Home, "", K("ctrl+,")),
    S("view.next", Ask, "alt+v", K("tab")),                        // next pane
    S("view.prev", Ask, "alt+v tab", K("shift+tab")),
    S("view.back", Ask, "alt+s", K("`")),                          // Esc
    S("list_mode", Lens("alt+r"), "", K("v")),
    S("refresh", Lens("alt+r"), "", K("r")),
    S("prs_spawn", Pr, "", K("f")),
    S("prs_toggle_scope", Lens("alt+r"), "", K("shift+f")),
    S("prs_fix_ci", Pr, "", K("f")),
    S("prs_address_review", Pr, "", K("f")),
    S("prs_approve", Lens("alt+r"), "", K("shift+a")),
    S("prs_approve_all", Lens("alt+r"), "", K("ctrl+shift+a")),
    S("prs_auto_merge", Lens("alt+r"), "j j", K("shift+m")),
    S("settings.toggle", Lens("ctrl+,"), "j j j j j j enter enter", K("space")),
    S("ledger.prev", Lens("alt+l"), "", K("[")),
    S("ledger.next", Lens("alt+l"), "[", K("]")),
    // The acts of a hub view that have no key in §12.4 and no outside effect: found by name
    // in the menu while the lens is in focus (§9.6; `hub_lens::BY_NAME`).
    S("ledger.larger", Lens("alt+l"), "", M("ledger: longer period (day, week, month, all)")),
    S("ledger.smaller", Lens("alt+l"), "", M("ledger: shorter period")),
    S("ledger.usd", Lens("alt+l"), "", M("ledger: show or hide the usd estimate")),
    S("ledger.learning_accept", Lens("alt+l"), "", M("ledger: accept the learning")),
    S("ledger.learning_reject", Lens("alt+l"), "", M("ledger: reject the learning")),
    S("ledger.learning_copy", Lens("alt+l"), "", M("ledger: copy the learning")),
    S("feed.mark_read", Lens("alt+f"), "", M("mark read (this and older)")),
    S("feed.mark_all_read", Lens("alt+f"), "", M("mark all read")),
    S("feed.toggle_pause", Lens("alt+f"), "", M("pause / resume the subscription")),
    S("SubPause(\"\", true)", Lens("alt+f"), "", M("pause / resume the subscription")),
    S("prs_toggle_watch_filter", Lens("alt+r"), "", M("watched prs: all / mine / others'")),
    S("prs_toggle_mark", Lens("alt+r"), "", M("mark or unmark this watched pr")),
    S("prs_approve_selected", Lens("alt+r"), "", M("approve the marked watched prs")),
    S("diary.accept", Lens("alt+d"), "", M("diary: accept a proposed topic or summary")),
    S("diary.reject", Lens("alt+d"), "", M("diary: reject a proposed topic or summary")),
    // --- Plumbing: no chord, no config name, not in the palette
    P("ShellHistoryAct(Clear)"),
    P("SpawnWithPrompt(\"\")"),
    P("RailStop(Ready)"),
    P("Submit"),
    P("JumpLight(Red)"),
    P("ChoiceNext"),
    P("ChoicePrev"),
    P("PickChoice(\"\")"),
    P("DragArm"),
    P("DragArmGroup(\"\")"),
    P("DragOver(Header(\"\"))"),
    P("DragDrop"),
    P("DragCancel"),
    P("ToggleGroup(\"\")"),
    P("PickHit(0)"),
    P("WizardBack"),
    P("WizardNewline"),
    P("WizardDescend"),
    P("WizardProfile"),
    P("WizardStart"),
    P("SelectBy(0)"),
    P("InboxMove(0)"),
    P("OpenFeedbackDraft(\"\")"),
    P("OpenPrNum(\"\", 0)"),
    P("OpenArtifact(\"\")"),
    P("SubmitAlt"),
    P("InboxSkip"),
    P("InboxSnooze"),
    P("CopyQuestion"),
    P("AnuNewline"),
    P("ConfigureWithClaude(None)"),
    P("OpenDocs(\"\")"),
    P("OpenHit(Prs, \"\")"),
    P("QuickFix(1)"),
    P("ConfirmFix"),
    P("OpenLink(ClaudeLink { url: \"https://claude.ai/code\" })"),
];

/// Parity gaps: an action with no Stage route today. Each is a screen or a field of the
/// classic layout that Stage does not have (a whole missing screen is no small route); the
/// reason says which. Nothing else may be here: `every_gap_is_a_real_gap` checks that none
/// is a route, and the report of the audit lists them.
const GAPS: &[(&str, &str)] = &[
    (
        "term_page_up",
        "Terminal scrollback is the wheel in Stage (the strip says \"scrolled back n lines\"); no key scrolls it, `PgUp` pages the evidence.",
    ),
    (
        "term_page_down",
        "Terminal scrollback is the wheel in Stage; no key scrolls it, `PgDn` pages the evidence.",
    ),
    (
        "term_live",
        "Terminal scrollback is the wheel in Stage; no key goes back to live.",
    ),
    (
        "SearchOpen",
        "A session's terminal history has no search in Stage: `/` finds in a pull request pane and filters a lens only.",
    ),
    (
        "SearchNext",
        "A session's terminal history has no search in Stage: `/` finds in a pull request pane and filters a lens only.",
    ),
    (
        "SearchPrev",
        "A session's terminal history has no search in Stage: `/` finds in a pull request pane and filters a lens only.",
    ),
    (
        "group_new",
        "The key is in the §12.4 table of the Sessions lens, but the lens reducer reads none of the group keys: the title field and the group picker are not built.",
    ),
    (
        "group_move_to",
        "The key is in the §12.4 table of the Sessions lens, but the lens reducer reads none of the group keys: the title field and the group picker are not built.",
    ),
    (
        "group_rename",
        "The key is in the §12.4 table of the Sessions lens, but the lens reducer reads none of the group keys: the title field and the group picker are not built.",
    ),
    (
        "move_up",
        "The key is in the §12.4 table of the Sessions lens, but the lens reducer reads none of the group keys: the title field and the group picker are not built.",
    ),
    (
        "move_down",
        "The key is in the §12.4 table of the Sessions lens, but the lens reducer reads none of the group keys: the title field and the group picker are not built.",
    ),
    (
        "assign_topic",
        "A text field or overlay of its own (a topic, a learning, a note, a memory file) that no lens or pane of Stage holds yet: the lens never holds a field it cannot type in (`hub_lens` readings).",
    ),
    (
        "add_learning",
        "A text field or overlay of its own (a topic, a learning, a note, a memory file) that no lens or pane of Stage holds yet: the lens never holds a field it cannot type in (`hub_lens` readings).",
    ),
    (
        "open_memory",
        "A text field or overlay of its own (a topic, a learning, a note, a memory file) that no lens or pane of Stage holds yet: the lens never holds a field it cannot type in (`hub_lens` readings).",
    ),
    (
        "diary.topic",
        "A text field or overlay of its own (a topic, a learning, a note, a memory file) that no lens or pane of Stage holds yet: the lens never holds a field it cannot type in (`hub_lens` readings).",
    ),
    (
        "diary.learning",
        "A text field or overlay of its own (a topic, a learning, a note, a memory file) that no lens or pane of Stage holds yet: the lens never holds a field it cannot type in (`hub_lens` readings).",
    ),
    (
        "diary.memory",
        "A text field or overlay of its own (a topic, a learning, a note, a memory file) that no lens or pane of Stage holds yet: the lens never holds a field it cannot type in (`hub_lens` readings).",
    ),
    (
        "diary.note",
        "A text field or overlay of its own (a topic, a learning, a note, a memory file) that no lens or pane of Stage holds yet: the lens never holds a field it cannot type in (`hub_lens` readings).",
    ),
    (
        "ledger.learning_edit",
        "A text field or overlay of its own (a topic, a learning, a note, a memory file) that no lens or pane of Stage holds yet: the lens never holds a field it cannot type in (`hub_lens` readings).",
    ),
    (
        "ledger.learning_add",
        "A text field or overlay of its own (a topic, a learning, a note, a memory file) that no lens or pane of Stage holds yet: the lens never holds a field it cannot type in (`hub_lens` readings).",
    ),
    (
        "ledger.learning_apply",
        "Applying a learning picks a profile prompt in a dialog that Stage does not have.",
    ),
    (
        "diary.summarise",
        "Starts a paid summary run: an outside effect that needs its own confirm, and Stage has none for it.",
    ),
    (
        "screenshot",
        "Stage has one browser check (`b`); a screenshot of a URL has no key or name.",
    ),
    (
        "snooze_custom",
        "Stage snoozes for the preset hour (`Shift+Down`); a typed duration needs a field.",
    ),
    (
        "open_integrations",
        "The setup, integrations and configuration screens (§9.5 lists no lens for them): Stage has Settings and `edit config with Claude…`, not this screen.",
    ),
    (
        "open_cloud_guide",
        "The setup, integrations and configuration screens (§9.5 lists no lens for them): Stage has Settings and `edit config with Claude…`, not this screen.",
    ),
    (
        "add_tool",
        "The setup, integrations and configuration screens (§9.5 lists no lens for them): Stage has Settings and `edit config with Claude…`, not this screen.",
    ),
    (
        "ToolInfo(\"\")",
        "The setup, integrations and configuration screens (§9.5 lists no lens for them): Stage has Settings and `edit config with Claude…`, not this screen.",
    ),
    (
        "open_setup",
        "The setup, integrations and configuration screens (§9.5 lists no lens for them): Stage has Settings and `edit config with Claude…`, not this screen.",
    ),
    (
        "OpenSetupPage(Config)",
        "The setup, integrations and configuration screens (§9.5 lists no lens for them): Stage has Settings and `edit config with Claude…`, not this screen.",
    ),
    (
        "OpenConfigFile",
        "The setup, integrations and configuration screens (§9.5 lists no lens for them): Stage has Settings and `edit config with Claude…`, not this screen.",
    ),
    (
        "ExplainSetting",
        "The setup, integrations and configuration screens (§9.5 lists no lens for them): Stage has Settings and `edit config with Claude…`, not this screen.",
    ),
    (
        "CheckConfig",
        "The setup, integrations and configuration screens (§9.5 lists no lens for them): Stage has Settings and `edit config with Claude…`, not this screen.",
    ),
    (
        "ShowPaths",
        "The setup, integrations and configuration screens (§9.5 lists no lens for them): Stage has Settings and `edit config with Claude…`, not this screen.",
    ),
    (
        "DismissSetup",
        "The setup, integrations and configuration screens (§9.5 lists no lens for them): Stage has Settings and `edit config with Claude…`, not this screen.",
    ),
    (
        "AttachFiles",
        "Attaching files to the next message needs the classic composer; the Stage reply field is text only.",
    ),
    (
        "AttachClipboard",
        "Attaching the clipboard image needs the classic composer; the Stage reply field is text only.",
    ),
    (
        "open_claude_home",
        "Opening the claude.ai home page has no object in Stage; a session opens its own page (`Alt+Enter`).",
    ),
    (
        "slash_picker",
        "The picker of Claude's slash commands is a classic overlay; Stage sends a typed line in the reply field.",
    ),
    (
        "perf_overlay",
        "The performance overlay is drawn by the classic window only.",
    ),
    (
        "notify_mute",
        "Muting desktop notifications has no key or name in Stage; `Alt+M` style mutes are per session.",
    ),
    (
        "open_charts",
        "The charts overlay is a screen of the classic layout; Stage has charts in the peek only.",
    ),
    (
        "open_slack_thread",
        "The Slack thread form is a screen of the classic layout.",
    ),
    (
        "open_organize",
        "The organize overlay is a screen of the classic layout.",
    ),
    (
        "copy_agent_config_guide",
        "Copying the agent guide has no key or name in Stage.",
    ),
    (
        "send_feedback",
        "The feedback form is a screen of the classic layout.",
    ),
    (
        "AnuComposeOpen",
        "The anu composer is a screen of the classic layout.",
    ),
    (
        "AnuUse(\"\")",
        "The anu identity picker is a screen of the classic layout.",
    ),
    (
        "RunPlugin { plugin: \"\", command: \"\" }",
        "Plugin commands are listed by the classic palette only.",
    ),
    (
        "CloudTeleport",
        "Teleport continues a cloud session here; Stage offers `attach here…` only.",
    ),
    (
        "group_delete",
        "Deleting a user group has no key in the Sessions lens (§12.4 lists new, rename, move).",
    ),
    (
        "Schedule(\"\", RunNow)",
        "No key of the Workflows lens runs or changes a schedule (`wf_lens`: nothing writes).",
    ),
    (
        "feed.start_session",
        "Opens the classic spawn wizard filled from the event; Stage's new session dialog is not wired to it.",
    ),
    (
        "feed.add_subscription",
        "Adding a subscription is a form of the Settings screen.",
    ),
    (
        "settings.add",
        "The Settings form's own keys: Stage's Settings lens has the toggle and the discard only; editing, saving and the entry keys need a field in the lens (`hub_lens`, §9.5 reading of task 11.2).",
    ),
    (
        "settings.delete",
        "The Settings form's own keys: Stage's Settings lens has the toggle and the discard only; editing, saving and the entry keys need a field in the lens (`hub_lens`, §9.5 reading of task 11.2).",
    ),
    (
        "settings.rename",
        "The Settings form's own keys: Stage's Settings lens has the toggle and the discard only; editing, saving and the entry keys need a field in the lens (`hub_lens`, §9.5 reading of task 11.2).",
    ),
    (
        "settings.make_default",
        "The Settings form's own keys: Stage's Settings lens has the toggle and the discard only; editing, saving and the entry keys need a field in the lens (`hub_lens`, §9.5 reading of task 11.2).",
    ),
    (
        "settings.reset",
        "The Settings form's own keys: Stage's Settings lens has the toggle and the discard only; editing, saving and the entry keys need a field in the lens (`hub_lens`, §9.5 reading of task 11.2).",
    ),
    (
        "settings.diff",
        "The Settings form's own keys: Stage's Settings lens has the toggle and the discard only; editing, saving and the entry keys need a field in the lens (`hub_lens`, §9.5 reading of task 11.2).",
    ),
    (
        "settings.save",
        "The Settings form's own keys: Stage's Settings lens has the toggle and the discard only; editing, saving and the entry keys need a field in the lens (`hub_lens`, §9.5 reading of task 11.2).",
    ),
    (
        "settings.undo",
        "The Settings form's own keys: Stage's Settings lens has the toggle and the discard only; editing, saving and the entry keys need a field in the lens (`hub_lens`, §9.5 reading of task 11.2).",
    ),
    (
        "settings.ask_claude",
        "The Settings form's own keys: Stage's Settings lens has the toggle and the discard only; editing, saving and the entry keys need a field in the lens (`hub_lens`, §9.5 reading of task 11.2).",
    ),
    (
        "settings.open_file",
        "The Settings form's own keys: Stage's Settings lens has the toggle and the discard only; editing, saving and the entry keys need a field in the lens (`hub_lens`, §9.5 reading of task 11.2).",
    ),
    (
        "settings.pause",
        "The Settings form's own keys: Stage's Settings lens has the toggle and the discard only; editing, saving and the entry keys need a field in the lens (`hub_lens`, §9.5 reading of task 11.2).",
    ),
    (
        "settings.test",
        "The Settings form's own keys: Stage's Settings lens has the toggle and the discard only; editing, saving and the entry keys need a field in the lens (`hub_lens`, §9.5 reading of task 11.2).",
    ),
    (
        "Settings(Go(Environments))",
        "The Settings form's own keys: Stage's Settings lens has the toggle and the discard only; editing, saving and the entry keys need a field in the lens (`hub_lens`, §9.5 reading of task 11.2).",
    ),
];

// ---------------------------------------------------------------------------------------
// The harness: the real reducer on fixtures F and F2
// ---------------------------------------------------------------------------------------

struct H {
    fx: Fixture,
    cfg: Config,
    now_ms: i64,
    cmds: Vec<Cmd>,
}

fn chord(s: &str) -> KeyChord {
    s.parse().unwrap_or_else(|_| panic!("bad chord {s:?}"))
}

fn local_request() -> neil_orchestrator::handoff::LocalRequest {
    neil_orchestrator::handoff::LocalRequest {
        question: "Please run the migration on your machine".into(),
        command: "cargo test".into(),
        explicit: true,
    }
}

fn watched_pr(n: u64, mine: bool, ready: bool) -> neil_ui::views::prs::Watched {
    neil_ui::views::prs::Watched {
        repo: "acme/api".into(),
        number: n,
        title: format!("Demo pull request {n}"),
        author: if mine { "me" } else { "alice" }.into(),
        mine,
        ready,
        reasons: vec![],
        head_sha: format!("{n:040x}"),
        url: format!("https://github.com/acme/api/pull/{n}"),
        label: "team".into(),
    }
}

impl H {
    fn with(fx: Fixture) -> H {
        H {
            // Browser checks on: `b` opens nothing while they are off.
            cfg: load_str(&include_str!("../../../examples/neil.toml").replacen(
                "enabled = false\nbin = \"narro\"",
                "enabled = true\nbin = \"narro\"",
                1,
            ))
            .unwrap(),
            now_ms: fx.now * 1000,
            cmds: vec![],
            fx,
        }
    }

    /// The state a route starts on.
    fn at(at: At) -> H {
        let mut fx = match at {
            At::Watched => fixture_f2(),
            _ => fixture_f(),
        };
        fx.state.hub.data.prs = neil_ui::views::prs::Data {
            watched: vec![
                watched_pr(301, false, true),
                watched_pr(302, true, true),
                watched_pr(304, false, true),
            ],
            policies: vec![neil_ui::views::prs::RepoPolicy {
                repo: "acme/api".into(),
                approve_allowed: true,
                auto_merge_allowed: true,
            }],
            configured: vec!["acme/api".into()],
            ..Default::default()
        };
        fx.state.hub.data.ledger.today = "2026-12-08".into();
        // A wide window: two panes have room (§4.1).
        fx.state.win_w = 1920.0;
        fx.state.hub.data.feed = neil_ui::views::feed::Data {
            events: vec![neil_ui::views::feed::Event {
                id: 7,
                ts: fx.now - 600,
                kind: "gh.review".into(),
                sub: "reviews".into(),
                title: "review #482".into(),
                detail: String::new(),
                repo: Some("acme/api".into()),
                number: Some(482),
                link: None,
            }],
            subs: vec![neil_ui::views::feed::SubInfo {
                id: "reviews".into(),
                kind: "github".into(),
                paused: false,
                last_run: Some(fx.now - 60),
                last_error: String::new(),
                runs_today: 1,
                runs_max: None,
                spend_cents: None,
            }],
            now: fx.now,
            ..Default::default()
        };
        let example = include_str!("../../../examples/neil.toml");
        fx.state.hub.data.settings = neil_ui::views::settings::Data {
            loaded: true,
            path: Some("/home/u/.config/neil/neil.toml".into()),
            text: Some(example.into()),
            layered: Some(Box::new(load_str(example).unwrap())),
            ..Default::default()
        };
        fx.state.hub.set_workflows(neil_ui::views::workflows::Data {
            items: vec![neil_ui::views::workflows::Workflow {
                name: "nightly-docs".into(),
                enabled: true,
                runs: vec![neil_ui::views::workflows::Run {
                    id: "run-a1".into(),
                    trigger: "schedule".into(),
                    status: "ok".into(),
                    dry_run: false,
                    started: 1_999_990_000,
                    ended: Some(1_999_990_090),
                    error: None,
                    steps: None,
                }],
                ..Default::default()
            }],
            dir: "/home/u/.config/neil/workflows".into(),
            error: None,
            loaded: true,
        });
        if matches!(at, At::RunLocally) {
            let id = fx.views[ASK_AWAY_2].facts.id.clone();
            fx.state.cloud_loop.found.insert(id, local_request());
        }
        // Attach is offered once Neil runs no process for the session (§10).
        for i in [ASK_AWAY, WATCHED_IN_F2] {
            fx.views[i].facts.status = "exited".into();
        }
        let mut h = H::with(fx);
        let row = |h: &H, i: usize| h.fx.views[i].facts.id.clone();
        match at {
            At::Home => {}
            At::Ask => h.click(row(&h, ASK_YES_NO)),
            At::AskNumbered => h.click(row(&h, ASK_NUMBERED)),
            At::Hosted => h.click(row(&h, STUCK)),
            At::Watched => h.click(row(&h, WATCHED_IN_F2)),
            At::RunLocally => h.click(row(&h, ASK_AWAY_2)),
            At::Pr => h.open_item(ItemKind::Pr),
            At::Lens(c) => {
                h.press(c);
            }
        }
        h.cmds.clear();
        h
    }

    fn click(&mut self, id: SessionId) {
        self.event(Input::Click(&Click::Row(id)));
    }

    fn open_item(&mut self, kind: ItemKind) {
        let key = (self.fx.state.stage.queue.items.iter())
            .find(|i| i.kind == kind)
            .map(|i| i.key.clone())
            .unwrap_or_else(|| panic!("fixture has no {kind:?} item"));
        let o = ObjectRef::of_item(&key).expect("an object");
        neil_ui::stage::open(&mut self.fx.state, o);
    }

    fn run<R>(&mut self, f: impl FnOnce(&mut UiState, &ReduceCtx) -> R) -> R {
        let Fixture {
            views, meta, state, ..
        } = &mut self.fx;
        let at = |id: &SessionId| views.iter().position(|v| &v.facts.id == id);
        let hosted = |id: &SessionId| at(id).filter(|i| !meta[*i].watched);
        let guard = |id: &SessionId| {
            hosted(id).map(|i| PtyGuard {
                session_id: id.clone(),
                pid: 9,
                state: views[i].facts.state.clone(),
                generation: 3,
                fingerprint: None,
                issued_at: Instant::now(),
            })
        };
        let has_decision =
            |id: &SessionId| at(id).is_some_and(|i| views[i].facts.state == "needs_me");
        let view = |id: &SessionId| at(id).map(|i| views[i].clone());
        let screen = |id: &SessionId| {
            hosted(id).map(|i| match &meta[i].ask {
                Some(a) => match &a.options {
                    AskOptions::YesNo => format!("{} (y/n)\n", a.question),
                    AskOptions::Numbered(v) => {
                        let mut s = format!("{}\n", a.question);
                        for (i, o) in v.iter().enumerate() {
                            let cur = if i == 0 { "❯" } else { " " };
                            s.push_str(&format!("{cur} {}. {o}\n", i + 1));
                        }
                        s
                    }
                },
                None => "working\n".into(),
            })
        };
        let ctx = ReduceCtx {
            cfg: &self.cfg,
            guard: &guard,
            has_decision: &has_decision,
            view: &view,
            screen: &screen,
            now: self.now_ms / 1000,
        };
        f(state, &ctx)
    }

    fn event(&mut self, ev: Input) {
        let now = self.now_ms;
        let cmds = self.run(|st, ctx| event(st, ev, ctx, now));
        self.cmds.extend(cmds);
    }

    /// Chords, one key-down each, as the window sends them. The clock moves on a second
    /// between keys so a hold of the window (F3) is over.
    fn press(&mut self, s: &str) {
        for c in s.split_whitespace() {
            let c = chord(c);
            let typed = match c.key.as_str() {
                "space" => Some(" ".to_string()),
                "enter" => Some("\r".to_string()),
                k if k.chars().count() == 1 && !c.ctrl && !c.alt => Some(if c.shift {
                    k.to_uppercase()
                } else {
                    k.to_string()
                }),
                _ => None,
            };
            self.event(Input::Key {
                chord: &c,
                typed: typed.as_deref(),
                repeat: false,
            });
        }
    }

    /// Text typed into a field: one text key per character.
    fn type_text(&mut self, text: &str) {
        for ch in text.chars() {
            let key = if ch == ' ' {
                "space".to_string()
            } else {
                ch.to_string()
            };
            let c = chord(&key);
            let typed = ch.to_string();
            self.event(Input::Key {
                chord: &c,
                typed: Some(&typed),
                repeat: false,
            });
        }
    }

    /// Everything a key can change that a person could see, as text.
    fn print(&self) -> String {
        let st = &self.fx.state;
        let words = st
            .stage_vm
            .notice
            .as_ref()
            .map(|n| n.text(&|t| t.to_string()));
        // What a key leaves behind whatever it does (the event before, T3; the hold of the
        // window, F3) is no act.
        let mut vm = st.stage_vm.clone();
        for p in vm.panes.iter_mut().chain(vm.inset.iter_mut()) {
            p.input.prev = Default::default();
        }
        vm.hold_until = None;
        format!(
            "{:?}|{:?}|{:?}|{:?}|{:?}|{:?}|{}|{}|{:?}|{:?}|{:?}|{:?}|{:?}",
            vm,
            st.mode,
            st.toast,
            words,
            st.light_theme,
            st.hub,
            st.stage.here_only,
            st.term_back,
            st.shells,
            self.cmds,
            st.stage_vm
                .menu
                .as_ref()
                .map(|m| m.find.as_str().to_string()),
            st.stage.queue.items.len(),
            st.zoom,
        )
    }

    /// The words the person is told: the notice and the toast.
    fn told(&self) -> String {
        let st = &self.fx.state;
        let n = st
            .stage_vm
            .notice
            .as_ref()
            .map(|n| n.text(&|t| t.to_string()));
        format!(
            "{} {}",
            n.unwrap_or_default(),
            st.toast.as_ref().map_or("", |t| &t.text)
        )
    }
}

/// What a route did: the print of the stage before and after, the words told, and whether
/// the pane is locked after (a text key that is no key of the object locks it, T5: that is
/// a refusal, not an act).
struct Done {
    after: String,
    told: String,
    locked: bool,
    /// The menu is still open: the name found no row to act on.
    menu_open: bool,
    /// The same keys with the last act left out: what the person gets from the keys that
    /// only set the scene (the menu opened and closed, a field opened and closed).
    control: String,
}

impl H {
    fn locked(&self) -> bool {
        self.fx
            .state
            .stage_vm
            .pane()
            .is_some_and(|p| p.input.locked.is_some())
    }
}

/// Runs a route on a fresh state.
fn drive(step: &Step) -> Done {
    let run = |commit: bool| {
        let mut h = H::at(step.at);
        h.press(step.pre);
        h.cmds.clear();
        let before = h.print();
        match step.via {
            Via::Keys(last) => {
                if commit {
                    h.press(last);
                }
            }
            Via::Menu(text) => {
                h.press("ctrl+shift+space");
                h.type_text(text);
                h.press(if commit { "down enter" } else { "esc" });
            }
            Via::Reply(text) => {
                h.press("i");
                h.type_text(text);
                h.press(if commit { "ctrl+enter" } else { "esc" });
            }
        }
        let open = h.fx.state.stage_vm.layer == Some(Layer::Menu);
        (before, h.print(), h.told(), h.locked(), open)
    };
    let (before, after, told, locked, menu_open) = run(true);
    let control = match step.via {
        Via::Keys(_) => before.clone(),
        _ => run(false).1,
    };
    Done {
        after,
        told,
        locked,
        menu_open,
        control,
    }
}

// ---------------------------------------------------------------------------------------
// The tests
// ---------------------------------------------------------------------------------------

fn gap(id: &str) -> Option<&'static str> {
    GAPS.iter().find(|(g, _)| *g == id).map(|(_, why)| *why)
}

fn route(id: &str) -> Option<&'static Route> {
    ROUTES.iter().find(|r| match r {
        Route::Step(i, ..) | Route::Window(i, ..) | Route::Plumbing(i) => *i == id,
    })
}

fn route_id(r: &Route) -> &'static str {
    match r {
        Route::Step(i, ..) | Route::Window(i, ..) | Route::Plumbing(i) => i,
    }
}

/// Every registry action has exactly one entry: a route, plumbing, or a listed gap. The
/// tables hold no id the registry lacks. A new action fails here until it has one.
#[test]
fn every_action_has_one_stage_route() {
    let ids = ids();
    let have: BTreeSet<&str> = ids.iter().map(String::as_str).collect();
    assert_eq!(have.len(), ids.len(), "registry ids are unique");
    let missing: Vec<&str> = ids
        .iter()
        .map(String::as_str)
        .filter(|i| route(i).is_none() && gap(i).is_none())
        .collect();
    assert!(
        missing.is_empty(),
        "actions with no Stage route and no listed gap (add a route to ROUTES, or a gap with its reason to GAPS):\n{}",
        missing.join("\n")
    );
    let stale: Vec<&str> = ROUTES
        .iter()
        .map(route_id)
        .chain(GAPS.iter().map(|(g, _)| *g))
        .filter(|i| !have.contains(i))
        .collect();
    assert!(
        stale.is_empty(),
        "entries of actions that are gone: {stale:?}"
    );
    let mut seen = BTreeSet::new();
    for r in ROUTES {
        assert!(seen.insert(route_id(r)), "{} has two routes", route_id(r));
    }
}

/// A gap is not also a route, and each has a reason in words.
#[test]
fn no_gap_is_also_a_route() {
    for (id, why) in GAPS {
        assert!(route(id).is_none(), "{id} is a gap and a route");
        assert!(why.split_whitespace().count() >= 3, "{id}: say why");
    }
}

/// No action is "classic only": the gaps of the table are the whole of what is left, and
/// every one has a reason (the allow-list is the report). The count may only go down.
#[test]
fn no_action_is_classic_only_without_a_listed_reason() {
    assert!(
        GAPS.len() <= MAX_GAPS,
        "{} gaps; the audit allows {MAX_GAPS}: close one or explain it in the report",
        GAPS.len()
    );
}

/// The number of listed gaps at the end of PLAN task 16.1.
const MAX_GAPS: usize = 67;

/// Plumbing is no command: nothing binds it, it has no config name and the palette does not
/// offer it.
#[test]
fn plumbing_is_no_command() {
    for r in ROUTES {
        let Route::Plumbing(id) = r else { continue };
        let s = SPECS
            .iter()
            .find(|s| id_of(s) == *id)
            .unwrap_or_else(|| panic!("{id}"));
        assert!(s.name.is_empty(), "{id} has a config name");
        assert!(s.default_chords.is_empty(), "{id} has a chord");
        assert!(!s.palette, "{id} is in the palette");
    }
}

/// Each route, driven on the real reducer, does something a person can see or a command the
/// app runs, and never tells the person to go to the classic layout.
#[test]
fn every_route_does_something_in_stage() {
    let mut faults = vec![];
    for r in ROUTES {
        match r {
            Route::Plumbing(_) => {}
            Route::Window(id, at, action) => {
                // The window does theme and zoom: the registry gives the chord to the act.
                let chord = Scope::Normal
                    .bindings()
                    .iter()
                    .find(|b| b.action.is_some_and(|a| a == *action))
                    .map(|b| b.chord.clone());
                let _ = at;
                if chord.is_none() {
                    faults.push(format!("{id}: Normal binds no chord to {}", action.name));
                }
            }
            Route::Step(id, at, pre, via) => {
                let step = Step {
                    at: *at,
                    pre,
                    via: *via,
                };
                let d = drive(&step);
                if d.after == d.control {
                    faults.push(format!("{id}: {via:?} on {at:?} after {pre:?} did nothing"));
                }
                if d.menu_open && matches!(via, Via::Menu(_)) {
                    faults.push(format!("{id}: the menu found no row for {via:?}"));
                }
                if d.locked {
                    faults.push(format!(
                        "{id}: {via:?} on {at:?} locked the pane: no key there"
                    ));
                }
                let told = d.told;
                let lower = told.to_lowercase();
                if lower.contains("classic") || lower.contains("not in this layout") {
                    faults.push(format!(
                        "{id}: Stage tells the person to use classic: {told}"
                    ));
                }
            }
        }
    }
    assert!(
        faults.is_empty(),
        "routes that fail:\n{}",
        faults.join("\n")
    );
}

// ---------------------------------------------------------------------------------------
// The gaps this audit closed: the acts of a hub view, by name (§9.6)
// ---------------------------------------------------------------------------------------

use neil_ui::{
    Action,
    stage::menu::{self, Target},
    views::{feed, ledger, prs},
};

/// The acts of the view that is in focus, as the menu lists them.
fn lens_acts(h: &H) -> Vec<Action> {
    menu::menu(&h.fx.state)
        .map(|m| {
            (m.entries.iter())
                .filter_map(|r| match &r.target {
                    Target::LensAct(a) => Some(a.clone()),
                    _ => None,
                })
                .collect()
        })
        .unwrap_or_default()
}

/// §9.6: the menu lists the acts of the lens in focus that have no key, and only those: no
/// other lens' acts, none on the home stage, none that needs a field of its own or that
/// has an outside effect.
#[test]
fn the_menu_lists_the_acts_of_the_lens_in_focus() {
    let mut h = H::at(At::Home);
    h.press("ctrl+shift+space");
    assert_eq!(lens_acts(&h), vec![], "no lens in focus: no lens acts");

    let mut h = H::at(At::Lens("alt+l"));
    h.press("ctrl+shift+space");
    let acts = lens_acts(&h);
    assert!(acts.contains(&Action::Ledger(ledger::Act::SizeLarger)));
    assert!(acts.contains(&Action::Ledger(ledger::Act::ToggleUsd)));
    assert!(
        !acts.contains(&Action::Feed(feed::Act::MarkRead)),
        "another view's act"
    );
    assert!(
        !acts.contains(&Action::Ledger(ledger::Act::LearnAdd)),
        "an act that needs a field of its own"
    );

    let mut h = H::at(At::Lens("alt+f"));
    h.press("ctrl+shift+space");
    let acts = lens_acts(&h);
    assert!(acts.contains(&Action::Feed(feed::Act::MarkAllRead)));
    assert!(
        !acts.contains(&Action::Feed(feed::Act::AddSub)),
        "a form of Settings"
    );

    // Pull requests: marks and the filter are listed; approve stays on its own keys.
    let mut h = H::at(At::Lens("alt+r"));
    h.press("ctrl+shift+space");
    let acts = lens_acts(&h);
    assert!(acts.contains(&Action::Prs(prs::Act::ToggleMark)));
    assert!(
        !acts.contains(&Action::Prs(prs::Act::Approve)),
        "has `Shift+A`"
    );
    assert!(
        !acts.contains(&Action::Prs(prs::Act::Spawn)),
        "starts a session: it has `f`"
    );
}

/// The act runs the view's own reducer: `longer period` changes the Ledger's period size
/// and `mark all read` moves the Feed's watermark; a held `Enter` on the row does not.
#[test]
fn a_lens_act_by_name_runs_the_view_act() {
    let mut h = H::at(At::Lens("alt+l"));
    let size = h.fx.state.hub.ledger.period.clone();
    h.press("ctrl+shift+space");
    h.type_text("longer period");
    h.press("enter");
    assert_eq!(
        h.fx.state.hub.ledger.period, size,
        "Enter acts only on a chosen row"
    );
    h.press("down enter");
    assert_ne!(h.fx.state.hub.ledger.period, size, "a longer period");
    assert_eq!(h.fx.state.stage_vm.layer, None, "the panel closed");

    let mut h = H::at(At::Lens("alt+f"));
    assert_eq!(h.fx.state.hub.feed.read_upto, None);
    h.press("ctrl+shift+space");
    h.type_text("mark all read");
    h.press("down enter");
    assert_eq!(
        h.fx.state.hub.feed.read_upto,
        Some(7),
        "read up to the newest event"
    );
}

/// I9: approve-the-marked reached by name only opens the stage confirm; `Ctrl+Enter` sends,
/// at the head that was shown. Nothing goes without a mark.
#[test]
fn approve_marked_by_name_opens_the_confirm_and_sends_nothing() {
    let approves = |cmds: &[Cmd]| {
        cmds.iter()
            .filter(|c| matches!(c, Cmd::ApprovePrs(..)))
            .count()
    };
    let mut h = H::at(At::Lens("alt+r"));
    h.press("ctrl+shift+space");
    h.type_text("approve the marked");
    h.press("down enter");
    assert_eq!(approves(&h.cmds), 0, "nothing marked: nothing sent");
    assert!(
        h.fx.state
            .stage_vm
            .pane()
            .is_some_and(|p| p.input.confirm.is_none())
    );

    let mut h = H::at(At::Lens("alt+r"));
    h.press("ctrl+shift+space");
    h.type_text("mark or unmark");
    h.press("down enter");
    h.press("ctrl+shift+space");
    h.type_text("approve the marked");
    h.press("down enter");
    assert_eq!(approves(&h.cmds), 0, "the name opens the confirm only");
    assert!(
        h.fx.state
            .stage_vm
            .pane()
            .is_some_and(|p| p.input.confirm.is_some()),
        "the stage confirm is open"
    );
    h.press("ctrl+enter");
    assert_eq!(approves(&h.cmds), 1, "Ctrl+Enter sends");
}
