# Redesign round 2 — the Queue direction, stress-tested

Status: design only. Builds on `round1.md` (pick: direction A, Queue).
Mockups: `mockups/round2/` (demo data).

A first draft of this round was reviewed against the action table in
`crates/neil-ui/src/registry.rs`, `docs/UX.md`, `docs/SHELLS.md`,
`docs/WORKFLOWS.md` and the PR view. The review found 14 features with no
place, 11 interaction conflicts and 3 high render risks. §6 lists each one and
the change it caused. The design below already includes those changes.

## 1. The frame

Working name: **Stage**.

```
┌ Line (32 px) ─ Neil ▾ · mode · counts · profiles · next › … · usage ─┐
│                                                                      │
│  Stage: one of                                                       │
│    Triage  – one queue item: evidence | decision + facts             │
│    Focus   – 1–3 panes side by side                                  │
│    Lens    – a full-stage list with a peek                           │
│                                                                      │
│  each pane ends with an action row of key chips                      │
└──────────────────────────────────────────────────────────────────────┘
```

No tabs, no rail, no inspector column, no footer. At 1440×900 the stage is
1440×868: 96 % of the window against 55 % today.

### 1.1 The Line

One 32 px line, the only fixed chrome. Left to right:

| Segment | Content | Click |
|---------|---------|-------|
| `Neil ▾` | menu button | opens the menu (§3.2) |
| mode | TRIAGE, FOCUS, TERMINAL, INPUT, a lens name, READY | — |
| counts | `■ 4 need you  □ 2 stuck  ● 12 moving  ○ 45 quiet` | opens the Queue lens / Sessions lens |
| profiles | `Work · Personal ■ 1` (only with more than one profile) | profile picker |
| next | `next › title · repo · age › … › +3` | puts that item on the stage |
| usage | `5h 62% · 7d 31%` (amber ≥ 75, red ≥ 90) | Ledger lens |
| freshness | only when a source is stale | — |

- The Line is the only place fleet counts are shown ("a fact once"). The tab
  badge, rail section count, chip and inbox count are gone.
- Needs-you is a filled red square; stuck is a hollow yellow square. Shape
  differs, so the pair survives when the words are dropped.
- Drop order when narrow: next, quiet, moving, count words, usage 7d, other
  profiles. Mode, needs-you and stuck are never dropped.
- Toasts do not use the Line. They float under its right end (absolute, as
  today above the footer) and keep the clickable undo.
- The perf strip (`Ctrl+Shift+D`) sits under the Line when on.

### 1.2 Triage

Mockups: `01-triage-ask.png`, `02-triage-pr.png`, `10-triage-narrow-1024.png`,
`11-triage-light.png`.

- Pane head (44 px): position `1 of 6`, mark, title, repo · where · profile ·
  age · PR.
- Main column (flex): evidence for the item kind. Right column (400 px fixed):
  decision or readiness card, then facts.
- Action row: the keys that work on this item now.

| Item kind | Evidence (main) | Right column | Primary |
|-----------|-----------------|--------------|---------|
| Session question / permission | recap + session tail | decision card, facts, PR card | `y` `n` digit, `Enter` |
| Cloud "run locally" | what it asks, command (not run) | card: open local shell, hand off | `Shift+R` |
| Stuck (stalled, CI failed, conflict) | failing check output or last lines | reason card, facts | `f` fix CI…, `t` |
| PR to approve / review | description, files, commits | ready card, checks, review, policy tags | `Shift+A` approve… |
| PR of mine ready to merge | same | ready card | `Shift+M` auto-merge… |
| Workflow run failed / wants review | step list, output | run facts, sessions started | `l` log, `Enter` rerun… |
| Config changed by Claude | diff | keep / undo card | `Shift+K` keep, `Ctrl+Z` undo |
| Neil itself (safe mode, restart needed, integration needs a token, limit hit, resumable sessions) | what is wrong | the fix, as one action | per item |

Rules:

1. **The stage never changes by itself.** If the item is resolved elsewhere,
   a banner says so: "answered on claude.ai · `Enter` next". New arrivals only
   change the Line.
2. **Advance after delivery, not after the key.** An answer shows "sent ✓" in
   the card, holds for the guard time (0.8 s), then the next item is put on the
   stage. "Not sent — reason" stays on the item. Auto-advance is a preference
   (on in Triage by default; the existing toggle remains).
3. **A change of item kind is announced.** A kind banner sits under the head
   (`02-triage-pr.png`), and the guard hold doubles. `y`, `n`, digits and
   `Enter` do nothing on items that are not session questions.
4. **Approve keeps its own key.** `Shift+A`, then the confirm, pinned to the
   head sha, never for own PRs. Round 1 counted `y y`; that is withdrawn.
   The count is still two keys.
5. **Cloud items that Neil cannot answer are handed off.** After `o` (open on
   claude.ai) or the run-locally card, the item is marked "handed off" and
   leaves the queue until the session changes state.
6. `g` goes to the next item (this is also "skip"). A skipped item sleeps
   until its state changes or every other item has been shown.
7. Queue empty: the all-clear stage (`09-all-clear.png`): "Nothing needs
   you", the "while you were away" digest, what is moving now, start actions.
   The digest is not a queue item; it is marked seen after 1.5 s in focus.

### 1.3 Focus

Mockup: `03-focus-split.png`.

- One to three panes side by side. Fixed fractions only: 1; ½ + ½;
  ⅓ + ⅓ + ⅓. Two panes at most below 1600 px, one below 1100 px.
- A pane shows one object: a session (terminal with its shell tabs, or brief),
  a PR, a workflow run, or a lens.
- Pane head 28 px: pane number, mark, title, kind. Shell tab strip under it
  (`agent`, shells, `history`), as in `docs/SHELLS.md`; `t` enters the tab used
  last.
- Facts for a pane are a column inside it (280 px), off by default in Focus,
  on in Triage. Menu `i` toggles; `[` `]` page it by blocks as today.
- **Interruptions.** When a new item needs the person, the focused pane gets a
  26 px red strip under its head naming the session and the question. It is
  the only red on screen. It works in terminal focus because the menu chord
  does (§3.1).
- `g` pulls the next queue item into the current pane (pull, never push).

Terminal geometry: a session has one grid. It is resized only by a user act —
entering terminal focus, a split, a facts toggle, a window resize — debounced
150 ms. Triage advance never resizes: triage and single-pane focus share the
same main-column width, so the same session has the same grid in both.

Only the focused terminal is live. Other panes show a tail snapshot refreshed
at most once a second and only when its generation changed.

### 1.4 Lenses

Mockups: `05`–`08`.

A lens is a full-stage list that replaces a view. Lens head (36 px): title,
summary, `/` filter, layout note. `Enter` opens the row on the stage; `Esc`
returns to what was there. A lens can also sit in a Focus pane.

| Lens | Menu key | Replaces | Notes |
|------|----------|----------|-------|
| Queue | `q` | Inbox overlay, NEEDS YOU chips | every waiting item in buckets, marks, bulk snooze/mute; `Enter` puts it on stage; answers are sent only from the stage |
| Sessions | `s` | rail, table, archived drawer | see below |
| Pull requests | `p` | PRs view | same groups, `Shift+F` scope, `m` watched filter, approve-all with list confirm; charts in the peek |
| Workflows | `w` | palette-only workflows, Workflow log overlay, schedules | workflows, schedules, runs, step list, run output; new |
| Feed | `f` | Feed view + Updates drawer | subscription events, workflow runs, cloud routines; filter `f`; `Enter` goes to the session a run started |
| Artifacts | `a` | Artifacts drawer | quick look in the peek |
| Ledger | `l` | Ledger view | period keys move to `[` `]` |
| Diary | `d` | Diary view | unchanged content |
| Notices | `n` | Notification trace overlay | |
| Settings | `,` | Settings, capabilities, integrations hub, setup | sections as today; an unsaved draft is kept when leaving and shown in the Line as `settings: unsaved` |

**Sessions lens** (`05-lens-sessions.png`). The ranked list from the current
rail (sections, groups, folds, children, the 60 % attention budget) is laid
out as newspaper columns: it fills column 1, continues in column 2. One
paging offset, as today. Column width 330 px; one column below 1100, two from
1100, three from 1600. The rest of the width is a peek of the selected row:
verdict, terminal tail, facts. A glance needs no `Enter`.

- At 1440×900 this shows about 60 rows against 30 in the rail; at 1920 about
  100.
- All rail features keep working because the model is the same: marks
  (`Space`, `Shift+J/K`), bulk actions, groups (`Ctrl+N`, `Shift+G`, `F2`,
  reorder), fold `h`/`l`, stable order `s`, filter tokens, archived as a group
  at the end.
- `v` cycles layout: columns (default), by state, table.
- **By state** (`06-lens-sessions-state.png`) is direction C's board: group-by
  state, one column per state, peek strip below. Group and parent become a
  tag; reorder and stable order are off there, with the reason stated.

### 1.5 What replaces what

| Today | Stage |
|-------|-------|
| Top bar tabs 1–6 | menu `GO` column; `Ctrl+1..6` stay as aliases |
| Top bar chips (unread, archived, this profile, notices, updates) | filter tokens in lenses; Notices and Feed lenses; profile control in the Line |
| Left rail | Sessions lens; Line counts; `next` |
| Center pane (terminal, brief, table, zero) | Triage main column / Focus pane |
| Inspector | right column in Triage; facts column in a pane |
| Session info (`Shift+S`), why-trace (`w`), timeline | blocks of the facts column |
| Footer hints | action row in each pane; menu; `.` all actions |
| Footer mode badge, source ages | Line |
| Inbox overlay (`Shift+I`) | Triage + Queue lens |
| Updates drawer (`Shift+U`) | Feed lens |
| Artifacts drawer (`Shift+W`) | Artifacts lens |
| Archived drawer | Sessions lens, archived group |
| Palette (`Ctrl+P`) | command field in the Line (`/`); same items |
| New-session dialog (`Ctrl+K`) | unchanged dialog; menu `k` |
| Help (`?`) | unchanged; first page is the menu content |
| Setup, safe mode | Neil-itself queue items; screens hosted on the stage |
| Empty fleet | all-clear stage with the setup checklist |

## 2. The queue

One ordered list of everything that waits for the person, across all profiles
(the profile filter narrows it; each item shows its profile).

Classes and order:

1. **Neil itself** — always first: safe mode, config needs a restart,
   integration needs a token, usage limit hit, sessions to resume.
2. All others by **weighted wait**: `wait × weight`, weights asks 4, stuck 2,
   PRs 1, workflow runs 1, config changes 1. An ask that waited 5 minutes
   ranks with a PR that waited 20. Nothing starves: a PR waiting three days
   outranks a question asked a minute ago.

Also true:

- Snooze, mute and pin apply to every kind. Today they are session-only, so
  the overlay store gets an item key (kind + id).
- 40 items: head shows `1 of 40`; the Queue lens lists them all with the kind
  breakdown (`07-lens-queue.png`).
- The next item's detail is prefetched off the UI thread, so advance shows
  content, not a skeleton.
- Ended sessions' next steps (`o`, `f`, `a`) appear as a "ready" item only
  when a PR is open or checks finished; otherwise they stay in the Sessions
  lens.

## 3. Keys

### 3.1 Principle

1. Single keys act on the object in focus and mean one thing per object kind.
2. Everything else is two keys through one menu that is drawn on screen.
3. One chord reaches the menu from any mode, including terminal focus.

| Key | Meaning | Where |
|-----|---------|-------|
| `,` | menu | Normal mode |
| `Ctrl+Shift+Space` | menu | every mode, including terminal focus |
| `/` or `Ctrl+P` | find anything / run a command | everywhere but text and terminal |
| `.` | all actions for the object in focus | as round 3 |
| `g` | next queue item | Normal; menu `g` from the terminal |
| `Tab` / `Shift+Tab` | next / previous pane | Focus |
| `Esc` | back one layer | never sent away from a terminal in focus |
| `?` | help | |

`Space` stays "mark" in lists (and toggle / quick look where it is today). The
first draft used it as the leader; it has four other meanings, so it was
moved.

In terminal focus only these stay with Neil: `Ctrl+Shift+T` leave,
`Ctrl+Shift+V/C`, zoom, `Ctrl+Shift+Space`. Everything else goes to the PTY,
as today, plus one new chord.

### 3.2 The menu

Mockup: `04-leader.png`. Generated from the registry, like help. Four columns:

- **GO** — `q` queue, `s` sessions, `p` pull requests, `w` workflows, `f` feed,
  `a` artifacts, `l` ledger, `d` diary, `n` notices, `,` settings.
- **DO** — `g` next item, `k` new session…, `r` resume session…, `c` configure
  with Claude…, `b` browser check…, `u` run workflow….
- **PANES** — `v` split right, `x` close pane, `o` only this pane, `1 2 3` go
  to pane, `i` facts on/off.
- **NEIL** — `P` profile…, `t` theme, `+ −` zoom, `?` help, `h` what can I do.

Actions with parameters (anu post, Slack thread, attach, teleport, plugin
commands, CLI tools, feedback) stay in the command field, as in the palette
today. Typing a letter that is not a menu key moves the text into the command
field.

### 3.3 Scopes

The registry scope stays "view". A view id now names the kind of object or
lens in focus: a session on the stage uses the Sessions scope, a PR the PRs
scope, and so on. So:

- All current single keys keep their meaning on their object (`a` archive on a
  session, `a` address review on a PR).
- `[[bind]] view = "prs"` in user config keeps working.
- New ids: `queue`, `workflows`, `artifacts`, `notices`.

Every existing chord stays bound as an alias until the old layout is removed
(`Ctrl+1..6`, `Shift+U`, `Shift+I`, `Shift+W`, `Shift+N`, `Ctrl+K`, …). Each
opens the new place.

## 4. Stress test against jobs

| Job | Stage | Keys (was) |
|-----|-------|------------|
| See who needs me | Line; start-up lands on the oldest item | 0 (0) |
| Answer a question | read, `y` `Enter` | 2 (3) |
| Answer the next three | auto-advance | 6 (9) |
| Type a reply | `i` … `Enter` | same |
| Work in a terminal | `t`; leave `Ctrl+Shift+T` | same |
| Terminal next to its PR | `,` `v`, `,` `p`, `Enter` | 5 (not possible) |
| Start a session | `,` `k` or `Ctrl+K` | 2 (1) |
| Approve a ready PR | reaches the stage by itself; `Shift+A` `y` | 2 (≥ 4) |
| Approve all ready | `,` `p`, `Ctrl+Shift+A`, confirm | 4 (3) |
| What changed while away | all-clear stage, or `,` `f` | 0–2 (2–4, three places) |
| Find a session | `/` type `Enter` | same |
| Archive 8 stale | `,` `s`, marks, `a`, `y` | +2 |
| Run a workflow | `,` `w`, `j`…, `Enter` | 3+ (palette, typing) |
| Cost | Line pill; `,` `l` | same |
| Change a setting | `,` `,` | 2 (1) |

Slower by one or two keys: starting a session through the menu (the old chord
still works), bulk archive, settings. Faster: everything about attention, PRs,
workflows, and side-by-side work.

## 5. Stress test against size

**2000 sessions, 40 waiting, 23 stuck** (`05`, `06`, `07`).
- Default screen: one item. Cost does not depend on fleet size.
- Line: `■ 40 need you □ 23 stuck ● 212 moving ○ 1,725 quiet`.
- Sessions lens: 2,000 sessions as about 96 rows; attention budget and folds
  as in round 3; three pages by wheel.
- Rows on screen: at most 3 columns × 34 = 102 one-line rows plus the peek.
  Today: about 30. The view-model work stays O(visible rows); the budget bench
  gets a stage case (§7).

**Narrow.**
- Below 1100: one pane. Triage stacks: decision card above the evidence, no
  facts column (menu `i` swaps evidence for facts). Sessions lens: one column
  and the peek.
- Below 760: lens without peek; Line shows mode, `■ n`, `□ n`.

**Light theme** (`11-triage-light.png`): same tokens, same contrast tests.

**Pointer only.** `Neil ▾`, every Line segment, every key chip and every row
is a click target. Group reorder by drag stays in the Sessions lens.

**Multi-window.** Not possible today: one window per process, global statics.
The stage model makes it cheap later — a second window is a second stage on
the same queue — but it is its own phase, after the statics move into
per-window state and a check that dioxus-native can open a second root.

## 6. Review findings and what changed

High findings first. "Draft" is the first draft of this round.

| # | Finding | Change |
|---|---------|--------|
| 1 | `Space` leader collides with mark, mark-read, toggle, quick look | leader is `,`; `Ctrl+Shift+Space` everywhere |
| 2 | Terminal focus swallows the leader, `Tab`, `g`, `Esc` | one new reserved chord; `Esc` is never taken from the PTY |
| 3 | Approve could start with a repeated `y`/`Enter` after auto-advance | approve keeps `Shift+A`; kind banner; double hold; answer keys off on non-session items |
| 4 | No list of the queue; item 17 unreachable | Queue lens |
| 5 | Marks and bulk had no place in a one-item stage | marks and bulk live in lenses, unchanged |
| 6 | Groups, fold, reorder, stable order broken by a state board | Sessions lens default is the rail model in columns; by-state is an optional layout |
| 7 | Items missing from the queue (safe mode, integrations, limit hit, resumable, restart needed) | class "Neil itself" |
| 8 | Profiles had no slot | profile control in the Line; queue spans profiles |
| 9 | Ask class starves PRs, runs, config | weighted wait across classes |
| 10 | Cloud asks cannot be resolved in Neil and stick at the head | "handed off" state |
| 11 | Stage swaps while reading | the stage never changes by itself |
| 12 | Interruption in Focus is one number changing | red strip on the focused pane |
| 13 | PTY resize on every stage change | one grid per session; resize only on user acts |
| 14 | Release build merges identical components; stale panes | one `Pane` component with a kind enum, keyed by object id; release test extended |
| 15 | Three live terminals under full repaint | one live terminal; two panes below 1600 |
| 16 | Same key, several meanings on one stage | scope follows the object kind (§3.3) |
| 17 | `.` reused for facts | `.` stays "all actions"; facts is menu `i` |
| 18 | Toast displaces `next` | toasts float, as today |
| 19 | Needs-you and stuck had the same shape | hollow square for stuck |
| 20 | Updates drawer, artifacts, trace, archived had no home | Feed, Artifacts, Notices lenses; archived group |
| 21 | Settings draft lost on leaving | draft kept, shown in the Line |
| 22 | Digest as a queue item means the queue is never empty | digest belongs to the all-clear stage |
| 23 | "Slides in" needs transitions | no motion; content swap with the "sent ✓" hold |
| 24 | First run, safe mode land on a queue | Neil-itself items host the setup screens |

Borrowed from the rejected directions:

- From B (Deck): the on-screen key menu; side-by-side panes; `g` pulls into
  the current pane; digits go to panes.
- From C (Board): by-state layout of the Sessions lens; the peek, so a glance
  needs no `Enter`; `/` filters every column.

## 7. Blitz and budget check

| Concern | Answer |
|---------|--------|
| Layout primitives | flex rows/columns, fixed widths, absolute overlays for menu, command field, toast, dialogs. Nothing new. |
| No scroll containers | lenses reuse `fleet_window_at` with a column count; facts reuse `paging.rs`; evidence blocks (files, diff, run output) page by block |
| No ellipsis | titles cut in the view-model per column width, as today |
| Full repaint | fewer signals: the Line is one view-model struct written only when it changes; ages follow the "now" rule |
| Node count | Triage ≈ today's center + inspector minus the rail; lens ≤ 102 rows + peek; Focus ≤ 1 live terminal + 2 snapshots |
| Identical-function merge | one `Pane`, one `Lens` component; no per-kind wrappers; keys by object id |
| 2 ms at 2000 | new bench cases: queue build + order at 2000 sessions / 60 items; stage frame view-model; lens window at 3 columns. Same 2 ms assert. |
| 47 MB | no new dependency |
| No animation | none specified |
| Mixed 24/40 px rows in columns | greedy fill per column from one offset; if Blitz drifts, attention rows fall back to 24 px (round 3's fallback) |

## 8. Open for round 3

Final measures and tokens; the full key table; empty and error states for
each stage kind; accessibility roles; the phased plan and the layout switch.
