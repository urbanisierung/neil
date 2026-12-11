# TUI round 2: the three lanes (2026-12-11)

Branch `stage/tui2-lanes`. Owner feedback: the main screen is three vertical lanes,
**Projects | Activities | Details**, keyboard first. Other lanes of the same round: Ctrl+K
input (`stage/tui2-palette`), first-run wizard + `neil reset` (`stage/tui2-setup`). This
lane does not touch palette key routing, onboarding or the wizard.

## Decisions

| # | Decision |
|---|---|
| L1 | New area `views/lanes/` (mod, tree, picker, details). `App.lanes.on` picks the lanes as the body of the shell; `App::live` sets it, test constructors leave it off, so the existing Stage snapshots stay valid. The classic Stage stays reachable: Ctrl+K "lanes: classic stage" toggles; a lens, PR or watch pane opened from Ctrl+K draws over the lanes as before (the lanes give way while one is open). |
| L2 | Data: `project.parent_id` (migration 0026, additive, NULL = top level, `ON DELETE CASCADE`; older binaries ignore the column). `neil_core::project::{creates_cycle, subtree}` are pure; storage refuses a cycle or a missing parent. Deleting a project deletes its sub-projects; their activities go back to unassigned (existing `SET NULL`). |
| L3 | Empty start: the lanes show only projects and the activities filed in them. Unassigned (discovered) activities are never listed in a lane; they appear only in the add-activity picker. |
| L4 | Picker "Sessions": unassigned top-level Local and Cloud activities that pass `ScopeFilter` (profiles.<p>.repos, cloud_scope, `[[repos]]`), cloud first. `Snapshot.candidates` carries them; `DesktopStore` applies the filter off the loop, the plain `Db` store lists all. Multi-select with Space, Enter assigns (children follow, `activity_file`). |
| L5 | Picker "Start new": local session, cloud session (prompt field), terminal, watch PR (`owner/name#12`), watch command (argv, every 60 s). Sessions go through the plan executor + `spawn_planned` with the project set, the rest through `Store::add_activity`. Workflows and subscriptions are not activity kinds: they stay on Ctrl+K. |
| L6 | Activities lane = the selected project's activities, then one group row per sub-project (recursive) with theirs. Children (`parent_id`) under parents. Left/Right fold; at an edge they move the focus. |
| L7 | Details: a Local/Cloud activity whose session the board knows shows the session pane (terminal tabs, `Enter` enters the terminal); every other kind, or an unknown session, shows facts (kind, title, repo, account, key). Activity events are not shown yet. |
| L7b | Details terminal: a Terminal activity gets a shell of its own (`TermKey` session `term:<activity id>`, tab `Shell(0)`; started off the loop in `$HOME` when first shown, kept running across selection, ended on quit; a discovered `session/n` terminal uses that session's shell when it runs here). Focusing Details (Tab, Right, click) or `Enter`/`i` gives the shown terminal (shell or session agent) the keyboard; `Ctrl+g Esc` gives it back, focus stays on Details; another lane taking focus leaves too. An ended shell restarts on `Enter`. Outside terminal focus `/`, `End`, `PgUp/PgDn` are the pane's. The footer shows `keys::lanes::TERMINAL` while the terminal has the keys; Ctrl+K "lanes: type in the terminal". Under the lanes the session pane no longer takes `Esc`/`Enter` itself (`term::intercept`). |
| L8 | Keys (hints live in `neil_ui::stage::keys::lanes`, used by the footer and help): `Tab`/`Shift+Tab` lanes; `j k ↑ ↓` move; `h l ← →` fold / lane at the edge; `n` new project, `N` new sub-project, `a` add activity, `r` rename, `d` delete (confirm `y`), `m` move (pick a new parent, top row = top level), `u` unassign activity; `Esc` cancels. Ctrl+K lists: lanes, new project, new sub-project, add activity, classic stage. Mouse: click selects and focuses a lane. |
| L9 | Shared files: `app.rs` (field, two routing lines), `views/mod.rs` (body switch), `drive.rs`/`layers/mod.rs` (one line each: `lanes::open_cmd`), `keys.rs`/`menu.rs` (appended actions). |
| L10 | The old Home pages (projects/project with Unsorted) stay reachable from Ctrl+K "home: projects"; nothing became dead code. |

## Tests

`tests/lanes.rs` (TestLoop over an in-memory Db): snapshots of each lane at 80x24, 120x40,
200x60 (`tests/snapshots/lanes/`); flows: empty start hints, create project, create
sub-project, rename, delete with confirm, move under another parent (cycle refused), fold,
focus by Tab/arrows/click, picker assigns two sessions, picker hides out-of-scope and
assigned ones, start terminal. Storage: migration, parent, cycle, subtree delete.
