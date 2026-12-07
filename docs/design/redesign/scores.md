# Stage scored against the rubric

Rubric: `rubric.md`. Scored: `round3.md` as amended by `round2.md`, and the
11 mockups in `mockups/round2/`. Evaluator: independent of the design rounds.
All evidence is written specification or browser mockups (Chrome, not Blitz),
so no criterion can pass the 75 % level (rubric §1 rule 2).

**Total: 51 / 100 — "promising but incomplete" (band 40–59).**

The triage loop for session questions is good and the safety thinking is
serious. The score is held down by five things: no way back after a
mis-answer; interruption handling that stops at "a red strip appears";
contradictions about `Enter`, `/` and bare menu keys; mockups that disagree
with the specification; and no evidence from the real renderer.

## 1. Scores

| # | Criterion | Points | Max | Justification |
|---|-----------|--------|-----|---------------|
| C1 | Core-job efficiency | 5 | 14 | 10 of 16 within limit, 6 at target, 6 failed (S4, S5, S7, S8, S12, S13). Two of three clauses of the 50 % level hold: one step above 25 %. |
| C2 | Error prevention and safety | 7 | 12 | Own keys, confirms, sha pin: 50 % level, plus one step for the planned fuzz tests. `Enter` contradiction and `y`/`n` chips on a 3-option card stop 75 %. |
| C3 | Glanceability and information scent | 5 | 9 | 50 % level: counts and `next` always visible, but counts disagree between places, `next` shows no kind, oldest age is absent. |
| C4 | Interruption handling in a terminal | 4 | 9 | T1 passes; target of `g`, dismissal, several arrivals, return, and grid effect are all undefined. 50 % level, rounded down. |
| C5 | Consistency of the key model | 3 | 8 | More than 6 exceptions, two type-(c) conflicts, mockup chips that break the table: 25 % level plus one step. |
| C6 | Density and use of space | 4 | 8 | 50 % level: 1024, 1440 and 2,000 sessions drawn; 1920, 760, three panes, zoom 200 % not drawn; row-count claim not met by the mockup. |
| C7 | Recovery and undo | 3 | 7 | Archive and config undo, back stack; no way back to an answered item, no undo stated for snooze, skip, hand-off. Between 25 % and 50 %. |
| C8 | Learnability and discoverability | 5 | 7 | Menu, action row, `.`, help are a real gain; chips lose labels at 1024, queue order is not explained on the item. 50 % level plus one step. |
| C9 | Visual hierarchy and clarity | 5 | 7 | Decision card is clear and red is kept for it; mode badge is the loudest Line element, kind banner is weak, question and card are diagonal. |
| C10 | Accessibility | 3 | 7 | Light-theme tokens fail 4.5 and 3.0 in several pairs; moving/review differ by colour only; roles unverified in Blitz. 25 % level plus one step. |
| C11 | Feasibility, performance, scope | 4 | 7 | Constraints answered and benches planned (50 % level); no prototype, no numbers, nine phases, long content without scroll unsolved. |
| C12 | Empty, error and edge states | 3 | 5 | 6 of the ten check states covered in text, one drawn; a profile or lens filter can produce a false all-clear. 50 % level, plus half a step. |
| | **Total** | **51** | **100** | |

## 2. Scenario counts

Counting rule: rubric §2. "?" = a step the specification does not define.

| # | Path in Stage | Count | Target / limit | Result |
|---|---------------|-------|----------------|--------|
| S1 | `y` `Enter` | 2 | 2 / 3 | at target |
| S2 | (`y` `Enter`) × 3, two 0.8 s holds | 8 | 7 / 9 | within limit |
| S3 | `i`, 10 characters, `Enter` | 12 | 12 / 13 | at target |
| S4 | `Ctrl+Shift+Space` `p` `j` `j` `Shift+A` `y` `Esc` `t` — if approve works from the lens row and `Esc` restores the pane (?) | 8.5 | 5 / 8 | failed, unverified |
| S5 | `Ctrl+Shift+Space` `g` (reaches the queue head, which need not be the new item) `y` `Enter`, hold, then return (?) `Esc` `t` | 7.5 | 5 / 7 | failed, unverified |
| S6 | `/`, 4 characters, `Enter`, `t` | 7 | 6 / 8 | within limit |
| S7 | No path. `Shift+G` is the previous queue item, and the answered item has left the queue; the advance does not push `back`. Cheapest: `/`, 4 characters, `Enter`, `i` | 7 | 2 / 5 | failed |
| S8 | `,` `v` `,` `p` `j`… `Enter`; no "this session's PR" target | ≥ 6 | 3 / 5 | failed (5 only when the PR is the first row) |
| S9 | `Ctrl+K` | 1 | 1 / 2 | at target |
| S10 | `,` `s`, move (?), `Space`, `Shift+J` × 7, `a`, `y` | ≥ 12 | 8 / 12 | within limit, unverified |
| S11 | `,` `f` | 2 | 2 / 3 | at target |
| S12 | `,` `q`, `/`, 4 characters, `Enter` (leave the filter), `Enter` (open) | 8 | 4 / 7 | failed |
| S13 | Not specified. `z` snoozes; no undo toast is stated for snooze | — | 1 / 2 | failed |
| S14 | click option, click `Enter` chip | 2 | 2 / 3 | at target |
| S15 | `,` `i` (facts replace evidence), `,` `i` back, `y` `Enter` | 6 | 4 / 6 | within limit |
| S16 | `,` `s` (tree by repo shows moving / quiet per repo) | 2 | 2 / 4 | at target |

At target: S1, S3, S9, S11, S14, S16 (6). Within limit: those plus S2, S6,
S10, S15 (10). Failed: S4, S5, S7, S8, S12, S13 (6). Unverified: S4, S5, S10.
Four of the six failures are in the two areas the design calls its
strengths: attention handling from a terminal and side-by-side work.

Timed checks: T1 pass (strip in the pane, with a mark and words). T2 fail
(count yes; oldest age no). T3 pass for non-session items (banner), weak for
sessions (mark only). T4 pass for approve; fail for workflow rerun (see G2).

## 3. Ranked gaps

Ranked by points at stake, then by cost to close.

| Rank | Gap | Criterion | Points at stake | Evidence | What closes it |
|------|-----|-----------|-----------------|----------|----------------|
| G1 | No real-renderer evidence. Every mockup is HTML in a browser; no prototype, no frame time, no node count, no screenshot from Blitz. Caps every criterion at 75 %. | all (C11 first) | up to 25 across the rubric; 2 in C11 now | `round2.md` §7 is a table of answers, not measurements; `stage.css` line 1 "Blitz-safe subset" is a claim | Build phases 1–2 as a spike; record frame time and node count for Triage, a 3-column lens with a live peek, and two panes; replace the 11 PNGs with `ui-shots` output. |
| G2 | `Enter` has contradictory rules. Round 2 §1.2 rule 3: `Enter` does nothing on non-session items. Round 3 §5.3: workflow run `Enter` = rerun…. Round 3 §9: `Enter` = retry a failed send, and `Enter` = next after "answered elsewhere". The send key therefore also reruns, retries and advances. | C2, C5 | 4 | `round3.md` §4.2, §5.3, §9; `round2.md` §1.2 | `Enter` only ever sends or opens. Rerun gets `Shift+R`-class key plus confirm; retry needs the same two presses as a send; "next" is `g` only. Add the workflow kind to the fuzz test. |
| G3 | Mis-answer has no recovery path. The answer leaves on the second press, the card shows `sent ✓` for 0.8 s (not cancellable), then the item is gone. `Shift+G` does not reach it; `back` is not pushed by an advance. | C7, C1 (S7) | 4 | `round3.md` §1 (`back`), §4.2, §5.1 | Push the answered item to `back` on advance so `Esc` returns to it with the reply field one key away; add a "handled" bucket at the end of the Queue lens (last 20); keep `sent ✓ · Esc go back` in the Line for 8 s like the archive toast. |
| G4 | Interruption strip is half designed. Not defined: which item `g` pulls (the strip says "go to it", `g` means queue head); how to dismiss or defer; what a second arrival shows; how to get the terminal back after `g` replaced it; whether 26 px of strip resizes the PTY grid (forbidden by round 2 §1.3) or covers rows. No answer in place. Only asks are named — stuck and PR arrivals get nothing. | C4, C1 (S4, S5) | 5 | `03-focus-split.png`; `round2.md` §1.3; `round3.md` §2.4 | Reserve the strip's 26 px always (no grid change). Strip key opens *that* item in a split or over the pane and pushes `back`; one reserved chord defers it; show `+n` for more; after `Enter` the pane and terminal focus are restored. Let a yes/no be answered from a held chord menu without leaving the pane, through the same guard. |
| G5 | Mockups contradict the keymap in the answer path. `01`, `10`, `11` show chips `y yes` / `n no` on a question with options 1–3; what `y` does there is undefined. Option 2 is drawn pre-selected with ✓ before any key, which reads as "`Enter` sends it" — one press. At 1024 the chips are bare `y` `n` with no labels. | C2, C5, C8 | 3 | `01-triage-ask.png`, `10-triage-narrow-1024.png`; `round3.md` §10 "`Enter` never sends on first press" | Action row is generated from the item's real answer set (digits for options, `y`/`n` only for yes/no). No pre-selection; state "nothing selected" visibly. Chips drop whole, never their labels. |
| G6 | Bare menu keys and `/` conflict. `09-all-clear.png` and §9 offer bare `k`, `q`, `s`, `p`, `w`; the keymap binds these only after `,` (bare `k` is "up", `s` is stable order / start session, `p` is pin). §5.1 makes `/` the global command field while §4.5 makes `/` the lens filter. `Ctrl+Z` is both "undo config change" and "undo archive". `,` is menu and, pressed twice, settings. | C5 | 3 | `round3.md` §4.5, §5.1–5.3, §9; `09-all-clear.png` | Pick one: `/` = filter in a lens, `Ctrl+P` = command everywhere. All-clear chips show `, k` or use the real chord. Add a registry test that fails when one key has two bare meanings in one scope. |
| G7 | Menu key vs object key with different risk. `x` = terminate session, `,` `x` = close pane; `o` open vs `,` `o` only this pane; `a` archive (session) vs `a` address review (PR, starts a session) across an auto-advance; `g` next item vs `Shift+G` previous on stage but "move to group" in a lens. The weighted queue interleaves kinds, so kind changes are frequent. | C5, C2 | 3 | `round3.md` §5.1–5.3, §4.3 | Rename pane keys so none equals a destructive object key (`,` `c` close, `,` `1` only). Give "previous item" a key that does not exist in lenses. State that terminate and archive always confirm on the stage. |
| G8 | Accessibility claims do not hold on the drawn tokens. Light theme: faint text 3.69–4.34 (11 px caps labels), yellow 3.96, green 3.99–4.16 as text, grey mark 2.86–3.08. Dark: grey mark 3.44–3.6 only; all borders 1.2–1.5. Moving (green dot) and review (blue dot) have the same shape; quiet and pending are both rings; terminal-tail bullets are colour only. 10 px text in badges and pane numbers. Chips are about 18 px high. Timed holds (0.8 / 1.6 s) with auto-advance on by default. No proof that Blitz exposes roles; `role=status` on a Line with ticking ages would re-announce every minute. | C10 | 4 | computed from `stage.css` `:root` and `:root.light`; `round3.md` §6, §8; `11-triage-light.png` | Fix the light tokens to ≥ 4.5; give review a distinct shape (diamond or half); minimum 11 px; chips ≥ 24 px; make auto-advance wait for a key when a reduced-timing preference is on; verify one role in Blitz before listing eleven; exclude ages from the Line's label. |
| G9 | Counts do not agree. Line: `4 need you · 2 stuck`, head: `1 of 6`, yet item 4 of 6 is a PR, and the Queue lens lists 40 + 23 + 9 + 2 + 1 = 75 while the Line says 40 and 23. Line `1,725 quiet` hides the 311 "ready for review" that the by-state layout shows (1,414 quiet). `next ›` entries show no kind, so an ask and a PR look alike. The age of the oldest item is nowhere fixed. | C3 | 3 | `01`, `02`, `05`, `06`, `07` PNGs; `round3.md` §2.3 | One queue total in the Line that equals `n of m`; a kind mark before each `next` entry; oldest wait shown beside the count; decide whether review is a Line state. |
| G10 | Sizes that matter are not drawn, and one claim is wrong. No mockup at 1920, at < 760, with three panes, or at zoom 200 %. Round 2 §1.4 claims "about 60 rows" at 1440; `05-lens-sessions.png` shows about 44, with column 1 spent on the 17 attention rows that the Queue lens already lists and 54 % of the width given to the peek. At 1920 Triage keeps a 440 px card and gives 1,480 px to prose and a tail (line length about 200 characters). `02-triage-pr.png` leaves the lower quarter empty. At 1024 the recap ("what it did") is dropped and facts replace the evidence. | C6 | 3 | PNGs `02`, `05`, `10`; `round3.md` §2.1–2.2 | Draw 1920 Triage, 1920 three panes, 760, and 1440 at 200 %. At wide, Triage shows the next two queue items or the fleet summary beside the stage instead of stretching prose. Make the peek narrower or optional so 3 columns fit at 1440. Keep the recap at 1024. |
| G11 | Reading long evidence has no scroll. PR description, files, diff and run output "page by block"; a PR with 40 files or a long diff in Triage is the main evidence for an approval, and `d` diff exists only for config changes. Approving from the stage therefore rests on a file list. | C11, C2 | 2 | `round2.md` §7 "no scroll containers"; `02-triage-pr.png`; `round3.md` §5.3 | Specify the paging keys and the position indicator for evidence blocks; add a diff view for PR items; state what approve shows when the diff was never opened. |
| G12 | Side-by-side costs too much. `,` `v` opens the Queue lens in the new pane; reaching the session's own PR needs the PR lens and a search. `,` `i` at narrow swaps evidence for facts, so the question's context and the facts are never visible together. | C1 (S8, S15) | 2 | `round3.md` §4.4; `round2.md` §4 "5 keys" | "Open related beside" as one object key (`Shift+O`: the session's PR, the PR's session, the run's session) that splits and fills in one step. |
| G13 | Housekeeping undo is not stated for the new acts. Snooze, mute, pin now apply to every item kind; skip (`g`) and hand-off remove items from the queue. Only archive has the undo toast. The back stack and lens are lost on restart. | C7 (S13) | 2 | `round3.md` §4.1, §4.3; `round2.md` §2 | The archive toast pattern for every act that removes an item from the queue; `Ctrl+Z` undoes the last such act; persist the last stage and lens. |
| G14 | False all-clear and other edge states. With `profile filter: Work` on, an empty filtered queue shows "Nothing needs you." while Personal has items. Not covered: all sources down, a queue of one skipped item, more than 5 options or a long option in a 400 px card with no scroll, approve refused for permission, two Neil-itself items. Only the all-clear is drawn. | C12 | 2 | `round3.md` §9, §2.3; `09-all-clear.png` | All-clear text names the filter and the hidden count; add the six rows; draw not-sent, answered-elsewhere, stale source, long question. |
| G15 | Kind banner and Line emphasis. The banner that guards against a habit key on a PR is a 26 px low-contrast blue strip; the mode badge (`TRIAGE`) is the most saturated element of the Line though it changes least; the question is at the bottom-left of the tail and its card at the top-right. | C9 | 2 | `02-triage-pr.png`, `01-triage-ask.png` | Tint the whole pane head by item kind; make the mode word plain text; put the decision card directly under or beside the last tail lines, or repeat the question at the card only. |
| G16 | Scope. Nine phases; classic and Stage live together through phase 8; daily use only after phase 4; by-state layout brings back the five-column windowing that round 1 listed as direction C's cost. | C11 | 1 | `PLAN.md` "Order and size", "Risks" | Cut by-state and table layouts, Artifacts/Notices lenses and three panes from the first release; flip the default after Triage + Queue + Sessions lens + two panes. |
| G17 | Queue order is not explained. The weights (4/2/1) decide what the person sees first, but the item does not say why it is first, and a 3-day PR can jump ahead of a fresh ask without a cue. | C8, C3 | 1 | `round3.md` §4.3 | Show "waited 3d × 1" or a plain reason word in the pane head; let the Queue lens sort by plain age with `s`. |

## 4. What is good (and why it still does not score higher)

- The two-key answer with advance after delivery, and "the stage never
  changes by itself", are right. They earn S1–S3 and most of C2.
- One Line with shape + word marks is a real gain over four counters. It
  loses points only on disagreement between counts.
- The on-screen menu generated from the registry is the best single
  learnability step. It loses points on overloads, not on the idea.
- The safety list (§10) is the strongest section. It needs the `Enter` rule
  to be true everywhere before it can reach 75 %.

## 5. Path to 75+

Closing G2, G3, G4, G5, G6, G7 and G9 is design work only and is worth about
18 points (to about 69). G8, G10, G12 and G13 add about 8 (to about 77).
Passing 80 needs G1: the same screens and counts shown in the real renderer.

## Round 4

Rubric: `rubric.md`, unchanged. Scored afresh: `round3.md` as amended by
`round4.md` (round 4 wins), with the 20 Chrome mockups in `mockups/round4/`
and the 20 Blitz renders in `mockups/round4/blitz/`. Evaluator: independent
of the design rounds. The baseline section above is not changed.

Evidence class. The Blitz PNGs are real-renderer screenshots of static
HTML. I compared all 20 pairs: same size, 0.3–1.7 % of pixels differ (glyph
edges only). They count as real-renderer evidence for static rendering
(C6, C9, parts of C10 and C11). They are not evidence for frame time, a live
PTY, input, roles or the reducer. No criterion that needs behaviour passes
75 % on them.

Points are the level arithmetic of rubric §1 rule 4 with no extra rounding;
only the total is rounded.

**Total: 67 / 100 (66.9) — "sound; ship behind a switch" (band 60–74).**
Baseline: 51. Change: +16.

### R4.1 Scores

| # | Criterion | Points | Max | Level | Justification |
|---|-----------|--------|-----|-------|---------------|
| C1 | Core-job efficiency | 10.5 | 14 | 75 % | 16 within limit, 11 at target, none failed, S1–S7 all verified. S10 and S13 unverified; S2, S4, S12 above target. 100 % needs all 16 at target in the running app. |
| C2 | Error prevention and safety | 7.5 | 12 | 50 % + step | `Enter` is fixed and "Will send …" is drawn. Stops 75 %: menu keys `1` `2` `3` and `i` equal answer-path keys, so a missed `,` turns `,` `2` `Enter` into "send option 2", and §5.7 and registry test 3 say this cannot happen; the return to the shell after a short-pane send is guarded by 0.8 s only. |
| C3 | Glanceability and information scent | 5.6 | 9 | 50 % + step | T2 and T3 pass; kind and age on every queue reference; reason on the item. Counts do not agree everywhere: `05` shows `+72` where the rule gives `+73`; `11` lists a skipped item as "still in the queue", round 3 §4.3 says it is out; "99 rows" is 84 session rows. |
| C4 | Interruption handling in a terminal | 6.8 | 9 | 75 % | All five points defined and drawn; S5 = 4.5; one chord defers; yes/no answered over the pane with the grid unchanged. 100 % needs S4 at target (7.5 against 5) and a live PTY. |
| C5 | Consistency of the key model | 3.0 | 8 | 25 % + step | Applied as written: type (b) counts every key that differs bare and after the menu key, and there are 18. Three type (c) conflicts remain. None pairs a harmless act with a destructive one (the step). |
| C6 | Density and use of space | 5.0 | 8 | 50 % + step | 1024, 1440, 1920, 760, zoom 200 %, three panes and 2,000 sessions are drawn, in Blitz too. Stops 75 %: prose lines are 114–121 characters at 1440 and 1920 (limit 110; the spec says "about 105"). |
| C7 | Recovery and undo | 5.3 | 7 | 75 % | S7 = 2, S13 = 1; `Ctrl+Z` for every housekeeping act; Handled list drawn and kept over a restart. No cancel window; `Ctrl+Z` ends at the next act; nothing verified in the app. |
| C8 | Learnability and discoverability | 5.3 | 7 | 75 % | Chips drop whole with `all actions (+n)` at 1024, 760 and 200 %; rows are built from the real answer set; queue order is stated on the item. The move from the old layout is thin (aliases and one toast). 100 % needs users. |
| C9 | Visual hierarchy and clarity | 5.3 | 7 | 75 % | At 25 % size the decision card, the tinted kind head and the red strip lead. Blemishes: three blues (focus, review, kind head); question and `y`/`n` shown three times; a hole in the right column. Light theme drawn once, so not 100 %. |
| C10 | Accessibility | 5.3 | 7 | 75 % | I recomputed every pair in `tokens.cjs` plus 50 pairs it does not list: all text ≥ 4.9, all marks ≥ 3.9, in both themes. Six mark shapes. 11 px minimum. One open item of the list: roles are unverified in Blitz. |
| C11 | Feasibility, performance, scope | 4.4 | 7 | 50 % + step | Static Blitz render of all 20 screens with node counts (≤ 908) and one renderer difference found and designed around. No app frame time, no live terminal or peek prototype. PLAN.md is still nine phases and now contradicts round 4. |
| C12 | Empty, error and edge states | 3.1 | 5 | 50 % + step | 9–10 of the ten check states have text and a key; no false all-clear. Only 3 of the ten are drawn (queue empty, filter hides the queue, not sent as a strip row); 75 % needs 4. |
| | **Total** | **66.9** | **100** | | |

### R4.2 Change against the baseline

| # | Baseline | Round 4 | Delta | One line |
|---|----------|---------|-------|----------|
| C1 | 5 | 10.5 | +5.5 | Six failures to none: S4, S5, S7, S8, S12, S13 all have a path now. |
| C2 | 7 | 7.5 | +0.5 | `Enter` and the chips are fixed; a new slip path (menu digits) and a time-only guard at the shell keep it under 75 %. |
| C3 | 5 | 5.6 | +0.6 | Oldest age, kind tags and one total added; three small disagreements remain. |
| C4 | 4 | 6.8 | +2.8 | The strip is fully designed; answer-in-place exists. |
| C5 | 3 | 3.0 | 0 | The dangerous collisions are gone, but the count of bare-against-menu keys did not fall, and that count sets the level. |
| C6 | 4 | 5.0 | +1.0 | All sizes drawn; held back by one measurable clause (line length). |
| C7 | 3 | 5.3 | +2.3 | Way back after an answer, undo for all housekeeping, Handled list. |
| C8 | 5 | 5.3 | +0.3 | Labels never cut; order explained. The baseline was rounded up. |
| C9 | 5 | 5.3 | +0.3 | Banner, mode badge and card position fixed. The baseline was rounded up. |
| C10 | 3 | 5.3 | +2.3 | Tokens pass in both themes; shapes differ; sizes fixed; timing has a preference. |
| C11 | 4 | 4.4 | +0.4 | Static renderer evidence added; scope grew and the plan was not revised. |
| C12 | 3 | 3.1 | +0.1 | More states in text, false all-clear closed; too few of the ten are drawn. |

### R4.3 Scenario counts (my recount)

| # | Path | Mine | Designer | Target / limit | Result |
|---|------|------|----------|----------------|--------|
| S1 | `y` `Enter` | 2 | 2 | 2 / 3 | at target |
| S2 | (`y` `Enter`) × 3, two holds | 8 | 8 | 7 / 9 | within limit |
| S3 | `i`, 10 characters, `Enter` | 12 | 12 | 12 / 13 | at target |
| S4 | `Ctrl+Shift+Space` `p` `j` `j` `Shift+A` `y` `Esc` | 7.5 | 7.5 | 5 / 8 | within limit |
| S5 | `Ctrl+Shift+Enter` `y` `Enter`, one hold at the shell | 4.5 | 4.5 | 5 / 7 | at target |
| S6 | `Ctrl+P`, 4 characters, `Alt+Enter` | 6 | 6 | 6 / 8 | at target (rests on one table cell, §5.6) |
| S7 | `Esc` `i` | 2 | 2 | 2 / 5 | at target |
| S8 | `Shift+O`, then `t` when the pane is not on its terminal | 1–2 | 1 | 3 / 5 | at target |
| S9 | `Ctrl+K` | 1 | 1 | 1 / 2 | at target |
| S10 | `,` `s`, move, then `Space` `Shift+J` × 7 `a` `y`, or `a` × 8 | 12 at best | ≥ 12 | 8 / 12 | within limit, unverified |
| S11 | `,` `f` | 2 | 2 | 2 / 3 | at target |
| S12 | `Ctrl+P`, 4 characters, `Enter` | 6 | 6 | 4 / 7 | within limit |
| S13 | `Ctrl+Z` | 1 | 1 | 1 / 2 | within limit, unverified |
| S14 | click the option, click `Enter send` | 2 | 2 | 2 / 3 | at target |
| S15 | `y` `Enter`; facts are on screen in `17` | 2 | 2 | 4 / 6 | at target |
| S16 | `,` `s`; repository heads carry five counts in `12` | 2 | 2 | 2 / 4 | at target |

At target: 11 (S1, S3, S5, S6, S7, S8, S9, S11, S14, S15, S16). Within
limit: 16. Failed: 0. Unverified: S10, S13.

Notes on the two unverified rows:

- S10. The fixture gives no position. The cheapest plausible path is 12 and
  needs the eight rows to be visible and the selection to reach the first
  one with a click. In the lens as drawn (`12-lens-sessions.png`) every
  quiet row is folded and at most five old rows are next to each other, so
  the real cost is 13–15: one more key fails it.
- S13. A snooze advances the stage, and an advance starts the 0.8 s hold in
  which keys are dropped (UX.md; round 4 §3.3). Round 4 does not say that
  `Ctrl+Z` is exempt. If it is not, the count is 2.

Timed checks: T1 pass. T2 pass. T3 pass (a stuck item on the stage is not
drawn). T4 pass for stage items; not for the return to the shell after a
short-pane send, which rests on 0.8 s alone.

### R4.4 Ranked gaps

Ranked by points at stake, then by cost to close. "To 75 %" is design work;
the rest needs the app.

| Rank | Gap | Criterion | Points at stake | Evidence | What closes it |
|------|-----|-----------|-----------------|----------|----------------|
| H1 | Two key sets. 18 keys mean one thing bare and another after `,`: `p` `f` `e` `o` `i` `t` `w` `z` `1`–`3` `,` on a session, and `s` `l` `u` `c` `k` `r` `v` `h` `d` in a lens or on a PR. Three conflicts between sections: (1) §5.7 says `z` is the same bare and in the menu, but menu `z` is "later, nothing is snoozed" (§3.4) and bare `z` snoozes (`07`, `10`); (2) rule 5, §5.7 and registry test 3 say no menu key selects an answer, but `1` `2` `3` do and `i` opens the reply; (3) `[` `]` page the facts (§5.4) and page options above five (§4) on the same item. Also `Shift+K` is "keep" on a config change and "mark range" in a lens. | C5 | 3 to 75 %, 5 in all | `round4.md` §3.4, §4, §5.3, §5.4, §5.5, §5.7; `10-menu-arrival.png` | Give menu entries keys that have no bare meaning in any object scope, or the same key as the bare act; at most three left, each shown. Go to pane by `Tab` only. "Later" gets its own letter. Options page with other keys than `[` `]`. Then add the five registry tests. |
| H2 | Counts are not confirmed in the app, and five scenarios miss target: S2 8/7, S4 7.5/5, S12 6/4, S10 and S13 unverified. | C1 | 3.5 | R4.3 | A "stale" fold that `Space` marks whole (S10). State that `Ctrl+Z` is live in the hold (S13). A menu or strip key for "ready PRs" that lands on the lens with `Esc` back (S4). `,` `q` plus a row number (S12). Then replay all 16 in the running app. |
| H3 | An answer can leave by one slip. Intended `,` `2` `Enter` (go to pane 2, open the row): if `,` does not register, `2` selects option 2 and `Enter` sends it. After a short-pane send the pane closes by itself and the shell gets the keys after 0.8 s; a late habit `Enter` runs a half-typed command line (`07`, `08`). The strip renames itself when its item is handled elsewhere, and `Ctrl+Shift+Enter` then opens another item with live answer keys and no hold. Confirms for terminate and archive accept `y`, the most used answer key. | C2 | 1.5 to 75 %, 4.5 in all | `round4.md` §3.1, §3.3, §5.1 rule 5, §5.3; UX.md hold rules | Remove digits and `i` from the menu. Keep the short pane open with `sent` until a key that is not an answer key, as the default there. Start a hold on the chord when the strip's item changed in the last 0.8 s. Then run the fuzz test and show it in the app. |
| H4 | Line length. Recap and PR description lines are 114, 120 and 121 characters at 1440 and 1920; the rubric limit is 110. The fleet table head in `15` overlaps ("repository" over "need you") in Chrome and in Blitz. Not drawn: the short pane under 560, a lens at 1920, 760 or 200 %. `15` is close to 15 % empty. | C6 | 1 to 75 %, 3 in all | `01`, `03`, `15` PNGs; `stage.css` `.prose{max-width:760px}` | Cap prose at 700 px or by characters; fix the table head; draw the missing four. With that, the Blitz set already supplies the 100 % evidence. |
| H5 | Plan and proof. PLAN.md is nine phases with daily use after phase 4, and still names the kind banner, the double hold, `sent ✓`, `/` as the command field and `StagePrev`. Round 4 adds the short pane, Handled, `Shift+O` and a diff view. The Blitz numbers are one cold frame of static HTML. | C11 | 2.6 | `PLAN.md` phases 2, 3, 5, 6; `round4.md` §12, §14 items 6–8 | Rewrite the plan to three phases to daily use (Triage; Queue and Sessions lens; two panes with the strip). Measure frame time in the app for Triage, a 3-column lens with a live peek, and the short pane over a live terminal. |
| H6 | Small disagreements. `05-recovery-back.png` shows `+72`; total 74, nothing of the queue on stage, one shown, so `+73` (compare `08`: 75 and `+74`). `11` Handled: "skipped … still in the queue: position 31" against round 3 §4.3. `12` is called 99 rows and says itself "84 shown as rows". "asks" in the Line is "need you" in the Sessions lens and the fleet table. The Line in `14` hides asks and stuck, which §6 says are never dropped. A stuck item on the stage is not drawn. `× 4` is not explained on screen. | C3 | 1.1 to 75 %, 3.4 in all | PNGs `05`, `08`, `11`, `12`, `14`; `round4.md` §6 | Put `+n` in the `data.cjs` check; pick one word; decide whether a skipped item counts; draw a stuck item; write "ask, waited 19h" in words. |
| H7 | S4 costs 7.5 and nothing is proven with a live PTY. The short pane covers the top rows, which a full-screen program uses. `Ctrl+Shift+Enter` and `Ctrl+Shift+Z` are unchecked against the kitty keyboard protocol. | C4 | 2.2 | `round4.md` §3.3, §14 items 2, 9, 10 | See H2 for S4. Prototype the strip and the short pane over a live terminal in the app; test in one terminal program that uses the kitty protocol. |
| H8 | Three of the ten edge states are drawn. Text only: answered elsewhere, all sources down, more than five options, long question, the only item skipped, approve refused, two Neil items, terminal dead. A long question text has no rule (only long options have). | C12 | 0.6 to 75 %, 1.9 in all | `round4.md` §9; `13`, `14`, `09` PNGs | Draw four more through Blitz: sources down, eight options with a long one, approve refused, answered elsewhere. |
| H9 | Roles are unverified in Blitz; no screen-reader test; the light theme is drawn for one screen. Line kind tags are 18 px high and round 3 §4.6 makes each Line segment a click target. | C10 | 1.7 | `round4.md` §8.5, §14 items 5, 12 | Prove `role=alert` on the strip in the spike; state the hit height of Line segments; render all 20 pages light. |
| H10 | No cancel window before an answer leaves. `Ctrl+Z` works only until the next act; after that the way back is `,` `q`, move to Handled, `Enter`, the act's key. "Leave settings" has no stated way back. | C7 | 1.7 | `round4.md` §2, §9 G13 | An opt-in 2 s cancel window; `Ctrl+Z` steps back through the last few housekeeping acts; verify in the app. |
| H11 | The move from the classic layout is one toast and a set of aliases, several of which round 4 removes. `Shift+P` and `Ctrl+Shift+P` are the only way out of `14` and are not in the round 4 key tables. Panes 2 and 3 in `06` and `16` have no `,` chip though §4 says it is never dropped. | C8 | 1.7 | `round4.md` §5.2; `14`, `16` PNGs | A table old chord → new place; add the two chords to §5.2; then test S1, S6, S9 with three new users. |
| H12 | Three blues: focus and selection, the review mark, the kind head. The question and its keys are shown three times in Triage. | C9 | 1.7 | `03`, `06`, `01` PNGs | Give the kind head its own hue or a neutral ground with the boxed word; drop the "Nothing selected `y` or `n`" key caps when the action row shows them. |

### R4.5 Path to 75 and beyond

H1, H3, H4, H6 and H8 are design work only: about +7, to about 74. H5 (plan)
adds about 1. Past 80 needs the running app: scenario replay (H2), a live
PTY under the strip (H7), the fuzz and registry tests (H1, H3) and roles
(H9).

## Round 5

Rubric: `rubric.md`, unchanged. Scored afresh: `round3.md` as amended by
`round4.md` and `round5.md` (later wins), `PLAN.md` as rewritten, the 39
Chrome mockups in `mockups/round5/` and the 39 Blitz renders in
`mockups/round5/blitz/`. Evaluator: independent of the design rounds.
Earlier sections are not changed.

How I checked. I read the text of all 39 pages (chips, counts, cards) and
opened 16 PNGs. I compared all 39 Chrome / Blitz pairs by pixel: same size,
0.2–1.8 % of pixels differ. I recomputed the count sums of every page. I
checked the claims about the code against `gui/app.rs`, `termkeys.rs`,
`neil-vt/src/queries.rs`, `registry.rs` and `docs/UX.md`. The Blitz source
(§8.1) is not in this checkout; §8.1 stays a claim.

Evidence class, as in round 4: the Blitz PNGs are real-renderer evidence for
static rendering (C6, C9, C12, parts of C10 and C11). They are not evidence
for input, a live PTY, frame time or the reducer.

**Total: 75 / 100 (74.75).** Round 4: 67 (66.9). Change: +7.9. The number
sits on the line between two bands. I read it as the lower one ("sound; ship
behind a switch"): nothing ran in the app, and one way to send text by one
slip is open (J2).

### R5.1 Scores

| # | Criterion | Points | Max | Level | Delta | Justification |
|---|-----------|--------|-----|-------|-------|---------------|
| C1 | Core-job efficiency | 10.5 | 14 | 75 % | 0 | 16 within limit, 14 at target, none failed, none unverified. S2 (8/7) and S4 (7.5/5) miss target. 100 % needs all 16 at target, confirmed in the app. |
| C2 | Error prevention and safety | 7.5 | 12 | 50 % + step | 0 | The four round 4 holes are closed (menu digits, hold at the shell, strip rename, `y` confirm). Stops 75 %: a missed `,` or `i` followed by plain text still sends a reply or archives (J2); the lock leaves `i` `t` `f` `e` `a` `x` live; a confirm ignores other keys and takes the same key again. |
| C3 | Glanceability and information scent | 6.75 | 9 | 75 % | +1.1 | T2, T3 pass. All sums on all 39 pages agree (I recomputed them). Reason for the order is on the item. No step: the strip and the short-pane head drop the age when narrow (`23`); no test with users. |
| C4 | Interruption handling in a terminal | 6.75 | 9 | 75 % | 0 | All five points defined and drawn; S5 = 4.5; one chord defers; the two chords are well chosen against missed modifiers. 100 % needs S4 at target and a live PTY. |
| C5 | Consistency of the key model | 5.0 | 8 | 50 % + step | +2.0 | Type (b) fell from 18 to 0: checked against `10`. One key model. Stops 75 %: conflicts between sections remain (J3). |
| C6 | Density and use of space | 7.0 | 8 | 75 % + step | +2.0 | 760, 1024, 1440, 1600, 1920, 200 %, three panes and 2,000 sessions are drawn, in Blitz too; longest prose line is under 110. Not 100 %: the 620 px cap leaves the right 38 % of the recap card empty at 1440 and 1920; `37` is a third empty. |
| C7 | Recovery and undo | 6.1 | 7 | 75 % + step | +0.9 | S7 = 2, S13 = 1 and now specified; `Ctrl+Z` eight deep; settings draft kept; a cancel window exists (off by default, timer path not specified). Not verified in the app. |
| C8 | Learnability and discoverability | 5.25 | 7 | 75 % | 0 | The map shows every chord; chips drop whole; first-run card and old → new table are drawn (`39`). 100 % needs users. |
| C9 | Visual hierarchy and clarity | 5.25 | 7 | 75 % | 0 | Blue is focus only; the kind head works; the lock card is strong. No step: the "Ready to approve" card in `03` is cut by the action row; only two light Blitz pages are kept. |
| C10 | Accessibility | 5.25 | 7 | 75 % | 0 | Tokens recomputed with `tokens.cjs`: all pass. 11 px minimum, 24 px targets. One open item: roles are read from source, not tested; live regions do not exist in Blitz, so the strip is silent for a screen reader. |
| C11 | Feasibility, performance, scope | 4.4 | 7 | 50 % + step | 0 | The plan now reaches daily use after phase 3 and puts each safety test before its code. Still no frame time in the app and no live prototype. New: the `Alt` class does not arrive on macOS as the code is today (J4). |
| C12 | Empty, error and edge states | 5.0 | 5 | 100 % | +1.9 | All ten check states have text, a key and a Blitz render; none gives a false all-clear. Blemishes are in J12. |
| | **Total** | **74.75** | **100** | | **+7.9** | |

### R5.2 Scenario counts (my recount)

| # | Path | Mine | Designer | Target / limit | Result |
|---|------|------|----------|----------------|--------|
| S1 | `y` `Enter` | 2 | 2 | 2 / 3 | at target |
| S2 | (`y` `Enter`) × 3, two holds | 8 | 8 | 7 / 9 | within limit |
| S3 | `i`, 10 characters, `Enter` | 12 | 12 | 12 / 13 | at target |
| S4 | `Ctrl+Shift+Space` `Alt+R` `j` `j` `Shift+A` `Shift+A` `Esc` | 7.5 | 7.5 | 5 / 8 | within limit |
| S5 | `Ctrl+Shift+L` `y` `Enter` `Esc` | 4.5 | 4.5 | 5 / 7 | at target (short-pane case; see note) |
| S6 | `,`, 4 characters, `Alt+Enter` | 6 | 6 | 6 / 8 | at target |
| S7 | `Esc` `i` | 2 | 2 | 2 / 5 | at target |
| S8 | `Shift+O`; `t` first when the pane is not on its terminal | 1–2 | 1–2 | 3 / 5 | at target |
| S9 | `Ctrl+K` | 1 | 1 | 1 / 2 | at target |
| S10 | `Alt+S`, click the box of the stale fold (2), `a`, `a` | 5 (6 by range) | 5 | 8 / 12 | at target |
| S11 | `Alt+F` | 1 | 1 | 2 / 3 | at target |
| S12 | `Alt+Q`, click row 17 (2), `Enter` | 4 | 4 | 4 / 7 | at target |
| S13 | `Ctrl+Z`, live in the hold | 1 | 1 | 1 / 2 | at target |
| S14 | click the option, click `Enter send` | 2 | 2 | 2 / 3 | at target |
| S15 | `y` `Enter`; facts are on screen in `17` | 2 | 2 | 4 / 6 | at target |
| S16 | `Alt+S`; repository heads carry five counts | 1 | 1 | 2 / 4 | at target |

At target: 14. Within limit: 16. Failed: 0. Unverified: 0. All designer
counts hold.

Notes:

- S5. 4.5 holds when the short pane opens. When the cursor row is in the
  top rows (new shell, after `clear`) or a full-screen program runs, §3.2
  opens a full pane instead. What the stage does there after the send
  (advance, then `Esc` to the handled item, then `Esc` again?) is not
  written. That branch is 5.5 or more and unspecified.
- S10. 5 needs the eight sessions to be exactly one stale fold. `29` is
  drawn that way (8 in acme/api; the other folds hold 21 and 13). The range
  path (click, `Shift`+click, `a`, `a`) is 6 when the rows are unfolded.
  Keyboard only is 4 + moves, over the limit from row 1.
- S12. Row 17 is on page 1 of `11`. Keyboard only is 6.
- S4. The floor argument in §3.3 is sound. 5 is out of reach with R4 and
  the confirm.

Timed checks: T1 pass. T2 pass. T3 pass (stuck is drawn in `21`). T4 pass
for the stage, the short pane and the strip.

### R5.3 Ranked gaps

Ranked by points at stake, then by cost to close.

| Rank | Gap | Criterion | Points at stake | Evidence | What closes it |
|------|-----|-----------|-----------------|----------|----------------|
| J1 | Nothing ran in the app. S2 is 8 against 7; S4 is 7.5 against 5 and cannot reach 5. | C1 | 3.5 | R5.2; `round5.md` §3.3, §15.1 | Replay S1–S16 in the running app (PLAN 7.7 is too late: move it to the end of phase 3 for the scenarios that exist then). Decide the seventh terminal chord (S4 = 6.5). |
| J2 | Plain text after a missed `,` or `i` still acts. (1) The lock turns off `y` `n` digits `Enter` only; `24` draws `i` `t` `f` `a` live. "ship" → `s` locks, `i` opens the reply field, `p` `Enter` sends "p". (2) The design's own command names: "artifacts" → `a` opens the confirm, `r` `t` `i` `f` are ignored, the second `a` archives; "profile" and "run workflow" reach `f` and put text and `Enter` into the follow-up dialog; "notices" reaches `t` (§15.4 admits this one only). (3) S6 with a missed `,` and a session name that starts with `t`: the rest and `Alt+Enter` go to the terminal of a session that waits for an answer. (4) A confirm ignores every other key and takes the asking key again, with no least time: any stream with two `a` archives, two `x` terminates. `Shift+X` `Shift+X` (skip, discard) with a dropped `Shift` is `x` `x` = terminate on a run-locally session. (5) `a` `a` is taught on the stage; in a lens it archives two rows with no confirm. | C2 | 1.5 to 75 %, 4.5 in all | `round5.md` §2.1 R2, R3, §2.2, §15.4; `24`, `25`, `29` | The lock turns off every plain key of the item until `Esc`, not the answer keys only. A confirm closes on any key that is not its own key (cancel, not ignore). A text field or terminal that a plain key opened drops the keys of the same burst. Terminate gets a `Shift` key, as I7 says. Then the fuzz test with word lists, in the app. |
| J3 | Conflicts between sections. I7 and §1.2 say every outside act has a `Shift` key; terminate is plain `x`. §1.2 lists `Ctrl+F`; §1.4 has no row for it; `Ctrl+Z` is in a class "also in text fields" but has no † mark. R4 lists four ways into a terminal; `Shift+R` (local shell), `t` new shell (`36`) and `Alt+T` are not in it. `09` "put off" shows `Ctrl+Shift+L open the oldest here`; §1.4 says "the item that the strip names". `PgDn` is evidence page, full pane and lens page. The chip `open here` can open a full pane (§3.2). `round5.md` names phases 1b, 1c, 1d and tasks 1b.3, 1b.6, 1c.2; `PLAN.md` has none of them. | C5 | 1 to 75 %, 3 in all | `round5.md` §1.2, §1.4, §2.1, §3.2, §13, §14; `PLAN.md`; `09`, `36` | One pass over the tables; generate §1.4 from the chip list; fix the phase names. Then the registry tests. |
| J4 | `Alt` chords are not feasible as claimed. `gui/app.rs:2342` builds the chord from the logical key. On macOS Option+S is "ß", so `alt+s` never matches; Option+I, E, U, N are dead keys and are dropped (`_ => return`). `UX.md` says key delivery on macOS and Windows was not checked. §1.3 says the shell-tab chords "already work there". The fallback `Ctrl+Alt`+letter is AltGr on Windows: on a German layout AltGr+Q is `@`. The † mark (lens chords also in text fields) takes typed characters away on those layouts. i3 and sway with `Mod1` take most of the letters. Also: no frame time in the app; PRs join the queue in phase 5, but the Line counts them from task 2.1 and `counts_agree` lands in 1.7. | C11 | 2.6 | `gui/app.rs:2342`; `docs/UX.md` "Key delivery"; `round5.md` §1.3, §15.5; `PLAN.md` 2.1, 2.2, 5.1 | Match `Alt` chords on the physical key, test on macOS, Windows with AltGr and one tiling WM before phase 3; choose a fallback that is not AltGr. Drop † for `Alt` chords. Run probes 2.12, 3.12, 4.10. State what the Line counts in phases 2–4. |
| J5 | Age is dropped from the strip and the short-pane head when narrow (`23`). `+12 other` hides the kinds at compact. "1 asks" in `35`. No test with users. | C3 | 2.25 | `23`, `27`, `35`; round 4 §3.1 drop order | Drop the repository before the age; write "1 ask". A 5-second test. |
| J6 | S4 above target; no live PTY; the full-pane branch of `Ctrl+Shift+L` has no stated end (R5.2, S5). | C4 | 2.25 | `round5.md` §3.2, §3.3 | Write the branch: after a send in the full pane nothing moves and `Esc` returns to the terminal. Probe 4.10. |
| J7 | The "Ready to approve" card in `03` runs under the action row (no lower boundary, last line at the edge), in Chrome and in Blitz. `37` is a third empty. Light theme in Blitz: two pages kept. | C9 | 1.75 | `03`, `37`; `blitz-light/` | Let the discussion block yield to the card; keep the light renders of `03`, `06`, `24`, `25`. |
| J8 | No users yet. `g next` is shown on the only item (`35`), where it does nothing. `Alt+R` and `Alt+A` are weak names for pull requests and workflows. | C8 | 1.75 | `35`, `10` | Test S1, S6, S9 with three new users. |
| J9 | Roles are not tested in the renderer; no live region; a screen reader cannot press a chip; no node has bounds. | C10 | 1.75 | `round5.md` §8.1, §15.6 | Move test 7.4 to phase 2 for the Line and the card. One session with a real reader. |
| J10 | The prose cap leaves the recap card 38 % empty at 1440 and 1920; the short pane under 560 px hides `i` and `PgDn` behind `(+3)`. By-state, Workflows and Feed layouts are not redrawn. | C6 | 1.0 | `01`, `15`, `23` | Put the facts or the changed files beside the recap when the column is over 900 px. |
| J11 | The cancel window is off by default and its timer path is not specified. Nothing verified in the app. | C7 | 0.9 | `round5.md` §7, §15.11 | Specify cancel when the app loses focus or the item changes; test in the app. |
| J12 | Blemishes in full-mark states: the question in `31` is cut on the card that asks for the decision; `37` is sparse. | C12 | 0 | `31`, `37` | Show the whole question when an option is selected. |

### R5.4 Path from here

J2, J3, J5, J6 (text), J7 and J10 are design work: about +5, to about 80.
J4 needs a change of approach for `Alt` before phase 3, or the lenses fall
back to the menu on two of three platforms. Past 85 needs the running app:
scenario replay (J1), the fuzz tests (J2), a live PTY (J6) and roles (J9).

## Round 6

Rubric: `rubric.md` with the §5 addendum (F2, S17–S25, T5–T8), scored here
for the first time; not changed. Scored afresh: `round3.md` as amended by
`round4.md`, `round5.md`, `round6.md` (later wins), `no-terminal.md` as
folded in by round 6, `PLAN.md`, the 56 Chrome pages in `mockups/round6/`
and the 56 Blitz renders in `blitz/`. Evaluator: independent of the design
rounds. Earlier sections are not changed.

How I checked. I read the chips and counts of all 56 pages from the HTML
and opened 12 PNGs (`01` `03` `10` `40` `42` `44` `45` `46` `50` `53` `55`
`56`; nine of them the Blitz render). All 56 Chrome / Blitz pairs: same
size, 0.4–2.5 % of pixels differ. I recomputed every count sum of pages
`40`–`56` (all give 2,000) and ran `tokens.cjs` (all pass). I traced the
typed-word table of §1.4 and my own words through every scope. I read
`gui/app.rs:2341–2400, 2607`, `keymap.rs:40–70`, `termkeys.rs:109–114`, and,
after `cargo fetch`, `winit-appkit-0.31.0-beta.4/src/view.rs` and
`event.rs`, `winit-win32-0.31.0-beta.4/src/keyboard_layout.rs` and
`event_loop.rs`, `blitz-shell-0.3.0-beta.6/src/lib.rs`. Nothing ran on
macOS or Windows.

Evidence class, as before: Blitz PNGs are real-renderer evidence for static
rendering only. Not for input, a live PTY, frame time or the reducer.

**Total: 72 / 100 (71.9).** Round 5: 75 (74.75). Change: −2.9. Band:
"sound; ship behind a switch".

The design is better than round 5 in substance: the hole J2 (text that
sends or destroys) is closed, and the cloud design passes T5, T7 and T8 with
no dead key. The total falls for three reasons, all cheap to remove: one
sentence (K5) contradicts the paths of S4, S6 and S22; the new check T6
fails on two block heads; and the new commit chord opens a slip in terminal
focus. With G1, G2 and G3 closed on paper the total is about 78.

### R6.1 Scores

| # | Criterion | Points | Max | Level | Delta | Justification |
|---|-----------|--------|-----|-------|-------|---------------|
| C1 | Core-job efficiency | 8.75 | 14 | 50 % + step | −1.75 | 24 of 25 within limit, 19 at target. S4, S6, S22 use an `Alt` chord inside the find field; K5 says `Alt` chords are not live in Neil's text fields. Scored as the worse meaning (rubric §1.1): S4 = 8.5, failed; S6 and S22 = 7. 75 % needs none failed and none unverified among S1–S7. |
| C2 | Error prevention and safety | 7.5 | 12 | 50 % + step | 0 | J2 is closed: no word I tried sends, approves, archives, terminates or reaches a PTY. The level does not move, for new reasons: `Ctrl+Enter` in terminal focus is `Enter` to the PTY (G3); I7 and registry test 4 say every outside act has a `Shift` key, but `i` `f` `b` `Ctrl+K` send from a field; T2 and T5 disagree on what the key that closes a confirm does; dialogs opened by chord or by name have no stated commit key. |
| C3 | Glanceability and information scent | 5.6 | 9 | 50 % + step | −1.1 | T2, T3, T5 pass; all sums agree. T6 fails by its own words: the blocks Changed and Commits on `40` `42` `47` `49` are polled from GitHub and carry no source age; ages are "static text, redrawn on a check", so no rule makes them tick. `53` writes `+12 other` where §6.1 and `18` write the kinds. |
| C4 | Interruption handling in a terminal | 6.75 | 9 | 75 % | 0 | Five points defined; the visit rule closes J6; a cloud arrival is drawn (`50`). S5 = 4.5, S23 = 3.5. 100 % needs S4 at target and a live PTY. |
| C5 | Consistency of the key model | 5.0 | 8 | 50 % + step | 0 | Type (b) 0; type (e) 0 on watched objects (I checked every cap on `40`–`56`). Six exceptions: (a) `Enter`, `Shift+X`, `Shift+R`; (c) K5 against §8.5 / §8.6, T2 against T5 and §1.4, I7 against the field keys. One act (open the page) has three keys on one card: `Enter`, `o`, `Alt+Enter`. |
| C6 | Density and use of space | 7.0 | 8 | 75 % + step | 0 | F and F2 at 760, 1024, 1440, 1920, three panes, 2,000 sessions, in Blitz. `01` and `03` are repaired. Not 100 %: no cloud page at zoom 200 %; "Its last message" leaves a third of its card empty at 1440. |
| C7 | Recovery and undo | 6.1 | 7 | 75 % + step | 0 | S7 = 2, S13 = 1, S20 = 1. Hand-off is on the `Ctrl+Z` stack. Not run in the app. |
| C8 | Learnability and discoverability | 5.25 | 7 | 75 % | 0 | Chips, map, lock card and `39` hold. T3 (an answer key must be a first key) can be learned only from the lock card. No users. |
| C9 | Visual hierarchy and clarity | 5.25 | 7 | 75 % | 0 | The away card sits at the decision's place with its boundary; `03` is fixed. `42` shows "last event 38s ago" three times. Light Blitz: `03` and `40` only. |
| C10 | Accessibility | 5.25 | 7 | 75 % | 0 | Tokens pass in both themes (recomputed). Roles are still read from source, not tested. |
| C11 | Feasibility, performance, scope | 4.4 | 7 | 50 % + step | 0 | The chord scheme is now sound in outline and I could confirm its base in the winit source (R6.4). Three claims in it are wrong (G5). Still no frame time, no live PTY, no prototype with input. |
| C12 | Empty, error and edge states | 5.0 | 5 | 100 % | 0 | All fourteen states have text, a key and a Blitz render; `46` gives no false all-clear. |
| | **Total** | **71.9** | **100** | | **−2.9** | |

### R6.2 Scenario counts (my recount)

| # | Path | Mine | Designer | Target / limit | Result |
|---|------|------|----------|----------------|--------|
| S1 | `y` `Enter` | 2 | 2 | 2 / 3 | at target |
| S2 | (`y` `Enter`) × 3, two holds | 8 | 8 | 7 / 9 | within limit |
| S3 | `i`, 10 characters, `Ctrl+Enter` | 12 | 12 | 12 / 13 | at target |
| S4 | by K5: `Ctrl+Shift+T` `Alt+R` `j` `j` `Shift+A` `Ctrl+Enter` `Esc` `Alt+Enter` (by §8.6: 7.5) | 8.5 | 7.5 | 5 / 8 | **failed** (conflict) |
| S5 | `Ctrl+Shift+L` `y` `Enter` `Esc` | 4.5 | 4.5 | 5 / 7 | at target |
| S6 | by K5: `,`, 4 characters, `Enter`, `Alt+Enter` (by §8.5: 6) | 7 | 6 | 6 / 8 | within limit (conflict) |
| S7 | `Esc` `i` | 2 | 2 | 2 / 5 | at target |
| S8 | `Shift+O` | 1–2 | 1–2 | 3 / 5 | at target |
| S9 | `Ctrl+K` | 1 | 1 | 1 / 2 | at target |
| S10 | `Alt+S`, click the fold's box (2), `a`, `Ctrl+Enter` | 5 | 5 | 8 / 12 | at target |
| S11 | `Alt+F` | 1 | 1 | 2 / 3 | at target |
| S12 | `Alt+G`, click row 17 (2), `Enter` | 4 | 4 | 4 / 7 | at target |
| S13 | `Ctrl+Z` | 1 | 1 | 1 / 2 | at target |
| S14 | click the option, click `Enter send` | 2 | 2 | 2 / 3 | at target |
| S15 | `y` `Enter` | 2 | 2 | 4 / 6 | at target |
| S16 | `Alt+S` | 1 | 1 | 2 / 4 | at target |
| S17 | `Enter` on the away card; `45` shows `[opened]`, the notice, the next item | 1 | 1 | 1 / 2 | at target |
| S18 | `Enter`, hold, `Enter`, hold, `y`, `Enter` | 6 | 6 | 5 / 7 | within limit |
| S19 | nothing: "Set aside" on `45` names the ask and "still waits · checked 12s ago" | 0 | 0 | 0 / 2 | at target |
| S20 | `Ctrl+Z` | 1 | 1 | 1 / 2 | at target |
| S21 | nothing: `42` shows state, "last event 38s ago", checks by name, with `cloud 12s` and `github 41s` | 0 | 0 | 0 / 1 | at target |
| S22 | by K5: `,`, 4 characters, `Enter`, `Alt+Enter` (by §8.5: 6) | 7 | 6 | 6 / 8 | within limit (conflict) |
| S23 | `Ctrl+Shift+L` `Enter` `Esc` | 3.5 | 3.5 | 3 / 5 | within limit |
| S24 | `Down` `Down` `y` `Enter` | 4 | 4 | 4 / 6 | at target |
| S25 | click (2), `Shift`+click (1), `a`, `Ctrl+Enter`; `55` says "They keep running on claude.ai." | 5 | 5 | 8 / 12 | at target |

At target: 19. Within limit: 24. Failed: 1. Dead keys on watched objects:
none. With K5 corrected (G1): 21 at target, 25 within limit, none failed,
as the designer counts.

Timed checks: T1–T4 pass (T4 now also by T3 and the lock). T5 pass (boxed
`CLOUD`, card head `ANSWER ON CLAUDE.AI`). T6 fail on one clause (G2). T7
pass: no `t`, tail, answer key or "terminal" on any watched object. T8 pass
(`46`).

### R6.3 Ranked gaps

| Rank | Gap | Criterion | Points at stake | Evidence | What closes it |
|------|-----|-----------|-----------------|----------|----------------|
| G1 | K5 says `Alt` chords are not live in Neil's text fields and drops round 5's †. The menu is the find field: §8.6 and `10` ("These keys work with the panel closed too") say `Alt+G S R O F L D` act there, §8.5 gives the find field `Alt+Enter`. S4, S6, S22 run through it. | C1 (also C5, C8) | 1.75 to 75 %; 5.25 with the app replay | `round6.md` §2.2 K5, §8.1, §8.5, §8.6, §10; `10` | One sentence: the find field is the exception; there the chord is taken before the character (the event carries the physical key, R6.4), and Option does not type in it on macOS. Mark those rows †. |
| G2 | T6. Changed and Commits have no source age. "Static text, redrawn on a check" gives an age that is right for one frame. `53`: `+12 other`. | C3 | 1.1 to 75 % | `40` `42` `47` `49`; `round6.md` §4.5; `53` against `18` | `github 41s ago` on the two heads. One rule: ages are redrawn every 10 s under one minute and every minute after, on a timer, not per frame. Redraw `53`. |
| G3 | `Ctrl+Enter` is now the commit for every confirm and every field, and in terminal focus it is `\r` to the PTY. A person who is still in terminal focus (a missed `Ctrl+Shift+Space` or `Ctrl+Shift+L`) and runs `a` `Ctrl+Enter`, `Shift+A` `Ctrl+Enter` or `i` text `Ctrl+Enter` submits that text to the shell or the agent of the wrong session. Round 5's `Shift+A` `Shift+A` did not submit. §7 names this danger for a seventh chord only. | C2 | 1.5 to 75 %; 4.5 in all | `termkeys.rs:114`; `round6.md` §1.2 T1, §7 | Terminal focus takes `Ctrl+Enter` as a seventh reserved chord: it sends nothing and the strip says "You are in a terminal". Then fix the two text conflicts: I7 and test 4 ("a `Shift` key or a field with `Ctrl+Enter`"); T2 against T5 (does the closing key also lock?). State the commit key of new session…, resume session…, run workflow…, edit config with Claude…. |
| G4 | Nothing ran in the app. S2 8/7, S4 7.5/5, S18 6/5, S23 3.5/3 are above target by design. | C1 | 3.5 (after G1) | `round6.md` §7, §10, §13 | PLAN 3.13. S18 and S23 cannot reach target with the hold and the visit; say so in the rubric owner's next revision or accept. |
| G5 | Three chord claims are wrong. (1) K8 says `Alt+1`–`5` are read by physical key under K1 / K2. On AZERTY on Windows and Linux the unshifted digit row gives `&` `é` `"` `'` `(`; four of them are ASCII, so K3 applies and `alt+&` matches nothing. (2) K1 reads every Option press on macOS by position. On a German or French Mac `[` and `]` are Option+5 / 6: the safe keys `[` `]` cannot be typed and become `alt+5` `alt+6`. (3) K7 `super` on GNOME: Super+`L` locks the screen; `D` `S` `V` `H` and the digits are the shell's. | C11 | 2.6 with the probe | `round6.md` §2.2; `keymap.rs:57`; R6.4 | Digits: always by physical key. K1: only when the chord built from the physical key is bound; otherwise use the character. K7: offer `super` with the list of letters GNOME takes, or only for sway / i3. Then run PLAN 2.0. |
| G6 | The lock fires on a correct, frequent sequence: snooze, then answer the next item. A safety signal that shows many times a day is dismissed by reflex. Also `p` then `y` on the same item. | C2, C8 | part of G3's 4.5 | `round6.md` §1.5, §9; `56` | Recommendation (a) below. |
| G7 | A typed `Enter` on an away card opens the browser and sets the ask aside for 10 minutes (out of the total). On F2 three of four asks are away cards: `⏎`, `p⏎`, `zoom⏎` do it. `Shift+R` on a run-locally request starts a shell and pastes with no confirm; the fuzz allow-list of §1.4 (`set_note` `pin` `mute` `snooze` `open_url`) does not hold it, nor `k` keep, `u`, `c`, `r` check now, `Shift+P`. | C2 | 0 alone | `round6.md` §1.4, §4.3, §8.3 | `Enter` on an away card obeys T3: not directly after a text key. Complete the allow-list, or the test fails on day one. |
| G8 | One act, three keys on the away card (`Enter`, `o`, `Alt+Enter`); §8.3 lists neither `o` nor `Alt+Enter` for a cloud ask. `24` draws `i reply` inside the lock card; `24` and `56` draw the full action row while every text key is off. `44` labels `z` "later", the rows say "snooze". | C5 | 1.0 to 75 % (with G1, G3) | `round6.md` §4.3, §8.3; `24` `44` `56` | `Enter` and `Alt+Enter` on the card; `o` in `.` only. In a locked pane draw `Esc` and the chords only. |
| G9 | No cloud page at zoom 200 %; light Blitz renders for `03` and `40` only; `42` repeats one age three times. | C6, C9 | 1.0 + 1.75 | `mockups/round6/`, `blitz-light/` | Draw `40` and `42` at 200 %; keep light renders of `24` `25` `45` `46`; the strip of a watch pane drops what the state block says. |
| G10 | Roles untested; no live region; no users. | C10, C8 | 1.75 + 1.75 | `round6.md` §13.7 | As round 5 J8, J9. |

### R6.4 Safety and feasibility findings

Typed text (the J2 hunt). I typed, on paper, into each scope: `ship`,
`artifacts`, `profile`, `notices`, `yes please`, `ok`, `no`, `my`, `toy`,
`zoom`, `keep`, `summary`, `pump up`, `test`, `Approve`, `Exit`, `Run`,
`Please`, `21`, and lines after an empty `Enter`. Result: nothing is sent,
approved, archived or terminated, and no key reaches a PTY. The only
sending stream is a one-character line `y`, `n` or a digit on a hosted ask,
which is S1. What typed text can still do: pin, mute, snooze, a note, a
browser page, a hand-off (G7), a pasted shell (G7), a profile dialog.
`pump up a camp` in a lens with marks is more than eight housekeeping acts:
the `Ctrl+Z` stack does not hold them all.

Chord delivery, read from the winit source (the design could not):

| Claim | Finding | Where |
|-------|---------|-------|
| K1: Option+letter can be matched by position on macOS | Holds. `keyDown:` queues `KeyboardInput` with the physical key for Option+letter. The logical key is the composed character (`©`), so today's code never matches. | `winit-appkit/src/view.rs:458–512`, `event.rs:108–125` |
| K8: avoid dead keys | Needed, and right. When IME is on (blitz-shell turns it on for a focused text input), a dead key puts the view in preedit and no `KeyboardInput` is queued at all. | `view.rs:481–506`; `blitz-shell/src/lib.rs:126` |
| K4: AltGr never matches | Holds. On a layout with AltGr, right Alt clears `CONTROL` and `ALT` from the modifier state. Consequence not in the design: on those layouts only the left Alt makes a chord. | `winit-win32/src/keyboard_layout.rs:275–281` |
| `Alt`+letter on Windows without a menu | No system beep: `WM_MENUCHAR` returns `MNC_CLOSE`. | `winit-win32/src/event_loop.rs:1632` |
| Not considered | winit has `OptionAsAlt` for macOS windows. It is a second way to K1 and worth one line in the probe. | `view.rs:474` |
| `Ctrl+Enter` in a terminal | `\r`, the same as `Enter` (G3). `Alt+Enter` is `ESC \r`. | `termkeys.rs:109–114, 310` |

### R6.5 The two open choices

(a) Extra `Esc` before an answer after snooze, or a non-text snooze key:
**a non-text key.** `Shift+Down` snooze, next to `Down` next (one family:
"later"). It cannot occur in typed text, so T3 loses nothing; S-type cost
falls from `z` `Esc` `y` `Enter` to `Shift+Down` `y` `Enter`; and the lock
card keeps its meaning because it stops firing on correct use. Keep `z` in
lenses, where no answer key exists. Do not make `z` a safe key: `zy⏎` would
send. `t` and `w` before an answer need no change: there `Esc` closes the
view, which is what a person does anyway.

(b) `Enter` or `Alt+Enter` only for the cloud hand-off: **keep `Enter` on
the away card**, with `Alt+Enter` as the chord that works everywhere, and
drop `o` from the card. The counts are equal (S17 1, S18 6, S23 3.5). The
difference is the miss. On F2 the queue mixes 30 away cards and 10 hosted
asks. A habit `Enter` that lands on a hosted ask does nothing (no
selection). A habit `Alt+Enter` that lands on a hosted ask gives the
keyboard to the terminal of a session that waits for an answer, guarded by
the 0.8 s hold alone, and the next keys go to its PTY. Condition: `Enter`
on an away card must obey T3 (G7), so a typed line cannot hand off.

### R6.6 Path from here

G1, G2, G3 (text), G7 and G8 are one pass over the document and four
pages: about +6, to about 78. G5 needs the probe of PLAN 2.0. Past 85 needs
the running app: the replay (G4), the fuzz test with the completed
allow-list, a live PTY, roles.

## Round 7

Rubric: `rubric.md` with the §5 addendum; not changed. Scored afresh:
`round3.md` as amended by `round4.md` … `round7.md` (later wins),
`no-terminal.md` as folded in, `PLAN.md`, the 49 pages of
`mockups/round7/` and the 12 unchanged pages of `mockups/round6/`.
Evaluator: independent of the design rounds. Earlier sections are not
changed.

How I checked. I listed every key cap of all 61 pages from the HTML and
opened 10 Blitz PNGs (`09` `24` `42` `44` `56` `57` `58` `59` `60` `61`).
I re-added the counts of `counts-cloud.md` (all give 2,000). I traced my
own typed streams through every scope, including two-line streams,
`Shift` words, non-Latin layouts and a stream that crosses a focus change.
I read `gui/app.rs:2251–2402, 2576–2607`, `keymap.rs:11–119`,
`termkeys.rs:18–141`, and, after `cargo fetch`,
`blitz-shell-0.3.0-beta.6/src/window.rs:695–740`,
`winit-win32-0.31.0-beta.4/src/event_loop.rs:1922–1937`,
`winit-appkit` `view.rs`, `winit-common` `xkb/state.rs`,
`dioxus-native` `dioxus_application.rs:259–261`. Nothing ran on macOS or
Windows; nothing ran in the app.

Evidence class, as before: Blitz PNGs are real-renderer evidence for
static rendering only.

**Total: 73 / 100 (73.35).** Round 6: 72 (71.9). Change: +1.45. Band:
"sound; ship behind a switch".

The specification is clearly better: G1, G3, G6, G7 and G8 are closed in
the text, and I found no destroy-by-typing path. The total moves little
because the pages do not follow the text in four places (R7.3 H1–H4), and
two of them hit rules that the rubric scores hard: a dead chip on the
object of S18 and S24, and a block of polled data without its source age.
All four are drawing fixes: with them the total is about 77.

### R7.1 Scores

| # | Criterion | Points | Max | Level | Delta | Justification |
|---|-----------|--------|-----|-------|-------|---------------|
| C1 | Core-job efficiency | 8.75 | 14 | 50 % + step | 0 | 23 of 25 within limit, 19 at target, 2 failed. The K5 conflict is gone: S4 = 7.5, S6 = 6, S22 = 6. But `45` `54` `56` draw `Shift+O PR beside` on the hosted ask whose Facts say "PR none yet". Rubric §5: a drawn key that does nothing on the object in that state fails the scenario. That object is the end of S18 and S24. 75 % needs none failed. |
| C2 | Error prevention and safety | 9.0 | 12 | 75 % | +1.5 | Every clause of 75 % holds now: I7 has one wording, T2 / T5 agree, dialogs have a commit key, `Shift+S` asks, `Ctrl+Enter` is held back in terminal focus (possible: `termkeys.rs:114` sends `\r`, and no kitty / CSI u mode exists). No step up: the new focus-gain clause of T3 (H5), key repeat on `Shift`+arrow and on the away card's `Enter` is not specified, K2 maps a bare non-ASCII letter to an answer key (H8). |
| C3 | Glanceability and information scent | 5.6 | 9 | 50 % + step | 0 | T2, T3, T5 pass; sums agree; Changed and Commits have their age; the age rule is sound (§2.2). T6 still fails on one block: Facts on `42` `51` reads `cloud 12s ago` and holds PR and Diff, which are GitHub data; §2.1 says "the sources of the rows shown". `57` writes `+12 other` at 720 px (§6.1: kinds above 700 px), the defect of round 6 `53` on a new page. `58` has no Line. |
| C4 | Interruption handling in a terminal | 6.75 | 9 | 75 % | 0 | Unchanged in substance. The held-back `Ctrl+Enter` and its strip row (`09`) are good. S5 = 4.5, S23 = 3.5. 100 % needs S4 at target and a live PTY. |
| C5 | Consistency of the key model | 5.0 | 8 | 50 % + step | 0 | Type (b) 0, type (c) 0 (was 3). Six exceptions remain: (a) `Enter`; `Shift+X`; `Down` = `j` in a lens but `Shift+Down` snoozes while `Shift+J` extends marks. (d) `24` draws `/` `]` `Shift+O` `Down` hints in a locked pane, against §5.4; `09` draws `End live` in terminal focus, against N1 and registry test 7. (e) `Shift+O PR beside` with no PR. 75 % needs at most 3 and no (d). |
| C6 | Density and use of space | 7.0 | 8 | 75 % + step | 0 | Cloud pages at 200 % exist (`57` `58`); two columns remove the empty card. Not 100 %: `57` and `58` carry the two Line defects above; at 200 % the Activity block shows 1 of 16 rows. |
| C7 | Recovery and undo | 6.1 | 7 | 75 % + step | 0 | S7 = 2, S13 = 1, S20 = 1. Snooze by marks is one key now; whether it is one entry on the eight-deep stack is not said. Not run. |
| C8 | Learnability and discoverability | 5.25 | 7 | 75 % | 0 | First-run card now states T3 and the arrow family. `Shift+Down` against "extend the selection" is accepted by the design, not solved. No users. |
| C9 | Visual hierarchy and clarity | 5.25 | 7 | 75 % | 0 | `42` shows each fact once; `59` and `60` read well at 25 %. Light Blitz: `20` only in this round. |
| C10 | Accessibility | 5.25 | 7 | 75 % | 0 | Tokens unchanged. Roles untested, no live region (the age timer makes that question larger, not smaller). |
| C11 | Feasibility, performance, scope | 4.4 | 7 | 50 % + step | 0 | G5 is corrected on paper. New finding H6: blitz-shell acts on `Alt+D`, `Alt+H`, `Alt+T` by physical key before the app can stop it. Still no prototype with input, no frame time, no live PTY. |
| C12 | Empty, error and edge states | 5.0 | 5 | 100 % | 0 | All fourteen states drawn in Blitz; `46` gives no false all-clear. |
| | **Total** | **73.35** | **100** | | **+1.45** | |

### R7.2 Scenario counts (my recount)

| # | Path | Mine | Designer | Target / limit | Result |
|---|------|------|----------|----------------|--------|
| S1 | `y` `Enter` | 2 | 2 | 2 / 3 | at target |
| S2 | (`y` `Enter`) × 3, two holds | 8 | 8 | 7 / 9 | within limit |
| S3 | `i`, 10 characters, `Ctrl+Enter` | 12 | 12 | 12 / 13 | at target |
| S4 | `Ctrl+Shift+Space` `Alt+R` `j` `j` `Shift+A` `Ctrl+Enter` `Esc` | 7.5 | 7.5 | 5 / 8 | within limit |
| S5 | `Ctrl+Shift+L` `y` `Enter` `Esc` | 4.5 | 4.5 | 5 / 7 | at target |
| S6 | `,`, 4 characters, `Alt+Enter` | 6 | 6 | 6 / 8 | at target |
| S7 | `Esc` `i` | 2 | 2 | 2 / 5 | at target |
| S8 | `Shift+O` | 1–2 | 1–2 | 3 / 5 | at target |
| S9 | `Ctrl+K` | 1 | 1 | 1 / 2 | at target |
| S10 | `Alt+S`, click the fold's box (2), `a`, `Ctrl+Enter` | 5 | 5 | 8 / 12 | at target |
| S11 | `Alt+F` | 1 | 1 | 2 / 3 | at target |
| S12 | `Alt+G`, click row 17 (2), `Enter` | 4 | 4 | 4 / 7 | at target |
| S13 | `Ctrl+Z` | 1 | 1 | 1 / 2 | at target |
| S14 | click the option, click `Enter send` | 2 | 2 | 2 / 3 | at target |
| S15 | `y` `Enter` | 2 | 2 | 4 / 6 | at target |
| S16 | `Alt+S` | 1 | 1 | 2 / 4 | at target |
| S17 | `Enter` on the away card | 1 | 1 | 1 / 2 | at target |
| S18 | `Enter`, hold, `Enter`, hold, `y`, `Enter` | 6 | 6 | 5 / 7 | **failed** (dead chip `Shift+O` on the hosted ask, `45`) |
| S19 | nothing: "Set aside" row | 0 | 0 | 0 / 2 | at target |
| S20 | `Ctrl+Z` | 1 | 1 | 1 / 2 | at target |
| S21 | nothing: `42` state block, Checks, strip with both ages | 0 | 0 | 0 / 1 | at target |
| S22 | `,`, 4 characters, `Alt+Enter` | 6 | 6 | 6 / 8 | at target |
| S23 | `Ctrl+Shift+L` `Enter` `Esc` | 3.5 | 3.5 | 3 / 5 | within limit |
| S24 | `Down` `Down` `y` `Enter` | 4 | 4 | 4 / 6 | **failed** (same chip, same object, `54`) |
| S25 | click (2), `Shift`+click (1), `a`, `Ctrl+Enter` | 5 | 5 | 8 / 12 | at target |

At target: 19. Within limit: 23. Failed: 2. Unverified: 0. With the chip
removed: 21 at target, 25 within limit, as the designer counts.

Timed checks: T1–T4 pass. T5 pass. T6 fail on one block (Facts of the
watch pane). T7 pass: no `t`, `o`, tail, answer key or "terminal" on any
watched object on `40`–`61`; `Shift+D` and `Enter` on `59` are dimmed
under the lock. T8 pass (`46`).

### R7.3 Ranked gaps

| Rank | Gap | Criterion | Points at stake | Evidence | What closes it |
|------|-----|-----------|-----------------|----------|----------------|
| H1 | `Shift+O PR beside` is drawn on a session with no pull request. | C1, C5 | 1.75 to 75 %; 5.25 with the app replay | `45` `54` `56`: Facts "PR none yet"; round 6 §5 row 10, registry test 9 | The chip list takes `Shift+O` only when a related object exists. Add the build check. |
| H2 | T6: Facts in the watch pane names one source and shows data of two. `57`: `+12 other`. `58`: no Line. | C3, C6 | 1.15 to 75 % | `42` `51` `58`; `57`; `round7.md` §2.1, round 6 §6.1 | Head `cloud 12s ago · github 41s ago`; build check per row source, not per block name. Redraw `57` `58`. |
| H3 | The pages break two rules of this round. A locked pane (`24`) still draws `/` `]` `Shift+O` `Down` in block heads (§5.4: "no object key, no safe key"). The terminal strip (`09`) draws `End live` (N1: reserved chords only). | C5 | 1.0 to 75 % (with H1, H4) | `24`, `09`; §5.4, §3.4 | Block-head hints follow the lock. `End`: reserve it while scrolled back and say so in test 7, or drop the chip. |
| H4 | `Down` and `j` are one key in a lens; `Shift+Down` snoozes and `Shift+J` extends marks. With marks set, the habit "extend down" snoozes all marked rows at once. | C5, C8 | part of H3's 1.0; 1.75 in C8 needs users | `round7.md` §1.2 (2), §9 | `Shift+Down` in a lens with marks extends the marks; snooze there is in `.` and by pointer. Or keep it and make a marks-snooze one undo entry, stated. |
| H5 | T3 now arms the answer keys on "the window getting focus". A typed stream cannot make a focus change, but it can cross one: with focus-follows-mouse (the default of sway and i3) or when another window closes, the tail of a line typed elsewhere lands in Neil. `git log -n 2⏎` crossing before `2` sends option 2; `npm run⏎` crossing before `n` sends "no". No hold is stated after a focus gain. | C2 | 0 at 75 %; blocks the step to 100 % | `round7.md` §1.3, I18; `app.rs:2315` (the event exists) | Arm on focus gain only when Neil's own act took the focus away (`o`, `Enter` on an away card), and apply the 0.8 s hold after every focus gain. State that key repeat never fires `Shift`+arrow or the away card's `Enter`. |
| H6 | blitz-shell handles `Alt+D` (layout overlay), `Alt+H` (hover highlight) and `Alt+T` (prints the layout tree) by physical key, not behind a feature, and the app's handler cannot cancel it. The design binds all three (diary lens, shell tabs). It also zooms the document on `Ctrl`/`Super` + `=` `-` `0` by itself. The key probe has no UI and will not show this. | C11 | 0.85 to 75 % with the probe | `blitz-shell/src/window.rs:702–737`; `dioxus_application.rs:259–261`; `Cargo.toml:25` | Check in the app what the two toggles draw. Then patch blitz-shell, or move the three letters (K8 leaves `B C F G J K L O P R S V X`). Add the check to PLAN 2.0. |
| H7 | Nothing ran in the app. S2, S4, S18, S23 are above target by design. | C1, C4 | 3.5 + 2.25 | `round7.md` §8, §11 | PLAN 3.13. S18 and S23 cannot reach target under T4 and I11: a decision for the rubric's owner. |
| H8 | Chord rules, small. K2 has no "modifier held" condition: on AZERTY a bare `é` is `2`, on a Russian layout `н` is `y`, so one-letter lines in those scripts answer. K1 (1) against K5: on a German Mac Option+L types `@`, an ASCII character, in the find field; which rule wins is not said. `Ctrl+Enter` in a shell tab is "send the local result" today (`app.rs:2584`); the design makes it inert there and does not say so. The fuzz list (§5.3) omits what `Shift+P` `Enter`, `s`, `v`, `Space`, `Shift+O` emit. | C2, C11 | part of H5, H6 | `round6.md` K2; `round7.md` §4, §5.3 | K2 only with `Ctrl` or `Alt` held; without one, a non-ASCII key is a stray key. One sentence each for the other three. |
| H9 | Roles untested; no live region; no users; light renders for one page. | C10, C8, C9 | 1.75 each | `round7.md` §11 | As round 6 G10. |

### R7.4 Safety and feasibility findings

Typed text. Streams tried in every scope: the table of §7, and `ls`,
`such`, `curl`, `trust`, `us⏎y⏎`, `every thing⏎y⏎`, `OK`, `Go`, `P⏎`,
`Shell`, `Down`, `é⏎`, `нет⏎`, `да⏎`, lines after an empty `Enter`.
Result: nothing archives, terminates, approves, reruns, attaches or
reaches a PTY; all of these end in `Ctrl+Enter`. Sending by typing: only
the one-character line `y`, `n` or a digit on a hosted ask, directly after
a non-text key. That includes a second line after any harmless first
line (`ls⏎` in a lens opens the row; `y⏎` then answers it). This is the
S1 path and the price of its target of 2; the guard is the drawn "Will
send". The new paths are H5 and the non-Latin lines of H8.

Chords, read from source:

| Claim | Finding | Where |
|-------|---------|-------|
| `Ctrl+Enter` can be held back in a terminal | Holds. `\r` for `Enter` and `Ctrl+Enter`; a kitty query gets no reply. | `termkeys.rs:109–114`; `neil-vt/src/queries.rs` |
| `Shift`+arrow is free | Holds on all platforms. In terminal focus they go to the PTY as `ESC[1;2B` and so on. | `termkeys.rs:18–44`; `keymap.rs:33–69` |
| `Alt` chord in the find field before the character | Holds. Neil's fields are drawn by the app; the window-event handler runs first. | `app.rs:2251, 2380–2392` |
| Focus gain is known | Holds: `WindowEvent::Focused`. | `app.rs:2315` |
| Digit chords by physical key | Possible; the event carries it. | `app.rs:2350` |
| `Alt`+letter on Windows | Delivered, then also passed to `DefWindowProc`. No chord uses `Alt+Space` or `Alt+F4`. | `winit-win32/src/event_loop.rs:1926` |
| `super` on Linux | Arrives as `META` when the compositor does not take it; a taken chord never reaches the app, so Neil cannot detect a loss. | `winit-common/src/xkb/state.rs:132` |
| Not in the design | H6. | `blitz-shell/src/window.rs:702–737` |

Desktops (from general knowledge, not run): with `alt`, GNOME, KDE,
Windows, macOS (K1) and sway / i3 on `Mod4` leave the whole `Alt` class
free. i3 or sway on `Mod1` take most of it (`Enter`, `D` `F` `S` `V` `H`
`J` `K` `L` `R`, digits); that is the case for `super`.

### R7.5 The open question: refusing `super` under GNOME and KDE

**Acceptable as a default, not as a refusal.** The reasoning is right:
GNOME takes Super+`L` `D` `S` `V` `H` `A` and the digits, KDE takes
Meta+`L` `D` `V` `G` `T` and the digits, so about half of the lens and
shell chords would be dead or would lock the screen, and Neil cannot see
a chord the desktop took. Nobody on those desktops needs `super` either:
`Alt` is free there. No point is lost for it.

Three faults in the rule as written. (1) It overrides an explicit
setting; a person who freed those keys, or runs i3 inside a KDE session,
has no way through. (2) The test is too narrow: Cinnamon, COSMIC,
Hyprland, Budgie and Unity take `Super` as well and are not named, and
`XDG_CURRENT_DESKTOP` is a list (`ubuntu:GNOME`). (3) "One notice" does
not say what to do.

Better: keep `alt` as the default everywhere; when `super` is set on a
desktop in a known table, keep the notice with the taken chords named,
and accept `keys.go_modifier = "super!"` (or a second setting) as "I know".
Per-chord `[[bind]]` already covers the rest.

### R7.6 Path from here

H1, H2, H3: one pass over the build script and six pages, about +4, to
about 77. H4, H5, H8: text, no points at these levels, but H5 should be
closed before any code for T3. H6 needs ten minutes in the running app
and belongs in PLAN 2.0. Past 85 needs the running app, as before.

## Round 8 (final spec)

Rubric: `rubric.md` with the §5 addendum; not changed. Scored afresh:
`stage-spec.md` alone (it says it needs no other design document, so a
rule that is only in `round3.md` … `round8.md` scores as absent), the 62
pictures of its §19.2 with their Blitz twins, and `PLAN.md`. Evaluator:
independent of the design rounds. Earlier sections are not changed.

How I checked. I read `stage-spec.md` and `PLAN.md` in full and recounted
S1–S25. Three separate read-only audits ran beside me: (1) key delivery,
from `gui/app.rs:2251–2660`, `termkeys.rs`, `registry.rs`,
`lineedit/keys.rs` and, after `cargo fetch`, `blitz-shell-0.3.0-beta.6`
(`window.rs:702–760`, `application.rs:226–245`), `winit 0.31.0-beta.4`
(`winit-win32` `event_loop.rs:1926`, `keyboard_layout.rs:277–281`,
`winit-common` `xkb/state.rs`); (2) every still-valid rule of rounds 3–8
and `no-terminal.md` against the spec; (3) the pictures: all 62 files and
their Blitz twins exist, contrast recomputed for every token on all nine
grounds, 21 pages opened. I opened `01` and `40` (Blitz) myself and
grepped the HTML of `40` `42` `45` `47` `54` `56` `57`. Nothing ran on
macOS or Windows; nothing ran in the app beyond phase 1.

**Total: 73 / 100 (73.0).** Round 7: 73 (73.35). Change: −0.35. Band:
"sound; ship behind a switch".

The four drawing faults of round 7 (H1–H4) are closed and H5, H6, H8 are
closed in the text. The total does not rise because consolidation lost
one rule that a core scenario needs (S4), and because reading the spec as
the only document shows a destroy chord that its own invariant I7
forbids. Both are one-sentence fixes; with them the total is about 77.

### R8.1 Scores

| # | Criterion | Points | Max | Level | Delta | Justification |
|---|-----------|--------|-----|-------|-------|---------------|
| C1 | Core-job efficiency | 8.75 | 14 | 50 % + step | 0 | 25 of 25 within limit, 20 at target, 0 failed, 2 unverified (S4, S21). The dead `Shift+O` chip is gone from `45` `54` `56`, so S18 and S24 pass. But S4 needs "the PR lens opens with the selection on the first row of *ready to approve*" (`round4.md:193`); the spec does not say where a lens selection starts, group heads are selectable lines (§9.1, §9.3), and §2.2 keeps the last selection for the run. With the head selected S4 is 8.5, over the limit. 75 % needs none unverified among S1–S7. |
| C2 | Error prevention and safety | 7.5 | 12 | 50 % + step | −1.5 | No send-by-typing path beyond the one-key line (R8.4). Two clauses of 75 % fail on the spec's own words. (1) `Alt+X` closes a shell tab, which ends its process, with no confirm, one key from `Alt+C` (close pane, undoable); `Alt+T` starts a process. §1 calls both outside effects, I7 allows them only by the three ways of §10, and the `Alt` class "never changes data". (2) The fuzz allow-list of §14.1 has no answer command, but the row above it says `y⏎` sends; and it forbids `snooze` from text keys and `Enter`, but `Space` `.` `Enter` in a lens snoozes the marked row (§9.4). Half of the 75 % clauses hold: step. |
| C3 | Glanceability and information scent | 6.75 | 9 | 75 % | +1.15 | T2, T3, T5, T6 pass. Facts on `40` `42` reads `cloud 12s ago · github 41s ago`; `57` names only the sources of the rows it shows; the Line has no `other`; counts agree inside each fixture (75 = 40+23+9+2+1; 2,000 both ways). Not higher: no users. |
| C4 | Interruption handling in a terminal | 6.75 | 9 | 75 % | 0 | Unchanged. S5 = 4.5, S23 = 3.5. Open: how an item leaves `put_off` and what the strip names next (lost, R8.5); strip order omits five of its own states. 100 % needs S4 at target and a live PTY. |
| C5 | Consistency of the key model | 5.0 | 8 | 50 % + step | 0 | Round 7's (d) and (e) are fixed. Six remain. (a) `Enter`; `Shift+X`; `Shift+Down`/`Up` with marks: all drawn. (c) `.` `Enter` snoozes against registry test 12; §17 row 17 gives `r` on a hosted ask or PR, where `r` locks (§14.1); §7.5 says a watched session has no `i`, `f`, `Shift+X`, but §7.2 and §7.6 give the run-locally card `i` and `Shift+X` and a failed session `f`. (d) `40` `41` `47` `48` drop `e` `w` `r` and write `all actions` without `(+3)` (§4.3). 75 % needs at most 3 and no (c), (d). |
| C6 | Density and use of space | 7.0 | 8 | 75 % + step | 0 | All widths, zoom 200 %, three panes and 2,000 sessions drawn in Chrome and Blitz. Not 100 %: no lens at 1024; `01` and `17` leave about 11 % empty against the spec's own 10 %; `31` cuts option 6 without " …". |
| C7 | Recovery and undo | 6.1 | 7 | 75 % + step | 0 | S7 = 2, S13 = 1, S20 = 1; a bulk act is one undo entry now. Not run. |
| C8 | Learnability and discoverability | 5.25 | 7 | 75 % | 0 | Marks rule fixed. Open: where the lock is drawn in a lens, a PR pane or a watch pane (the lock card replaces "the card's status line"; those have no card); `t` on 1,760 of 2,000 lens rows locks the lens. No users. |
| C9 | Visual hierarchy and clarity | 5.25 | 7 | 75 % | 0 | `01`, `40`: the red-bounded card is the one accent and reads first; the terminal block is large but dim. Light theme: still one page (`20`). |
| C10 | Accessibility | 5.25 | 7 | 75 % | 0 | Text pairs all ≥ 4.5, marks ≥ 3. One boundary under 3: dark `--ctl` on the warn strip ground, 2.97. §15 lists no ground colours (nine per theme are only in `tokens.cjs`). Roles untested; no live region. `Ctrl+=` has no reachable form on a German layout. |
| C11 | Feasibility, performance, scope | 4.4 | 7 | 50 % + step | 0 | K9 answers H6 on paper. Still no prototype with input, no frame time with a stage, no live PTY. New from source: the app's window hook is an observer and cannot veto a key, and after the K9 patch `blitz-dom` still walks focus on `Tab` and copies on `Ctrl+C`; `Ctrl+K` "in every text field" removes kill-to-end-of-line (`lineedit/keys.rs:47`), unsaid; K1 uses the physical key on macOS and the logical key on Linux although winit has `key_without_modifiers`. Daily use is 10 sessions away. |
| C12 | Empty, error and edge states | 5.0 | 5 | 100 % | 0 | All fourteen drawn in Blitz. Two states of `no-terminal.md` were lost (R8.5); they are outside the fourteen. |
| | **Total** | **73.0** | **100** | | **−0.35** | |

### R8.2 Scenario counts (my recount)

| # | Path | Mine | Spec | Target / limit | Result |
|---|------|------|------|----------------|--------|
| S1 | `y` `Enter` | 2 | 2 | 2 / 3 | at target |
| S2 | (`y` `Enter`) × 3, two holds | 8 | 8 | 7 / 9 | within limit |
| S3 | `i`, 10 characters, `Ctrl+Enter` | 12 | 12 | 12 / 13 | at target |
| S4 | `Ctrl+Shift+Space` `Alt+R` `j` `j` `Shift+A` `Ctrl+Enter` `Esc` | 7.5 (8.5 from a group head) | 7.5 | 5 / 8 | **unverified**: start of the lens selection not specified |
| S5 | `Ctrl+Shift+L` `y` `Enter` `Esc` | 4.5 | 4.5 | 5 / 7 | at target |
| S6 | `,`, 4 characters, `Alt+Enter` | 6 | 6 | 6 / 8 | at target |
| S7 | `Esc` `i` | 2 | 2 | 2 / 5 | at target |
| S8 | `Shift+O` | 1–2 | 1–2 | 3 / 5 | at target |
| S9 | `Ctrl+K` | 1 | 1 | 1 / 2 | at target |
| S10 | `Alt+S`, click first (2), `Shift`+click last, `a`, `Ctrl+Enter` | 6 | 5 | 8 / 12 | at target (5 only when the stale fold is exactly these 8) |
| S11 | `Alt+F` | 1 | 1 | 2 / 3 | at target |
| S12 | `Alt+G`, click row 17 (2), `Enter` | 4 | 4 | 4 / 7 | at target |
| S13 | `Ctrl+Z` | 1 | 1 | 1 / 2 | at target |
| S14 | click the option, click `Enter send` | 2 | 2 | 2 / 3 | at target |
| S15 | (`]`) `y` `Enter` | 2–3 | 2 | 4 / 6 | at target |
| S16 | `Alt+S` | 1 | 1 | 2 / 4 | at target |
| S17 | `Enter` on the away card | 1 | 1 | 1 / 2 | at target |
| S18 | `Enter`, hold, `Enter`, hold, `y`, `Enter` | 6 | 6 | 5 / 7 | within limit |
| S19 | nothing: Set aside row | 0 | 0 | 0 / 2 | at target |
| S20 | `Ctrl+Z` | 1 | 1 | 1 / 2 | at target |
| S21 | nothing: state block, Checks, strip ages (`42`) | 0 | 0 | 0 / 1 | **unverified**: `42` draws `r check now` with the cloud list 12 s old; the limiter is 30 s and the spec does not say what `r` does inside it (dead key or notice) |
| S22 | `,`, 4 characters, `Alt+Enter` | 6 | 6 | 6 / 8 | at target |
| S23 | `Ctrl+Shift+L` `Enter` `Esc` | 3.5 | 3.5 | 3 / 5 | within limit |
| S24 | `Down` `Down` `y` `Enter` | 4 | 4 | 4 / 6 | at target, reading `Down` as the person's change (no hold); §6.5 calls it an "advance", so say so |
| S25 | click (2), `Shift`+click, `a`, `Ctrl+Enter` | 5 | 5 | 8 / 12 | at target |

At target: 20. Within limit: 25. Failed: 0. Unverified: 2. The spec
counts 21 at target.

Timed checks: T1–T5 pass. T6 pass. T7 pass on Triage, the peek and the
strip (no `t`, `o`, tail, answer key, "terminal" or "live" on `40`–`58`),
open on the watch pane for `r` inside the limiter. T8 pass (`46`).

### R8.3 Ranked gaps

| Rank | Gap | Criterion | Points at stake | What closes it |
|------|-----|-----------|-----------------|----------------|
| J1 | Lens selection on open is not specified (lost from `round4.md:193`). | C1 | 1.75 | One rule in §9.1: on open the selection is the first row, not a head; say whether the remembered selection wins. |
| J2 | `Alt+X` ends a shell process with no confirm, next to `Alt+C`; `Alt+T` starts one. I7, §1 and the `Alt` class disagree. | C2 | 1.5 with J3 | `Alt+X` asks when the shell has a running job (or `Shift+X` on the tab); name `open_shell` and `close_shell` in the allow-lists; reword the `Alt` class. |
| J3 | Fuzz allow-list: no answer command; `Space` `.` `Enter` snoozes. The `.` list has no scope in §12 (its movement keys, its first row). | C2, C5 | with J2 | Add "`answer` only by the path of §10"; in `.`, `Enter` runs no housekeeping row after a text key, or the allow-list names it. |
| J4 | Key conflicts inside the spec: §17 row 17 `r`; §7.5 against the run-locally card and §7.6 `f`; `all actions` without `(+n)` on four pages; `Enter send` dim against "a chip is drawn only when its key acts". | C5 | 1.0 | Four text edits, one build check. |
| J5 | `r check now` inside the 30 s limiter: no stated effect. | C1, C5 | part of J1 | Notice "checked 12s ago · next check at …", or the chip is absent until it can act. |
| J6 | I10 says a peek and a lens row never show question text; the hosted peek shows terminal lines, which end with the question (§9.1, §6.1), and the compact row shows the last output line. | C4, C2 | 0 now | Peek shows the lines above the question, or I10 excludes the hosted peek. |
| J7 | After a send with `ui.advance = key` or `off`, and inside the cancel window, the state of the answer keys on the same item is not said; a key dropped in a hold is not said to count as a text event for T3. | C2 | 0 now; blocks 100 % | "Answer keys are off on a sent item"; a dropped key sets `prev = Text`. |
| J8 | Nothing ran in the app. Light theme one page. No roles test, no users. | C1 C4 C8–C11 | about 12 | `PLAN.md` phases 7.6, 10.5, 11.4, 13.6, 16.4. |
| J9 | Chords from source: observer hook cannot veto; `Tab` and `Ctrl+C` stay in `blitz-dom` after K9; `Ctrl+K` in fields; `Ctrl+-` (readline undo) is taken from the PTY by zoom; `Ctrl+=` on QWERTZ; §13.1 "tabs 5 and 6" (there are five); `Ctrl+Shift+A` is "show archived" today. | C11 | 0.85 with the probe | One line each in §13; K9 lists six handlers and the two DOM ones. |

### R8.4 Safety and feasibility findings

Typed text. I traced the table of §14.1 and my own streams (`[y⏎`,
`]2⏎`, `ls⏎y⏎`, ` .⏎`, `w y⏎`, `oy⏎`, `a⏎`, `XX⏎`, `k`, lines after a
focus change). Nothing archives, terminates, approves, reruns, attaches
or reaches a PTY: each ends in `Ctrl+Enter`, which no text stream holds.
Sending: `y`, `n` or a digit, then `Enter`, after a non-text **or a safe
key**. So `[y⏎` and `]2⏎` send, and `ls⏎` `y⏎` in a lens opens a row and
answers it; §14.1 "the one sending stream is the one-character line" is
too narrow by that much. Housekeeping by typing: ` .⏎` in a lens (J3);
`k` keeps a config change (stated). Not by typing but by one slip:
`Alt+X` (J2).

Chords, read from source (not run on macOS or Windows):

| Claim | Finding |
|-------|---------|
| `Alt`+letter set of K8 | Free on X11, GNOME, KDE; on Windows delivered and also passed to `DefWindowProc`; on macOS needs K1 (today `app.rs:2342` reads the logical key only and drops dead keys). |
| No `Ctrl+Alt`; AltGr types | Holds without Neil code: `winit-win32` clears both modifiers for AltGr. |
| Seven terminal chords | Buildable. Today only `Ctrl+Shift+T` `C` `V` are kept; `Ctrl+Enter` sends `\r` in the agent tab and is "local result" in a shell tab (`app.rs:2593`), so 6.6 changes behaviour. A missed `Shift` on `Ctrl+Shift+C` is `Ctrl+C`; §12.2 names only `L` and `N`. |
| `Ctrl+Shift+Space` | Delivered where no input method takes it; not checked by the probe list (no IME run, no KDE, no fcitx). |
| K9 | Needed: `Alt+D` `H` `T` and zoom fire in the shell today. The patch is feasible; the gui test must read the document flags, since the hook cannot see a veto. |
| `super` rule | Sound. i3 often sets no `XDG_CURRENT_DESKTOP`; then `super` is used, which is the wanted case. |

Dead keys on a watched session: none drawn on `40`–`58`. Open by text
only: `u` (unread) on a watched lens row, `Alt+B` on a watch pane whose
side column is always shown, `Alt+Enter` in the find field on a session
with no link, snooze and mute on a session that is not in the queue.

### R8.5 Lost in consolidation

Still needed, not in `stage-spec.md`:

| Rule | Was in |
|------|--------|
| Lens selection on open (J1) | `round4.md:193` |
| A put-off item never returns by itself; the strip then names the next arrival | `round4.md:119, 181` |
| Settings: the notice "Draft kept" and the discard key | `round5.md:492` |
| Activity with no events; session archived on claude.ai | `no-terminal.md:353–354` |
| `ui.stale_days` default 14; a value for the stuck limit | `round5.md:617` |
| Line label adds "cloud states are 6 minutes old" when stale | `no-terminal.md:299` |
| K9 fallback when the patch cannot be kept | `round8.md:113` |
| Where session memory (`Shift+M`, old) went | `round4.md:300` |
| F4 (a click is a non-text event) as a rule; §11 credits "new key-down" to F5 | `round8.md:92` |

Changed without a source: Commits "the last two when a PR exists"
(§7.2) against "newest 5" (`round6.md:292`). Also undefined in the spec:
"guard", the `pending` mark, the mode word for a confirm, dialog, lock
and handled state. `rubric.md:314–318` still carries old design counts
(`o`, `g` `g`); it is not mine to edit.

### R8.6 Spec → plan coverage

Present: gates and budgets (§0, per-phase bench lines), the switch, test
names per invariant, renderer probes in 7.6, 10.5, 13.6.

Missing from `PLAN.md`:

| Spec item | Hole |
|-----------|------|
| §6.1 workflow-run pane, config-change pane, Neil-item pane | Phase 14 adds the queue kinds and shots `329`, `340`, `341`; no GUI task draws these panes (only 14.3 for the PR). |
| §6.1 stuck (hosted) reason card; §7.6 watched stuck, failed, done, unknown (`49`) | No task. |
| §7.3 watch pane | In 13.4, after "daily use" (11). From phase 10 `Enter` on 1,760 lens rows has no pane to open. |
| §12.3 `e` note, `w` why, `b` browser check…, `f` start a session on it… | 6.2 names reply, follow-up, result and four dialogs only. |
| §4.3 pointer: clickable chips, options, rows, heads; double click; `Shift`+click | Only wheel and focus (13.5). S14 has no task before 16.7. |
| §2.2 `ui.stale_days`; §9.7 profile dialog; `Ctrl+Shift+P` | Not named. |
| §16 OS notification as the announced channel | Not named. |
| §18 mockup-build checks "as tests in the app" (11 px, 110 characters, cap allow-list) | Not named. |
| §9.7 lock card outside Triage | Not in the spec either. |

Order and tests:

| Fault | Where |
|-------|-------|
| Guard after the code: I11 fuzz lands in 12.1, but `Alt+Enter` gives the keyboard in 7.4. Registry test 5 lands in 12.1, `Enter` on the stage is bound in 5.3. I9 "stage and lens" lands in 14.1, the PR lens with `Shift+A` ships in 11.2. | "Safety invariants and their tests" |
| I7 fuzz covers session scopes (2) and PR, run, config (14.1); never the lens, the menu, the find field or `.`. | 9, 10 |
| Dependency: 9.2 draws the band from the strip's item; the strip view-model is 12.3. 10.4 draws a watched peek with Activity; `stage/activity.rs` is 8.1, and 10 runs beside 8. | phases table |
| Parallel phases share files not listed: `neil.css` (7.1, 9.3), `benches/budgets.rs` (7.6, 10.5), `stage/mod.rs` and `actions.rs` (12, 15.3), `gui/stage_hosted.rs` (14.6, 15.4), `registry.rs` (9.4, 12.4, 14). | phases table |
| No gate on the flip (17) for: macOS and Windows probe rows (3.2 needs people), the renderer numbers of 7.6 / 10.5 / 13.6 inside budget, the roles test. | 16 exit |
| Fixture source: 2.1 ports `mockups/round6/data.cjs`; round 8 pages use other fleet numbers (210 / 300 / 1,427 against 212 / 311 / 1,414). | 2.1 |
| 3.3 says five shell handlers; the shell has six (three zoom, three debug). | 3.3 |

### R8.7 Path from here

J1–J5: nine sentences in `stage-spec.md` and one build check: C1 to
10.5, C2 to 9.0, C5 to 6.0, total about 77. The plan faults are table
edits: move test 5 to 5.1, I11 to 7, I9 (lens) to 11.1; add the three
pane tasks; move the band to 12 and the watched peek after 8. Past 85
still needs the running app.

## Post-round-8 fixes applied

Round 8 is not rescored. Each fix below follows R8.3, R8.5 and R8.6.

| Fix | Changed in |
|-----|-----------|
| J1 lens selection on open (first non-head row; remembered selection only on `Esc` return); S4 starts on the first ready row | `stage-spec.md` §9.1, §2.2; `PLAN.md` 10.1, 11 tests |
| J2 `Alt+X`: confirm when a job runs, idle shell closes at once; `Alt+T` empty shell; `Alt` class reworded; I7 case stated | §10 (shell tabs, guard table), §12 class, §12.3, §18 I8; `PLAN.md` 6.8, safety table |
| J3 fuzz allow-list: `answer` by §10 only; `open_shell` / `close_shell`; `.` list: no row chosen at open, `Enter` only after `Up`, `Down` or a click; sending streams widened | §14.1, §12.3, §9.4; `PLAN.md` 6.7, 9.1, 10.1 |
| J4 §17 row 17 `r`; §7.5 exceptions (run-locally card, `f` on a PR); build checks for `all actions (+n)` and dim `Enter send` | §17, §7.5, §18 |
| J5 `r` inside the 30 s limiter: notice, chip stays | §11; `PLAN.md` 6.4 |
| J6 peek and compact row show lines above the question | §9.1, I10; `PLAN.md` 10.4 |
| J7 answer keys off on a sent item; a dropped key is a text event | §10 T3; `PLAN.md` 5.1 |
| J9 one line per source finding; K9 fallback; "tab 5" | §13.1, K9 |
| R8.5 put-off never returns; F4; Line stale label; Activity with no events, session archived; `ui.stale_days` 14 and `ui.stuck_after_h` 2 | §12.2, §10, §16, §7.3 text, §2.2; `PLAN.md` 9.5 |
| §9.7 lock card outside Triage (bar over the action row) | §9.7; `PLAN.md` 7.2, 8.6, 10.4 |
| R8.6 missing tasks: run, config, Neil panes (14.8); stuck card (7.7); watched stuck, failed, done (8.5); watch pane moved to 8.6; object keys `e` `w` `b` `f` (6.7); pointer (7.8, 10.6); profile dialog, `ui.stale_days` (9.5); OS notification (16.9); build checks as tests (16.10); settings draft notice (15.6); watched peek (11.5) | `PLAN.md` |
| R8.6 order and table faults: registry test 5 to 5.1; I11 to 7.0; I9 to 7.0 and 11.0; I7 fuzz over lens, menu, find field, `.`; band to 12.3; shared files; flip gate; fixture counts (2.1); 3.3 six handlers | `PLAN.md` safety table, phases table, 2.1, 3.3, phase 16 Exit |

Not applied: the pictures `40` `41` `47` `48` still draw `all actions`
without `(+n)` and `Enter send` dim; the build check now fails them, so
they must be redrawn. J8 (nothing ran in the app) needs the running app.
Items of R8.5 with no source text in the repo (the exact "Draft kept"
wording is kept as in round 5; session memory `Shift+M`) were not added.
