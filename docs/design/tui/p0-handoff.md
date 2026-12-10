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
[`docs/PERFORMANCE.md`](../../PERFORMANCE.md#terminal-ui-budgets-tui-plan-012--013). Key latency is
gated inside the binary (`NEIL_TUI_STATS`): the PTY path alone has a 1.8 ms p99 floor.

## Shared files touched outside the TUI

- `crates/neil-core/src/{lib.rs, ui_thread.rs}`: the loop-thread guard (one `pub mod` line).
- `crates/neil-storage/src/db.rs`: `assert_off("storage")` in `conn()` / `rconn()`.
- `crates/neil-ui/src/{handle.rs, gui/mod.rs, lib.rs, Cargo.toml}`: `AppHandle` moved out of
  `gui/` (`GuiHandle` is an alias); tokio is no longer optional in `neil-ui`.
- `crates/neil-ui/src/stage/fit.rs`: `fit_cols` (new code only).
- `apps/neil-desktop`: features `tui`, `app-handle`; `tui_launch.rs`; `demo` builds without
  `gui`; `--gui`, `--headless` flags.
