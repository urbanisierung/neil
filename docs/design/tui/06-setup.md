# 06 First run and reset (lane `stage/tui2-setup`)

## Analysis
- `neil_ui::setup` + `views/layers/setup.rs` already run the first-start plan and setup pages, but nothing asks
  *which repositories Neil may touch*. Scope semantics exist: `profiles.<p>.repos` / `cloud_scope`
  (`cloud_discovery::scope_allows`: exclude `!x` wins; only excludes = all else; empty = none for `repos`).
- Writes go through `onboard::write` (`Edits.sets`, `write_user`/`SetupHooks.write_config`): comments and other keys kept.
- Data dir lock: `neil_storage::AppLock` (`<dir>/neil.lock`, try-lock).

## Decisions
1. `neil reset [--yes] [--with-config]`. (`--config` is the global config-path flag, so the config switch is `--with-config`.)
   Logic lives in `neil-storage::reset` (pure plan + move, testable): rename `<dir>` -> `<dir>.bak-<UTC yyyymmddThhmmssZ>`
   (never delete; suffix `-N` on clash); with `--with-config` the user config file the same way. Refuses when
   `AppLock::acquire` fails. y/N on a TTY, `--yes` skips, non-TTY without `--yes` refuses. Respects `--instance`.
2. TUI: Settings row "Reset Neil..." -> confirm dialog -> notice with the restart instruction
   (`quit, run neil reset, start neil`). A running Neil holds the lock, so it cannot move its own dir.
3. First-run wizard = new layer `views/layers/scope.rs` (`Layer::Scope`), model pure and unit-tested, view thin.
   Opens before the main view when: no profile has `repos`/`cloud_scope`, no `[[repos]]`, and the DB is empty
   (and `NEIL_NO_SETUP!=1`, not skipped before: `onboarding.toml` `scope_skipped`). Also from Ctrl+K "Setup..." entry
   (`Action::OpenScopeSetup`) and a Settings row. Steps: 1 Allow (candidates + free patterns), 2 Deny (`!` patterns,
   multi-select of candidates), 3 Work dirs (+ default agent only if the profile config has the field), 4 Review+Write.
   Skippable (`s` / Esc = skip for now, resumable: draft kept in memory + `scope_skipped` flag only when skipped).
4. Candidates load async via jobs: local checkouts (`RepoFinder::local`, origin remotes) and `gh repo list`
   (`SetupHooks.gh_repos`, gh CLI; no token read). UI never blocks; list fills as results arrive.
5. Output: `profiles.<p>.repos = [allow..., "!deny"...]` and `profiles.<p>.cloud_scope` same list; work dirs to
   `profiles.<p>.work_dirs`. Skipping writes nothing. Empty allow + deny only = "everything else".
6. Main view is untouched; app.rs/keys.rs edits additive only.

## Tests
- reset: plan naming, move, config move, lock refusal, instance dir, no-TTY refusal, never deletes.
- scope model: patterns, toggles, edits output, round trip through `render` + `allows_repo`, comments kept.
- snapshots (rt/test.rs `TestLoop`) of each wizard step at 80x24 and 120x40.

## Implementation notes (scope wizard, reset row)
- Files: `views/layers/scope/{mod,model}.rs` (pure model + layer), `views/layers/reset.rs` (confirm, then the
  `neil reset` line; names `--instance NAME` when running as an instance), `Action::OpenScopeSetup` (palette
  "Setup: repositories...", registry entry; the reducer returns no command, the TUI opens the layer in `run_action`).
- Jobs reuse `setup::Env`: scope jobs answer as `setup::Msg::Scope(..)`, so one runner and one test seam serve both.
  Local checkouts come from `hooks.detect` (`local_repos` and `work_dirs`), GitHub from `hooks.gh_repos`; they answer
  separately, so the list fills in twice. `gh` missing = no gh rows and a dim line. Write = `read_config` ->
  `onboard::write::render` (hook validator, `Mode::Edit`, or `New` without a file) -> `write_config`. The profile is
  the active one of the file (`default_profile`, else `default`). A failed write keeps the layer on Review with the text.
- Output: `profiles.<p>.repos` and `.cloud_scope` = allows then `!denies` (same list); `work_dirs` when any is ticked.
  Nothing selected: Ctrl+S / Enter on Review count as "later" (nothing written, flag saved).
- Typing: `/`, `!` or any letter but `s` opens the box (so `s` = skip is only a letter inside the box). A pattern is
  checked with `cloud_discovery::valid_scope`, a folder with `profile::path_ok`; the error shows under the box.
- Skip (`s`, Esc outside the box) saves `scope_skipped = true` in `onboarding.toml` (new `State` field, serde default).
  The draft is not kept in memory beyond the layer: reopening from Ctrl+K starts a fresh list (cheap: loads are fast).
- Auto-open: `scope::should_open(cfg, state, db_empty, env)`. "DB is empty" = the handle's `views` hook (the session
  list read) is empty, read on the blocking pool; no new hook. A user whose sessions are all archived may see the
  wizard once: skippable. Never in safe mode or with `hooks.no_setup`. The first-start plan waits behind the wizard
  (`scope::hold_plan`, `setup::open_held`) and opens when the wizard closes; no double open.
- Settings lens: two action rows after the sections ("Setup repositories...", "Reset Neil..."). The lens replaces the
  shell view, so choosing a row closes the lens and opens the layer. Only `sections_200x60`, `notify_200x60` and
  `new_entry_200x60` goldens changed (two more rows).
- Not done: mouse on the wizard rows (keyboard first), a filter box over a long candidate list.
