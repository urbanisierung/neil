# Neil UI design rubric (100 points)

Status: evaluation tool. It replaces the self-graded table in `round1.md` §6
(55/55, no headroom). Scores against it are in `scores.md`.

## 1. How to use it

1. Score the design as specified and drawn, not as intended. A behaviour that
   is not written down or drawn scores as absent. A behaviour written in two
   places with two meanings scores as the worse one.
2. Evidence, strongest first: a measurement in the real renderer; a
   screenshot from the real renderer; a browser mockup; a written
   specification. A written specification alone can reach at most the 75 %
   level of any criterion. 100 % needs a measurement or a real-renderer
   screenshot.
3. Count keys on the fixed scenarios in §3 with the rule in §2. Do not use
   scenarios the design chose for itself.
4. Each criterion has five anchored levels: 0, 25, 50, 75, 100 % of its
   points. Pick the highest level whose every clause is true. One step of
   interpolation between two levels is allowed when half of the clauses of
   the higher level hold; say so in the justification.
5. Volume is not quality. A table with 19 states scores on the states that
   matter and on whether they are right, not on the row count.

What the totals mean:

| Total | Meaning |
|-------|---------|
| 90–100 | Excellent. Measured in the real renderer; no known gap that costs a core job. |
| 75–89 | Good. Ship as default; gaps are polish. |
| 60–74 | Sound. Ship behind a switch; named gaps must close before the default flips. |
| 40–59 | Promising but incomplete. Core flows have holes or contradictions. |
| < 40 | Do not build. |

## 2. Keystroke counting rule

- One press of a non-modifier key = 1. A chord with one modifier = 1. A chord
  with two or more modifiers (`Ctrl+Shift+Space`) = 1.5.
- Typed text = one per character. To find a named object, the fixture
  guarantees that 4 characters are enough; count 4.
- Movement in a list = one per row or column moved. The fixture gives the
  position. A filter may be used when it costs less.
- A forced wait (a hold in which the needed key is inert) = 1 per full 0.8 s.
- A pointer click = 1, plus 1 when the hand must leave the keyboard for it.
- Reading time is not counted. A confirm that the design requires is counted.
- The count ends when the stated end state is true, including "back where I
  was" when the scenario says so.
- When the specification does not say what a key does in the state reached,
  the step is "unspecified": count the cheapest plausible path and mark the
  scenario "unverified". An unverified scenario cannot count as "at target".

## 3. Fixture and scenarios

Fixture F: window 1440×900, dark theme, zoom 100 %. 2,000 sessions in 3
repositories. The queue holds 40 asks, 23 stuck, 9 pull requests, 2 workflow
runs, 1 config change. The three oldest items are yes/no asks. The app is in
Triage on the head item unless the scenario says otherwise. "Terminal focus"
means the keys go to the PTY of a local session in a single pane.

| # | Scenario | Start | End state | Target | Limit |
|---|----------|-------|-----------|--------|-------|
| S1 | Answer the oldest question (yes) | Triage | answer delivered | 2 | 3 |
| S2 | Answer the 3 oldest questions | Triage | 3 answers delivered | 7 | 9 |
| S3 | Answer a 3-option question with a typed reply of 10 characters | Triage | reply delivered | 12 | 13 |
| S4 | Approve a named ready PR (row 3 of its group) while a terminal is in focus | terminal focus | approved; typing in the same terminal again | 5 | 8 |
| S5 | A new question arrives while typing in a shell: answer it (yes) | terminal focus | delivered; typing in the same shell again | 5 | 7 |
| S6 | Find session X among 2,000 and type in its terminal | Triage | terminal focus on X | 7 | 8 |
| S7 | Recover from a mis-answer: option 1 was sent, option 2 was meant; noticed after the advance | Triage, next item on stage | reply field or terminal of the answered session is open | 2 | 5 |
| S8 | Put the PR of the session in focus next to its terminal | one pane, session | 2 panes: terminal and its PR | 3 | 5 |
| S9 | Open the new-session dialog | any Normal mode | dialog open | 1 | 2 |
| S10 | Archive 8 stale sessions that are next to each other | Triage | archived, confirm done | 8 | 12 |
| S11 | See what changed while away, queue not empty | Triage | digest visible | 2 | 3 |
| S12 | Act on queue item 17 before the 16 ahead of it | Triage | item 17 on stage | 4 | 7 |
| S13 | Take back the last housekeeping act (snooze of a queue item) | just snoozed | item is back in its place | 1 | 2 |
| S14 | Pointer only: answer the oldest question | Triage | answer delivered | 2 | 3 |
| S15 | At 1024×768: read the facts of the item on stage, then answer it | Triage, narrow | delivered | 4 | 6 |
| S16 | See the state mix of one repository in the fleet | Triage | counts per state for that repo visible | 2 | 4 |

"At target" = count ≤ target. "Within limit" = count ≤ limit. "Failed" =
above the limit, or no path exists.

Timed checks (no keys; judged from the specification and mockups):

| # | Check | Pass when |
|---|-------|-----------|
| T1 | In terminal focus, a new ask is noticeable within 2 s without reading the top bar | a change inside the focused pane, with a non-colour cue |
| T2 | Any screen, 1 s glance: how many items need me, and how old is the oldest | both readable from fixed places |
| T3 | Triage, 1 s glance: what kind of item is on stage | kind readable without the action row |
| T4 | After any app-driven change of the stage, a habit key cannot act on the new item | a guard exists and does not rest on time alone for irreversible acts |

## 4. Criteria

Weights sum to 100.

| # | Criterion | Points |
|---|-----------|--------|
| C1 | Core-job efficiency | 14 |
| C2 | Error prevention and safety | 12 |
| C3 | Glanceability and information scent | 9 |
| C4 | Interruption handling while in a terminal | 9 |
| C5 | Consistency of the key model | 8 |
| C6 | Density and use of space across sizes | 8 |
| C7 | Recovery and undo | 7 |
| C8 | Learnability and discoverability | 7 |
| C9 | Visual hierarchy and clarity | 7 |
| C10 | Accessibility | 7 |
| C11 | Renderer feasibility, performance risk, scope | 7 |
| C12 | Empty, error and edge states | 5 |

### C1 Core-job efficiency — 14

Measures: the cost of the frequent jobs. Evidence: S1–S16 counted with §2.

| Level | Anchor |
|-------|--------|
| 0 % | Fewer than 6 scenarios within limit, or S1 above its limit. |
| 25 % | 6–8 within limit. |
| 50 % | At least 9 within limit and at least 6 at target; at most 3 failed. |
| 75 % | At least 13 within limit and at least 10 at target; none failed; none unverified among S1–S7. |
| 100 % | All 16 at target, none unverified, and the counts are confirmed in the running app. |

### C2 Error prevention and safety — 12

Measures: whether a wrong answer, a wrong approval or a destructive act can
happen by habit, by timing or by ambiguity. Evidence: T4; the answer and
approve paths; every place where a key that sends, approves, reruns,
terminates or archives is live after an app-driven change; contradictions
between documents and mockups on those keys.

| Level | Anchor |
|-------|--------|
| 0 % | An irreversible act can fire with one habit key after an app-driven change. |
| 25 % | Two-step sends, but protection across item kinds rests on a timed hold only. |
| 50 % | Irreversible acts have their own keys and a confirm; but the specification contradicts itself on at least one send/approve/rerun key, or a mockup shows a key whose effect is undefined. |
| 75 % | No contradiction; every irreversible act has its own key, a confirm that names the object, and a guard that does not rest on time alone; destructive single keys are not one slip away from a harmless sequence. |
| 100 % | As 75 %, proven by reducer fuzz tests and observed in the real renderer; what will be sent is shown in words before the second press. |

### C3 Glanceability and information scent — 9

Measures: what one look tells the person, and whether labels predict what a
key or click will show. Evidence: T2, T3; the Line; rows in lenses; the
counts' consistency across mockups.

| Level | Anchor |
|-------|--------|
| 0 % | Attention state is not visible without a key. |
| 25 % | A count is visible; kind, age and identity need a key. |
| 50 % | Count, and the next items by name, are always visible; but counts disagree between places, or item kind / oldest age is missing, or the fleet is not visible from the default screen. |
| 75 % | T2 and T3 pass; counts agree everywhere; every queue reference shows kind and age; the fleet's state mix is one glance or one key from anywhere. |
| 100 % | As 75 %, plus the reason for the queue order is visible on the item, and a 5-second test with users confirms it. |

### C4 Interruption handling while in a terminal — 9

Measures: noticing, triaging and returning when something needs the person
during terminal work. Evidence: T1, S4, S5; behaviour for a second arrival;
dismissal; effect on the terminal grid; privacy of the signal.

| Level | Anchor |
|-------|--------|
| 0 % | Nothing changes in the pane; the person must look at global chrome. |
| 25 % | A signal appears in the pane, but acting on it needs leaving the terminal with no defined way back. |
| 50 % | T1 passes and a shown key reaches an item; but one of these is undefined or wrong: which item the key reaches, how to dismiss or defer the signal, several arrivals, return to the terminal, effect on the PTY grid. |
| 75 % | All five are defined; S5 within limit; the signal can be deferred with one chord; a yes/no can be answered without losing the terminal view. |
| 100 % | As 75 %, S4 and S5 at target, and verified in the real renderer with a live PTY. |

### C5 Consistency of the key model — 8

Measures: one key, one meaning; the same act, the same key. Evidence: the
key tables; count (a) keys whose bare meaning differs between stage, lens
and object kinds for acts of different risk, (b) keys with a different
meaning bare and after the menu key, (c) conflicts between two sections,
(d) chips in mockups that do not match the table.

| Level | Anchor |
|-------|--------|
| 0 % | Meaning depends on hidden mode in more than 10 cases. |
| 25 % | A stated principle exists, but more than 6 exceptions of type (a)–(d). |
| 50 % | 4–6 exceptions; none pairs a harmless act with a destructive one. |
| 75 % | At most 3 exceptions, all shown on screen where they apply; no conflict of type (c) or (d); one key model, not two in parallel. |
| 100 % | No exception that a user could trip on; confirmed by a registry test that fails on a new collision. |

### C6 Density and use of space across sizes — 8

Measures: whether the pixels show what the job needs at 1024, 1440 and
1920 wide, at zoom 200 %, and at 2,000 sessions. Evidence: mockups at each
size; rows visible in the fleet list; empty area on the default screen;
line length of prose; what is dropped when narrow.

| Level | Anchor |
|-------|--------|
| 0 % | One size designed. |
| 25 % | Two sizes drawn; large fleets by paging only; claims about row counts not supported by the mockups. |
| 50 % | 1024 and 1440 drawn and sound; 2,000 sessions drawn; but 1920 or zoom 200 % is not drawn, or more than 25 % of the default screen is empty at one drawn size, or narrow drops information the decision needs. |
| 75 % | All four widths and 2,000 sessions drawn; no size wastes more than 15 %; prose lines ≤ 110 characters; narrow keeps everything the decision needs within one key. |
| 100 % | As 75 %, in real-renderer screenshots, including three panes and zoom 200 %. |

### C7 Recovery and undo — 7

Measures: getting back after a wrong act. Evidence: S7, S13; for each of
answer, skip, snooze, mute, archive, hand-off, close pane, approve, leave
settings: is there a way back, how many keys, how long is it offered.

| Level | Anchor |
|-------|--------|
| 0 % | No undo anywhere. |
| 25 % | Undo for one or two housekeeping acts; no way back to an item that left the stage. |
| 50 % | Undo for most housekeeping acts; a back stack for navigation; but no direct way back to the last answered item, or state is lost on restart. |
| 75 % | S7 and S13 within limit; every reversible act has a one-key undo while its notice shows; a list of recently handled items exists. |
| 100 % | As 75 %, at target, with a cancel window before an answer leaves, and verified in the app. |

### C8 Learnability and discoverability — 7

Measures: whether a new user can find every act without a manual, and an old
user can move over. Evidence: on-screen key hints at each size; the menu;
help; first run; how the old chords map.

| Level | Anchor |
|-------|--------|
| 0 % | Keys must be memorised. |
| 25 % | Help lists keys; the screen shows a few. |
| 50 % | Menu and per-object hints on screen; but hints lose their labels or are cut at a supported size, or the queue order is not explained, or there is no first-run path. |
| 75 % | Every act reachable by reading the screen at every width class; hints never contradict the object; first run and the move from the old layout are designed. |
| 100 % | As 75 %, confirmed with 3 or more new users completing S1, S6, S9 without help. |

### C9 Visual hierarchy and clarity — 7

Measures, on the mockups: does the eye land on the decision first; is
emphasis in proportion to importance; are related things close; is there
noise. Evidence: each PNG, judged at full size and at 25 % size.

| Level | Anchor |
|-------|--------|
| 0 % | No clear focal point. |
| 25 % | A focal point on one screen; others flat or noisy. |
| 50 % | The primary object stands out on every screen; but the loudest element on at least one screen is not the most important, or the question and its evidence are far apart, or a safety signal is weaker than decoration. |
| 75 % | At 25 % size the decision, the item kind and the interruption are still the three strongest things; one accent per meaning; no redundant chrome. |
| 100 % | As 75 %, in real-renderer screenshots in both themes. |

### C10 Accessibility — 7

Measures: contrast, non-colour signals, keyboard, pointer target size, zoom,
roles, timing. Evidence: computed contrast of the mockup tokens in both
themes (text ≥ 4.5, UI marks and boundaries ≥ 3); each state pair that
differs by colour only; smallest text; smallest target; timed behaviour;
proof that the renderer exposes roles.

| Level | Anchor |
|-------|--------|
| 0 % | Colour-only states; contrast not considered. |
| 25 % | Contrast targets stated; several failures in the drawn tokens; roles listed without proof. |
| 50 % | Full keyboard access; main states have shape and word; but at least two of: a text pair under 4.5, a state pair by colour only, text under 11 px, targets under 24 px, timed auto-change with no stated pause, roles unverified in the renderer. |
| 75 % | At most one of those; zoom 200 % keeps all functions; reading order and focus handling for menu and dialogs defined. |
| 100 % | None; tested with a screen reader on the real renderer. |

### C11 Renderer feasibility, performance risk, scope — 7

Measures: whether it can be built in Blitz inside the budgets, and at what
cost. Evidence: use of unsupported features; node count; per-frame work;
measurements; size of the plan; time with two layouts.

| Level | Anchor |
|-------|--------|
| 0 % | Needs features the renderer lacks. |
| 25 % | Feasible in principle; no budget analysis. |
| 50 % | Constraints listed and answered, benches planned; but no measurement or prototype in the renderer, at least one open layout risk with only a fallback, and a long period with two layouts. |
| 75 % | The riskiest two parts prototyped in the renderer with numbers; reading long content without scroll containers is solved; the plan reaches daily use in 3 phases or fewer. |
| 100 % | Built and inside every budget at 2,000 sessions. |

### C12 Empty, error and edge states — 5

Measures: the states that are not the happy path. Evidence: the state table;
which are drawn; check these ten: queue empty; filter hides the whole queue;
all sources down; item resolved elsewhere; send failed; long question or
more than 5 options; one item only and it is skipped; approve refused;
terminal dead; two Neil-itself items.

| Level | Anchor |
|-------|--------|
| 0 % | Happy path only. |
| 25 % | Fewer than 4 of the ten covered. |
| 50 % | 4–6 covered in text; one drawn. |
| 75 % | 7–9 covered, each with text and a key; at least 4 drawn; none gives a false "all clear". |
| 100 % | All ten covered and drawn in the real renderer. |

## 5. Addendum (after round 5): watched cloud sessions, no terminal

Added by the user's request: a cloud session Neil cannot follow (no terminal output). Weights unchanged. Scored from round 6 on. Source: `no-terminal.md` §D.

Fixture **F2** = fixture F with: 1,760 of the 2,000 sessions are watched
cloud sessions; 30 of the 40 asks are cloud (answer away), 10 are hosted;
the 2 oldest asks are cloud with a known question text; the third oldest is
a hosted yes/no ask; the cloud list is 12 s old; attach is offered for the
login. Counting rule: rubric §2, plus:

- Opening the browser = the key that opens it (1). Keys pressed inside the
  browser are not counted. Returning to the Neil window is not counted.
- "Opened" as an end state means: the session's claude.ai page was opened
  by Neil **and** the design shows the item as opened, not as answered.
- A drawn key that does nothing on the object in that state = the scenario
  is "failed" (dead key), whatever the count.

| # | Scenario | Start | End state | Target | Limit |
|---|----------|-------|-----------|--------|-------|
| S17 | Hand off the oldest ask (cloud) | Triage, F2 | its page is opened; the item is shown as opened; next item on stage | 1 | 2 |
| S18 | Hand off the 2 oldest asks, then answer the third (hosted, yes) | Triage, F2 | 2 pages opened, 1 answer delivered | 5 | 7 |
| S19 | After S18, back in Neil: one opened ask was not answered. See which | Triage | title and "still waits" of that ask visible | 0 | 2 |
| S20 | Put an opened item back in the queue (opened by mistake) | just opened | item back at its place, on stage | 1 | 2 |
| S21 | Read state, age of the last event, and PR check result of a running cloud session | Focus pane on it | all three visible, each with the age of the data | 0 | 1 |
| S22 | Find cloud session X among 2,000 and get to where it can be typed into | Triage, F2 | its page opened | 7 | 8 |
| S23 | A cloud ask arrives while typing in a hosted shell: hand it off, type again | terminal focus | page opened; item shown as opened; typing in the same shell | 3 | 5 |
| S24 | Answer the oldest ask that can be answered here (2 cloud asks are before it) | Triage, F2 | answer delivered | 4 | 6 |
| S25 | Archive 8 quiet cloud sessions next to each other | Sessions lens, F2 | archived in Neil, confirm done; the confirm says they keep running | 8 | 12 |

Design count for this document: S17 `o` = 1. S18 `o`, hold, `o`, hold, `y`
`Enter` = 6 (the hold is the audited rule; within limit). S19 = 0 (Line
`[opened]`, "Set aside" block). S20 `Ctrl+Z` = 1. S21 = 0. S22 `Ctrl+P`, 4
characters, `Alt+Enter` = 6. S23 `Ctrl+Shift+Enter` `o` = 2.5. S24 `g` `g`
`y` `Enter` = 4. S25 as S10 (unverified in round 4 for the same reason).

Timed checks:

| # | Check | Pass when |
|---|-------|-----------|
| T5 | Triage on an ask, 1 s glance: can I answer it here | readable without the action row, by a word and a place, not by colour |
| T6 | Any watched session: is this live | no block says "live"; every block of polled data shows the age of its source; a failed source is named within one glance of the count |
| T7 | No dead keys | on Triage, a Focus pane, a peek and the strip, for a watched session, every drawn key acts; no `t`, tail, answer key or "terminal" label |
| T8 | Cloud list down, hosted queue empty | the stage does not say "nothing needs you" without the qualifier and the age |

Criteria wording to extend (weights unchanged):

- C1: evidence "S1–S25"; the 75 % anchor "none unverified among S1–S7 and
  S17–S19".
- C3: 75 % adds "T5 and T6 pass".
- C5: count type (e) "a key drawn on an object on which it cannot act".
- C6: "at 2,000 sessions **in fixtures F and F2**"; an empty terminal or
  tail block counts as empty area.
- C12: add to the ten: cloud list down; ask with unknown question text;
  opened and still waiting; session with no link.


Note (2026-12-09): S6 and S22 targets are 7, not 6. The user decided that `Enter` in the find field acts only on a row chosen with `Up`/`Down` (stage-spec §9.6), which adds one `Down`.
