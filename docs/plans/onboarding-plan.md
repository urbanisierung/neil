# Onboarding: implementation plan (TDD)

Spec: [../design/onboarding.md](../design/onboarding.md) (decisions D1–D12, screens S01–S08,
acceptance criteria AC1–AC20). Screens: <https://claude.ai/artifact/JdQfdCKestDA9j5puhHSTd>.

## How to use this plan

* Each task: write the listed failing tests first, then the code, then run the task's check.
* Global check after every task: `cargo fmt --check && cargo clippy --workspace --all-targets -- -D warnings && cargo test --workspace`.
* Tasks in the same wave touch disjoint files and can run in parallel. A task may start when its "Needs" are merged.
* Logic goes in feature-free modules with unit tests; the GUI shell only maps view models to elements (UX.md principle 6).
* No new dependency except `toml_edit` (already in `Cargo.lock` transitively; add as a direct dependency of `neil-core`).
* Do not change guard semantics. Nothing here may widen what a config allows.

```
Wave 1:  T1  T2  T3  T4          (core, independent)
Wave 2:  T5  T6  T7              (core + app wiring)
Wave 3:  T8  T9  T10 T11         (CLI, UI logic)
Wave 4:  T12 T13 T14             (GUI shell, web, docs)
```

| Task | Needs | Owns (only these files change) |
|---|---|---|
| T1 Implicit default environment | — | `crates/neil-core/src/config/validate.rs`, `crates/neil-core/src/config/profile.rs` (helper only), `crates/neil-core/tests/config_defaults.rs` (new), call sites that list environments |
| T2 Load outcome and paths | — | `crates/neil-core/src/config/load.rs`, `crates/neil-core/src/error.rs`, `crates/neil-core/tests/config_outcome.rs` (new) |
| T3 Field docs | — | `crates/neil-core/src/config/docs.rs` (new), `crates/neil-core/src/config/mod.rs`, `crates/neil-core/tests/config_docs.rs` (new) |
| T4 Detection | — | `crates/neil-core/src/onboard/{mod,detect,probe}.rs` (new), `crates/neil-core/src/lib.rs`, `crates/neil-core/tests/onboard_detect.rs` (new) |
| T5 Config writer | T3 | `crates/neil-core/src/onboard/write.rs` (new), `crates/neil-core/Cargo.toml`, `crates/neil-core/tests/onboard_write.rs` (new) |
| T6 Setup state and answers | T3, T4 | `crates/neil-core/src/onboard/{state,answers}.rs` (new), `crates/neil-core/tests/onboard_state.rs` (new) |
| T7 Startup never fails; safe mode | T1, T2 | `apps/neil-desktop/src/wire.rs`, `apps/neil-desktop/src/main.rs`, `crates/neil-orchestrator/src/orchestrator.rs`, `apps/neil-desktop/tests/startup.rs` (new) |
| T8 `neil init` | T5, T6 | `apps/neil-desktop/src/init.rs` (new), `apps/neil-desktop/src/cli.rs` (Init variant only), `apps/neil-desktop/tests/init_cli.rs` (new) |
| T9 `neil doctor`, `config explain`, `config path` | T3, T4, T7 | `apps/neil-desktop/src/doctor.rs` (new), `apps/neil-desktop/src/cli.rs` (those variants only), `apps/neil-desktop/tests/doctor_cli.rs` (new) |
| T10 Setup view model | T6 | `crates/neil-ui/src/setup.rs` (new), `crates/neil-ui/src/lib.rs`, `crates/neil-ui/tests/setup.rs` (new) |
| T11 Palette, hints, empty states, safe-mode view model | T10 | `crates/neil-ui/src/{palette,hints,view,model,keymap,actions}.rs`, `crates/neil-ui/tests/setup_surface.rs` (new) |
| T12 GUI shell | T7, T11 | `crates/neil-ui/src/gui/{setup.rs (new),app.rs,mod.rs,widgets.rs}`, `crates/neil-ui/assets/neil.css`, `apps/neil-desktop/src/main.rs` (GuiHandle fields only), `scripts/ui-shots.sh` |
| T13 Web status card and headless messages | T7, T10 | `apps/neil-desktop/src/web.rs`, `apps/neil-desktop/tests/cli.rs` (web cases) |
| T14 Docs and messages | T8, T9 | `README.md`, `docs/CONFIG.md`, `docs/INSTALL.md`, `docs/UX.md`, `docs/SECURITY.md`, `scripts/install.sh`, `scripts/install.ps1` (final hint line only) |

`cli.rs` is shared by T8 and T9: each adds only its own enum variants; merge conflicts there are trivial. `main.rs` is shared by T7 (startup), T8/T9 (one dispatch arm each) and T12 (handle fields): land T7 first.

---

## T1 Implicit default environment (D2, AC3)

Tests (`crates/neil-core/tests/config_defaults.rs`):
1. `default_config_validates`: `validate(&Config::default(), ctx)` is `Ok`.
2. `empty_file_validates`: `load_str("")` then `validate` is `Ok`.
3. `explicit_envs_still_checked`: one `[[environments]] id = "a"` and `default_environment = "default"` ⇒ `Invalid("global.default_environment")`.
4. `repo_env_default_ok_without_envs`: `[[repos]] slug = "o/r"` with no environments is `Ok`; with `environment = "x"` is `Invalid`.
5. `environment_names_lists_implicit`: `config::environment_names(&Config::default()) == ["default"]`.

Code:
* Add `pub const DEFAULT_ENVIRONMENT: &str = "default"` and `pub fn environment_names(cfg) -> Vec<String>` and `pub fn environment<'a>(cfg, id) -> Option<Cow<'a, Environment>>` next to the profile helpers (same shape as `profile()` / `profile_names()`).
* `validate.rs`: build `envs` from `environment_names`.
* Replace direct `cfg.environments.iter().find(..)` lookups in `prompt.rs`, `neil-orchestrator`, `neil-ui/src/wizard.rs` with `environment()` (grep `environments`). An implicit environment has empty `cloud_env_id` and `prompt`.

Check: `cargo test -p neil-core --test config_defaults` and the existing `prompt`, `wizard` tests.

## T2 Load outcome and paths (D1, D11, AC19)

Tests (`config_outcome.rs`, all with temp dirs, no real `$HOME`):
1. `no_files_is_defaults`: `load_outcome(&[missing])` ⇒ `Loaded { cfg == Config::default(), layers: [], source: Source::Defaults }`.
2. `one_file_is_loaded`: `source == Source::Files`, `layers` lists the path.
3. `parse_error_names_file`: broken file ⇒ `Err(vec![Located { file, line: Some(2), col: Some(5), err: Parse{..} }])`.
4. `collects_one_error_per_broken_layer`: two broken layers ⇒ two errors (do not stop at the first).
5. `unknown_key_suggests`: `max_sessions` under `[global]` ⇒ message contains `did you mean max_concurrent_sessions`.
6. `default_paths_xdg`: with an injected env map `{XDG_CONFIG_HOME:/x, HOME:/h}` ⇒ contains `/x/neil/neil.toml` before `/h/.config/neil/neil.toml`; with `{APPDATA:..}` and `cfg!(windows)` the AppData path. `NEIL_CONFIG=/c.toml` is appended like `--config` (explicit flag wins when both).
7. `load_layered_compat`: existing `load_layered` still returns `Ok(Config::default())`-equivalent for no files (old "no config file found" test updated, not deleted).
8. `user_config_path`: returns the first user-level path (XDG, else HOME, else AppData) — the write target for T5.

Code:
* `error.rs`: `pub struct Located { pub file: Option<PathBuf>, pub line: Option<usize>, pub col: Option<usize>, pub err: ConfigError }` with `Display` = `file:line:col: message`.
* `load.rs`: `pub enum Source { Defaults, Files }`, `pub struct Loaded { cfg, layers: Vec<PathBuf>, source }`, `pub fn load_outcome(paths) -> Result<Loaded, Vec<Located>>`; `default_paths_from(explicit, env: &dyn Fn(&str)->Option<OsString>)`; `default_paths` delegates with the real env; `pub fn user_config_path(env) -> Option<PathBuf>`.
* Suggestion: Levenshtein ≤ 2 against the sibling keys taken from `toml::Value::try_from(Config::default())` at that table path (falls back to no suggestion for map-typed tables).
* Line numbers for validation errors are added in T7 (needs `toml_edit` spans from T5's dependency); here only parse errors are located.

Check: `cargo test -p neil-core --test config_outcome --test config_load --test cwd_layer`.

## T3 Field docs (D8, AC10)

Tests (`config_docs.rs`):
1. `every_default_key_documented`: walk `toml::Value::try_from(Config::default())` and `load_str(examples/neil.toml)` serialised back; every leaf path, normalised (`profiles.work.x` → `profiles.<p>.x`, array index dropped, map keys → `<n>`), has a `FieldDoc`.
2. `every_optional_none_key_documented`: a hand list of keys that are `Option` and absent from both walks (taken from `schema.rs`) is covered; the test also asserts the hand list has no entry that the walk already finds (keeps it minimal).
3. `summaries_are_short`: every summary ≤ 90 chars, one sentence, ends with `.`, contains no `token|secret|password`.
4. `no_orphans`: every `FieldDoc.path` exists in the walk or the hand list.
5. `lookup`: `docs::get("profiles.work.work_dirs")` returns the `profiles.<p>.work_dirs` entry.

Code: `docs.rs` with `pub enum Tier { Required, Wizard, Later, Advanced }`, `pub struct FieldDoc { path, summary, default: &'static str, tier, step: Option<Step> }`, `pub static FIELDS: &[FieldDoc]` seeded from spec §7 (split the combined rows into one entry per key), `get`, `for_step`.

Check: `cargo test -p neil-core --test config_docs`.

## T4 Detection (D9, AC14, AC15)

Tests (`onboard_detect.rs`) use `FakeProbe { files, dirs, path_bins, cmds: HashMap<String,(i32,String)>, env, delay }`:
1. `claude_on_path`: ⇒ `Claude::Found { path, version: Some("2.4.1"), on_path: true }`.
2. `claude_in_known_place`: not on PATH, exists at `~/.claude/local/claude` ⇒ `on_path: false`.
3. `claude_missing_lists_searched`: `Claude::Missing { searched }` has ≥ 4 entries.
4. `claude_configured_wins`: a `claude_bin` argument that exists is used; one that does not ⇒ `Missing` with `did_you_mean` when a sibling file within edit distance 2 exists.
5. `login_states`: credentials file ⇒ `Present`; none ⇒ `Unknown` (never `Absent` on macOS, where the keychain may hold it).
6. `extra_logins`: `~/.claude-work/.credentials.json` ⇒ `extra_logins == ["work"]`.
7. `work_dirs_ranked`: `~/src` (14 repos) before `~/Developer` (2); home and dot-folders never returned; cwd git root's parent included.
8. `repos_from_remotes`: ssh and https GitHub URLs ⇒ slugs; non-GitHub skipped; duplicates removed; cap respected.
9. `gh_states`: missing / present-not-logged-in (exit 1) / ready (exit 0).
10. `budget`: a probe sleeping past the per-probe timeout yields `Unknown` for that item and `detect` returns within the total budget (use injected clock/timeouts of a few ms).
11. `read_only`: `FakeProbe` panics on any write call; `Probe` has no write method at all (compile-level guarantee, asserted by the trait surface).
12. `no_cloud_environment_from_the_environment`: no cloud environment id is detected (claude reads no environment variable for it; it is the `remote.defaultEnvironmentId` setting, which `[[environments]] cloud_env_id` feeds).

Code:
* `probe.rs`: `pub trait Probe: Send + Sync { fn env(&self,k)->Option<String>; fn is_file(&self,&Path)->bool; fn is_dir(..); fn read_dir_names(&self,&Path,max)->Vec<String>; fn which(&self,&str)->Option<PathBuf>; fn run(&self, bin:&Path, args:&[&str], timeout)->Option<(i32,String)>; }` and `SystemProbe` (std only; `run` kills on timeout; stdout capped at 4 KiB).
* `detect.rs`: `pub struct Detected { claude, login, extra_logins, work_dirs: Vec<DirHit>, repos: Vec<RepoSlug>, git, gh, keychain, notify, narro, display, tty, existing_layers }`, `pub fn detect(p:&dyn Probe, cfg:&Config, home:&Path, cwd:&Path, limits:Limits) -> Detected`, plus `pub fn detect_claude(..)` alone for the 5 s re-check.
* Sync API; callers run it on a blocking thread. Internally `std::thread::scope` for parallel probes.

Check: `cargo test -p neil-core --test onboard_detect`.

## T5 Config writer (D6, AC7, AC11, AC13)

Tests (`onboard_write.rs`):
1. `new_file_only_non_defaults`: answers `{location: local, work_dirs:[~/src]}` ⇒ text contains those two keys, each preceded by its `FieldDoc.summary` as a `#` comment, nothing else but the header line; `load_str(text)` + `validate` ok.
2. `all_defaults_is_header_only`: no answers ⇒ header comment only; still loads.
3. `edit_keeps_comments_and_order`: existing file with comments and odd spacing; set one key ⇒ every other byte unchanged (compare line sets).
4. `merge_adds_only_missing`: `Mode::Merge` never changes an existing key.
5. `refuses_secret_like`: an answer that would write a key matching `SECRET_WORDS` is an error.
6. `result_is_validated`: an answer making the config invalid (repo with unknown environment) ⇒ `Err`, file untouched.
7. `atomic_and_backup`: writes `neil.toml.tmp` then renames; an existing file is copied to `neil.toml.bak` first; file mode 0600 on unix; parent dir created.
8. `undo`: `Undo::apply` after a new-file write removes it; after an edit restores the exact previous bytes; `.bak` remains.
9. `render_is_pure`: `render(existing: Option<&str>, &Answers, Mode) -> Result<String, _>` does no I/O (used by S04 and `--print`).
10. `repos_array_of_tables`: adding repos appends `[[repos]]` blocks; removing one written by setup deletes only that block.

Code: `write.rs` with `Mode { New, Edit, Merge, Replace }`, `render`, `write(path, text) -> Result<Undo, _>`, `Undo`. Uses `toml_edit::DocumentMut`. Validation callback injected (`&dyn Fn(&Config)->Result<(),Vec<ConfigError>>`) so core stays free of `neil-rules`.

Check: `cargo test -p neil-core --test onboard_write`.

## T6 Setup state and answers (D5, AC8, AC9)

Tests (`onboard_state.rs`):
1. `fresh_state`: all steps `Open`, `seen_plan == false`.
2. `roundtrip`: `State` ↔ TOML; unknown keys ignored (forward compatible); corrupt file ⇒ fresh state, no error.
3. `step_transitions`: `Open → Done | Skipped`, `Skipped → Done`, `Done` stays `Done`; `remaining()` counts only optional `Open` steps.
4. `answers_from_detected`: `Answers::suggest(&Detected, &Config)` prefills claude path (only when not plain PATH lookup), location `cloud`, first work dir, repos (all when ≤ 10, none otherwise), notify `true`.
5. `answers_from_config`: an existing config's values win over detection (AC: current value first).
6. `skip_removes_answers`: `answers.skip(Step::Repos)` ⇒ `render` writes no repo key.
7. `draft_persisted`: partial answers saved in the state file and restored (AC9).
8. `no_setup_env`: `should_show_plan(state, source, env)` is false when `NEIL_NO_SETUP=1`, when `seen_plan`, or when `source == Files`.
9. `claude_step_status`: `Required` step is `Done` iff `Detected.claude` is `Found`.

Code: `state.rs` (`Step { Claude, Location, Repos, Notify, Gh, Slack, Narro, Web, Backup, Profile }`, `StepState`, `State`, `load(dir)`, `save(dir)` atomic like `prefs.rs`), `answers.rs` (`Answers`, `suggest`, `skip`, per-field `check(&self, field, typed, &dyn Probe) -> InputCheck`-like result with message and optional suggestion).

Check: `cargo test -p neil-core --test onboard_state`.

## T7 Startup never fails; safe mode (D1, D3, D4, D12, AC1, AC2, AC4, AC5)

Tests:
* `apps/neil-desktop/tests/startup.rs` (`assert_cmd`, temp `HOME`, a fake `claude` script as in the existing `spawn` test):
  1. `spawn_without_config_runs_on_defaults`: exit 0, session row exists, stderr has exactly one line containing `neil init`.
  2. `config_check_without_file`: exit 0, stdout says defaults are in effect.
  3. `spawn_with_broken_config_exit_2`: stderr lists `file:line:col`, no session row.
  4. `headless_without_config_stays_up`: start `neil` (no `gui`), wait for the hint line, send SIGINT, exit 0.
  5. `headless_broken_config_safe_mode`: process stays up, stderr has the problem list and `safe mode`; rewriting the file with valid content prints `config ok, leaving safe mode` within 2 s.
* Unit tests in `wire.rs`: `startup(paths) -> Startup::{Ready(cfg, Source), Safe(Vec<Located>)}`; `locate_validation_errors` maps `Invalid{path}` to a line through `toml_edit` spans for the user layer (best effort: `None` when the key is absent).
* `crates/neil-orchestrator` unit test: with `set_safe_mode(Some(reason))`, `spawn` returns `Err(SpawnRefused::SafeMode)` and existing sessions still accept `answer`.

Code:
* `wire.rs`: `pub enum Startup`, `pub fn startup(paths) -> Startup`; `build_wire` takes a `Config` instead of re-loading (today `run_app` loads twice); `load_validated` kept for CLI callers but built on `load_outcome` and returning `Vec<Located>`.
* `main.rs`: `run_app` uses `startup`. `Ready` ⇒ as today. `Safe` ⇒ wire with `Config::default()` restricted (`safe_config()`: surfaces off, bridges none, integrations none, no sources, no plugins start, no workflow scheduler, no auto-backup), orchestrator in safe mode, data dir = default data dir (document: sessions under a custom `data_dir` are not visible in safe mode; say so in the banner when the broken file sets `data_dir` and it can be read with a lenient `toml::Value` parse — if readable, use it).
* File watch: poll `mtime` of all layer paths every 1 s on a tokio task (no new dependency). On change re-run `startup`; `Safe → Ready` performs the full wire and starts the deferred services; `Ready → Ready` with a different config emits a bus event `ConfigChanged { restart_needed: true }` (live reload is out of scope); `Ready → Safe` on a running app only raises a banner event and changes nothing in effect.
* All action-taking CLI arms: no file ⇒ hint + defaults; invalid ⇒ exit 2 (D4). Centralise in `fn cfg_for_cli(paths) -> Result<Config, ExitCode>`.
* `AppLock` failure: split into "already running" and "cannot write <dir>: <os error>".

Check: `cargo test -p neil-desktop --test startup --test cli`, `cargo test -p neil-orchestrator`.

## T8 `neil init` (AC7, AC11, AC12, AC18)

Tests (`init_cli.rs`, temp `HOME`, fake `claude`/`git`/`gh` on a temp `PATH`):
1. `yes_writes_valid_file`: exit 0; stdin is `/dev/null`; `neil config check` exit 0.
2. `yes_twice_exit_3`: second run exit 3, file bytes unchanged, stderr names `--merge` and `--force`.
3. `merge_keeps_existing`: hand-written file with comments ⇒ kept; missing keys added.
4. `force_keeps_bak`.
5. `print_writes_nothing`: stdout parses as valid config; no file.
6. `flags_override_detection`: `--location local --work-dir D --repo o/r --no-notify` appear in the output.
7. `no_tty_no_yes_exit_2`: exact message from spec §8.
8. `claude_missing_still_writes`: exit 0 with a warning.
9. `step_only`: `--step notify --yes --no-notify` changes only `notify.enabled`.
10. Interactive (unit, not PTY): `init::run_interactive(reader, writer, detected, …)` driven by a scripted `&[u8]`: `"\n"` accepts all; `"2\nlocal\n\ns\n\n"` customises with a skip; invalid input re-asks with the inline message; EOF ⇒ cancel, nothing written.
11. `invalid_existing_config`: `neil init` with a broken file prints the problems and offers only `--force` or fixing; never merges into a file it cannot parse.

Code: `init.rs` (`InitArgs` clap struct, `run`, `run_interactive` generic over `BufRead`/`Write`, prompts built from `docs::for_step`), `cli.rs` `Cmd::Init(InitArgs)`, `main.rs` one arm. Saves `State` (steps done/skipped) so the GUI badge agrees.

Check: `cargo test -p neil-desktop --test init_cli`.

## T9 `neil doctor`, `config explain`, `config path` (AC10, AC16)

Tests (`doctor_cli.rs`):
1. `doctor_ok_exit_0` / `doctor_missing_claude_exit_1` with a `fix:` line under every `fail`.
2. `doctor_json`: array of `{id, status: ok|fail|skip, detail, fix}`; stable ids (`config`, `claude`, `login`, `git`, `gh`, `data_dir`, `keychain`, `notify`).
3. `doctor_broken_config`: `config` is `fail` with located errors; other checks still run.
4. `explain_key`: prints summary, default, current value, the layer that set it (`default` when none).
5. `explain_unknown_suggests` (exit 2).
6. `explain_all`: no argument ⇒ every `FieldDoc`, grouped by section.
7. `config_path`: lists each layer with `exists`/`missing` and marks the write target.

Code: `doctor.rs`; `ConfigCmd::{Explain{key}, Path}`; `Cmd::Doctor{json}`. "Layer that set it": re-parse each layer as `toml::Value` and report the last layer containing the key.

Check: `cargo test -p neil-desktop --test doctor_cli`.

## T10 Setup view model (S01–S04; AC6–AC9 at the logic level)

Tests (`crates/neil-ui/tests/setup.rs`): pure reducer `setup::reduce(&mut SetupUi, SetupEvent) -> Vec<SetupCmd>`.
1. `plan_lines`: `plan(&Detected,&Answers)` ⇒ 5 `PlanLine { title, value, help, tag }` matching S01 for the "all found" fixture and the "claude missing" fixture (required line red, primary action becomes "Fix").
2. `enter_on_plan_goes_to_review`; `c` goes to step 1; `Esc` emits `SetupCmd::Close` and marks `seen_plan`.
3. `step_nav`: `Enter` next, `Shift+Tab` back, `s` skip (state recorded, answers cleared for that step).
4. `inline_validation`: typing a non-existent path ⇒ `field.problem == Some(..)`, `Enter` ignored; a "did you mean" ⇒ `Tab` accepts.
5. `review_text`: equals `write::render` output; `Enter` emits `SetupCmd::Write(text)`; `Esc` emits `Close` without write.
6. `undo_window`: after `Written`, `u` within 10 s emits `SetupCmd::Undo`; after 10 s it does nothing.
7. `recheck`: `r` emits `SetupCmd::Detect`; a `Detected` event updates lines without losing typed answers.
8. `resume`: constructing from a `State` with a draft restores step and answers.
9. `keys_footer`: `setup::hints(&SetupUi)` lists exactly the keys that act in the current screen (feeds the footer).
10. `repos_filter`: typing filters the checklist; `Space` toggles; preselection rule (≤ 10).

Code: `setup.rs` with `SetupUi { screen: Plan|Step(Step)|Review, answers, detected, state, field, toast }`, events, commands, `plan`, `step_view`, `review`, `hints`. No I/O.

Check: `cargo test -p neil-ui --test setup`.

## T11 Palette, hints, empty states, safe-mode view model (S05, S06)

Tests (`setup_surface.rs`):
1. `palette_has_setup_group`: `palette::snapshot` contains every entry from spec §5 "Reopening later"; `Setup: continue (n left)` shows the count; done steps are still listed.
2. `search_setup`: query `setup` ranks the group first.
3. `badge`: `view::top_bar` shows `Setup n of 4` iff optional steps are open and not dismissed; hidden with `NEIL_NO_SETUP`.
4. `empty_fleet_variants`: the six rows of the spec's empty-state table, each with its single primary key.
5. `safe_mode_banner`: `model::SafeMode { problems }` ⇒ banner text, problem rows with `file:line`, explanation from `docs`, and `QuickFix` only when unambiguous (rename unknown key with one close match; set dangling reference when exactly one candidate).
6. `safe_mode_blocks_spawn`: reducer turns `n` into a toast naming the config problem, no `Cmd::Spawn`.
7. `actions`: new `Action::{OpenSetup(Option<Step>), OpenConfigFile, ExplainSetting, CheckConfig, DismissSetup}` resolve from the palette; `OpenSetup(None)` is bindable via `[[bind]] action = "open_setup"`.
8. `quick_fix_preview`: `QuickFix::render(existing)` yields the changed text through `write::render`-compatible editing; applying needs a confirm event.

Code: additions in the listed files only; no behaviour change when setup is complete and config valid (assert with an existing golden render test staying byte-identical).

Check: `cargo test -p neil-ui`.

## T12 GUI shell

No new logic. Maps `SetupUi`, `SafeMode`, badge and empty states to elements.
* `gui/setup.rs`: overlay for S01–S04, safe-mode panel S06; classes follow the artboards (`.setup-card`, `.setup-line`, `.setup-steps`, `.banner-warn`); colours only through `--cv-*` tokens; both themes.
* `GuiHandle` gains: `startup: Source | Safe(problems)`, `detect: Arc<dyn Fn() -> Detected + Send + Sync>` (runs `SystemProbe` on `rt.spawn_blocking`), `write_config: Arc<dyn Fn(&str) -> Result<Undo>>`, `undo`, `open_file: Arc<dyn Fn(&Path, Option<usize>)>` (`$VISUAL`/`$EDITOR` in a terminal-less way is not possible: use the OS opener; line number passed only to editors known to accept `+N`/`:N`), `config_events` (bus subscription for T7's watch events).
* `scripts/ui-shots.sh`: add shots `13-setup-plan`, `14-setup-claude-missing`, `15-setup-dirs`, `16-setup-review`, `17-empty-setup`, `18-safe-mode` using fixtures (no real detection).
* Manual check list (record results in `docs/UX.md` iteration log): AC1, AC5, AC6, AC13, AC15 on Linux and macOS; contrast check passes (`contrast.rs` test covers new pairs — add the pairs there).

Check: `cargo check -p neil-desktop --features gui`, `cargo test -p neil-ui`, `scripts/ui-shots.sh`.

## T13 Web status card and headless messages (D7, AC17)

Tests (in `apps/neil-desktop/tests/cli.rs`, axum `oneshot`):
1. `GET /api/setup` ⇒ `{steps:[{id,state}], claude:"found|missing", source:"defaults|files"}`; contains no path under the user's home and no config values beyond step states.
2. No route accepts `POST`/`PUT` for setup or config (enumerate the router; assert 404/405).
3. The board page renders the status card when the fleet is empty and setup is open; absent when complete.
4. Token and `Host` checks apply to `/api/setup` like every other route.

Code: one handler and one HTML fragment in `web.rs`; the `neil init --web [PORT]` flag is implemented in T8's `Answers` (sets `surface.web.enabled`, `port`, default `fields`, `verbs = ["view"]`) — T13 only reads.

Check: `cargo test -p neil-desktop --test cli`.

## T14 Docs and messages

* `README.md`: quick start becomes `neil` (opens, setup appears) and `neil init --yes`; CLI list gains `init`, `doctor`, `config explain`, `config path`.
* `docs/CONFIG.md`: add the "Explanation" and "Default" columns generated from `config::docs` (a test in T3 can print the table; commit the output; a test asserts the committed table equals the generated one).
* `docs/INSTALL.md`: first-run section; `NEIL_CONFIG`, `NEIL_NO_SETUP`; where `onboarding.toml` lives; uninstall list.
* `docs/UX.md`: new §5 subsection "Setup and safe mode"; screenshots 13–18.
* `docs/SECURITY.md`: safe mode rationale (D3), "setup never handles secrets", web status is read-only.
* `scripts/install.sh`, `install.ps1`: last line `Run: neil` (remove any instruction to create a config first).

Check: `cargo test --workspace` (doc table test), links resolve.

---

## Acceptance map

| AC | Task(s) |
|---|---|
| 1, 2, 4, 5, 19 | T2, T7 |
| 3 | T1 |
| 6, 8, 9 | T6, T10, T12 |
| 7, 13 | T5, T10, T12 |
| 10 | T3, T9 |
| 11, 12, 18 | T8 |
| 14, 15 | T4, T12 |
| 16 | T9 |
| 17 | T13 |
| 20 | every task (global check) |

## Out of scope (follow-ups)

* Live reload of a valid → valid config change in a running app (T7 only signals "restart needed").
* Guided Slack, Narro, backup and profile steps beyond a prefilled form and the hand-over command (entries exist in the palette; each opens the generic step view from `docs::for_step`).
* Translations.
