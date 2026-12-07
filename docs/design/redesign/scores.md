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
