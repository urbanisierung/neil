# 13 Fixes: handoff (lane tui11-fixes, 2026-12-12)

Branch `stage/tui11-fixes`. Eight follow-ups of rounds 11 and 12, one commit each.

| # | Item | What changed | Test |
|---|---|---|---|
| 1 | Plugin tests share a host | The desktop plugin host is a `RwLock<Option<_>>`. `set_host_for_test` returns a guard that holds a global lock and clears the host on drop, so tests run one after the other, each with its own host. | `subscribe::tests` (both plugin tests, run together) |
| 2 | "Text file busy" | `install::retry_busy` tries the helper spawn again (25 ms, up to 40 times) only on ETXTBSY. Cause: another thread of the test process forks while it holds a write fd of the script; the child keeps the fd until its exec. | `install::busy_tests`; `a_hung_helper_is_killed_at_the_deadline` |
| 3 | Demo run rows under Billing | `seed_issues` returns the Widgets project id; the run rows use it. New `widgets_project` finds or makes the one Widgets project (issues, runs, services). | `demo::tests::run_rows_sit_under_widgets` |
| 4 | Catch-up lost at restart | New `neil_ui::catchup_keep` (text file `ui-catchup.txt` in the prefs dir: `since` and one letter per activity). Written on a job when focus is lost and once after the restore. Read on a job at start; on the first loaded snapshot it becomes the comparison point, and the card opens by itself when 10 minutes or more passed. | `catchup_keep` unit tests; `lanes_rows::catch_up_state_kept_by_the_last_run_is_used_after_a_restart` |
| 5 | `group_titles` not wired | The "Sessions rail" is the Left column. `left.rs` builds a `Kind::Title` fold row over sibling sessions without children whose titles share their first 2 words (3 or more), using the same `title_group` code as the lanes. Members show only their own rest, one level deeper. Open by default; fold with `l`/`h`/`Enter`; the state lives for the run (`Local.toggled`). `list::group_titles` itself stays (still used by hub lists). | `left::tests::similar_session_titles_fold_under_one_row`; lens snapshots regenerated |
| 6 | No Plugins group | Settings lens: new section "Plugins" (`DEFS`, `PLUGIN_DOCS`). `neil_ui::views::settings::Data.plugins` is filled by the desktop hub from the registry (no plugin code runs). Entries are read-only (lock text names `neil plugin`); `Enter` on `docs` opens the guide through the integrations `open_url` hook, on a job. | `tests/settings.rs::plugins_group_lists_installed_plugins_read_only` |
| 7 | Ext reload | `apply_items` returns how many rows got a different state; the tick then emits bus event `ext.state` (like `service.state`). The bus watcher in `app.rs` reloads on it. It is not a Feed kind and sends no notification. | `subscribe::tests::demo_plugin_feeds_the_feed` |
| 8 | 80x24 probe | Cause: the lanes footer fits the shell keys (`Ctrl+K menu · ? help · Tab lane · Ctrl+Q quit`) into two fifths of the row (32 cells at 80 columns) and `fit` drops the last hint first, which was quit. `always_keys` drops the keys before quit instead. 80 columns now show `Ctrl+K menu · Ctrl+Q quit`. | `lanes::view::tests::the_shell_keys_keep_quit_at_every_width`; 80x24 snapshots regenerated |

## Decisions

- Item 5: the Sessions rail in the TUI is `views/left.rs`; `neil_ui::rail::shape` feeds the old GUI rail only and was not touched. Title groups there are not kept across runs (fold state in memory).
- Item 6: only the TUI Settings lens (schema-driven) gets the group. The old GUI `Sec` list in `neil-ui` is unchanged. The docs URL is the public repo's `docs/PLUGINS.md`.
- Item 4: the file holds states, not text, no titles; a bad file counts as no file. After a restore the current states are kept, so a change you did not look at is shown once, not on every start.
- Item 7: `ext.state` rows are small events in the database. They are written only when a state changed.

## Probe at 80x24

`scripts/tui-probe.sh target/debug/neil demo --cols 80 --rows 24 --flood-lines 0`: first frame 126 ms and the marker is seen. On the debug build only the latency budgets fail (3.7 ms against 1.5 ms; 200x60 fails the same way). With the flood phase the debug build in this container fails identically at 80x24 and 200x60 (terminal pane), so that is not the layout. Run the release probe on a quiet machine to confirm.

## Migrations

None. The next free number is still 0033 (another lane may take it).

## Follow-ups

- Title groups in the Left column: keep the fold state across runs; a header row shows no needs count.
- The old GUI Settings `Sec` list has no Plugins entry.
- `ext.state` events are never pruned except by the normal event retention.
