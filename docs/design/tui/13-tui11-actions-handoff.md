# 13 Plugin item actions lane handoff (`tui11-actions`, 2026-12-12)

Follow-up "Plugin `[[action]]`s under `.`" of [`12-ext-handoff.md`](12-ext-handoff.md).
User docs: [`docs/PLUGINS.md`](../../PLUGINS.md#actions-on-an-item-row).

## What changed

| Piece | Where |
|---|---|
| `ActionDecl` gains `kind` (item action), `key` (`A-Z`/`0-9`), `write`; `label` is an alias of `title`. Rules: `kind` must be an `[[activity]]` kind, keys unique per kind, ids unique, `write` needs `request-write`, `key`/`write` need `kind`. An item action needs `activities`, not `palette`. | `crates/neil-plugin/src/manifest.rs` |
| `PluginHost::item_actions()` (plugin, decl, may run), `run_item_action(plugin, action, kind, id)` (gate: `activities` granted; `write` → `request-write` granted, else `HostError::NoWrite`; args `{"kind","id"}` as JSON; `poll_budget` deadline). `actions()` / `run_action` are palette-only now (no `kind`). | `crates/neil-plugin/src/host.rs` |
| `Store::item_actions`, `Store::run_item_action`, `ItemActionLine` | `crates/neil-tui/src/views/home/store.rs` |
| `.` menu: `menu::Item.key` is `Cow<'static, str>`; an ext row's menu gets the plugin's actions (`ext::menu_items`); `open_menu` reads them off the loop (`ext::load_actions`, `Msg::Actions`) and rebuilds the open menu. `Msg::Act` runs one (job), `Msg::Acted` shows the result (state at once; failure: status + `Action` fact). | `crates/neil-tui/src/views/lanes/{menu,mod}.rs`, `kinds/ext.rs` |
| Desktop: `plugin::items::{actions, run, state_of, ACTION_WAIT}` (15 s wait; the answer is parsed with `split_items`, so the same URL/host/text rules apply), `DesktopStore` forwards. | `apps/neil-desktop/src/{plugin,home_store}.rs` |
| Demo plugin 0.3.0: `request-write`, actions `close` (`C`) and `assign-me` (`A`), both `write`; state kept in kv, answer is the ticket JSON. Fixture rebuilt. | `examples/plugins/acme-tracker/`, `crates/neil-plugin/tests/fixtures/acme-tracker.wasm` |
| v2 test fixture: `on-action "spin"` (hangs in the guest). Rebuilt. | `crates/neil-plugin/tests/fixture-src-v2/`, `fixtures/test-plugin-v2.wasm` |

## Keys

- `.` on an ext row: Neil's rows, then the plugin's actions with their own key (capital
  letter or digit, so it never clashes with the menu's lower-case keys). No key: Enter only.
- Details "Keys" line: `o open link · s session from it · . actions`.

## Migrations

None. The state an action returns goes to the existing `activity_state` (`activity_state_put`).

## Tests

- `neil-plugin/tests/item_actions.rs`: manifest parse and refusals (no feature); with
  `--features compile`: run updates the item (acme), gating without the grant
  (`NoWrite`, plugin not called), a hung action stopped at the deadline (fx2 `spin`).
- `neil-tui/tests/lanes_ext.rs`: menu lists actions (snapshot `menu_actions_120x40`), a
  not-granted action runs nothing, a run updates the row (and survives a reload), a failure
  shows in status and Details.
- Desktop `plugin::items::action_tests`: answer parsing (same id only, host check).

## Decisions

- "argv run by the plugin host": plugins are WASM components, so the action's "argv" is
  the structured args `{"kind","id"}` passed to `on-action`. No shell, no process; an
  `argv` field in the manifest is refused (unknown field).
- Consent is the existing grant: `request-write` asked in the manifest and granted at
  install/enable. No extra confirm dialog per run. A not-granted write is listed (so the
  user sees why) but refused in the TUI and again in the host.
- Two deadlines: the host's `poll_budget` epoch (30 s; stops the guest) and the desktop's
  `ACTION_WAIT` (15 s; also covers a full queue). The menu never waits.
- The action list is cached in `lanes.ext_acts`, refreshed on every `.` on an ext row.

## Follow-ups

- Confirmation prompt for destructive actions (`danger = true` in the manifest).
- Item actions in the command palette / Find.
- `neil plugin show` does not list item actions separately yet.
