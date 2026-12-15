# 12 External-item lane handoff (`tui10-ext`, 2026-12-12)

Plan: [`12-activities-r3-plan.md`](12-activities-r3-plan.md) §2.6. Spec:
[`12-activities-r2.md`](12-activities-r2.md) S6. User docs:
[`docs/PLUGINS.md`](../../PLUGINS.md#items-as-activities).

## What exists

| Piece | Where |
|---|---|
| Capability `activities` (API v2), `[[activity]]` (`kind`, `label`, `hosts`), `item_hosts()` | `crates/neil-plugin/src/{capability,manifest}.rs` |
| WIT record `item`, world `plugin-activities` (= `plugin` + `list-items`) | `crates/neil-plugin/wit-v2/neil-plugin.wit` |
| Host: `bindings3` (imports shared with v2 via `with`), `Job::List`, `list_items`, `activity_kinds`, item events gated on `activities`, `clean_item` | `crates/neil-plugin/src/host.rs` |
| `PluginItem` | `crates/neil-plugin/src/lib.rs` |
| `split_items` (item events → `ItemEvent`, URL host check, baseline-free), `item_key`, `url_on_hosts` | `crates/neil-subscribe/src/plugin.rs` |
| Kind `Ext` (`ext`, `⊞`, `e`, Direct, can need, parent of sessions, item) | `crates/neil-core/src/kind.rs` |
| `KindView` + the `a e` flow (`Pick`, `Msg`, `key`, `view`), `brief`, `parts` | `crates/neil-tui/src/views/lanes/kinds/ext.rs` |
| `Store::item_kinds`, `Store::list_items`, `ItemKindLine`, `ListedItem` | `crates/neil-tui/src/views/home/store.rs` |
| `BrowserLink::Item(ItemLink)` (https, no user, no secret) | `crates/neil-ui/src/model.rs` |
| Desktop: `plugin::items` (kinds, bounded `list`, `down`, `mark_down`), store hooks, `PollOut.items` + `apply_items` in the subscription tick | `apps/neil-desktop/src/{plugin,home_store,subscribe}.rs` |
| Demo plugin: tickets (open, waiting, done), `list-items`, item events | `examples/plugins/acme-tracker/`, fixture `crates/neil-plugin/tests/fixtures/acme-tracker.wasm` |
| Demo rows: project "Widgets tickets", three tickets with states | `apps/neil-desktop/src/demo.rs` `seed_ext_items` |
| Tests | `neil-plugin/tests/activities.rs` (needs `--features compile`), `neil-subscribe` `plugin::item_tests`, `neil-tui/tests/lanes_ext.rs`, desktop `subscribe::tests::demo_plugin_feeds_the_feed` (`--features plugin-compile`) |

## Shared touch points changed

- `kind.rs`: one variant `Ext` and one row, at the end.
- `kinds/mod.rs`: `pub mod ext;`, one `view_of` arm, the picker-letters test (`loctpwe`).
- `lanes/mod.rs`: `State.ext`, `Msg::Ext`, its update arm, modal key routing, paste, typing
  (one line each). `lanes/view.rs`: `active`, hints, overlay (one line each). `picker.rs`:
  its letters test.
- `home/store.rs`: two `Store` methods with defaults, two line types.
- `neil-ui` `keys::lanes`: `PICK_TOP` letters gain `e`; new rows `EXT_KINDS`, `EXT_SEARCH`,
  `EXT_EMPTY`, `EXT_ROW`. No golden changed.
- `neil-ui` `model.rs`: `BrowserLink::Item` (one test match in `neil-tui/tests/cmds.rs`
  gained an arm).
- `neil-tui/Cargo.toml`: `serde_json` in `[dependencies]` (already in the binary).
- `neil-core/src/capabilities.rs` + `docs/CAPABILITIES.md`: entry `plugins.items`.
- `neil-core` tests written for "no item kind yet": `plan.rs` (two), `project.rs` (derive
  covers every non-item kind), `tests/kinds.rs`. Sibling lanes adding item kinds will touch
  the same lines.
- `tests/typing.rs`: row "lanes plugin item search (a e)". `tests/home_projects.rs`: one ext
  row in the seeded project (its kind-label loop walks `ActivityKind::ALL`).
- Snapshots regenerated: picker rows (`lanes/picker_top_*`, `focus_picker_80x24`,
  `lanes_add/picker_120x40`, `lanes_usage/preflight_120x40`), capabilities dialog (count).
- Desktop `subscribe.rs`: `PollOut` gained `items` (every literal got `items: vec![]`).
- Docs: `LANES.md` (one row in the add table, one in the status table), `PROJECTS.md` (kind
  list), `SECURITY.md` (one paragraph), `PLUGINS.md` (section), `CHANGELOG.md`.

For the note lane's `LANES.md` table: kind row `External item ⊞ — a e — glyphs: the 8 shared
states; s session from it`.

## Decisions

- API stays v2: `list-items` is in a second world, so every existing v2 component still
  instantiates as `plugin`. A component gets `list-items` only with the grant and the export
  (`PluginActivities::new` on the same instance).
- Item events reuse `emit-event` on the `[[activity]]` kinds; they need `activities`, not
  `emit-events`, are split off before the Feed mapping and bypass the baseline (state, not
  news). The demo plugin ignores a refused item event so its issues still flow.
- The kind is not polled by Neil (H19): the plugin's own `[poll]` writes `activity_state` from
  the subscription tick; the lane reads it from the snapshot on its next reload.
- A plugin that cannot answer: `DesktopStore::snapshot` marks its rows `Unknown` and adds a
  `Plugin` fact with the reason, in memory only. `neil demo` uses the plain `Db` store, so its
  rows show their seeded states.
- `list-items` is a blocking `Store` call on a job, bounded by `LIST_WAIT` (10 s) on the app
  runtime. Searches are numbered by one process-wide counter, so an answer to a search of a
  closed flow never lands in a new one. `list-items` drops an item whose id would change on
  the way, so a row key always matches the item events of the same item.

## Cut or deferred

- Plugin `[[action]]`s under `.` on an item row: not done (writes stay behind `request-write`;
  the menu has no per-kind action hook yet).
- `s`: calls a stub (`ext::brief` + the local flow's prompt) instead of the issue lane's
  `kinds/brief.rs`; swap it once issue is merged. The new session is not filed under the item
  row yet (`Store::nest` after start), so Details show no `Tokens` line for it.
- No reload on `data_changed` of its own: states appear on the lane's next snapshot load.
- Item text cap: `ItemState::clean` (kind lane) cuts at 200 characters and adds `…` (201).
- Item and Feed events share the host's 100 emits per poll.
- The two desktop plugin tests share one `OnceLock` host (`set_host_for_test`); run alone they
  pass, together one of them sees the other's host.
