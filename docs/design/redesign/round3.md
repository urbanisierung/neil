> Superseded by `stage-spec.md`.

# Redesign round 3 — final specification: Stage

Status: ready to implement behind a switch. No round 4.
Builds on `round1.md` (pick) and `round2.md` (stress test). Mockups:
`mockups/round2/`. Plan: `PLAN.md`.

Where this document and round 2 differ, this one wins. Everything not named
here (dialogs, wizard, help, setup screens, brief blocks, decision card,
table, charts) keeps its current design and moves into a pane unchanged.

## 1. Model

| Term | Meaning |
|------|---------|
| Line | the one 32 px bar at the top |
| Stage | the rest of the window |
| Pane | a rectangle on the stage showing one object |
| Object | session, pull request, workflow run, config change, Neil item, or a lens |
| Lens | a full list: queue, sessions, pull requests, workflows, feed, artifacts, ledger, diary, notices, settings |
| Queue | the ordered list of objects that wait for the person |
| Stage kind | Triage (the queue's head in one pane), Focus (1–3 panes), Lens (one lens) |

State, all in the view-model:

```
Stage { kind: Triage | Focus | Lens,
        panes: [Pane; 1..=3], focus: usize, back: Vec<StageSnapshot /* ≤ 8 */> }
Pane  { object: ObjectRef, facts: bool, tab: ShellTab, facts_page: usize }
ObjectRef = Session(id) | Pr(id) | Run(id) | ConfigChange | NeilItem(kind)
          | Lens(LensId)
```

`Esc` pops `back`. Opening a row from a lens pushes. The stack is in memory
only.

## 2. Layout

Logical px; zoom scales everything (one-scale rule).

### 2.1 Width classes

| Class | Window width | Panes max | Triage | Sessions lens |
|-------|--------------|-----------|--------|---------------|
| compact | < 760 | 1 | stacked, no facts | 1 column, no peek |
| narrow | 760–1099 | 1 | stacked, facts by menu `i` | 1 column + peek |
| mid | 1100–1599 | 2 | main + 400 | 2 columns + peek |
| wide | ≥ 1600 | 3 | main + 440 | 3 columns + peek |

Pane positions depend on the window width and the pane count only.

### 2.2 Measures

| Part | Size |
|------|------|
| Line | 32 high; padding 0 12; segment gap 16 |
| Pane head (Triage) | 44 |
| Pane head (Focus) | 28 |
| Kind banner | 26 |
| Interrupt strip | 26 |
| Shell tab strip | 26 |
| Lens head | 36 |
| Action row | 36; chip gap 16 |
| Row, one line | 24 |
| Row, attention (two lines) | 40 |
| Triage right column | 400 mid, 440 wide |
| Facts column in a Focus pane | 280 |
| Lens list column | 330 |
| Peek strip (by-state layout) | 150 |
| Menu panel | 860 × ≤ 320, at left 8, top 36 |
| Command field | replaces the Line's middle; results panel 720 wide, ≤ 12 rows, under it |
| Toast | right 12, top 40; 360 wide |
| Pane divider | 1 px `--cv-border` |

### 2.3 The Line

Segments and drop order are in round 2 §1.1. Added here:

- Mode words: `TRIAGE`, `FOCUS`, `TERMINAL`, `INPUT`, `COMMAND`, `HELP`,
  `READY` (queue empty), or the lens name in capitals.
- `next` shows at most three items and `+n`. An item is title · short repo ·
  wait. It never shows the question (redaction rule: the Line is always
  visible).
- A count of zero is shown dim, not hidden (stable frame).
- Extra chips, only when true: `settings: unsaved`, `profile filter: Work`,
  `filter: …` (a lens filter is active), `stale: github 4m`.

### 2.4 Pane anatomy

```
head         mark · title · meta                       [n of m | pane no.]
kind banner  only for non-session items in Triage
tab strip    only for sessions with a terminal
strip        interrupt (red) or state (warn): at most one
body         main column            | right column (decision, facts)
action row   key chips, fitted to the pane width, always ends . , /
```

The action row is fitted with the existing `hints::fit` logic per pane width.
Order of chips: primary action, other object actions by registry rank, then
`.` `,` `/`.

## 3. Components

New components are few; most are existing ones in a new parent.

| Component | New? | Notes |
|-----------|------|-------|
| `Line` | new | one view-model struct `LineVm`; written only when changed |
| `Pane` | new | single component, `match` on object kind inside; keyed by `ObjectRef` |
| `ActionRow` | new | replaces footer hints; chips are buttons |
| `KindBanner`, `InterruptStrip` | new | static strips |
| `Menu` | new | which-key panel from the registry |
| `CommandField` | moved | palette input in the Line; same `palette.rs` |
| `LensList` | new | column flow over the existing row models; one component for all lenses |
| `Peek` | new | verdict + tail + facts; read-only |
| Decision card, brief blocks, terminal, shell tabs, table, charts, inspector blocks | existing | re-parented |
| Dialogs: new session, confirm, snooze, help, setup, hub | existing | unchanged |
| Toast | existing | new position |

## 4. Interaction

### 4.1 Start-up

1. Neil-itself items exist → Triage on the first.
2. Queue not empty → Triage on the head.
3. Otherwise → the all-clear stage.
The last lens is not restored at start; `ui.last_view` is read only by the
classic layout.

### 4.2 Triage rules

Round 2 §1.2 rules 1–7 are final. Timing:

| Event | Behaviour |
|-------|-----------|
| Answer key | option selected; `Enter` sends (two presses minimum, as today) |
| Sent | card shows `sent ✓`; hold 0.8 s; then advance if auto-advance is on |
| Next item is another kind | kind banner; hold 1.6 s; answer keys inert |
| Not sent | card shows `not sent — reason`; no advance |
| Item resolved elsewhere | state strip: `answered elsewhere · Enter next` |
| App-driven move of any sort | input guard 0.8 s (existing rule) |

### 4.3 Queue order

```
rank(item) = class 0 (Neil itself)  → first, by age
           | otherwise              → wait_seconds × weight, descending
weights: ask 4, permission 4, run-locally 4, stuck 2, pr 1, run 1, config 1
```

- Pinned items rank before unpinned in the same class.
- Snoozed, muted and handed-off items are out until their time or a state
  change.
- A skipped item (`g`) is out until its state changes or the queue has no
  other item.
- Ties: older first, then id. The order is recomputed on data change, not per
  frame; the item on stage keeps its place.

### 4.4 Focus rules

- `,` `v` splits: the new pane shows the Queue lens until something is opened
  in it. `,` `x` closes; `,` `o` keeps only the focused pane.
- `Tab` / `Shift+Tab` or `,` `1..3` move focus. Pointer click focuses.
- Opening an object that is already in a pane focuses that pane.
- Width class shrink closes panes from the right; they return to `back`.
- Layout (pane count and objects) is kept in memory per width class.

### 4.5 Lens rules

- `j`/`k`, arrows, `PgUp`/`PgDn`, wheel; `h`/`l` fold (tree) or column
  (by-state); `/` filter; `v` layout; `Space` mark; `Enter` open; `Esc` back.
- The peek follows the selection after 120 ms (existing detail-load rule).
- Lens state (selection, filter, layout, fold) persists per lens for the run.

### 4.6 Pointer

Every Line segment, chip, row, tab and pane head is clickable. Wheel routes by
pointer x to the pane or column under it. Drag is used only for group reorder
in the Sessions lens (keyboard alternative exists).

## 5. Keymap

Scope = the kind of the object or lens in focus (round 2 §3.3). Old chords
remain as aliases while the classic layout exists.

### 5.1 Global

| Key | Action |
|-----|--------|
| `,` | menu (Normal) |
| `Ctrl+Shift+Space` | menu (any mode, terminal included) |
| `/`, `Ctrl+P` | command field |
| `.` | all actions for the focused object |
| `g` | next queue item (into the focused pane) |
| `Shift+G` on the stage | previous queue item (in lenses it stays "move to group") |
| `Tab`, `Shift+Tab` | next / previous pane |
| `Esc` | back |
| `?` | help |
| `Ctrl+K` | new session |
| `Ctrl+T` | theme |
| `Ctrl+=` `Ctrl+-` `Ctrl+0` | zoom |
| `Ctrl+1..6` | lenses sessions, PRs, feed, ledger, diary, settings (alias) |

### 5.2 Menu

| Group | Keys |
|-------|------|
| GO | `q` queue · `s` sessions · `p` pull requests · `w` workflows · `f` feed · `a` artifacts · `l` ledger · `d` diary · `n` notices · `,` settings |
| DO | `g` next item · `k` new session… · `r` resume… · `c` configure with Claude… · `b` browser check… · `u` run workflow… |
| PANES | `v` split · `x` close · `o` only this · `1` `2` `3` go to · `i` facts |
| NEIL | `P` profile… · `t` theme · `+` `-` zoom · `?` help · `h` what can I do |

The menu is a mode: one key runs the entry and closes it; `Esc` closes; an
unbound printable key opens the command field with that character.

### 5.3 On an object

| Object | Single keys |
|--------|-------------|
| Session question | `y` `n` `1-9` `Enter` `i` |
| Session (any) | `t` terminal · `f` follow-up · `a` archive · `x` terminate · `p` pin · `m` mute · `z` snooze · `e` note · `w` why · `o` open · `[` `]` facts page · shells `Alt+T/W/H/1-5` |
| Pull request | `Shift+A` approve… · `Shift+M` auto-merge… · `f` fix CI… · `a` address review… · `s` start session… · `o` open |
| Workflow run | `Enter` rerun… · `l` log · `o` open file |
| Config change | `Shift+K` keep · `Ctrl+Z` undo · `d` diff |
| Lens rows | the view's current keys |

Changed from today: Ledger period `,` `.` → `[` `]`. `Tab` no longer cycles
views. `Space` unchanged. Nothing else moves.

## 6. Tokens

All current `--cv-*` tokens stay. Added:

| Token | Dark | Light | Use |
|-------|------|-------|-----|
| `--cv-line-h` | 32px | same | Line height |
| `--cv-info-bg` | #141c33 | #dfe6fb | kind banner |
| `--cv-info-fg` | #a9bcff | #24408f | kind banner text |
| `--cv-info-border` | #2a3a6b | #b4c3ee | kind banner border |
| `--cv-ok-bg` | #11261c | #dcf0e4 | ready card, `sent ✓` |
| `--cv-ok-fg` | #7fd6a8 | #17623f | |
| `--cv-ok-border` | #1f4a35 | #a9d5bd | |

Marks (8 × 8): needs you = filled red square; stuck = hollow yellow square,
1.5 px; moving = green dot; quiet = grey ring; review = blue dot; pending =
violet ring. The hollow square is new.

Type: unchanged (13/12/11; Triage title 16 semibold; all-clear headline 20).
Spacing and radius: unchanged.

Contrast: the new pairs go into `contrast.rs` tests — fg ≥ 7, dim/accent ≥ 4.5,
marks ≥ 3, both themes.

## 7. Motion

None. Blitz has no transitions and the design needs none. State changes are
shown by content: `sent ✓`, the kind banner, the 3 s "moved" tint (existing),
static skeleton blocks during the 120 ms detail load.

## 8. Accessibility

- Roles: Line `role=status` with an `aria-label` that reads the counts in
  words; pane `role=region` labelled by its title; lens list `role=listbox`,
  rows `role=option` with `aria-selected`; menu `role=menu`, entries
  `role=menuitem`; strips `role=alert` (interrupt) or `role=status`.
- Every chip is a button whose label is "key, action".
- Colour is never the only signal: each state has a shape and a word. The
  kind banner states the kind in words.
- Keyboard: every pointer action has a key; the menu lists them; `.` lists
  the object's actions; `?` searches all.
- Focus is always visible: 2 px accent inset ring on the focused pane, accent
  bar on the selected row.
- Zoom 80–200 %: width classes use logical px, so 200 % at 1440 behaves as
  720 (compact).

## 9. Empty and error states

Never a blank pane. Each state names what it is and one key.

| Where | State | Text | Key |
|-------|-------|------|-----|
| Stage | queue empty | "Nothing needs you." + digest + moving now | `k` new session |
| Stage | no sessions at all | "No sessions yet." + setup checklist | `k`, `,` `,` |
| Stage | safe mode | "Config has a problem — Neil started in safe mode." + reason | `Enter` open settings |
| Triage | item resolved elsewhere | "Answered elsewhere." | `Enter` next |
| Triage | not sent | "Not sent — {reason}." | `Enter` retry, `t` terminal |
| Triage | cloud item, cannot answer here | "This session can only be answered on claude.ai." | `o` open (hands off) |
| Triage | detail failed to load | "Could not load {what} — {reason}. Shown: last known." | `r` refresh |
| Pane | session ended | "Ended {age}." + next steps | `f` follow-up |
| Pane | terminal not attached | "Not attached." | `t` attach |
| Pane | PR head moved during approve | "Head changed to {sha}; nothing was approved." | `Shift+A` again |
| Lens | no rows | "{Lens} is empty." + what fills it | lens-specific |
| Lens | filter matches nothing | "No match for “{text}”." | `Esc` clear |
| Lens | source stale or failing | head note "github: last ok 4m ago — {error}" | `r` |
| Menu | key not bound | goes to the command field | — |
| Command field | no result | "Nothing found. `Enter` searches history." | `Enter` |
| Line | source stale | `stale: {source} {age}` chip | — |
| Feed | digest empty | "Nothing changed since {time}." | — |
| Workflows | none defined | "No workflows. They live in {dir}." | `c` create with Claude |
| Any | refused action | toast with the reason (existing rule) | — |

## 10. Safety review

Unchanged invariants, restated against the new frame:

- Answers leave only from a session item on the stage, through the fresh
  guard. Not from the Line, the menu, the command field, a peek, or a lens.
- `Enter` never sends on first press. Digits only select options.
- Approve: own key, confirm, sha-pinned, never own PR, never unattended.
  Approve-all only from the PR lens with the list confirm.
- The Line never shows question text or command text.
- Auto-advance never crosses an item kind without the banner and the long
  hold.
- Neil never runs what a cloud session asks; the run-locally card pastes.
- The GUI holds no PTY handle; panes read snapshots.

## 11. Not in this design

- Multi-window (later phase, see plan).
- Free pane resize, drag to split, saved named layouts.
- Any new data source. The queue is built from data Neil already has.
