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
| L4b | Picker top level lists groups, `Discovered cloud sessions (8) ›` and `Discovered local sessions (n) ›` (an empty group is left out), then the start items. `Enter`/`→` on a group lists only its sessions (breadcrumb in the title): type to filter (every word, title or repository), `Space` marks (marks survive the filter and the level), `Enter` adds the marked, else the current one, `Ctrl+O` opens a cloud session on claude.ai (plain `o` is a filter character here), `Esc` clears the filter, then goes up, then closes; `←` goes up at once. |
| L4c | `o` on a cloud activity (Activities and Details lanes, Ctrl+K "lanes: open the cloud session in the browser") opens `https://claude.ai/code/<session id>` (`neil_core::claude_ai::session_url`; the id is the board's `cloud_session_id`, not the activity key) with the profile's browser, else `xdg-open` / `open` / `rundll32`, on a job thread. A success toasts the URL; a failure (no display, no opener, opener exits non-zero within 1.5 s) toasts the URL with the reason and copies the URL to the clipboard (OSC 52). A local session says only cloud sessions have a page. |
| L5 | Picker "Start new": local session, cloud session (prompt field), terminal, watch PR (`owner/name#12`), watch command (argv, every 60 s). Sessions go through the plan executor + `spawn_planned` with the project set, the rest through `Store::add_activity`. Workflows and subscriptions are not activity kinds: they stay on Ctrl+K. |
| L6 | Activities lane = the selected project's activities, then one group row per sub-project (recursive) with theirs. Children (`parent_id`) under parents. Left/Right fold; at an edge they move the focus. |
| L7 | Details: a Local/Cloud activity whose session the board knows shows the session pane (terminal tabs, `Enter` enters the terminal); every other kind, or an unknown session, shows facts (kind, title, repo, account, key). Activity events are not shown yet. |
| L7b | Details terminal: a Terminal activity gets a shell of its own (`TermKey` session `term:<activity id>`, tab `Shell(0)`; started off the loop in `$HOME` when first shown, kept running across selection, ended on quit; a discovered `session/n` terminal uses that session's shell when it runs here). Focusing Details (Tab, Right, click) or `Enter`/`i` gives the shown terminal (shell or session agent) the keyboard; `Ctrl+g Esc` gives it back, focus stays on Details; another lane taking focus leaves too. An ended shell restarts on `Enter`. Outside terminal focus `/`, `End`, `PgUp/PgDn` are the pane's. The footer shows `keys::lanes::TERMINAL` while the terminal has the keys; Ctrl+K "lanes: type in the terminal". Under the lanes the session pane no longer takes `Esc`/`Enter` itself (`term::intercept`). |
| L7c | Terminal history (`term::persist`): a terminal activity's own shell (`term:<id>`) keeps, under `<data_dir>/terminals/<id>/` (dir 0700, files 0600): `history` (bash/zsh `HISTFILE`, `HISTSIZE`/`SAVEHIST` 10000; bash also `PROMPT_COMMAND` = `history -a` + OSC 7 cwd report; fish: `fish_history=neil_<id>` in fish's own data dir; other shells untouched); `scrollback` (last 5000 lines, plain text, SGR dropped) written on shell exit (blocking pool) and on quit (after the loop ended); `cwd` (last OSC 7, else the start folder). The next shell starts in `cwd` (if it still exists, else `$HOME`) with the saved scrollback above it and a dim `— restored from <UTC time> —` line. A user rc that sets `HISTFILE`/`PROMPT_COMMAND` wins. Every snapshot reload prunes folders of activities no longer in the store (off the loop). Discovered `session/n` shells are not kept. |
| L8 | Keys (hints live in `neil_ui::stage::keys::lanes`, used by the footer and help): `Tab`/`Shift+Tab` lanes; `j k ↑ ↓` move; `h l ← →` fold / lane at the edge; `n` new project, `N` new sub-project, `a` add activity, `r` rename, `d` delete (confirm `y`), `m` move (pick a new parent, top row = top level), `u` unassign activity; `Esc` cancels. Ctrl+K lists: lanes, new project, new sub-project, add activity, classic stage. Mouse: click selects and focuses a lane. |
| L9 | Shared files: `app.rs` (field, two routing lines), `views/mod.rs` (body switch), `drive.rs`/`layers/mod.rs` (one line each: `lanes::open_cmd`), `keys.rs`/`menu.rs` (appended actions). |
| L10 | The old Home pages (projects/project with Unsorted) stay reachable from Ctrl+K "home: projects"; nothing became dead code. |

## Tests

`tests/lanes.rs` (TestLoop over an in-memory Db): snapshots of each lane at 80x24, 120x40,
200x60 (`tests/snapshots/lanes/`); flows: empty start hints, create project, create
sub-project, rename, delete with confirm, move under another parent (cycle refused), fold,
focus by Tab/arrows/click, picker assigns two sessions, picker hides out-of-scope and
assigned ones, start terminal. Storage: migration, parent, cycle, subtree delete.
