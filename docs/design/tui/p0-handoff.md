# TUI phase 0: what the lanes get (2026-12-10)

Phase 0 of [`03-plan.md`](03-plan.md) (branch `stage/tui-p0`, merged into `stage/tui`).
Read this before starting a lane. Owner decisions D1-D5 are taken as the plan recommends.

## Crate `neil-tui`

| Need | Use |
|---|---|
| Root model, messages | `app::App` (the `rt::Program`), `msg::Msg` (complete: add variants only to your area's `Msg`) |
| Your area | `views/<area>/mod.rs`: `pub enum Msg`, `fn update(&mut App, Msg, &mut Fx)`, `fn view(&App) -> Node<Msg>`; the registry line in `views/mod.rs` already exists |
| cascivo | only via `neil_tui::ui` (re-exports); never `use cascivo_tui` elsewhere (H8) |
| Long lists / tables | `ui::vlist::VList` + `ListState`, `ui::vtable::VTable` + `TableRows` (rows stay in the model behind `Arc`/`Rc`; H4) |
| Mouse | widgets call `rt::hits::push(rect, Target::new(id).item(i))` while rendering; `App::mouse` maps `MouseIn` to messages. Overlays: `hits::set_layer(n)`; a modal area: `Target::block()`. Drag: `Target::draggable()` |
| Hardware cursor | `rt::cursor::request(pos, shape)` from the leaf that edits text |
| Popups, splits, scroll | `ui::popup::{place, Popup}`, `ui::split::{sizes, resize, Divider}`, `ui::scroll::ScrollView` |
| Tone -> colour | `ui::tone` (one table) |
| Width class | `neil_ui::stage::fit::fit_cols(cols)` (compact < 100, narrow < 140, mid < 200, wide) |
| I/O | never on the loop thread (H3). `app::Jobs` runs `AppHandle` calls on the app runtime and answers with a `Msg`. Storage panics in debug builds when called from the loop thread (`neil_core::ui_thread`) |
| Keys | `rt::input::chord_of(&KeyEvent, &dyn ChordScope)` = the GUI's chord rules. Phase-0 shell keys are in `App::key` (1.6/1.7 replace them with the registry) |
| Tests | `rt::test::TestLoop`: `press("ctrl+k")`, `type_text`, `paste`, `click`, `right_click`, `wheel`, `drag`, `resize`, `advance`, `snapshot(area, name)`; `proto = Proto::Legacy` to type as a terminal without the kitty protocol |
| Snapshots | `tests/snapshots/<area>/<name>.snap` (text + fg/bg role layers); `UPDATE_SNAPSHOTS=1` rewrites; a lane writes only its area |
| Key table | `tests/golden/keys.txt`: every default chord in legacy and kitty terminals; 19 legacy-unreachable today, 1.7 brings it to 0 |

## Launch

`neil` (and `neil demo`) with a terminal on stdin and stdout runs the TUI in the foreground
(feature `tui`, default). `--gui` opens the window while the `gui` feature exists;
`--headless` runs services only. While the TUI runs, stderr goes to `<data_dir>/neil.log`.
Built by the feature `app-handle` (shared by `gui` and `tui`): `app_handle()` in `main.rs`.
Hooks whose code is still GUI-only (`setup`, `integrations`, `feedback`, `cloud_guide`,
`organize`, `slack`, the hub) are `None` in the TUI until 4.4/4.6/4.7 ungate them. Safe mode
(invalid config) runs headless in a terminal until 4.4.

## Gates

`perf.yml` job `tui-probe` (`scripts/tui-probe.sh`, PTY), `bench.yml` (`neil-tui` bench
`frame`), the 20 MiB size gate (`scripts/size-gate.sh`). Numbers and budgets:
[`docs/PERFORMANCE.md`](../../PERFORMANCE.md#terminal-ui-budgets). Key latency is
gated inside the binary (`NEIL_TUI_STATS`): the PTY path alone has a 1.8 ms p99 floor.

## Shared files touched outside the TUI

- `crates/neil-core/src/{lib.rs, ui_thread.rs}`: the loop-thread guard (one `pub mod` line).
- `crates/neil-storage/src/db.rs`: `assert_off("storage")` in `conn()` / `rconn()`.
- `crates/neil-ui/src/{handle.rs, gui/mod.rs, lib.rs, Cargo.toml}`: `AppHandle` moved out of
  `gui/` (`GuiHandle` is an alias); tokio is no longer optional in `neil-ui`.
- `crates/neil-ui/src/stage/fit.rs`: `fit_cols` (new code only).
- `apps/neil-desktop`: features `tui`, `app-handle`; `tui_launch.rs`; `demo` builds without
  `gui`; `--gui`, `--headless` flags.

## 3.1 Lenses Queue and Sessions (`views/lens/host.rs`)

`App::host: Host` holds the `UiState` of `neil-ui`, the config and the last `SessionView`s; the TUI maps keys and
clicks to `neil_ui::stage::event` and paints `LensVm` (no lens logic of its own).

- Open a lens/pane: `Host::open(LensId)` (`Msg::Lens(lens::Msg::Open(id))`; `Alt+S` Sessions, `Alt+G` Queue in
  `App::key`). `Host::lens()` says which is open; `views::stage::view` draws it through `lens::view`
  (add your arm in `lens/mod.rs::view`, paint with `host::view(app, title)`).
- Run an Action: `Host::action(Action)` (`neil_ui::reduce`); a stage input: `Host::event(Input)`;
  keys/clicks: `Host::key`, `Host::click`. They return `Vec<Cmd>`.
- Run Cmds: `host::run(app, cmds)` -> `Jobs::run_cmd(cmd) -> Option<Cmd>` (off the loop; the answer is
  `lens::Msg::Done(toast)`). Wired: Refresh, ItemOverlay, Archive, Unarchive, Overlay, Batch, and in
  `lens/cmds.rs` (`Jobs::run_more`): OpenPr/OpenCompare/OpenArtifact/OpenClaude (`h.open`), PrTask (`hub.pr_task` ->
  `lens::Msg::PrTask` -> `pr_task_ready`: the wizard state is set), CloudCheck (`hub.cloud_check`, then a board read),
  ReloadView (`hub.load` -> `lens::Msg::View`; Prs -> `set_prs`, others -> `st.hub`), Spawn, Resume, FollowCloud,
  Alongside, CloneCheckout, CancelClone, Terminate, Group (blocking thread), Allow (`lens::Msg::Allow` -> stage
  `Input::Allow`). The rest is returned and kept in `Host::unrun` (tests read it). Tests: `tests/cmds.rs` (a minimal
  `AppHandle` with an in-memory orchestrator and stub hooks; also the live path `App::live` -> lens, Alt+S/G/R).
- Feeding: `Jobs::read_board` sends `lens::Msg::Views` before `RtMsg::Board`; `App::rt` calls `Host::feed_now`.
  Tests: `Host::feed_views(views, now)`.
- Layers: `Layer::DotList` (the `.` list of marked rows) and `Find` (filter) are drawn in the lens; any other
  stage layer is closed again with a toast until 4.x draw it; Menu/Help keys stay the shell's.

TODO (not done): Cmds not run: Answer, SendLine, Compact, SendKeys, Narro and Local terminal Cmds need a
terminal guard/screen (phase 2); Config (the Settings lens keeps its own edit state, 4b); setup/Open* dialogs,
Plugin, Anu, copy Cmds (4.x); the wizard that `PrTask` fills and the Allow lens are state only until 4.x draws them;
`ReduceCtx` has `guard`/`screen` = none; the peek/foot of the lens vm is not drawn; the head's state counts
are text, not click targets (`Click::FilterWord`); needs rows are one line; mouse `Shift` range needs a
terminal that reports it.

## 3.2 PRs lens and pull-request pane (`views/lens/prs.rs`, `views/stage/pr.rs`)

- Lens: `Alt+R` / `Host::open(LensId::PullRequests)`. Rows, groups, marks, filter and gates are the PRs view's
  (`views::screen(Prs)`, `stage::hub_lens`); `Host::remake` skips `lens_vm` for it. `Enter` opens the pane
  (`Host::open_pr`), `Space` marks, `Alt+A` approves the marked (the view's own confirm moved onto the stage pane).
- Pane: `Host::prs.pane` is the `PaneVm` of `stage::pane::screen`, drawn by `stage::pr::view`. Diff/pages/find/`Shift+A`/
  `Shift+M` are the reducer's (`stage::pr_pane`).
- Data: `Jobs::load_prs` (`hub.load(Prs)`), `read_pr` (`hub.pr_detail`), `run_pr` (`hub.pr_write`, then reload) run off the
  loop; answers are `lens::Msg::Prs`. `prs::pump` asks for reads after each lens message (`pr_pane::wants`/`lens_wants`).
  Tests feed `Host::set_prs` / `set_pr_detail`.
- Head pin: `prs::guard` (in `Host::settle`) drops a `Cmd::ApprovePrs`/`AutoMergePr` whose target head differs from the
  head the data shows now; `approve_refused_moved` draws the refused card; nothing is sent.
- Confirm: local bar in `stage/pr.rs` (the S1 `layers/confirm.rs` is still a stub); text/gate are the reducer's. Without
  kitty `Ctrl+Enter` arrives as `Enter` (which only closes): while a confirm is open `Ctrl+J` is `Ctrl+Enter`
  (`prs::legacy_accept`, named on the bar). A click only moves the cursor; it never approves.
- TODO: (`OpenPr`, `PrTask`, `Spawn` are wired in 3.x `cmds.rs`; `PrTask` sets the wizard, not drawn yet); the lens `.` list and menu by-name acts (4.1);
  mouse in the pane (paging by wheel); the 250 ms settle of `lens_wants` is not applied (the read starts at once);
  `Shift+A` on a pane when the pr_write is refused by GitHub shows a toast only (not the moved-head card).

## 3.3 Watched cloud pane and reply field (`views/stage/watched.rs`, `ui/textarea.rs`)

The watch pane is `neil_ui::stage::pane::screen_with` for a watched session on a Focus stage
(`watched::shown`); the TUI paints its `PaneVm` (head, strip, state block, away / no-link /
stuck cards, What it did, last message, Activity, Checks, Commits, Facts, State today, To type
into it, Set aside). Keys go to `Host::key`; a click only places the caret in the reply field.

- Open: `Enter` on a lens row (the reducer), or `stage::Msg::Watched(watched::Msg::Open(id))`.
- Detail: `Jobs::read_detail` on open and on every board read (`lens::Msg::Views` calls
  `watched::reread`); `watched::after` runs after every lens/pane update.
- Reply: the reducer's `TextUse::CloudSend` field (`Shift+D`, confirm) is drawn as a multi-line
  `TextArea`. `Enter` adds a line, `Alt+Enter` (and kitty `Ctrl+Enter`) puts the text into the
  reducer's draft and presses its save (`Cmd::SendCloud`). Paste inserts only. `Host::settle`
  keeps `Layer::Text` open for that field only.
- Run here (`watched::run`): `SendCloud` (`Jobs::send_cloud`, reply as `watched::Msg::Sent`),
  `OpenClaude` (`Jobs::open_claude`, `AppHandle::open` on a blocking thread). The rest goes to
  `host::run`.
- `Host::resize` sets `UiState::win_h` (rows x 18 px); the pane width is `cols x 9` px.

TODO (not done): `Cmd::CloudCheck` (`r`) is wired (`hub.cloud_check`); Changed and Commits need `brief::Lists` (no loader yet, so those blocks are
absent); the confirm of attach is `Ctrl+Enter` only (legacy-unreachable until 1.7 maps it);
`send_delay` has no window for cloud messages in the model (answers only); chips and card
buttons are not click targets (their keys work); Triage panes of watched items stay with 1.2.
