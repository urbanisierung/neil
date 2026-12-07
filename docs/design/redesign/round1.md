# Redesign round 1 — study, three directions, pick

Status: design only. No product code changes. Demo data only.
Scope: the whole window, not one view. The earlier rounds in
`docs/design/ui-redesign/` re-ranked the rail and added the brief; they kept
the frame (top bar, rail, center, inspector, footer). This round questions the
frame.

## 1. What Neil is for

One person supervises many agent sessions (cloud and local `claude`), their
terminals, their pull requests, and the workflows and schedules around them.
The person is a dispatcher: most sessions need nothing, a few need a decision,
one or two are being worked in directly.

### 1.1 Core jobs, by frequency

| # | Job | Today (keys / steps) |
|---|-----|----------------------|
| 1 | See who needs me | glance: tab badge, rail NEEDS YOU, chip, inbox (same count 3–4 times) |
| 2 | Answer a waiting session | `g`, read, `y`/`n`/digit, `Enter` — then `g` again |
| 3 | Type into a session | `i` … `Enter`, or `t` to enter the terminal, `Ctrl+Shift+T` to leave |
| 4 | Start a session | `Ctrl+K`, 5 fields, `Enter` |
| 5 | Read what a session did | select the row, page scrollback, brief |
| 6 | Work in a terminal or shell | `t`, `Alt+T`, `Alt+1..5` |
| 7 | Review and approve PRs | `Ctrl+2`, `j`…, `Shift+A`, `y` (leaves the session being watched) |
| 8 | See what changed while away | rail order + `Shift+U` drawer + Feed view + Diary view |
| 9 | Housekeeping (pin, snooze, archive, group) | one key each, about 12 keys |
| 10 | Find a session | `/` or `Ctrl+P` |
| 11 | Cost and limits | usage pill, `Ctrl+4` |
| 12 | Configure (settings, workflows, config agent) | `Ctrl+,`, `c`, palette only for workflows |

### 1.2 Pain points in the current frame

1. **The frame is navigation, not work.** At 1440×900 the top bar (40), footer
   (28), rail (300) and inspector (280) leave 860×832 for the thing being worked
   on — 55 % of the window. The other 45 % is lists and labels.
2. **Six tabs split one flow.** A session, its PR, its checks, its workflow run
   and its updates live in five places (Sessions, PRs, Updates drawer, Feed,
   inspector). Approving a PR means leaving the session.
3. **Attention is shown four times and processed nowhere.** Tab badge, rail
   section, chip, inbox overlay all count the same items. Only `g` moves
   through them, and only for session questions. PRs to approve, failed
   workflow runs and config diffs are not in that queue.
4. **About 50 chords.** `Shift+U/W/N/I/S/O/D/R/X/T/L/M/G/P/A/Z/B/J/K`, `Alt+…`,
   `Ctrl+Shift+…`. The footer shows six of them. The same key means different
   things per view.
5. **Features with no home.** Workflows and schedules exist only in the
   palette. The config agent is behind `c`. Shell tabs, Narro, anu, artifacts
   each have a private key family.
6. **Overlays over panes.** Inbox, trace, help, hub, capabilities, workflow
   log are modal; drawers cover the inspector.
7. **One thing at a time.** One center pane. A terminal and a PR, or two
   terminals, cannot be seen together. No second window.
8. **Large fleets fit a 300 px column.** At 2000 sessions the rail shows about
   30 rows; the rest is fold lines and paging.

### 1.3 Rules a new design must keep

From `docs/UX.md` and the earlier rounds; these are not open for redesign.

- Red ("needs you") is the only loud thing. Colour is never the only signal.
- Keyboard first, pointer complete. Every key is discoverable from the screen.
- Never a blank pane; always a selection; honest state in words.
- Safety: answers only through the fresh guard; `Enter` never sends on first
  press; digits only pick answer options; approve always asks, is pinned to a
  head sha, never for own PRs, never unattended; Neil never runs what a cloud
  session asks for; secrets never shown.
- Logic lives in testable view-models; the GUI only draws.
- No per-frame cost that grows with the fleet (frame view-model < 2 ms at 2000
  sessions); release binary < 47 MB.
- Blitz subset: flexbox and absolute overlays. No grid, sticky, transforms,
  transitions, animation, scroll containers, or painted ellipsis. Every write
  to a signal repaints the whole window.

## 2. Paradigms surveyed

| Paradigm | Reference | Fit for Neil |
|----------|-----------|--------------|
| Attention / inbox-to-zero | Superhuman, Linear triage, GitHub notifications | Strong: job 1–2 and 7 are queue work |
| Keyboard-first, command-centric | Helix/Kakoune which-key, Raycast, Zed | Strong: fixes the 50-chord problem |
| Tiled panes | tmux, Zed, i3 | Good for job 3, 5, 6; weak for glancing |
| Spatial board / canvas | Kanban, tldraw, Figma | Good overview; free canvas is not possible in Blitz (no transform, no drag test) |
| Timeline / river | Activity feeds, git graph | Good for job 8 only |
| Focus modes | iA Writer, Arc | A mode, not a frame; combine with others |
| Conversational shell | Warp blocks, chat-first IDEs | Neil already hosts the conversations; a chat about chats adds a layer |

Three directions follow from the three strong rows. Timeline and focus mode are
kept as parts (the "while you were away" digest, the single-item stage).

## 3. Direction A — Queue

Mockup: `mockups/round1/a-queue.png`

**Concept.** The window shows one decision at a time, with its evidence, at
full width. Everything that needs the person — session questions and
permissions, stuck sessions, PRs ready to approve, failed workflow runs, config
diffs, the digest — is one ordered queue. The only chrome is one 32 px line:
fleet counts, the next items, usage. The fleet list is a lens opened on demand,
not a permanent column.

**Key interactions.**
- Start-up lands on the oldest item. `y`/`n`/digit + `Enter` answers and the
  next item slides in (0.8 s guard kept). `s` skips, `z` snoozes.
- `t` enters the item's terminal in place. `Esc` returns to the queue position.
- `/` finds anything (sessions, PRs, commands). `Space` lists all commands.
- Queue empty: the stage shows the fleet lens and the digest.

**Pros.** Job 1–2 and 7 cost the fewest keys of any option. 96 % of the window
is content. One place for attention; the four duplicate counters go. Few DOM
nodes (one item) — cheapest to paint. Easy to learn: read, answer, next.

**Cons.** Weak for working in a terminal next to something else. The fleet is
out of sight unless the lens is open; people who like to watch the fleet lose
ambient view. Needs a real unified queue model (new logic).

**Blitz feasibility.** High. Two flex columns and one line. No lists to page in
the default state.

## 4. Direction B — Deck

Mockup: `mockups/round1/b-deck.png`

**Concept.** No fixed regions. The window is tiled panes; each pane shows any
object (terminal, brief, PR, list). A command line at the bottom is the only
chrome. One leader key (`Space`) opens a which-key menu, so commands are found
by reading, not remembered.

**Key interactions.**
- `Space` then one letter: `s` sessions list, `p` PRs, `w` workflows,
  `v` split right, `h` split down, `q` close pane. Digits jump to panes.
- `t` focuses the terminal in the current pane. `g` loads the next needs-you
  item into the current pane.
- Layouts are saved per window size.

**Pros.** Best for jobs 3, 5, 6: terminal next to PR next to brief. The leader
menu replaces about 40 chords with two-key sequences that are shown on screen.
Experts get a workspace they shape.

**Cons.** The person must build the layout before it is useful; empty panes on
first start. Attention is a number in the corner again. Several live terminals
multiply repaint cost (Blitz repaints the whole window on every write). Pane
resize by pointer drag cannot be tested under Xvfb. Hardest to learn.

**Blitz feasibility.** Medium. Nested flex is fine; pane sizes must be fixed
steps (halves, thirds), keyboard-resized. Cap the pane count.

## 5. Direction C — Board

Mockup: `mockups/round1/c-board.png`

**Concept.** The fleet is a board. Columns are the stages a session moves
through: needs you, stuck, moving, ready for review, quiet. Cards move left to
right as work proceeds. A peek strip at the bottom shows the selected card's
terminal tail and keys.

**Key interactions.**
- `h`/`l` move between columns, `j`/`k` between cards. A needs-you card expands
  in place to show the options. `Enter` opens the session full-window.
- `/` filters all columns at once.

**Pros.** Best glance: the shape of the fleet is visible in one look, and uses
the full width (5 columns ≈ 60–100 items against 30 rail rows). Familiar
(kanban).

**Cons.** Still a list view — work happens after `Enter`, in a second screen.
Cards cost 2–3× the height of a row; quiet sessions need a compact form. Five
windowed columns means five paging states and the most nodes on screen.
A session's detail gets 150 px.

**Blitz feasibility.** Medium-high. Flex columns with fixed card heights,
windowed per column. No drag; moves are state changes, not gestures.

## 6. Scores

Scale 1–5, 5 best. Weights reflect the brief: productive work first.

| Criterion (weight) | Today | A Queue | B Deck | C Board |
|--------------------|-------|---------|--------|---------|
| Productivity: work done per session of use (×3) | 3 | 5 | 4 | 3 |
| Efficiency: keys per core job, glance (×3) | 3 | 5 | 3 | 4 |
| Learnability (×2) | 3 | 5 | 2 | 4 |
| Blitz feasibility (×2) | 5 | 5 | 3 | 4 |
| Performance at 2000 sessions (×1) | 4 | 5 | 3 | 3 |
| **Weighted total (max 55)** | **38** | **55** | **35** | **40** |

Keys per job (after app start, item not yet selected):

| Job | Today | A | B | C |
|-----|-------|---|---|---|
| Answer oldest question | `g` `y` `Enter` = 3 | `y` `Enter` = 2 | `g` `y` `Enter` = 3 | `y` `Enter` = 2 |
| Answer the next 3 | 9 | 6 | 9 | 6–9 |
| Approve a ready PR | `Ctrl+2` `j`× `Shift+A` `y` ≥ 4 | `y` `y` = 2 (in queue) | `Space p` `j`× `a` `y` ≥ 5 | `l`× `j`× `Enter` `a` `y` ≥ 5 |
| Terminal + PR side by side | not possible | not possible | `Space v` `Space p` = 4 | not possible |
| See fleet shape | glance (30 rows) | glance (counts) / 2 keys (lens) | 2 keys | glance (all) |
| Open workflows | palette, typing | `Space w` = 2 | `Space w` = 2 | palette |

A wins the frequent jobs. Its two gaps are named: no side-by-side, and the
fleet is counts only until a lens opens.

## 7. Pick

**Direction A, Queue**, as the frame. Reasons:

1. It matches the product rule "attention is the product" literally: the
   default screen is the thing that needs the person, not a list of things.
2. Fewest keys for the jobs done most often, and it puts PRs, workflow results
   and config diffs into the same flow as session questions.
3. Cheapest in Blitz and at 2000 sessions: the default screen has no fleet
   list at all.
4. It is the largest change from "sidebar, navbar, footer" that is still easy
   to learn.

Round 2 will take two parts from the rejected directions to close A's gaps:

- From **B**: the `Space` leader with an on-screen which-key menu, and a small
  number of side-by-side panes for focus work.
- From **C**: the stage columns as the fleet lens, so the fleet uses the full
  width when it is asked for.

Open questions for round 2: where each current view goes; what the queue
contains and in what order; how terminals and shells live in it; what 2000
sessions and 40 waiting items look like; what replaces the footer's key hints;
multi-window.
