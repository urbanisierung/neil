# Enterprise without Remote Control — implementation plan

Input: `round2.md` (picks), `round3.md` (risks, ownership). Phase 0 (lead) → tracks A–D as child
sessions on own branches, merged A → D → B → C → Phase Z (lead). `ui/` = `crates/neil-ui/src/`.

## Global gates (every phase, every merge)
- Hard rules: no secret to the web session (only `claude_ai::is_claude_ai_url` URLs, ids only,
  `crates/neil-core/src/claude_ai.rs:44`); Neil never reads a token (never `~/.claude/.credentials*`,
  `~/.claude/sessions/*.json`); no side effect for other contributors (no push, label, comment,
  `mark_read`; link rows in Neil's DB; worktrees under Neil's data dir); nothing blocks the UI
  thread (subprocesses in `spawn_blocking`/tokio with timeouts; the view reads `UiState` only);
  screenshots from `neil demo` data only; Stage rules (rows grouped by title, ≤2 columns, counts
  as words: "2 need you · 5 working"); F1 opens the quick sheet from anywhere, generated from the keymap.
- Size: CI gate `[ "$s" -le $((93*512*1024)) ]` = 48,758,784 B (`.github/workflows/perf.yml:74-78`).
  Phase 0 records the local baseline (~48.10 MB); CI ≈ local + 74 KB. Feature total < 300 KB
  (planned 175 KB). Method: `docs/design/size-2026-12.md` (`cargo build --release -p neil-desktop
  --features gui`, `stat -c %s target/release/neil`; `cargo bloat --crates` when over budget).
- Bench: `cargo bench -p neil-ui --bench budgets` and `--bench ui`; fail at > +10 % vs Phase 0.
- Pre-merge checklist (each track, then the lead after each merge):
  1. `cargo fmt --all -- --check`, plus `--manifest-path site/Cargo.toml` and `tools/blitz-shot/Cargo.toml` (excluded crates).
  2. `cargo clippy --workspace --all-targets -- -D warnings`.
  3. `cargo test -p neil-ui --test stage_safety --test stage_parity --test stage_keys
     --test keymap_conflicts --test terminal_focus --test stage_menu --test stage_old_keys
     --test stage_lens --test capabilities`, then `cargo test --workspace`.
  4. Release size measure (above) and the per-track delta in the PR note.
  5. Shots: `ONLY=ent-<track> scripts/ui-shots.sh` (Xvfb, demo profile), then `CHECK=1` on `ONLY=stage`.

## Phase 0 — seams (lead, opus, ~1 commit, ≤10 KB)
Goal: every shared hot file is edited once, so tracks never touch the same hunk.
- `ui/stage/keys.rs` (lead owns for the whole feature): add actions `TELEPORT` ("work on it here…",
  `ShiftConfirm`), `FROM_PR` ("work on this PR here…"), `SEND_F1` ("send F1 to the terminal"),
  `HELP_DO` ("how do I…"); `m("f1", &HELP_DO, FIELD | TERM)` replaces `m("f1", &HELP, FIELD)`
  (`:801`); `TELEPORT` on `WATCHED_SESSION` (`:881`) and lens `.` list; grow `BY_NAME`
  (`:721`, `[&StageAction; 25]`) with `TELEPORT`, `FROM_PR`, `SEND_F1`, `SCHEDULED`.
  Handlers return a "coming in this branch" notice until the owning track replaces them.
- `crates/neil-ui/tests/golden/stage_keys.txt`: `UPDATE_GOLDEN=1 cargo test -p neil-ui --test stage_keys`.
- `ui/stage/mod.rs`: `pub mod howto; pub mod links; pub mod sessions_head;` (empty files with a doc line).
- `ui/model.rs`: `UiState` fields with `Default`: `local_agents: Vec<LocalAgent>`,
  `cloud_list_state: CloudListState` (`Ok | Refused{reason, as_of} | Unsupported | Unknown`),
  `links: BTreeMap<SessionId, Vec<Link>>`.
- `ui/stage/lens.rs`: one call each on a session row's line 2: `links::line(st, id)` (C) and
  `sessions_head::line(st)` on the Sessions/Queue head (B); both return `None` for now.
- `apps/neil-desktop/src/main.rs`: `mod agents_source; mod demo_agents; mod demo_links;
  mod demo_scheduled;` (empty); `apps/neil-desktop/src/demo.rs`: one call to each `demo_*::seed`.
- `scripts/ui-shots.sh`: four empty `ONLY=ent-a|ent-b|ent-c|ent-d` blocks after `stage-layers`
  (`:293`), marked `# ent-<x> begin/end`; `ONLY=ent` runs all four.
Record baseline bytes and bench medians in the PR description.

## Track A — quick sheet on F1 (sonnet; ~20 KB; bench: none, view built only while open)
Owns: `ui/stage/howto.rs`, `ui/help.rs`, `ui/stage/layers.rs`, `ui/gui/stage_layers.rs`,
`ui/termkeys.rs`, the Help block of `ui/stage/mod.rs` (`:1798-1911`), `crates/neil-ui/tests/capabilities.rs`.
- A1 Do tab: `HelpTab::Do` beside `Keys`/`Capabilities` (`ui/help.rs:24-50`); `stage/howto.rs`
  `struct HowTo{group,task,scope,action}` + `const HOWTO` (~60 rows, groups Views · Sessions ·
  Work locally · Pull requests · Routines & workflows · Terminal · Text fields). Key text comes
  from `Scope::bindings()` (`keys.rs:1411`) → `key_words`, else "`,` then <label>" via `BY_NAME`,
  else the row is dropped. F1 opens Do; `?` keeps Keys; Tab cycles three tabs (`layers.rs:94-127`).
- A2 F1 in terminal: F1 is in the `TERM` mark (Phase 0), so `termkeys::stage_route`
  (`termkeys.rs:27`) returns `Neil`; `SEND_F1` writes `ESC O P` (`termkeys.rs:110`) to the PTY.
- Tests (new, `ui/stage/howto.rs` `mod tests`): `every_howto_resolves`, `every_howto_action_exists`,
  `howto_has_no_literal_keys` (rejects `"Alt+`/`"Ctrl+`/`"Shift+` in the file), `sheet_is_generated`
  (snapshot `crates/neil-ui/tests/golden/howto.txt`). `crates/neil-ui/tests/terminal_focus.rs`:
  new `f1_in_the_terminal_opens_the_sheet_and_send_f1_reaches_the_pty`. Update
  `capabilities.rs::help_overlay_has_both_tabs_and_the_capabilities_tab_lists_every_row` (three tabs).
  Must stay green: `stage_safety::app_never_gives_keys_to_a_terminal`, `stage_keys::*`, `keymap_conflicts::*`.
- Shots: 386 `ent-help-do` (F1 on the Clear stage), 387 `ent-help-do-terminal` (F1 from a terminal pane).
- Done: F1 opens Do from Normal, fields and terminal; every row shows a live key; no key text
  typed in `howto.rs`; ≤20 KB.

## Track B — sessions, needs-me, web jump, degraded state (opus; ~45 KB; bench: budgets +50 rows)
Owns: `apps/neil-desktop/src/agents_source.rs`, `demo_agents.rs`, `cloud_api_source.rs`,
`cloud_source.rs`, `cloud_doctor.rs`, `crates/neil-backend/src/cloud_host.rs`,
`ui/stage/sessions_head.rs`, `ui/stage/lens.rs` (except the Phase 0 `links::line` call),
`crates/neil-ui/tests/stage_lens.rs`, `crates/neil-backend/tests/cloud_host.rs`.
- B1 Local source: `claude agents --json` via `tokio::process::Command`, 3 s timeout, poll 15 s
  while Sessions/Queue is visible else 60 s; tolerant serde (`#[serde(default)]`, unknown
  `kind`/`status` → other); merge by `sessionId` with the ledger; rows not started by Neil show
  as local sessions. Missing subcommand/error → source hidden + doctor line; never read
  `~/.claude/sessions/`. Last line of a local row from its transcript
  (`neil_core::ledger::paths::{config_dir, mangle}`), bounded tail read off-thread.
- B2 Degraded state (required whatever the channel does): on `Unavailable::Policy`,
  `Unsupported`, helper exit before `initialize`, or timeout, set `cloud_list_state`.
  `sessions_head::line` shows one sentence, never blank or a spinner:
  "Your organization does not let Neil list cloud sessions. Local sessions and pull requests
  still work." + chip `open claude.ai` (`CLAUDE_HOME`, `keys.rs:702`, `home_url` =
  claude.ai/code list); `Unsupported`: "This claude version cannot list cloud sessions; update
  claude." Rows of the last good poll greyed "as of 10:42", dropped after 1 day; no queue items;
  back-off 30 min; `r` retries. Local rows (B1) keep working.
- B3 Lens `Alt+Enter` on a cloud row resolves to `OPEN_CLAUDE` (same `GoType` verb, dispatch at
  `lens.rs:2361`), URL `claude_ai::session_url`. B4 `neil doctor cloud`: CLI min version for
  `list_cloud_sessions`, `agents --json`, `--teleport`, `--from-pr`; names the refusal reason.
- Tests: `stage_lens.rs` new `refused_cloud_list_shows_a_state_line_and_a_claude_ai_chip`
  (fixture `Refused{Policy}`: head text present, chip action `claude_home`, no spinner glyph,
  local rows still drawn, zero queue items), `unsupported_cli_says_update_claude`,
  `alt_enter_on_a_cloud_row_opens_claude_ai_and_gives_no_keyboard`; `cloud_host.rs` tests
  `helper_exit_before_initialize_is_unsupported`; `agents_source.rs` `mod tests`:
  `parses_unknown_kinds_as_other`, `missing_subcommand_hides_the_source`, `never_reads_sessions_dir`.
  Must stay green: `stage_safety::alt_enter_and_a_click_give_the_keyboard`,
  `stage_safety::lens_rows_never_show_question_text`, `stage_safety::fuzz_no_outside_effect_without_own_key_and_commit_lens`.
- Shots (`NEIL_DEMO_CLOUD=policy|old` in `demo_agents.rs`): 388 `ent-sessions-local` (Neil +
  outside local sessions, "2 need you"), 389 `ent-sessions-refused`, 390 `ent-sessions-old-cli`.
- Done: refused/missing channel always shows the sentence + claude.ai link; `agents --json` rows listed; doctor names versions; ≤45 KB; bench ≤+10 %.

## Track C — work locally, links, PRs of sessions (opus; ~60 KB; bench: budgets, link map O(1))
Owns: `crates/neil-storage/src/links.rs`, `crates/neil-storage/migrations/0024_links.sql`,
`crates/neil-storage/src/migrate.rs`, `crates/neil-storage/src/lib.rs`,
`crates/neil-orchestrator/src/cloud_follow.rs`, `ui/stage/links.rs`, `ui/stage/watch_pane.rs`,
`apps/neil-desktop/src/source.rs`, `crates/neil-runner/src/shape.rs`, `demo_links.rs`,
`crates/neil-ui/tests/stage_parity.rs`.
- C1 Links table `links(local_session_id, other_id, kind, created_at)` (kind teleport|from_pr|manual);
  `links::line` → "linked to <cloud title>"; `Shift+O` related (`keys.rs:825`) both ways.
- C2 `TELEPORT`: `CloudFollow::Teleport` (`cloud_follow.rs:30-35,101-113`) in a Neil PTY tab,
  off-thread, reusing the classic path (`ui/actions.rs:1466-1488`). Dirty checkout → confirm offers
  `git worktree add <neil data dir>/worktrees/<repo>/<csid>`; never stash/reset. Failure → Copy +
  open claude.ai (`ui/view.rs:2314-2327`, redacted `:2303`). `FROM_PR`: new `CloudFollow::FromPr(n)`
  = `claude --from-pr <n>` on a PR row.
- C4 `ALONGSIDE` (`new local session alongside…`, by name, Shift-confirm): any cloud session with a
  known branch and checkout, also while it runs. `Orchestrator::alongside` (`cloud_follow.rs`) runs
  off-thread with timeouts: `git fetch origin <branch>`, then `git worktree add --no-track -b
  neil/<short csid>-<n> <data>/worktrees/<repo>/<short csid>-<n> origin/<branch>` (first free `n`,
  so many local sessions per cloud session), then a fresh `claude` through the normal local spawn.
  Link kind `alongside` (new local → cloud session id, shown both ways; the cloud row says "linked
  to N local sessions"; `Shift+O` opens the next not yet open). A failed start removes worktree and
  branch; failure → toast. Never push, stash, reset or touch the checkout. Shot 396 `ent-alongside`.
- C3 PR by branch: branch from the `session.discovered` event data
  (`cloud_api_source.rs:290-300`, no B edit) → `gh pr list --head` first, then `--search <id>`
  (`source.rs:183,194`; shapes `shape.rs:610,628`); 20 s timeout; same back-off. Row line 2:
  "PR 1234 · checks failing · 2 reviews".
- Tests: `stage_parity.rs`: move `CloudTeleport` from `GAPS` (`:444`) to `ROUTES`;
  `every_action_has_one_stage_route`, `no_gap_is_also_a_route`,
  `no_action_is_classic_only_without_a_listed_reason` green. `stage_safety.rs` new
  `teleport_runs_only_after_shift_confirm_and_never_stashes`; must stay green
  `cloud_command_is_pasted_never_run`, `gui_holds_no_pty_handle`. `links.rs` `mod tests`:
  `migration_0024_applies_and_round_trips`, `links_are_local_only`; `source.rs` `mod tests`:
  `branch_lookup_before_search_fallback`.
- Shots: 391 `ent-local-linked` (linked row + PR line), 392 `ent-teleport-confirm` (worktree path named).
- Done: teleport/from-PR from Stage with confirm; link shown both ways; PR found by branch;
  parity gap removed; ≤60 KB.

## Track D — Scheduled group in Workflows (sonnet; ~50 KB; bench: budgets with 20 routines)
Owns: `ui/stage/wf_lens.rs`, `ui/views/workflows/mod.rs`, `ui/routines.rs`,
`apps/neil-desktop/src/routines.rs`, `ui/stage/old_keys.rs`, `crates/neil-ui/tests/stage_old_keys.rs`,
`demo_scheduled.rs`.
- D1 "Scheduled" group in `Alt+O`: one row per Neil workflow and per cloud routine, read from
  `crate::routines::Data` (`ui/views/feed/mod.rs:155`, not moved). Row: "<name> — 4 runs this
  week · last failed 2 hours ago"; same names grouped; ≤2 columns; "schedule on claude.ai";
  footer "Other routines are on claude.ai" → `home_url`.
- D2 `Enter` last run; `Alt+Enter` = `routine_url` (`claude_ai.rs:37`). Refused channel: same
  sentence as B2 via `sessions_head::line` (read-only use, no edit).
- D3 `Shift+U` notice (`old_keys.rs:75`) → "`Alt+O`, Scheduled"; `SCHEDULED` by name opens it.
- Tests: `stage_old_keys.rs::free_old_chords_do_the_new_act` and `the_registry_keeps_the_old_chords_out`
  updated/green; new in `wf_lens.rs` `mod tests`: `routines_group_by_name_and_count_in_words`,
  `no_cron_says_schedule_on_claude_ai`; `stage_lens.rs::title_key_groups_equal_titles_only` green.
- Shots: 393 `ent-scheduled` (workflows + routines), 394 `ent-scheduled-failed` (light theme).
- Done: routines visible in Stage; counts in words; Shift+U notice correct; ≤50 KB.

## Phase Z — integrate (lead, opus)
`docs/UX.md` (Stage keys: F1, teleport, Scheduled), `docs/design/redesign/stage-spec.md` §12.2
(eight terminal chords), `ONLY=ent scripts/ui-shots.sh`, `CHECK=1 ONLY=stage`; checklist; size: delta vs Phase 0 < 300 KB and local + 74 KB ≤ 48,758,784 B; bench table in the PR.

## Phase 0 baseline
- Release size (`cargo build --release -p neil-desktop --features gui`, `stat -c %s target/release/neil`,
  Linux x86_64, local rustc 1.97; CI uses 1.100.1, so absolute numbers differ from CI, deltas are
  comparable): base bd61569 **46,706,312 B**; Phase 0 + stub hide (227530b) **46,708,360 B**;
  delta **+2,048 B**. CI gate 48,758,784 B; headroom ≈ 2.05 MB.
- Bench medians (`cargo bench -p neil-ui --bench budgets`): skipped in Phase 0 (the release build
  alone took 11 min here); the first track to touch a bench records the Phase 0 numbers from this commit.
- Deviation: `TELEPORT` has no chord yet, by name only. Every `Shift` outside letter is either
  barred on a watched object (`stage_safety::watched_object_offers_no_stream_or_send_action`:
  `Shift+S`, `Shift+X`) or carries another verb (`Shift+A` approve, `Shift+M` auto-merge, `Shift+R`
  rerun, `Shift+D` attach; `stage_registry::same_verb_across_object_scopes`). The lead picks the
  chord before track C binds it.
- F1 in `TERM`: the terminal scope now keeps eight chords (`stage_registry`, `termkeys` tests
  updated); `HELP_DO` opens the help layer until track A adds the Do tab.

## Phase Z — done
- Shipped (A–D merged on `stage/ent-plan`, then Z fixes):
  - A: `F1` quick sheet "How do I…" from anywhere (a terminal too), generated from the keymap
    (`stage/howto.rs`, golden `tests/golden/howto.txt`). Z: one row per key in a section (a
    chord with two meanings by context says both: `Alt+Enter` "type in it · claude.ai if
    cloud"); a by-name row says the task ("run a workflow", "resume a session", "edit my
    config with Claude") behind the `, then` chip, never the command label.
  - B: local sessions from `claude agents --json` ("Local, not started by Neil") and the
    degraded cloud list (refused / old CLI). Z: an outside session that waits is in Needs
    you and its count; the Sessions list is one column beside its peek (a longer list pages;
    the third column of 388/389 came from the newspaper flow of §9.1 with the new group
    making the list long); the refused / old-CLI sentence is a one-line strip under the head
    with "Cloud rows as of 21:26" once, rows keep their end cell; `o` on any cloud row opens
    it on claude.ai in every state (on another row, claude.ai).
  - C: link rows, line 2 "linked to …", `work on it here…` (teleport into the checkout or a
    worktree under Neil's data dir), `work on this PR here…`. Z: demo times agree (392).
  - D: Workflows lens groups Scheduled (workflows + cloud routines) and Manual. Z: opens on
    the first scheduled row; the Scheduled head shows runs this week, failures and each next
    run ("schedule on claude.ai" for a routine, never fetched with a token); schedules in
    words by a local formatter (`views/workflows/cron.rs`: "daily 02:30 Berlin", "Mondays
    09:00 Berlin"; raw only for a shape it cannot read); no inspector column (≤ 2 columns).
- Size (local rustc 1.97, Linux x86_64): **46,881,672 B** at the Z fixes; Phase 0 46,708,360 B;
  feature delta **+173,312 B** (< 300 KB). CI measured 48,106,240 B at 227530b against local
  46,708,360 B, so CI ≈ local + 1.40 MB: estimated CI **≈ 48,279,552 B** ≤ 48,758,784 B
  (headroom ≈ 479 KB).
- Bench: `ui/fleet_rows_for` (`--bench ui`, 3 runs each, same machine, `touch`ed so each tree
  builds its own code): 6be8829 (Phase 0) 2.245 / 2.337 / 2.292 µs at n=20; HEAD + Z 2.255 /
  2.293 / 2.324 µs (n=200: 19.0–19.2 vs 18.9–19.4 µs). Within ±2 %: the +12 % CI reading at
  928fd81 (1.73 → 1.94 µs) is runner noise. `--bench budgets`: every budget ok (lens rows
  @2000 340 µs of 1 ms; lens 1 column + peek 31 µs of 2 ms).
  Note: worktrees on one `CARGO_TARGET_DIR` share artifact names; without a `touch` of the
  crate sources cargo can reuse the other tree's rlibs.
- Shots (demo data, 1440×900): 386 `ent-help-do`, 387 `ent-help-do-terminal`, 388
  `ent-sessions-local`, 389 `ent-sessions-refused`, 390 `ent-sessions-old-cli`, 391
  `ent-local-linked`, 392 `ent-teleport-confirm`, 393 `ent-scheduled`, 394
  `ent-scheduled-failed` (light), 395 `ent-scheduled-summary` (the Scheduled head, new in Z).
- Known limits:
  - The refused-list path (`Unavailable::Policy`, "Remote Control disabled" by an org) is
    built and tested against the shape we expect; it is not verified against a real org
    that disables it. Same for the old-CLI detection (no answer before `initialize`).
  - A cloud routine's schedule is not known to Neil: rows and the head say "schedule on
    claude.ai"; Neil never asks claude.ai for it.
  - The outside local sessions carry no time, so they are in Needs you's count but not in
    its "oldest".
  - `TELEPORT` and `FROM_PR` have no chord (by name only), see Phase 0 deviation.
  - The cron formatter reads the 5-field shapes workflow files use (daily, weekdays, day
    lists, hourly, every n min/h, monthly); names (`MON`) and month fields stay raw.
