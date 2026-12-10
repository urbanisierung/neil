# Stage — improvement backlog (from screenshot reviews during implementation)

Input for the post-implementation improvement rounds. Each item is checked against
`stage-spec.md` and the rubric there; not every item is a spec change.

| # | Where | Finding | Source | Status |
|---|-------|---------|--------|--------|
| B1 | Sessions lens (313) | Needs-you rows (asks, stuck) sit behind a fold ("1 ask · 2 stuck — in the queue") while moving rows are open; for picking the next session that is backwards. Expand them first, or one key to unfold. | review of e3108a7 | done · shot 313 (Needs you first, open) |
| B2 | Sessions lens (313) | Groups flow across columns; a group continues in the next column without a header. One group per column, or repeat the header at each column top. | review of e3108a7 | done · shots 313, 347 (`continued` head per column) |
| B3 | Sessions lens (313) | Rows do not say what a session waits for (stuck list shows "CI failed · #479", "stalled"); add the wait reason on needs-you rows. | review of e3108a7 | done · shot 313 (reason line on needs-you rows) |
| B4 | Sessions lens (313) | ~75 % of the frame empty below the rows; peek mostly empty. Denser rows or a bigger peek with last output lines. | review of e3108a7 | done · shots 313, 314 (two-line rows, peek with terminal lines and blocks) |
| B5 | Triage (302) | Left 2/3 empty below a 5-line transcript. | review of e3108a7 | done · 302, 308 |
| B6 | Triage (302) | Started "<1m ago" vs ask 24m old; Up next "0s" (demo clock / unknown wait shown as 0s). Fix in phase 8 (a). | review of e3108a7 | done r1 · 302 (`First seen 19h ago`) |
| B7 | Lens at 1920 (314) | 1920 layout rendered into a 1440 capture. Phase 8 (c). | review of e3108a7 | open |
| B8 | Line | Mode word says "Triage" while a lens is open. Phase 8 (b). | phase 7 report | open |
| B9 | Lens marks (316) | Marked rows show no tick. Phase 8 (d). | phase 7 report | open |
| B10 | Lens at 760 | 4 rows in one column, no peek. | phase 7 report | done · shot 315 (one column, foot) |

## User feedback on the Sessions lens (2,015-session demo, filter cloud, 4 columns)

> "hard to find sessions, and in the screenshots it looks like there are many sessions with
> a similar name. can't they be grouped? remember this view is for humans, I guess 4 column
> are too much. what about the designs from before, that improved the design/layout already.
> they must be included as well"

These come before B1–B10. Design first (stage-spec.md lens section, Fable), then phase 11
implements them.

| # | Requirement | Status |
|---|-------------|--------|
| R1 | Group same or similar titles ("Add the CSV import (12)", "(7)"): one row per title with a count and a status summary; expand to the sessions. | done · shots 349 (title row open), 313 |
| R2 | Fewer columns: at most 2 at wide widths, 1 when narrow; group header repeated at each column top. | done · shots 313, 347, 315 |
| R3 | Finding: filter/search obvious and one key; needs-you rows first and expanded (B1). | done · shots 348 (filter), 313 |
| R4 | Carry over earlier improvements (round-3 redesign shots 240–259: rail on a synthetic fleet, tables, brief, commits/files, question card, CI checks; classic rail: user groups, rail search, group_by toggle). List what the Stage spec drops; bring each back unless the spec has a hard reason. | done · shots 314 (peek blocks), 316 (marks), 317 (archive confirm), 336 |

Design answer (stage-spec.md §4.1, §9.1, §9.3, §9.4, §12.4, §21; pictures in
`mockups/lens-r1/`; build in PLAN.md phase 10b):

| # | Answer |
|---|--------|
| R1 | Title rows: equal `title_key` (counter `(n)` / `[n]`, case, spaces, end dot removed) in the same group → one row `× n` with state counts; `l` / `Enter` opens it. |
| R2 | One or two columns, never more; two from 1320 wide; a column inside a group starts with a `continued` head. |
| R3 | Filter field always in the lens head, key `/`; state counts are filter buttons; Needs you is the first part, open, two-line rows with the reason. |
| R4 | §21: 50 rows; 21 back, 4 dropped with a reason. |
| B1–B4, B10 | §9.3: Needs you first; continued head; reason line; peek with verdict, terminal lines or Activity, Changed, Checks, Facts; compact foot. |

## User feedback round 2 (Sessions lens, shots 314 and 349; task 11.6)

| # | Finding | Status |
|---|---------|--------|
| F1 | Title-row counts (`×18 ▬2 ●3 ○13`) have no labels. | done · shots 314, 313, 347 (`18 sessions`, `2 review`, `3 moving`, `13 quiet`; group heads too; spec §9.3 rows, §21.1 item 6) |
| F2 | `+1 above` is unclear. | done · shots 314, 347 (`+1 in Needs you`) |
| F3 | At 1920 the peek is about 70 % empty. | done · shots 314, 347 (demo: fleet cloud sessions carry a branch and commit events, so Activity, Changed and Facts fill) |
| F4 | Marks peek table cuts titles; BRANCH / PR / WHY KEPT empty. | done · shot 349 (columns with no data are not drawn; the title takes the width) |
| F5 | `≥ 2d` ages are noise. | done · shots 314, 313 (plain ages in rows, heads, Queue `why here`, peek) |
| F6 | `repeat::runs` unused, activity folds `× n` itself. | done (activity uses `repeat::runs`) |
| F7 | Sessions lens at 1920: the title ("Document the billing expor") is cut because the count words take its width. | done · shot 314 (title row cells short when the title would get under 230 px: `× 18` and a mark with its number, words in the heads and the hover text; `+n in Needs you` goes in a narrow column; a long title ends with `…`; spec §9.3 Rows, §21.1 item 6) |

## Phase 14 review (shots 327, 342)
- B11. (done r1 · 327, 342: bar above the action row) Confirm box (approve, run-locally) overlays the pane text at top-left; place it so it covers no evidence, or dim what it covers.
- B12. (done r1 · 327, 342, 317: `Esc cancel`) Confirm footer shows only `Ctrl+Enter accept`; add `Esc cancel` so the way out is visible.
- B13. Neil "resume" item opens the Sessions lens (no resume screen in stage); `.` list doesn't say muted/snoozed for non-session items.

## Phase 15 review (shots 314, 344, 345, 352, 353)
- B14. (hint done r1 · 352; width open) 352 setup list: no hint that `1`–`7` or a click opens a page; 352/353 use only the left 740 px.
- B15. (r2: session rows end with `…` · 313; I7 fuzz with the cancel window and 343 still open) Plain session rows still hard-clip (only title rows ellipsize); I7 fuzz not run with the cancel window on; 343 workflow output short in demo.
- B16. (done r1 · 314) Lens title rows (314 @1920): moving/quiet cells dropped and total shown as "× 18" though the row has room; drop cells by the title's real width, not a fixed 230 px minimum. Re-check 315/348/349 title rows.

## Handed over from the improve plan (after Stage 16)
- improve PLAN phase 11 (11.1–11.5) and 12.4 belong to the Stage improvement rounds. Inputs on the PR branch: unknown_screen, maybe_waiting, detect.untested_version, storage.degraded, mute state, tree::blocked_children; allow-rule suggestions read/revoke API (S19, PLAN 12.4 notes).
- First-frame hook in neil-ui with budgets: empty ~1000 ms, demo-2000 ~2000 ms (S17 suggestion).
- Fable is unavailable until 2026-12-13: map F tasks to opus.

## Phase 13 review (shots 320–325)
- B17. (done r2 · 324: one line + every fact row, no empty box) Background pane of a session with no screen draws an empty box (324 middle); PR/run/config panes outside focus draw without a body.
- B18. (part r2: the stacked short pane yields whole blocks, `overflow: hidden`; the half line under the edge not re-checked) Short pane: card cut at 340 px stacked; a half line of the pane below shows under its top edge (322).
- B19. (done r2: the offset survives a refresh; the wheel over a background snapshot scrolls its scrollback, over a PR or a full log/diff pages it; no focus or selection moves; spec §8) Wheel-scrolled lens offset snaps back on refresh; wheel over a background snapshot or PR pane does nothing.
- B20. Spec question: backquote acting as Esc in a terminal-focus visit (T4/I11 vs §9.7); its test is ignored.
- B21. Re-take 352 (setup demo now seeds no PRs/runs); classic CHECK=1 shows Ledger demo-date drift.
- B22. (done · peek r1 313, pane r2 324) Out-of-focus stuck/hosted pane with no recent output: show its last N lines, not an empty body (a person judges "stuck" from them) — extends B17.
- B23. (part r1 · 324: still cut by an estimate) Narrow strip cuts the title ("Paginate list e…") while there is free room; the title takes the slack before chips.

## Phase 16 review (shots 360-370, composites in before-after/)
- B24. (r1: lens `u`; r2: lens `c` folds a group · 379, `mute notifications` by name · 375, gaps 67 → 66; r3: seven screens by name, gaps 66 → 59) Parity: 67 registry actions have no Stage route (listed with reasons in `tests/stage_parity.rs` GAPS, ratchet): settings form keys, setup/integrations screens, group keys (`Ctrl+N`, `Shift+G`, `F2`, `Alt+J/K`), terminal scrollback/search, charts, Slack thread, organize, feedback, anu, plugin commands. Lens keys `u` and `c` are in §12.4 but the lens reducer ignores them. Copy (`act::COPY`) has no stage handler.
- B25. (resolved: §19.1 amended to 7, following the user decision in §9.6) Spec conflict: S6/S22 count 6 in §19.1 but §9.6 (user decision) needs a chosen row: 7. Amend §19.1 or reverse the decision.
- B26. (done r1: no dim chip, §6.2 amended) §18 dim `Enter send`: §6.1 keeps a dim one with nothing selected, §18 forbids dim chips (J4).
- B27. (part r1 · 360: Up next names `Alt+G`) §4.4 heights are view-model estimates (`block_px`); CSS is not tied to them. Recap/Changed/Up next that yield have no key ("no room for …").
- B28. §17 row 16 GUI: `pr_write` returns a string, so a real GitHub refusal is a toast, not the head-moved card. Row 34 notice is never surfaced.
- B29. (checked r2, no change: a first-ever Stage start saves `stage_intro = false` with its first prefs write, so only an earlier start without Stage shows the card) First-run card shows on the first start after any earlier start (a prefs file), not only after a classic one.

## improve r1b leftovers
- B30 (done r2 · shots 374-378; the mute toggle got a Stage name, "mute notifications", for 375). Demo seeds + shots for the new surfaces: unknown-screen card, `notifications: muted` chip, Neil storage/untested-version items, Allow rules lens, "while you were away" digest.
- B31. (done r4: the bus keeps the newest `storage.degraded` and `detect.untested_version`; the window reads them back after it subscribes and after a lag · 376) storage.degraded arrives only via the bus (a lag can miss it); no event-log read-back for untested_version; runtime per-repo mutes not shown (open).
- B32. ui.reduce_motion defaults to true and the OS preference is not followed (Blitz has no @media for it).

## After phase 17 — Allow rules lens (shot 377, parent review)
- B33. (done r3 · 377: key row from the registry, no dead chip) No key-hint row at the bottom; add `Shift+A` allow / `Shift+X` remove / `Esc`.
- B34. (done r3: the fold triangle shared its element with the 18×42 box) Grey tab-like marks above and below the selected row look like a rendering glitch.
- B35. (done r3) Folder path cut to "/home/(" — show the folder's last segment ("acme-api").
- B36. (done r3: command, folder, Claude rule, applies to, kept in) One suggestion leaves the detail pane mostly empty — show the command examples or the sessions that asked.
- B37. (done r3 · 122, 282, 377: key row, triangles, ellipsis, no repeated Details, empty Details column not drawn) List views (PRs lens 122, allow rules 377, …) need one shared pass: grey tab marks under every group header (shared group-header CSS, same as B34); no key-hint row at the bottom (B33); row titles cut hard with no ellipsis ("Paginate list endpoints with o") — ellipsis or two lines; wide but sparse detail pane, right DETAILS column repeats whose/ready.

## After phase 17 — critical (Stage is now the only layout)
- B38. (done r3 · 383–385) CRITICAL: Stage never renders Layer::Dialog (Ctrl+K new session / resume / run workflow), Layer::Help (`?`, F1) or Layer::Profile (Shift+P) — help and new session are unreachable.
- B39. (done r3 · 282; regression test reproduces the panic) CRITICAL: PR lens panic — Alt+R then j×4 → "keyed siblings must each have a unique key" (likely gui/views/mod.rs:112 keys Details rows by a repeating label). Blocks shot 282.
- B40. (done r3: checklist on a first start; setup page over a lens) Setup never opens by itself (NEIL_DEMO_SETUP=plan/nogh shows no checklist); Settings "Get started" Enter does nothing.
- B41. (done r3: `f` in the PR lens, §12.4 amended; PR pane outside the queue) In a PR pane `f` says "Keys are off".
- B42. (part r3: setup, integrations, charts, cloud guide, config file, check config, paths by name; gaps 66 → 59. r4: organize sessions, slack thread, send feedback, performance overlay, agent guide, open claude.ai, memory, attach files, attach the clipboard image by name; gaps 59 → 50. Left: slash picker, anu composer, settings value edit, diary text fields) Unreachable in Stage: charts, slash commands, Slack, attachments, feedback, anu, diary prompts, settings edit, updates drawer (overlaps B24 parity).
- B43. (part r3: profiles::chips, Pill, waiting_by_profile removed. r4: views::badge is the Line chip in words (decision 1); docs/UX.md rewritten to the Stage, 1664 → ~640 lines; ATTACHMENTS/FEEDBACK images still lost) Dead code: views::badge, UiState::waiting_by_profile, profiles::chips. docs/UX.md pre-Stage chapters marked history, not rewritten; ATTACHMENTS/FEEDBACK lost images.

## Round 4 (shots 304, 310, 313, 324, 352, 376, 379, 383, 385)
- B44. (done r4) Clear, filtered, stale and setup states: a centred 760 px card, not a strip on the left (304, 310, 352).
- B45. (done r4) Background panes: one quiet line "Tab or a click to focus" instead of an empty bar (324).
- B46. (done r4) Folded group peek: "3 sessions · 2 in Needs you. Of the 1 below, …" counts as its head does (379).
- B47. (done r4) Help and action caps: a plain letter is drawn lowercase (383); the new-session footer says `start` (385).
- B48. (done r4) Activity reads the terminal events without their text (asked, answered from, context used, output stopped): a local peek is not one line (313).
- B49. (done r5) Group keys of the Sessions lens (`Shift+G` group picker, `Ctrl+N` new group from the marks, `F2` rename, `Alt+J/K` group order) are built (`stage/own_groups.rs`: a picker and a title field as layers, the classic `Cmd::Group` edits) and bound again; parity gaps `group_*`, `move_up`, `move_down` closed.

## Deferred past the release (2026-12-09)
- B50. (done r5) Three-pane view (324): a background snapshot at the bottom brings the tail of its history (`stage::snapshots::TAIL_LINES`, scrollback then screen, `neil_vt::search::tail_text` via `Orchestrator::vt_tail` / `Shell::tail`) in the same off-thread read, at the §8 pace; a pane that draws lines fills its height from it. Demo: "Dark mode for settings" has scrollback (`DARK_HISTORY`).
- B51. (done r5: the watched PR selected in the PR lens is read with the PR pane's reader, `neil_github::pr_detail` through `HubHooks::pr_detail`, once the selection stays 250 ms, one read a PR, kept by head in `stage_vm.pr`; the detail shows checks failed first, reviewers with state, the five largest files and the total; "reading checks…" while it loads, the short reason when it fails; the demo gives #88 and #303 their own) PR detail (282): show checks, reviewers and files; watched PRs carry only reasons/head/author.
- B52. storage append_event bench: the regression vs main is real, not noise. Cause: index `session_events_kind_id` (kind, id) from migration 0011 (d64ba8e), a second B-tree written on every event insert. Local criterion medians of 3 (shared, noisy box): main 23.6 µs, PR 29.2 µs (+24%); interleaved, PR with the index dropped vs kept 26.6/32.8, 34.0/40.9, 30.2/36.0 µs (index ≈ 6 µs). `append_event` now caches its INSERT (prepare_cached): interleaved medians main 27.1, PR 33.8, fix 31.2 µs, so it recovers about a third. Open: keep the index (recent_events / last_event_of_kind read by kind) or narrow it, e.g. a partial index without `vt.activity`, which needs those reads to name the excluded kind; decide with the read benches beside it.
- B53. (part r5: terminal scrollback `Shift+PgUp` `Shift+PgDn` `End` and history search `/`; slash commands as menu rows into the reply / follow up… field; Settings value edit in the text field over the stage, save / undo through a confirm, reset, diff, add, rename, make default by name; diary / ledger / session topic, learning, note, memory by name in the same field; the anu composer as a dialog with preview then post; gaps 45 → 21. Left: settings delete / ask Claude / open file / pause / test / go to a section, learning apply, diary summarise, screenshot, snooze for…, setup and integrations screens' own keys, plugin commands, group delete, schedule run now, feed start session / add subscription) Parity gaps remain; C6 100%; user, screen-reader and 5-second tests; macOS/Windows keyprobe rows.
- B54. (done r5: "menu" everywhere (key table, help footer, action rows, spec §20 row 29; "the menu" cost a chip at 1440)) Help (383): `,` is labelled both "the menu" and "find anything" — pick one label.

## After round 5 (shots 282, 304, 399, 401)
- B55. PRs footer (282) still says ", the menu"; Sessions says ", menu". One label.
- B56. Open r5 user decisions: answer while scrolled back; settings save confirm vs direct; attachments chips vs strip; 324 "No lines on its screen" copy; demo nightly-deps date in the past.
- B57. r5 leftovers: 21 parity gaps; C6 below 100%; screen-reader checks; group drag; "no group" picker row; neil-desktop gui test shell_history::secrets_never_reach… failing (pre-r5).
- B58. ui/ bench noise after r5: fleet_rows_for/2000 +5–7%, visible_ids/2000 −2…+9% (paths untouched in r5). Re-run A/B on a quiet box.
