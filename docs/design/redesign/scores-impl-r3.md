# Stage implementation — improvement round 3 scores

Rubric: `rubric.md` with the §5 addendum and the S6/S22 note (target 7, user decision).
Phase 17 removed the classic layout, so Stage is the only layout; this round fixes what that
exposed (backlog B33–B43) and is scored on the running app: shots re-taken with demo data
(`scripts/ui-shots.sh ONLY=prs,nav,feed,ledger,diary,settings,artifacts,charts,watch,
stage-edge,stage-layers`, plus one-off runs of `NEIL_DEMO_SETUP=plan|nogh|partial`), `cargo
test -p neil-ui --features gui` all green, the parity ratchet and the budgets bench.

## Before → after

"Before" is round 2 (91.6). Scored on the phase-17 head as it was, B38 (help and new
session… unreachable) and B39 (a panic in the PR lens) cost C8 one level (3.5: "every act
reachable by reading the screen" was false) and C2/C11 their 100 % clause (a crash on a
documented path): about 88 on that head. Round 3 brings it back and adds to C5, C6, C8.

| # | r2 | r3 | Level | Evidence |
|---|----|----|-------|----------|
| C1 | 12.6 | 12.6 | 75 % + step | Unchanged; `f` in the PR lens saves the open-then-`f` step for "start a session on a PR" (not a §3 scenario). |
| C2 | 12.0 | 12.0 | 100 % | `stage_safety.rs` unchanged and green. Every new surface is view-only or modal: help, profile list, dialogs (nothing starts before `Ctrl+Enter`, T1), and the by-name screens (each overlay takes every key; `Esc` closes). B39 panic fixed with a regression test that reproduces the exact dioxus panic without the fix. |
| C3 | 8.1 | 8.1 | 75 % + step | Hub list rows end with `…` instead of a hard cut (122, 282); Details no longer repeats `whose`/`ready` (282). No 5-second test (100 % unreachable here). |
| C4 | 7.9 | 7.9 | 75 % + step | Unchanged. |
| C5 | 8.0 | 8.0 | 100 % | Registry collision test green; golden updated for `f` in the PR lens and seven by-name commands. The hub key row hides keys the lens takes and does nothing with (`Enter`/`v` in Allow rules, `v` in Settings and the named lenses): no dead chip. |
| C6 | 6.5 | 6.6 | 75 % + step | An empty Details column is not drawn (the detail gets the width, 282); the Allow rules detail is filled (377). Not 100 %: local peek half empty (313), clear and setup states use the left part (304, 310, 352). |
| C7 | 7.0 | 7.0 | 100 % | Unchanged. |
| C8 | 5.25 | 5.25 | 75 % | Back to 75 %: help (`?`, `F1`) draws the Stage keymap (here, GO, PANES, NEIL, the §13.3 notes; 383); new session… and the profile list draw (384, 385); every hub lens has a key row at the bottom (122, 136, 282, 377); setup shows on a first start; setup, integrations, charts, cloud guide, config file, check config, paths are found by name. 100 % needs a new-user test. |
| C9 | 7.0 | 7.0 | 100 % | The grey 26 px bars under every group head are gone (fold triangle fixed, 122, 282, 377). |
| C10 | 5.25 | 5.25 | 75 % | New layers carry roles (`dialog`, `listbox`/`option` with `aria-selected`, `status`). No screen-reader run possible here. |
| C11 | 7.0 | 7.0 | 100 % | Budgets bench all ok @2000 (stage Triage 55 µs, three panes 78 µs, reduce 1.4 µs, lens rows 372 µs, age tick 63 µs, title_key 130 µs). No new dependency; release size: see Gates. |
| C12 | 5.0 | 5.0 | 100 % | Plus: first start on defaults lists the setup checklist (`NEIL_DEMO_SETUP=plan`, `nogh`). |
| | **91.6** | **91.7** | | +0.1 on r2; about +3.7 on the phase-17 head. Band: excellent. |

## Fixes (commits on stage/improve-r3)

| Item | Fix | Commit |
|------|-----|--------|
| B38 | Help, profile list and the four dialogs are drawn (`stage::layers`, `gui::stage_layers`); help is the Stage keymap; `PgDn` `PgUp` page it. Shots 383–385. | 140ecd9 |
| B39 | Details rows keyed by position (two `reason` rows panicked); same for why lines, PR policy tags, facts rows. Shot 282. | 140ecd9 |
| B41 | `f` in the PR lens = start a session on it… for the selected PR (registry row, §12.4 amended); a PR pane not in the queue finds its title in the hub data. | 97bb0e9 |
| B40 | First start (plan not seen) lists the setup checklist; an open setup page takes the frame over a lens (Settings › Get started). | 7602cba |
| B33–B37 | Hub lens key row from the registry; fold triangle fixed; ellipsis on list rows; no repeated Details; Allow rules rows lead with the folder name and the detail says command, folder, Claude rule, where it applies, where it is kept. | 9636462 |
| B42, B24 | By name: setup, integrations, charts, try cloud discovery, open the config file, check the config, show Neil's paths (spec §9.6). Parity gaps 66 → 59 (`MAX_GAPS`). | 7987557 |
| B43 | Removed `profiles::chips`, `view::Pill`, `UiState::waiting_by_profile` and its loop write. | 7987557 |

## Gates

`cargo fmt --all --check` ok; `cargo clippy --workspace --all-targets -- -D warnings` ok;
`cargo clippy -p neil-ui --features gui --all-targets -- -D warnings` ok; `cargo test -p
neil-ui` and `--features gui` all suites green; budgets bench all ok; release `neil` 46,690,568 B (gate 48,758,784 B).
Shot 376 (two Neil items) came out with one item on both re-takes: the demo publishes
`storage.degraded` 2 s after start and the window had not subscribed yet (B31, the known bus
race); the committed 376 is kept.

## Decisions needed

1. `views::badge` (the classic tab badges) is drawn nowhere in Stage but is the tested
   "setup incomplete / an integration needs you" signal. Remove it with its tests, or
   surface it as a Line chip (`setup: 2 open`, spec §5 chip list)?
2. "what can I do" by name opens help; the capabilities overlay exists and is modal.
   Point it there?

## Left

C6: local peek half empty (313: no screen for a background local session), clear and setup
states narrow (304, 310, 352). B42 rest: slash commands, Slack thread, attachments,
feedback, anu, diary prompts, settings value edit, updates drawer (59 parity gaps, each with
its reason). B43 rest: `views::badge` (decision 1); docs/UX.md pre-Stage chapters.
C8/C10/C3: user, screen-reader and 5-second tests (outside this container).
