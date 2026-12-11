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
