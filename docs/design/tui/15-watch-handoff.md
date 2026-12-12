# 15 Watch lane handoff (`tui13-watch`, 2026-12-12)

Follows [`14-watch-handoff.md`](14-watch-handoff.md). User doc: [`docs/WATCHES.md`](../../WATCHES.md).

## Done

1. `every = "10s"` for `kind = "once"` (min 5s, max 24h; error on `watch`). The host re-runs after the last run ended: no overlap, own thread, stops when the row stops or is closed, or Neil quits. The last reading and the need carry over between runs (`Svc.held`); a failure notifies once.
2. Deleted pods without `--output-watch-events`: a 30s one-shot `kubectl get pods` (argv derived by `watch::reconcile_argv`, no shell, scrubbed env, 1 MiB cap, 20s kill) feeds `Watcher::reconcile`. Rows missing from the snapshot are dropped; a row a newer watch line set is kept. Output stays out of the 5,000-line log.
3. `notify = true | false | "fail"` per command, stored in the spec; the desktop asks `View::tells()` before it sends.
4. Palette rows show the state glyph and the reading of commands that have a row (from the existing rows snapshot, no polling).
5. Palette editing: `Ctrl+E` edit (a repo command opens "copy to your config"), `Ctrl+N` add, `Ctrl+D` twice delete. Writes only the user config via `toml_edit` (`commands::upsert_command` / `delete_command`, I/O in `commands::edit_user` on a job, `.bak` + atomic rename). Comments and formatting stay. Validated before write.

## Decisions

- No migration (spec JSON fields only; old specs read as before).
- `parse_every` lives in neil-core (neil-ui's duration parser is in minutes and not reachable).
- Reconcile is for `kubectl get pods` with `-w`/`--watch`/`--watch-only` and known flags only; unknown flags or `-o` other than `wide` mean no snapshot.
- `notify = "fail"` passes only for a non-zero exit, a start failure, or watch state Failed.
- Palette reads `[[command]]` from the user file itself so edits show before the hot reload.

## Not done

- Reconcile is skipped for `-o json` pod watches (the snapshot form differs).
- The form does not edit `cwd`, `parser`, `ok`, `fail` (kept as they are); no cursor movement inside a field; `Tab` belongs to the lanes, so fields move with Up/Down.
- No end-to-end desktop test of the OS notification or the desktop `edit_command` (covered via core tests).
- Palette editing uses the first user config path only if the config is split across layers.

## Migrations

None (0033 to 0036 stay free).

## Upstream cascivo issue text

None.
