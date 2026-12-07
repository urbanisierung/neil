> Superseded by `stage-spec.md`.

# Redesign round 4 — Stage, gaps closed

Where this differs from round3.md, this wins.

Status: design only. Input: `scores.md` (51/100, gaps G1–G17) and `rubric.md`
(not changed). Mockups: `mockups/round4/` (demo data; Chrome PNGs and Blitz
PNGs in `blitz/`). This round does not score itself.

Everything not named here keeps its round 3 design.

## 0. What changed, in one table

| Gap | Decision | Section |
|-----|----------|---------|
| G2 | `Enter` on the stage sends an answer and does nothing else | §1 |
| G3 | The advance pushes `back`; `Esc` returns to the answered item; a Handled list exists | §2 |
| G4 | The strip is a fixed 26 px status strip; two chords; a short pane answers in place | §3 |
| G5 | The action row and the card are built from the real answer set; nothing is selected at start | §4 |
| G6 | `/` finds inside the pane, `Ctrl+P` finds anything; `Ctrl+Z` has one meaning; start chips show real chords | §5 |
| G7 | No menu key equals a key that confirms something; archive and terminate confirm on the stage; "previous item" is `Esc` | §5 |
| G9 | One total, one fixture, kind and age on every queue reference; review is a Line state | §6 |
| G10 | 1920, three panes, 1024, 760 and 200 % drawn; wide Triage gets a third column; the lens shows 99 rows at 1440 | §7 |
| G8 | Tokens fixed and computed; six different mark shapes; 11 px minimum; 24 px targets; no forced timing | §8 |
| G11, G12, G13, G14, G15, G17 | Smaller changes | §9 |
| G1 | Mockups also rendered through Blitz (`tools/blitz-shot`) with node counts | §12 |

## 1. G2 — `Enter` has one job on the stage

Decision: on a stage item, `Enter` sends the selected answer or the typed
reply of a session question. It does nothing on any other item. In lists,
dialogs and the command field `Enter` still opens or accepts the selected row.

Why: the send key was also rerun, retry and "next". A habit `Enter` after an
advance could then start a workflow.

Spec changes:

| Was (round 3) | Now |
|---------------|-----|
| Workflow run: `Enter` rerun… | `Shift+R` rerun…, then a confirm that names the workflow and what it starts. `Enter` is inert on a run. |
| Not sent: `Enter` retry | Text: "Not sent — {reason}. Nothing was delivered. Select again." The selection is cleared. Retry is the same two presses as a send. |
| Answered elsewhere: `Enter` next | Text: "Answered elsewhere." Key: `g` next. |
| Safe mode item: `Enter` open settings | `o` open the fix. `o` is the primary key of every Neil-itself item. |
| Confirm dialogs | Accept `y` only. `n` and `Esc` cancel. `Enter` does nothing in a confirm. |
| Config change: `Ctrl+Z` undo | `Shift+X` discard change…, with a confirm. `Ctrl+Z` is only "take back my last act" (§5). |

The reducer fuzz test of PLAN.md covers all six item kinds: for any key
sequence without a `Shift` chord, no approve, merge, rerun, discard, archive
or terminate command is produced.

## 2. G3 — recovery after a mis-answer

Decision: an answer cannot be taken back, so the design makes the way back to
the session two keys long and keeps it for as long as the person needs it.

Mockups: `04-recovery-notice.png`, `05-recovery-back.png`,
`11-lens-queue.png` (Handled).

Spec changes:

1. Every advance (after a send, `g`, snooze, archive, hand-off) pushes the
   item that left onto `back`. `Esc` returns to it.
2. After a send the notice says: `sent  y to {title} · delivered   Esc go back
   to it`. For numbered options it says `option 2`. It never shows the option
   text. The notice sits at right 12, top 4 under the Line, 400 × 36.
3. `Esc` puts the answered item on the stage in the **handled** state: green
   pane head with the boxed word `HANDLED`, "answered 14s ago", the card "You
   answered" with the sent option marked `sent`, and the live tail. Answer
   keys are off. Keys: `i` reply to correct it, `t` terminal, `g` back to the
   queue.
4. The Queue lens ends with a **Handled** bucket: the last 20 acts (sent,
   approved, snoozed, skipped, archived, handed off), newest first, each with
   what undoes it. `Enter` opens the item in the handled state. The bucket is
   not in any count. It is kept over a restart (`ui.handled`, 20 entries; no
   question or answer text is stored, only item key, act and time).
5. The stage kind, the item on stage and the open lens are stored on exit
   (`ui.last_stage`) and restored at start, after Neil-itself items.
6. The notice is not the only way back. It goes away at the next act, not
   after a time. `Esc` works as long as the item is on `back` (8 deep).

S7: `Esc` `i` = 2.

Not done: a cancel window before the answer leaves. It would delay every
answer to protect a rare one. Open for round 5 as a preference.

## 3. G4 — interruptions in a terminal

Mockups: `06-terminal-arrival.png`, `07-terminal-answer-here.png`,
`08-terminal-returned.png`, `09-strip-states.png`, `10-menu-arrival.png`.

### 3.1 The status strip

Every pane that shows a terminal has a 26 px strip under the tab strip. It is
always there. So the terminal grid never changes when something arrives.

| State | Content | Style |
|-------|---------|-------|
| idle | tab · directory · grid size · `live`; right: `nothing new since {time}` | plain, faint |
| scrolled back | `scrolled back {n} lines`; `End` live | plain |
| new ask, permission, run-locally | boxed `ask` with the filled square · title · repo · age · `+n more` | red ground, 2 px red boundary |
| new stuck | boxed `stuck` with the hollow square · title · reason class | yellow boundary |
| Neil itself | boxed `Neil` · title | blue boundary |
| quiet arrivals (PR, run, config) | idle text; right: `since {time}: +1 PR · +1 run` | plain |
| put off | idle text; right: square · `2 put off · oldest 6m` · chord | plain |
| open below | the item · "open below · the terminal keeps running" · `Esc` | red |
| sent, returned | `sent  y to {title} · delivered · keys go to the terminal again` | green boundary |
| not sent | `not sent · {title} · {reason} · nothing was delivered` | red |

Rules:

- One state at a time. Order when several apply: open below, not sent, new
  ask, new stuck, Neil itself, sent, put off, scrolled back, idle.
- The strip never shows the question, an option or a command. It names the
  kind, the title, the repository and the age. A terminal pane is what people
  share on a call.
- Several arrivals: the oldest of the new ones is named; `+n more` counts the
  rest. When the named one is handled or put off, the next one is named.
- Drop order when the pane is narrow: repository, the word "here", age.
  The kind tag, the title and both chords are never dropped. (At a third of
  1920 the pane is 640 wide; see `16-focus-three-panes-1920.png` for idle.)
- Only asks, stuck and Neil-itself items take the strip. A new PR, run or
  config change adds to the right end of the idle strip and to the Line.

### 3.2 Keys in terminal focus

Neil keeps six chords. All others go to the terminal.

| Chord | Action |
|-------|--------|
| `Ctrl+Shift+T` | leave the terminal |
| `Ctrl+Shift+Space` | menu |
| `Ctrl+Shift+Enter` | open the item that the strip names, here (new) |
| `Ctrl+Shift+Z` | later: put the strip's item off (new) |
| `Ctrl+Shift+C`, `Ctrl+Shift+V` | copy, paste |

Zoom chords stay as today. The two new chords do nothing when the strip names
no item and no item is put off. A legacy terminal program cannot see
`Ctrl+Shift` chords as distinct keys, so nothing is taken from it.

The menu shows the same item as its first band, with plain keys: `Space`
answer here, `z` later (`10-menu-arrival.png`). The menu's `g` is still "next
item in the queue" (the head). The strip's chord always means the item that
the strip names. The two are not the same item and no longer share a label.

### 3.3 The short pane ("answer here")

`Ctrl+Shift+Enter` puts the named item on the stage as a short pane over the
top rows of the focused pane.

- It is a stage pane: the same `Pane` component, the same reducer path, the
  same guard. State: `Stage.inset: Option<Pane>`. It is not the menu, a peek
  or a lens. Safety invariant 1 of round 3 §10 holds unchanged.
- Position: absolute, top = under the strip, full pane width. Height: head
  28 + body (6 tail lines, decision card 330 wide) + action row 36; about
  320. It covers terminal rows. It does not resize the grid. The terminal
  keeps running below it.
- Mode word in the Line: `Answer`. Keys are the item's own keys (`y` `n` or
  digits, `Enter`, `i`, `z`), plus `Space` full pane and `Esc` back to the
  terminal.
- Opening it is the person's act, so the answer keys are live. The guard is
  issued at each keypress, as today.
- After delivery: the short pane closes, terminal focus returns, the strip
  says `sent`. This return is app-driven, so the 0.8 s input hold applies to
  the terminal too: keys pressed in the hold are dropped, not queued. A
  second `Enter` or a second `y` cannot reach the shell.
- With the preference "wait for a key" (§8.4) the short pane stays with
  `sent` until `Esc`.
- `Esc` closes it without an answer. The strip keeps naming the item.
- `Space` grows it to the whole pane and pushes `back`. `Esc` then returns to
  the terminal view, with terminal focus.
- For a stuck item or a Neil-itself item the short pane shows the reason
  card and that item's keys. For a PR it shows the ready card; `Shift+A`
  with its confirm works there, because it is a stage pane.

### 3.4 Later

`Ctrl+Shift+Z` (or menu `z`) puts the named item off. The item stays in the
queue at its rank; nothing is snoozed. The strip returns to idle and shows
`{n} put off · oldest {age}` with the filled square at its right end until
the items are handled. It never comes back by itself.

### 3.5 Getting the terminal back

`StageSnapshot` gains `term_focus: bool`. `Esc` to a snapshot that had
terminal focus restores terminal focus. This is the person's act, so there
is no hold.

So from terminal focus:

- S5: `Ctrl+Shift+Enter` `y` `Enter`, hold = 1.5 + 1 + 1 + 1 = 4.5.
- S4: `Ctrl+Shift+Space` `p` `j` `j` `Shift+A` `y` `Esc` = 7.5. The PR lens
  opens with the selection on the first row of "ready to approve", its first
  group. `Shift+A` on a lens row is the PR view's existing approve with its
  confirm. `Esc` restores the terminal pane and terminal focus.

## 4. G5 — the answer path is drawn as it works

Mockups: `01-triage-ask-yesno.png`, `02-triage-ask-options-selected.png`.

- The action row and the card are generated from the item's answer set. A
  yes/no question shows `y yes` `n no`. A numbered question shows `1–3
  choose`. Never both. `y` and `n` do nothing on a numbered question.
- Nothing is selected when an item arrives. The card says: "**Nothing
  selected.** `y` or `n` selects. Nothing is sent yet." The `Enter send` chip
  is drawn dim and is inert.
- After a selection the card says in words what will leave: "Will send **2 ·
  Dedicated chart palette, 8 hues** to Dark mode — `Enter` send, `Esc`
  clear". The selected option has a 2 px accent boundary and the word
  `selected`.
- `Esc` clears a selection first. With no selection it goes back.
- Chips are dropped whole, from the end of the rank order. A chip never loses
  its label. When chips are dropped, the `.` chip says how many: `all actions
  (+3)`. `.` and `,` are never dropped; `Ctrl+P find` is dropped first.
- A yes/no question lays its two options side by side (34 high). Numbered
  options are stacked, at most 5 visible; more than 5 page with `[` `]` and
  the card says `1–5 of 8`. An option longer than the card is cut in the
  view-model with `…`; the "Will send" line and `.` show it in full.

## 5. G6, G7 — one key model

### 5.1 Rules

1. A lower-case key on an object is reversible, or opens a dialog, or (for
   `a` archive and `x` terminate on the stage) opens a confirm that names
   the session.
2. Every act with an effect outside Neil that Neil cannot undo has a `Shift`
   key and a confirm that names the object: approve, auto-merge, rerun,
   discard a config change, run locally.
3. `Enter` on the stage only sends (§1). `g` is the only "next".
4. The menu never sends, approves, deletes, archives or terminates. Its keys
   go somewhere, open a dialog or arrange panes.
5. No menu key is `a`, `x`, `y` or `n`. So a `,` that did not register can
   at worst open a confirm or select an option; it cannot act.
6. `/` finds inside the pane in focus. `Ctrl+P` finds anything, anywhere.
7. `Ctrl+Z` takes back my last housekeeping act. It has no other meaning.

### 5.2 Global (Normal mode)

| Key | Action |
|-----|--------|
| `,` | menu |
| `Ctrl+Shift+Space` | menu, from every mode |
| `Ctrl+P` | command field: find anything, run a command |
| `/` | find inside the focused pane: filter a lens; search a session's tail or terminal (was `Ctrl+F`, which stays); search a diff or a log |
| `.` | all actions for the focused object |
| `g` | next queue item, into the focused pane |
| `Esc` | back one layer: clear a selection, close a short pane, pop `back` |
| `Ctrl+Z` | take back my last housekeeping act (snooze, mute, pin, skip, archive, hand-off, close pane) |
| `Tab`, `Shift+Tab` | next, previous pane |
| `?` | help |
| `Ctrl+K` | new session… |
| `Ctrl+T` | theme |
| `Ctrl+=` `Ctrl+-` `Ctrl+0` | zoom |

Removed: `Shift+G` "previous queue item" (use `Esc`; `Shift+G` is only "move
to group" in the Sessions lens). `/` as the command field. `Ctrl+1..6` and
the other old chords are aliases only while the classic layout is the
default; an alias is dropped where it would shadow a Stage key (`Shift+U`,
`Shift+I`, `Shift+W`, `Shift+N`, `Shift+O`, `Shift+A`, `Shift+M` on
sessions).

### 5.3 Menu (after `,` or `Ctrl+Shift+Space`)

| Group | Keys |
|-------|------|
| arrival band (only when the strip names an item) | `Space` answer here · `z` later |
| GO | `q` queue · `s` sessions · `p` pull requests · `w` workflows · `f` feed · `l` ledger · `d` diary · `,` settings |
| DO | `g` next item in the queue · `k` new session… · `r` resume session… · `u` run workflow… · `e` edit config with Claude… |
| PANES | `v` split right · `o` related beside · `c` close pane · `1` `2` `3` go to pane · `i` facts on / off |
| NEIL | `P` profile… · `t` theme · `?` help · `h` what can I do |

Changed: `x` close → `c`. `o` only this pane → cut (close is at most two
times `,` `c`). `a` artifacts and `n` notices → no menu key; type the name
(any key that is not a menu key opens the command field with that letter).
`c` configure → `e`. `b` browser check → back to the session key `b`, as
today. Zoom is cut from the menu (the chords exist).

### 5.4 On a stage object

| Object | Keys |
|--------|------|
| Session question, yes/no | `y` `n` select · `Enter` send · `Esc` clear · `i` reply |
| Session question, numbered | `1`–`9` select · `Enter` send · `Esc` clear · `i` reply |
| Run-locally request | `Shift+R` open a local shell with the command pasted, not run · `Shift+X` skip… · `Ctrl+Enter` send the result (all as today) |
| Session (any) | `t` terminal · `f` follow up… · `a` archive… · `x` terminate… · `p` pin · `m` mute · `z` snooze · `e` note · `w` why · `b` browser check… · `o` open elsewhere · `Shift+O` its PR beside · `[` `]` facts page · `PgUp` `PgDn` evidence page · shells `Alt+T/W/H/1-5` |
| Pull request | `Shift+A` approve… · `Shift+M` auto-merge… · `f` start a session on it… · `d` diff · `o` open on GitHub · `Shift+O` its session beside · `p` `m` `z` · `PgUp` `PgDn` |
| Workflow run | `Shift+R` rerun… · `l` log · `f` start a session on it… · `o` open file · `Shift+O` its session beside · `p` `m` `z` |
| Config change | `Shift+K` keep · `Shift+X` discard change… · `d` diff · `z` |
| Neil item | `o` open the fix · `z` |
| Handled item | `i` reply · `t` terminal · `g` back to the queue; the key of the act undoes it where it can (`z` wakes, `m` unmutes, `a` restores) |

Changed: PR `a` address review… and `s` start session… and `f` fix CI… are
one key, `f`. It opens the new-session dialog with "fix CI" or "address
review" chosen from the PR's state. So `f` means "give Claude more work on
this" on every kind, and `a` exists only on sessions. `a` and `x` confirm on
the stage ("Archive Rotate auth tokens? `y`"). In a lens a single archive
keeps today's rule (no confirm, `Ctrl+Z`); marked rows confirm with a list.
The session keys `Shift+A` (auto-advance) and `Shift+M` (memory) have no key
in the Stage layout; they are in `.` and the command field.

### 5.5 In a lens

| Key | Action |
|-----|--------|
| `j` `k` arrows `PgUp` `PgDn` | move |
| `h` `l` | fold, unfold; column in the by-state layout |
| `Enter` | open the row on the stage |
| `Space`, `Shift+J`, `Shift+K` | mark, mark range |
| `/` | filter; the selection follows the first match; `Enter` in the field opens it |
| `v` | layout |
| `s` | sort: Queue lens rank / age / kind; Sessions lens stable order |
| `t` `a` `z` `m` `p` `u` `c` `r` | as on the object or as today in the view (terminal, archive, snooze, mute, pin, unread, collapse, refresh) |
| `Shift+A`, `Shift+M`, `Ctrl+Shift+A` | PR lens only: approve…, auto-merge…, approve all… (list confirm) |
| `Shift+G`, `Ctrl+N`, `F2`, `Alt+J/K` | Sessions lens only: groups, as today |
| `Shift+F` | PR lens: scope, which now includes "watched" (`m` is mute there too) |

### 5.6 Text fields

| Field | Keys |
|-------|------|
| Reply | type · `Enter` send · `Esc` cancel |
| Command field | type · `Enter` open · `Alt+Enter` open in its terminal · `Shift+Enter` open beside · `Esc` close |
| Filter | type · `Enter` open the first match · `Down` to the list · `Esc` clear |

### 5.7 Check: one key, one meaning across an advance

After an advance the object kind can change. This table lists every key that
is live on more than one stage kind, and every key that acts.

| Key | Session | PR | Run | Config | Neil | Same meaning? |
|-----|---------|----|-----|--------|------|---------------|
| `y` `n` digits `Enter` `i` | answer path | — | — | — | — | one kind only; inert elsewhere |
| `t` `e` `w` `b` | session acts | — | — | — | — | one kind only |
| `a` | archive… (confirm) | — | — | — | — | one kind only |
| `x` | terminate… (confirm) | — | — | — | — | one kind only |
| `f` | follow up… | start a session on it… | start a session on it… | — | — | yes: a dialog that gives Claude work |
| `d` | — | diff | — | diff | — | yes |
| `l` | — | — | log | — | — | one kind only |
| `o` | open elsewhere | open on GitHub | open file | — | open the fix | yes: open, nothing changes |
| `Shift+O` | PR beside | session beside | session beside | — | — | yes |
| `p` `m` `z` | pin, mute, snooze | same | same | `z` | `z` | yes; `Ctrl+Z` takes each back |
| `g` `.` `,` `Esc` `Ctrl+Z` `Ctrl+P` `/` | global | global | global | global | global | yes |
| `Shift+A`, `Shift+M` | — | approve…, auto-merge… | — | — | — | one kind only; confirm |
| `Shift+R` | run-locally: paste, do not run | — | rerun… (confirm) | — | — | one verb ("run"), two objects; neither runs on this press |
| `Shift+X` | run-locally: skip… | — | — | discard change… | — | one verb ("drop this request"); both confirm |
| `Shift+K` | — | — | — | keep | — | one kind only |

Result: no lower-case key has two meanings on the stage. No key is harmless
on one kind and acts on another. Two `Shift` keys have one verb on two
kinds; both are gated on each.

Bare key against menu key (type b). The menu is a second, drawn key set, so
letters repeat: `s` `p` `w` `f` `l` `d` `k` `r` `u` `e` `v` `o` `c` `i` `t`
`h` and `1`–`3` mean something else after `,`. All menu entries are of one
risk class (rule 4) and none uses a key that confirms or selects an answer
(rule 5). `g` and `z` mean the same bare and in the menu.

Lens against stage (type a): `l` unfold / log, `s` sort / —, `u` unread / —,
`c` collapse / —. All harmless on both sides. A lens never advances by
itself.

Registry tests to add (they fail on a new collision):

1. One chord, one action per scope.
2. A chord bound in two object scopes must have the same `verb` tag, or both
   bindings must be of class `harmless`.
3. No menu key equals a chord whose class is `confirm` or `answer` in any
   scope.
4. Every action of class `outside-effect` has a `Shift` chord and a confirm.
5. `Enter` is bound on the stage only to `answer_enter`.

## 6. G9 — counts agree

Decision: the queue has one total. Every place derives from it.

The Line, left to right (mid width, `01-triage-ask-yesno.png`):

```
Neil ▾  Triage | 75 waiting · oldest 2d  ■ 40 asks  □ 23 stuck  [PR] 9  [run] 2  [config] 1
       | ● 212 moving  = 311 review  ○ 1,414 quiet | next [■ ask] Bump dependencies · web · 1d › +73 | 5h 62% · 7d 31%
```

| Rule | Text |
|------|------|
| Total | `{n} waiting · oldest {age}`. `n` = asks + stuck + PRs + runs + config (+ Neil items). It equals the `m` of `n of m` in the pane head and the total in the Queue lens head. |
| Kinds | Each kind with its count. Session kinds carry their mark; other kinds are a boxed word. A zero is drawn dim, not hidden. |
| Fleet | moving, review, quiet. With asks and stuck they sum to the session count in the Sessions lens head. Review is a Line state. |
| Profiles | `Work 61 · Personal 14`, from 1600 wide. They sum to the total. |
| `next` | Each entry: kind tag · title · repo · wait. Then `+n`: total − on stage − shown. One entry at mid, two at wide. |
| Filter | With a profile filter: `0 of 14 waiting` and the chip `profile filter: Work`. `n of m` uses the filtered `m`. |
| Mode word | Plain bold text, 64 wide. `Terminal` alone has a 2 px accent outline, because it means "keys go elsewhere". |
| Drop order | `next` entries, profiles, count words, `next`, usage 7d, fleet, the three boxed kinds (then `+12 other`). Never: menu button, mode, total with oldest, asks, stuck. |

The pane head says why the item is here: `first: oldest ask`, or `ask ·
waited 19h × 4`, or `waited 1d × 1` (G17). The Queue lens is sorted by rank
by default, shows the position and a `why here` column, and `s` sorts by age
or by kind.

The mockups are built from one fixture (`data.cjs`); a check fails the build
when a screen's counts do not add up.

| State (screens) | Total | Oldest | Asks | Stuck | PRs | Runs | Config | Moving | Review | Quiet | Sessions |
|---|---|---|---|---|---|---|---|---|---|---|---|
| base (01–03, 08, 11, 12, 15–20) | 75 | 2d | 40 | 23 | 9 | 2 | 1 | 212 | 311 | 1,414 | 2,000 |
| one answered (04, 05) | 74 | 1d | 39 | 23 | 9 | 2 | 1 | 213 | 311 | 1,414 | 2,000 |
| one arrived (06, 07, 10) | 76 | 2d | 41 | 23 | 9 | 2 | 1 | 211 | 311 | 1,414 | 2,000 |
| all clear (13) | 0 | — | 0 | 0 | 0 | 0 | 0 | 230 | 330 | 1,440 | 2,000 |
| filter Work (14) | 0 of 14 | 1d | hidden | hidden | — | — | — | 150 | 220 | 1,016 | Work: 1,386 |

T2: count and oldest age are the first two things after the mode word, on
every screen. T3: sessions have the mark and the card; every other kind has
a tinted pane head with the kind in a boxed word (§9).

## 7. G10 — sizes

### 7.1 Width classes (replaces round 3 §2.1)

| Class | Width | Panes | Triage | Sessions lens |
|-------|-------|-------|--------|---------------|
| compact | < 900 | 1 | stacked: card, recap, facts row, tail | 1 column, no peek |
| narrow | 900–1099 | 1 | main + 340 | 2 columns + peek |
| mid | 1100–1599 | 2 | main + 400 | columns + peek |
| wide | ≥ 1600 | 3 | main + up next 400 + 440 | columns + peek |

Lens columns = floor((width − 360) / 330), at least 1. The peek takes the
rest. 1024 → 2 columns + 364. 1440 → 3 + 450. 1920 → 4 + 600.

Zoom 200 % at 1440 × 900 is 720 × 450 logical: compact.

### 7.2 What each size shows

| Mockup | Size | Notes |
|--------|------|-------|
| `15-triage-wide-1920.png` | 1920 × 1080 | Third column: the next four items (read only) and the fleet by repository and state. S16 costs no key here. Prose is capped at 760 px (about 105 characters). The tail keeps the terminal's own line length. |
| `16-focus-three-panes-1920.png` | 1920 × 1080 | Terminal, its PR, the Queue lens. 640 px each. One live terminal. |
| `01`, `02`, `03` | 1440 × 900 | Right column: facts, changed files, then the decision at the bottom, on the line where the tail ends and above its keys. |
| `17-triage-narrow-1024.png` | 1024 × 768 | Two columns stay. Recap, facts, tail and card are all visible. S15 needs no key to read the facts. |
| `18-triage-compact-760.png` | 760 × 800 | Stacked. Card first. Facts as one row of three; `]` pages the rest. |
| `19-triage-zoom200-1440.png` | 720 × 450 at 200 % | Card, facts row, 5 tail lines, 7 chips with labels. The recap moves to `]`. All functions stay; nothing depends on width in px. |
| `12-lens-sessions.png` | 1440 × 900 | 99 rows: 3 columns × 33. Round 2 claimed 60 and drew 44. |

Block priority when height is short (compact): card, tail (at least 5
lines), facts row, recap. What does not fit is behind `]`, and the facts
head says `1 of n`.

Sessions lens: rows that need you or are stuck are one fold line per
repository ("15 need you · 9 stuck — in the queue"), because the Queue lens
lists them. `l` unfolds them. The repository head carries the five state
counts with their marks, so the state mix of a repository is visible on
opening the lens (S16).

Rows per column at height H: floor((H − 32 − 36 − 36) / 24). 900 → 33.
1080 → 40 (4 columns: 160 rows).

## 8. G8 — accessibility

### 8.1 Tokens (replaces the values of round 3 §6)

Computed by `mockups/round4/tokens.cjs` (WCAG 2 contrast). The build fails
under the minimum. "Lowest" is the worst ground the token is drawn on.

| Token | Use | Drawn on | Min | Dark | Light |
|---|---|---|---|---|---|
| `--fg` #e7e8ec / #1c1d22 | text | bg, panel, raised, sel, term, card | 7 | 12.82 | 13.11 |
| `--dim` #a9acb8 / #4b4d55 | secondary text | same | 4.5 | 6.94 | 6.57 |
| `--faint` #9194a0 / #5c5e66 | labels, ages, 11 px caps | same | 4.5 | 5.19 | 5.04 |
| `--acc` #8aa6ff / #2a48b8 | selection, focus ring, "selected" | bg, panel, raised, sel, term | 4.5 | 6.71 | 6.02 |
| `--accfg` #0b1020 / #ffffff | pane number in focus | acc | 4.5 | 8.10 | 7.73 |
| `--redfg` #ffa3a6 / #8a1b18 | decision label, ask strip | bg, card, redbg, term, panel | 4.5 | 8.20 | 7.17 |
| `--yelfg` #f2d37a / #5e4700 | stuck words, warn strip | bg, warnbg, term, panel | 4.5 | 10.17 | 7.15 |
| `--okfg` #7fd6a8 / #15593a | passed, sent, added lines | bg, okbg, term, panel, raised | 4.5 | 9.17 | 6.49 |
| `--infofg` #b3c4ff / #213b85 | kind head | infobg, bg, panel | 4.5 | 9.86 | 8.30 |
| `--red` #f2555a / #c9302c | mark: needs you | bg, panel, raised, sel, redbg, card | 3 | 4.62 | 4.10 |
| `--yel` #f2c037 / #8a6700 | mark: stuck | bg, panel, raised, sel, warnbg | 3 | 8.75 | 4.07 |
| `--green` #3fb97f / #1c7d4f | mark: moving | bg, panel, raised, sel | 3 | 6.32 | 4.00 |
| `--blue` #6b97ff / #2f5fd0 | mark: review | same | 3 | 5.60 | 4.46 |
| `--violet` #a78bfa / #6d3fd0 | mark: pending | same | 3 | 5.77 | 5.00 |
| `--grey` #7d808c / #6c6e76 | mark: quiet | same | 3 | 3.99 | 3.96 |
| `--ctl` #6b6f7d / #7d7868 | boundary of a control | bg, panel, raised, sel, card | 3 | 3.14 | 3.44 |
| `--redbd` #c05a60 / #b8554e | decision card, ask strip | bg, card, redbg | 3 | 3.62 | 3.63 |
| `--warnbd` #9c7f2a / #8a6f1f | stuck strip | bg, warnbg | 3 | 3.88 | 3.88 |
| `--okbd` #2f8a60 / #3d8a63 | ready card, handled head | bg, okbg | 3 | 3.74 | 3.52 |
| `--infobd` #4a66b8 / #5a74c4 | kind head | bg, infobg | 3 | 3.12 | 3.56 |

Green and yellow are split into a mark colour and a text colour. `--ctl` is
new: every key cap, option, field, check box and the menu panel uses it.
`--bd` (#23252e / #d6d2c6) stays for dividers; a divider is decoration, the
blocks are also separated by space.

### 8.2 Marks

10 × 10, one node each, borders and radius only.

| State | Shape | Colour |
|-------|-------|--------|
| needs you | filled square | red |
| stuck | hollow square, 2 px | yellow |
| moving | filled dot | green |
| review | two bars, like `=` | blue |
| quiet | ring, 2 px | grey |
| pending | two posts, like a pause sign | violet |

A mark means a session state. Any other object kind is a boxed word (`PR`,
`run`, `config`, `Neil`). Check results are words (`passed`, `running`,
`queued`), not coloured ticks. Tail and terminal lines keep the terminal's
own colours; Neil adds none. Diff lines carry `+` and `-`.

### 8.3 Sizes

Smallest text: 11 px (mode word, pane number and tags were 10). Smallest
target: 24 px high (chips are 24 high buttons; key caps 20 inside them;
Line button 24; rows 24; options 34).

### 8.4 Timing

| Round 3 | Round 4 |
|---------|---------|
| `sent ✓` on the card for 0.8 s, then advance | Advance on delivery. `sent` goes to the notice. |
| 0.8 s hold after an app-driven move | Kept. It is the audited rule of UX.md. It runs while the person reads the new item. The guard is also issued per keypress against the live screen, so it does not rest on time. |
| 1.6 s hold on a kind change | Cut. The answer keys are off on other kinds; the tinted head stays as long as the item does; every act there has its own key and a confirm. |
| Notice for 8 s | The notice stays until the next act. |

Preference `ui.advance`: `auto` (default), `key` (after a send the card says
`sent · g next` and nothing moves until `g`), `off`. With `key`, no content
on screen changes without a key.

### 8.5 Roles and reading order

- The Line's label reads: "Triage. 75 waiting, oldest 2 days. 40 asks, 23
  stuck, 9 pull requests, 2 runs, 1 config change." Ages of single items and
  the fleet counts are not in the label. The label is written when the
  total or a kind count changes, not when an age ticks. The Line is not a
  live region; the strip (`role=alert` for ask, `role=status` otherwise) and
  the notice (`role=status`) are.
- Reading order: Line, pane head, main column, right column top to bottom
  (the decision is last, before the action row), action row.
- Menu: focus moves to the panel; `Esc` returns focus to where it was;
  entries are read by column. Dialogs: as today.
- Round 3 listed eleven roles. Only what Blitz is shown to expose counts.
  One role (`role=alert` on the strip) is to be verified in the phase 1–2
  spike before the others are written into components.

## 9. Smaller gaps

| Gap | Change |
|-----|--------|
| G11 long evidence | The main column pages by block with `PgUp` `PgDn`. Its foot says `Evidence page 1 of 4 · PgDn files 11–23, discussion, commits`. A PR item has `d` diff: the main column becomes the diff, file by file, `PgDn` next page, `/` search, head `file 2 of 23`. The ready card and the approve confirm say `You opened 2 of 23 files.` (`03-triage-pr.png`) |
| G12 side by side | `Shift+O` (menu `o`): open the related object in a second pane, focus stays. Session → its PR; PR → its session; run → the session it started. No related object: notice "No pull request for this session yet." At one-pane widths it replaces the pane and pushes `back`. S8 = 1. |
| G13 housekeeping undo | Every act that removes an item from the stage or the queue shows the notice with `Ctrl+Z`: snooze, mute, pin, skip, archive, hand-off, close pane. `Ctrl+Z` restores the item, its queue position and the stage. It works until the next act; older acts are in Handled. S13 = 1. |
| G14 false all-clear | With a filter on and items hidden, the stage says "Nothing in Work needs you." and a warn card: "14 items wait in Personal. The profile filter hides them. Oldest 1d. `Shift+P` profile… `Ctrl+Shift+P` filter off". Mode word `Filtered`, not `Clear` (`14-filter-hides-queue.png`). Added states below. |
| G15 hierarchy | The kind banner is gone. A non-session item tints the whole 44 px pane head (blue ground, 2 px boundary, boxed kind word first). The mode badge is plain text. The decision sits at the bottom right, level with the end of the tail. Red is used for the ask mark, the decision card and the ask strip only. |
| G17 queue order | §6: reason in the pane head, `why here` column, sort key. |

States added to round 3 §9:

| Where | State | Text | Key |
|-------|-------|------|-----|
| Stage | filter hides the queue | as G14 | `Shift+P`, `Ctrl+Shift+P` |
| Stage | all sources down | "Cannot check anything — {reason}. Shown: last known, {age} old." Mode word `Stale`. Never "Nothing needs you." | `r` retry |
| Stage | the only item was skipped | The item returns with the head note "skipped once · nothing else waits". | `z` snooze, `g` stays |
| Triage | more than 5 options, or a long option | §4 | `[` `]` |
| Triage | approve refused | Ready card turns to the warn style: "Not approved — {reason from GitHub}. Nothing changed." | `o` open on GitHub |
| Triage | two Neil-itself items | Both are queue items; the head says `1 of 2 Neil items · 75 others wait`. | `g` |
| Triage | not sent | §1 | select again |
| Strip | not sent from the short pane | §3.1 | `Ctrl+Shift+Enter` |

Drawn: all clear, filter hides the queue, handled, not sent (strip), put
off, scrolled back.

## 10. Measures changed (round 3 §2.2)

| Part | Size |
|------|------|
| Kind banner | removed |
| Status strip | 26, always present in a terminal pane |
| Short pane | pane width × about 320, absolute |
| Triage right column | 340 narrow, 400 mid, 440 wide |
| Up-next column | 400, wide only |
| Notice | right 12, top 4 under the Line; 400 × 36 |
| Mark | 10 × 10 |
| Kind tag | 18 high, 11 px mono, 1 px `--ctl` |
| Chip | 24 high; key cap 20 |
| Option | 34 high; selected: 2 px `--acc` |
| Focused pane | 2 px `--acc` border (a border, not a shadow) |
| Selected row | 3 px `--acc` left border + `--cv-selected` ground |
| Prose | max width 760 |
| Peek | rest of the width, at least 360 |

## 11. Scenario recount

Rule: rubric §2. Fixture F.

| # | Path in round 4 | Round 3 | Round 4 | Target / limit |
|---|-----------------|---------|---------|----------------|
| S1 | `y` `Enter` | 2 | 2 | 2 / 3 |
| S2 | (`y` `Enter`) × 3, two 0.8 s holds | 8 | 8 | 7 / 9 |
| S3 | `i`, 10 characters, `Enter` | 12 | 12 | 12 / 13 |
| S4 | `Ctrl+Shift+Space` `p` `j` `j` `Shift+A` `y` `Esc` | 8.5 ? | 7.5 | 5 / 8 |
| S5 | `Ctrl+Shift+Enter` `y` `Enter`, one hold | 7.5 ? | 4.5 | 5 / 7 |
| S6 | `Ctrl+P`, 4 characters, `Alt+Enter` | 7 | 6 | 6 / 8 |
| S7 | `Esc` `i` | 7 (no path) | 2 | 2 / 5 |
| S8 | `Shift+O` | ≥ 6 | 1 | 3 / 5 |
| S9 | `Ctrl+K` | 1 | 1 | 1 / 2 |
| S10 | `,` `s`, move (not fixed by the fixture), `Space`, `Shift+J` × 7, `a`, `y` | ≥ 12 ? | ≥ 12 ? | 8 / 12 |
| S11 | `,` `f` | 2 | 2 | 2 / 3 |
| S12 | `Ctrl+P`, 4 characters, `Enter` | 8 | 6 | 4 / 7 |
| S13 | `Ctrl+Z` | — | 1 | 1 / 2 |
| S14 | click the option, click `Enter send` | 2 | 2 | 2 / 3 |
| S15 | `y` `Enter` (facts are on screen at 1024) | 6 | 2 | 4 / 6 |
| S16 | `,` `s` (0 at wide) | 2 | 2 | 2 / 4 |

"?" = a step the specification does not fix. Only S10 has one now.

S2 stays at 8 on purpose: the 0.8 s hold after an app-driven move is an
audited safety rule and is not traded for one count.

## 12. Blitz

`tools/blitz-shot` exists (binary `target/release/blitz-shot`). All 20 pages
were rendered through it into `mockups/round4/blitz/`. One cold frame each,
CPU paint. Blitz counts element and text nodes; Chrome's count is elements
only.

| Page | Size | Elements (Chrome) | Nodes (Blitz) | Layout ms | Paint ms |
|------|------|-------------------|---------------|-----------|----------|
| 01 triage ask | 1440 × 900 | 218 | 407 | 5.7 | 14.2 |
| 02 triage, selected | 1440 × 900 | 216 | 403 | 6.0 | 14.5 |
| 03 triage PR | 1440 × 900 | 241 | 448 | 5.5 | 13.1 |
| 04 recovery notice | 1440 × 900 | 207 | 385 | 5.4 | 12.3 |
| 05 recovery back | 1440 × 900 | 198 | 380 | 5.6 | 13.7 |
| 06 terminal, arrival | 1440 × 900 | 197 | 380 | 15.2 | 12.9 |
| 07 answer here | 1440 × 900 | 261 | 489 | 6.2 | 14.7 |
| 08 returned | 1440 × 900 | 194 | 374 | 5.6 | 13.4 |
| 09 strip states | 1440 × 490 | 127 | 232 | 4.2 | 6.8 |
| 10 menu | 1440 × 900 | 296 | 560 | 6.4 | 20.2 |
| 11 Queue lens | 1440 × 900 | 456 | 871 | 8.3 | 16.6 |
| 12 Sessions lens, 99 rows | 1440 × 900 | 524 | 884 | 7.1 | 14.9 |
| 13 all clear | 1440 × 900 | 210 | 375 | 5.0 | 10.9 |
| 14 filter hides queue | 1440 × 900 | 206 | 363 | 5.0 | 9.8 |
| 15 triage wide | 1920 × 1080 | 316 | 595 | 9.5 | 22.2 |
| 16 three panes | 1920 × 1080 | 495 | 908 | 8.1 | 19.7 |
| 17 narrow | 1024 × 768 | 174 | 315 | 5.3 | 10.7 |
| 18 compact | 760 × 800 | 130 | 247 | 4.7 | 8.7 |
| 19 zoom 200 % | 720 × 450 × 2 | 126 | 238 | 4.7 | 8.8 |
| 20 light | 1440 × 900 | 216 | 403 | 5.5 | 13.9 |

These numbers are for static HTML of the mockup, not for the app. They show
order of size: the heaviest screens are the lenses and three panes, about
900 nodes.

Differences from Chrome that were seen:

1. A key cap (`kbd` with border, ground and fixed height) inside running
   text lost its box in Blitz. As a flex child it is drawn right. Rule for
   the build: a key cap is always a flex child, never inline in a sentence.
   The mockups were changed to follow it.
2. All six marks (borders on two sides, rings, radius) are drawn the same.
3. `zoom: 2` on the body worked in Blitz for page 19. The app uses its own
   one-scale rule; this is not relied on.
4. Text metrics, wrapping and the absolute panels (menu, notice, short
   pane) matched to the pixel row at the sizes checked (01, 02, 07, 11, 12,
   19, 20 were compared by eye). The other pages were rendered but only
   checked for a complete frame.

The CSS uses flex, absolute position, borders and radius only. No shadow,
pseudo-element, transform, gradient, transition or grid.

Mockup files: `build.cjs` (pages), `data.cjs` (fixture and count check),
`tokens.cjs` (tokens and contrast check), `stage.css`.

## 13. Safety review

Round 3 §10 holds. Checked against this round:

| Invariant | This round |
|-----------|-----------|
| Answers leave only from a session item on the stage, through the guard | The short pane is a stage pane with the same reducer path and guard (§3.3). The menu band, the strip, the notice, a peek and a lens send nothing. |
| `Enter` never sends on first press | Nothing is selected on arrival; `Enter` is inert until a selection is drawn (§4). `Enter` does nothing in a confirm (§1). |
| Digits only select | Unchanged. `y` `n` are off on numbered questions. |
| Approve: own key, confirm, sha-pinned, never own PR | Unchanged. The confirm names the PR and the commit and says how many files were opened. |
| The Line never shows question or command text | Also true of the strip and the notice (§2, §3.1). |
| No kind change without a signal | The tinted head replaces the banner and stays; answer keys are off (§8.4). |
| New: keys after a return to a terminal | The hold applies to the terminal; held keys are dropped (§3.3). |

## 14. Open for round 5

1. S10 (archive 8 stale sessions) is unverified: the fixture does not fix
   where the rows are, and a range mark costs one key per row. Needs a
   decision: mark a whole fold with `Space`, or a "stale" group.
2. S4 is 7.5 against a target of 5. The lens round trip costs 2.5.
3. S2 is 8 against 7 because of the hold. Closing it means changing an
   audited safety rule; it needs a safety review, not a design round.
4. A cancel window before an answer leaves (rubric C7, top level) is not
   designed.
5. Roles in Blitz are unverified. One role must be proven in the spike.
6. The Blitz numbers are for static HTML. A frame time in the app for
   Triage, a 3-column lens with a live peek and two panes is still missing
   (G1).
7. The plan (G16) is unchanged: nine phases. This round adds the short
   pane, the Handled list and `Shift+O`; it cuts the banner, one menu entry
   and the double hold. PLAN.md needs a pass.
8. Diff view (§9, G11) is specified in a paragraph and drawn once. Long
   diffs at 2,000 lines need their own budget check.
9. `Ctrl+Shift+Enter` and `Ctrl+Shift+Z` are new reserved chords. Check
   them against terminals that use the kitty keyboard protocol.
10. The short pane at pane widths under 560 (three panes at 1600) is not
    drawn. The card would stack over the tail lines.
11. Workflows, Feed and by-state lens layouts were not redrawn with the new
    marks and tokens.
12. The light theme is drawn for one screen only.
