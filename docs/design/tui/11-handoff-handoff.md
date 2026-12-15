# 11 Lane `tui9-handoff`: handoff (2026-12-11)

Spec: [`11-strategy-r2.md`](11-strategy-r2.md) S4; plan: [`11-strategy-r3-plan.md`](11-strategy-r3-plan.md) §2.4.

## What shipped

| Task | Where |
|---|---|
| 1. `to_cloud_checks(dir, allowed)`: repository allowed, tree clean, branch pushed, not behind; each with a fix text and a fix action. `?` (unknown) never counts as a pass. | `neil-orchestrator/src/handoff.rs` (`READ_SHAPES`, `read_facts`, `checks_of`) |
| 2. `brief(BriefInput)` without a model (H15): title, repository, branch, last user prompt (redacted, from the claude transcript, newest 2 MiB), check lines. Editable before the start. | `handoff.rs` (`brief`, `last_prompt`), desktop store |
| 3. Card `H` on a local session: checks, `p` asks the session to commit and push (one line, `Surface::Local`, the user sees it), `c` copies the brief, `r` checks again; all green opens the brief field; `Ctrl+S` checks again and starts the cloud session (fake backend in tests), filed in the same project. | `neil-tui/src/views/lanes/handoff.rs`, `Orchestrator::handoff_to_cloud`, `handoff_ask_push` |
| 4. Card `H` on a cloud session: the route in words (folder on the branch / clean and switches / another worktree has it / "this folder has changes, a separate worktree is used"), teleport preselected, `←/→` alongside, one `Ctrl+S` (or Enter). | `branch_here::local_route` (read-only preview of `on_branch`), `Orchestrator::handoff_to_local`, `handoff_local_route` |
| 5. Links: `links` kind `handoff` (cloud is the child). Rows get `→` (local, continued in the cloud) or `←` (cloud, from a local session) in the status column; Details says it in words; `o` on either jumps to the other (falls back to the old `o` when there is no link). | `neil-storage/src/links.rs`, `views/status.rs` (`HANDOFF_OUT`/`HANDOFF_IN`), `lanes/handoff.rs` |

Tests: `neil-orchestrator/tests/handoff.rs` (10: every check against fixture repos, H14
no-change test hashing content and mtime of the tree and `.git` with a racy index, shape list
test, brief, last prompt, linked cloud start with the fake backend refused while dirty, route
reasons), `branch_here` unit test, `neil-tui/tests/lanes_handoff.rs` (5; snapshots in
`snapshots/lanes_handoff/`: each failing check with its fix line and the brief form at
80x24, 120x40, 200x60, the route card, linked rows, no route), `typing.rs` row
"lanes handoff brief (H)".

## Acceptance

- No `git push`, `commit`, `stash` or `fetch` in a handoff path: `READ_SHAPES` is the whole
  list (`symbolic-ref`, `config --get`, `status`, `rev-parse --verify`, `rev-list --count`,
  all with `--no-optional-locks` and `GIT_OPTIONAL_LOCKS=0`); a test asserts it and scans
  `handoff.rs` for write verbs and for `git_run(`/`::on_branch(`.
- Each failing check has a snapshot with its fix line; all green opens the brief form.
- `typing.rs` has a row for the brief field.

## Shared touch points changed

`lanes/mod.rs` (`pub mod handoff`, `Msg::Handoff`, `State.handoff`, `handoff::want` in
`want_refs`, one update arm, one key intercept, the `H` arm, the `o` arm now asks
`handoff::jump_target` first, `typing()` and `paste()` one line each), `lanes/view.rs`
(mark_rows, details, view dispatch; `active()` and the hint gate one line each),
`views/status.rs` (two cells appended), `home/store.rs` (six default trait methods),
`apps/neil-desktop/src/home_store.rs` (their implementations, `file_next_to`),
`neil-ui/src/stage/keys.rs` (`H` row, three hint tables), goldens `howto.txt`,
`neil-core/src/capabilities.rs` + `docs/CAPABILITIES.md` (`sessions.handoff`), `typing.rs`
(one row), `neil-orchestrator/src/lib.rs` (`branch_here` now `pub mod`), `CHANGELOG.md`,
`docs/LANES.md` (one row). No migration: `links.kind` has no CHECK, so `migrate.rs` is
untouched. Snapshots that moved: `dialogs/capabilities_*` (54 things), `layers/help_do_120x40`.

## Cut or deferred

- `branch_here::on_branch` still runs its best-effort `git fetch origin <branch>` when
  teleport puts a folder on a branch (existing behaviour of `follow_cloud`, not a handoff
  read). The preview `local_route` never fetches. Removing that fetch would break teleport
  for a branch only on origin; left for the owner.
- "Copy brief" copies through the existing OSC 52 `Copy` message (terminal clipboard).
- The brief's "last prompt" reads only the session's main transcript file, not a resumed
  one.

## Unverified claude behaviour

- Whether `claude --cloud "<brief>"` starts on the branch the brief names: claude has no
  branch flag Neil knows, so the brief asks the session to check it out. Tested with the
  fake backend only; manual steps: `docs/VERIFY-CLOUD.md` (d).
- Teleport and alongside are the existing `follow_cloud(Teleport)` / `alongside` paths
  (verified facts in `docs/CLOUD_FOLLOW.md`); the card adds only the read-only preview.

## Gates

`cargo fmt`, `clippy -D warnings`, `cargo test --workspace`: pass. Snapshots and goldens
regenerated and reviewed.

`scripts/size-gate.sh` (CI feature set `tui,web,keychain,plugins,os-notify`, release):

```text
lane: 21884912 bytes (budget 20971520)  FAIL: over by 913392 bytes
base: 21795056 bytes (budget 20971520)  FAIL: over by 823536 bytes   (d1a7fab, before this lane)
```

Size delta of this lane: +89,856 B. The base is already over; CI reports the gate without
failing (owner decision 2026-12-11, size work deferred). The gate was not raised.

`scripts/tui-probe.sh` (200x60, demo):

```text
first frame       53.00      1500 ms
key p50            0.60           ms
key p99            1.21       1.5 ms
pty p50            0.80           ms
pty p99            1.72         4 ms
bytes/frame       41.98      8192 B
idle CPU           0.00      0.75 %
idle ctx          12.96        14 /s
RSS               31.43       120 MB
ok
```

## Kit gaps

- A modal's width class has a fixed upper bound (`w-64`); a card that wants to use more of a
  wide terminal cannot. Worked around by clamping to 64.
