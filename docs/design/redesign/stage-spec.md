# Stage — the specification

This is the complete design of Neil's Stage layout. Build exactly this.
It needs no other design document. The build order is `PLAN.md`. The
scoring rules are `rubric.md`. The reference pictures are listed in §19;
where a picture and this text differ, this text wins.

Scope: design of the layout `global.layout = "stage"`. The classic layout
is not described here. Demo data only in every picture.

Hard constraints, for every part:

| Constraint | Meaning |
|------------|---------|
| Renderer | Blitz through `dioxus-native`. CSS subset: flex, absolute position, borders, radius. No grid, shadow, transform, gradient, transition, animation, pseudo-element. A key cap is a flex child, never inline in a sentence. |
| UI thread | Nothing blocks it. Network, cloud checks, timers, detail loads and prefetch run in the background runtime; the UI thread reads results. |
| Scale | 2,000 sessions. A frame holds 2 ms in the bench. Lists are windowed. View-models are written only when their value changes. Nothing is computed or drawn per frame. |
| Dependencies | None added. |
| Secrets | Neil never reads a credential or an access token. It starts the person's own CLI and opens pages. |
| Zoom | One scale for everything. Sizes below are logical px. |

## 1. Terms

| Term | Meaning |
|------|---------|
| Line | the one 32 px bar at the top; the only fixed chrome |
| Stage | the rest of the window |
| Pane | a rectangle on the stage that shows one object |
| Object | session, pull request, workflow run, config change, Neil item, or a lens |
| Lens | a full list: queue, sessions, pull requests, workflows, feed, ledger, diary, settings; by name: artifacts, notices |
| Queue | the ordered list of objects that wait for the person |
| Stage kind | Triage (the queue's head in one pane), Focus (1–3 panes), Lens (one lens) |
| Hosted session | Neil hosts its terminal (`reach.stream = live`) |
| Watched session | a cloud session Neil cannot follow: no terminal output, no send route (`reach.stream = none`) |
| Ask | a session that waits for an answer, a permission or a run-locally result |
| Away card | the card of a watched ask: it opens the claude.ai page |
| Opened | a watched ask whose page Neil opened; set aside, not answered |
| Visit | a pane opened from terminal focus by `Ctrl+Shift+L`; `Esc` returns to the terminal |
| Short pane | a visit drawn over the top rows of the terminal pane |
| Strip | the 26 px status row under the head of every session pane in Focus |
| Notice | one line under the right end of the Line that reports the last act |
| Text key | a key that types a character when no `Ctrl`, `Alt` or `Cmd` is held: letters, digits, punctuation, `Space`, with or without `Shift`. Caps Lock does not change the key. |
| Non-text key | `Enter`, `Esc`, `Tab`, arrows, `PgUp` `PgDn` `Home` `End`, function keys, every chord with `Ctrl`, `Alt` or `Cmd`; also a pointer click inside Neil |
| Safe key | a text key that only moves or opens Neil's own lists: `[` `]` `,` `.` `/` `?` everywhere; `j` `k` `h` `l` `Space` in a lens |
| Answer key | `y` `n` on a yes/no ask; `1`–`9` on a numbered ask |
| Commit | `Ctrl+Enter` (macOS also `Cmd+Enter`): do what the open confirm, field or dialog says |
| Housekeeping | snooze, mute, pin, next (skip), archive, hand-off, close pane, keep a config change |
| Outside effect | an act that changes something outside Neil or that Neil cannot undo: send, approve, auto-merge, rerun, discard, terminate, skip, attach, start a process or a session |

## 2. Model and state

All state is in the view-model (the feature-free part of `neil-ui`). The
GUI maps it.

```
Stage { kind: Triage | Focus | Lens,
        panes: [Pane; 1..=3], focus: usize,
        inset: Option<Pane>,                    // the short pane of a visit
        back: Vec<StageSnapshot>,               // at most 8, in memory only
        undo: Vec<HousekeepingAct>,             // at most 8
        put_off: Vec<ItemKey>, hold_until: Option<Instant> }
Pane  { object: ObjectRef, facts: bool, facts_page: usize, evidence_page: usize,
        tab: ShellTab, visit: bool,
        input: PaneInput }
PaneInput { selection: Option<AnswerKey>,       // lives for one key (R1)
            prev: PrevEvent,                    // NonText | Safe | Text   (T3)
            locked: Option<Vec<Key>>,           // the keys typed (T5)
            confirm: Option<Confirm>, field: Option<Field> }
StageSnapshot { kind, panes, focus, term_focus: bool }
ObjectRef = Session(id) | Pr(id) | Run(id) | ConfigChange(id) | NeilItem(kind) | Lens(LensId)
ItemKey   = (kind, id)
```

Keyboard owner (the mode word in the Line follows it):

| Mode word | Keys go to |
|-----------|-----------|
| `Triage` · `Focus` · a lens name | the object or list in focus (Normal) |
| `Terminal` (2 px accent outline) | the PTY, except the eight reserved chords |
| `Answer` | the visit |
| `Input` | a text field |
| `Find` | the menu's find field |
| `Help` | help |
| `Clear` · `Filtered` · `Stale` | the stage without an item (§9) |

Mode words are plain bold text, 64 px wide.

### 2.1 `reach`

Computed per session from data Neil already has. Cards, action rows, `.`,
the menu band and the registry scope are built from it, never from
"cloud" or "local".

| Field | Values |
|-------|--------|
| `stream` | `live` (Neil hosts a terminal) · `none` |
| `answer` | `here` (hosted, the guard path) · `away` (a claude.ai link exists) · `none` (no link) |
| `attach` | `offered` · `when_stopped` · `off` (the login is marked unavailable) |
| `as_of` | time of the last good check, per source (`cloud`, `github`) |

A cloud session that the person attaches becomes hosted and gets the
hosted design. The two designs never mix in one pane.

**Key rule.** A key that cannot act on the object in its state is not
drawn and not bound. This holds for action rows, block heads, strips, the
`.` list and the menu band. `.` ends with one dim line that says why keys
are missing ("No terminal: this session runs on claude.ai", "No pull
request yet").

### 2.2 Stored state

| Key | Content |
|-----|---------|
| `global.layout` | `"classic"` (default until the flip) or `"stage"`; override `NEIL_LAYOUT` |
| `keys.go_modifier` | Linux only: `"alt"` (default), `"super"`, `"super!"` (§13.4) |
| `ui.advance` | `auto` (default) · `key` · `off` (§11) |
| `ui.send_delay_s` | `0` (default) or `2`–`5` (§11) |
| `ui.stale_days` | age from which a session is in the stale fold of the Sessions lens |
| `ui.handled` | the last 20 acts: item key, act, time. Never question, answer or message text. |
| `ui.last_stage` | stage kind, item on stage, open lens; written on exit |
| `ui.stage_intro` | the first-run card was seen |
| `ui.stage_hints` | how often each old chord showed its hint (stops at 3) |

Lens state (selection, filter, layout, sort, folds, open title rows) and
the pane layout per width class are kept in memory for the run. The selection is used only
as §9.1 says.

`ui.stale_days` is 14 unless set. The stuck limit (no event on a running
cloud session) is 2 h unless set in `ui.stuck_after_h`.

### 2.3 Start-up

1. Neil items exist: Triage on the first.
2. Else `ui.last_stage` can be restored (the item still waits, or a lens):
   restore it.
3. Else the queue is not empty: Triage on its head.
4. Else the all-clear stage.

On the first start in Stage after a classic start: the first-run card
(§9.7).

## 3. The queue

One ordered list of everything that waits for the person, across all
profiles.

| Kind | Source | Weight | Mark or word |
|------|--------|--------|--------------|
| Neil item (safe mode, restart needed, integration needs a token, limit hit, sessions to resume, data may not be saved, an untested claude version) | Neil | class 0 | boxed `Neil` |
| ask (question, permission, run-locally request) | session | 4 | filled red square |
| stuck (stalled, failed, CI failed, conflict; a watched session with no event beyond the stuck limit) | session | 2 | hollow yellow square |
| pull request (to approve, to review, mine ready to merge) | GitHub | 1 | boxed `PR` |
| workflow run (failed or wants review) | workflows | 1 | boxed `run` |
| config change by Claude | config | 1 | boxed `config` |

```
rank(item) = class 0 (Neil item)  → first, by age
           | otherwise            → wait_seconds × weight, descending
```

- Pinned items rank before unpinned ones in the same class.
- Ties: older first, then id.
- The order is computed on a data change, off the frame path. The item on
  the stage keeps its place.
- `wait` of a watched ask = now − the time of Neil's own
  `session.cloud_status` event that first recorded the current waiting
  state. It is shown with `≥` (`waiting ≥ 2d`).
- Snoozed (default 1 h; other times in `.`): out until its time. Muted:
  out until its state changes. Opened: out for 10 minutes (§7.4).
- `Down` (next) moves the item to the end of the queue: after every item
  that was not skipped, in rank order among the skipped. It still waits
  and still counts. When it is the only item it is back at once with the
  note "skipped once · nothing else waits".
- Put off (`Ctrl+Shift+N` on the strip's item) changes no rank and no
  count. The strip stops naming the item.
- The detail of the next item is fetched before it is needed, off the UI
  thread, so an advance shows content.
- An ended session is a queue item only when a pull request is open or
  checks finished.

Filters narrow the queue; each item shows its profile.

| Filter | Set by | Effect |
|--------|--------|--------|
| profile | `Shift+P`, or by name in the menu | only that profile's items |
| `here` | the word `here` in the Queue lens filter, a click on `(n here)`, or by name in the menu | only items that can be acted on in Neil: `answer = here`, and every non-session kind |

With a filter on, the mode word is `Filtered` when the stage has no item,
the Line shows the filtered total and a chip with the hidden count, and
`n of m` uses the filtered `m`. `Ctrl+Shift+P` clears every filter.

### 3.1 Counts

Every printed count comes from one function. These relations always hold
(invariant I16; the mockup build and a property test assert them):

| Relation |
|----------|
| total = Neil items + asks + stuck + PRs + runs + config = queue length = the `m` of `n of m` = the Queue lens head |
| asks + stuck + moving + review + quiet + opened = the session count in the Sessions lens head |
| Sessions lens, no filter: every session is on exactly one line or behind exactly one count (a title row's `× n`, a parent row's `+n`, a fold line). The sum is the head count. Needs you = asks + stuck + opened. |
| `+n` after `next` = total − queue items on the stage (0 or 1) − entries shown in `next` |
| opened items are not in the total |
| `(h here)` = asks with `answer = here`; shown when `h` ≠ asks |

Words: `asks` is the only word for sessions that ask (`1 ask`, never
`1 asks`). A lens head says where the page is in the list, in rows:
"rows 1–58 of 388 · page 1 of 7". A row is a line that can be selected.

## 4. Layout

### 4.1 Width classes

| Class | Window width | Panes max | Triage | Lens |
|-------|--------------|-----------|--------|------|
| compact | < 900 | 1 | stacked: card, evidence, facts row | 1 column + peek foot |
| narrow | 900–1099 | 1 | main + right 340 | 1 column + peek |
| mid | 1100–1599 | 2 | main + right 400 | 1 column + peek; from 1320: 2 columns + peek |
| wide | ≥ 1600 | 3 | main + up next 400 + right 440 | 2 columns + peek |

- Zoom 200 % at 1440 × 900 is 720 × 450 logical: compact. No function
  depends on a width in px.
- Pane positions depend on the window width and the pane count only.
  Fractions are fixed: 1; ½ + ½; ⅓ + ⅓ + ⅓.
- When the class shrinks, panes close from the right and go to `back`.
- A lens has one or two list columns, never more. A person reads a list
  down, not across four columns.
  - Peek width = a third of the width, at least 360, at most 640. Under
    900 there is no peek; a peek foot of 96 (four lines) sits over the
    action row.
  - Two columns when two columns of 440 fit beside the peek: from 1320.
    Else one column, at most 640 wide; the peek takes the rest.
  - 760: one column of 760, foot. 1024: 640 + peek 384. 1280: 640 + 640.
    1440: 480 + 480 + peek 480. 1920: 640 + 640 + peek 640. Over 2,080
    the columns stay 720 and the peek takes the rest.
  - A list that fits in one column uses one column, and the peek takes
    the room of the second.
- Lines per lens column = floor((height − 104) / 24). 900: 33. 1080: 40.
  Compact: floor((height − 200) / 24).

### 4.2 Measures

| Part | Size |
|------|------|
| Line | 32 high; padding 0 12; segment gap 16; each segment is a button 24 high |
| Pane head, Triage | 44 |
| Pane head, Focus | 28 |
| Shell tab strip | 26 |
| Strip | 26; always present in a session pane in Focus |
| State block (watch pane) | 52 |
| Lens head | 36 |
| Action row | 36; chip gap 16; chip 24 high; key cap 20 |
| Row | one line of 24 (session, title row, head, fold, Activity) or two lines, 48 (a needs-you row in the Sessions lens). A row is never cut by a column end. |
| Option | 34 high up to five options; 28 for six to nine; selected: 2 px `--acc` |
| Right column, Triage | 340 narrow · 400 mid · 440 wide |
| Up-next column | 400, wide only |
| Facts or side column in a Focus pane | 280 (watch pane side: 270) |
| Lens list column | 440–720; one or two (§4.1) |
| Peek | a third of the width, 360–640; compact: a foot of 96 |
| Filter field (lens head) | 280 × 24, 1 px `--ctl`; 160 at compact |
| Short pane | pane width × about 320 (28 head + 6 lines + 36 action row); about 340 stacked under 560 px |
| Menu panel | 860 × at most 320, at left 8, top 36; results 720 wide, at most 12 rows |
| Notice | right 12, top 4 under the Line; 400 × 36 |
| Mark | 10 × 10, one node |
| Kind tag | 18 high, 11 px mono, 1 px `--ctl` |
| Focused pane | 2 px `--acc` border |
| Selected row | 3 px `--acc` left border and the selected ground |
| Pane divider | 1 px `--bd` |
| Prose | recap and description: max 620 px (13 px text); card sentences and notes: max 560 px (12 px). No wrapped line over 110 characters. Terminal and diff lines keep their own length. |
| Smallest text | 11 px |
| Smallest target | 24 px high |

Type: 13 / 12 / 11 px; Triage title and card question 16 semibold; state
word and all-clear headline 20.

### 4.3 Pane anatomy

```
head        position or pane number · mark · title · [CLOUD] · repo · profile · PR · here because
tab strip   hosted sessions in Focus only
strip       session panes in Focus only
body        main column | right column
action row  key chips for the object in its state; ends with  .  ,
```

- The action row and the cards are generated from one chip list per
  object kind and state. Order: primary act, the other acts by registry
  rank, then `.` `,`.
- Chips are dropped whole from the end of the rank order. A chip never
  loses its label. When chips are dropped the `.` chip says how many:
  `all actions (+3)`. `.` and `,` are never dropped.
- A chip is drawn only when its key acts now (the key rule, §2.1).
- Every chip, Line segment, row, tab and pane head is clickable. The wheel
  goes to the pane or column under the pointer. Drag is used only for
  group reorder in the Sessions lens.

### 4.4 Block priority when room is short

| Screen | Order (first keeps its room; later blocks yield, then move behind `]` or `PgDn`) |
|--------|------|
| Triage, hosted, right column | decision card · Facts (down to three rows) · Changed · Up next |
| Triage, hosted, compact | card · terminal lines (at least 5) · facts row (three facts; `]` pages) · recap |
| Triage, watched, compact | away card (its two buttons share one row: 2 parts and 1 part) · Activity (at least 3 rows) · facts row · last message · recap |
| Watch pane, compact | state block · Activity (at least 4 rows) · Checks as one summary row (`3 passed · 1 running · 1 queued`; `PgDn` by name) |
| Short pane under 560 px | three terminal lines, then the card at full width; five chips and `all actions (+n)` |

A block that yields is named in one dim line under the body with the key
that reaches it: "facts, recap behind ]"; Up next: "no room for up next ·
Alt+G the queue" (the Queue lens shows it). A block no key reaches is named
"no room for …" and no key is drawn (B27).

Empty area at 1440 and 1920 stays under 10 % of the screen.

## 5. The Line

```
Neil ▾ Triage | 75 waiting · oldest ≥ 2d  ■ 40 asks (10 here)  □ 23 stuck  [PR] 9 [run] 2 [config] 1
      [opened] 2 | ● 208 moving  = 300 review  ○ 1,427 quiet | Work 61 · Personal 14 | cloud 12s
      | next [■ ask] Bump dependencies · web · cloud · ≥ 1d › +73 | 5h 62% · 7d 31%
```

| Segment | Content | Click |
|---------|---------|-------|
| `Neil ▾` | menu button | the menu |
| mode | §2 | — |
| total | `{n} waiting · oldest {age}`; `≥` when the oldest is a watched ask | Queue lens |
| kinds | Neil items first (`Neil 2`), then asks, stuck (marks), then boxed `PR` `run` `config`. A zero is drawn dim, not hidden. | Queue lens |
| opened | `[opened] n`; hidden at zero | Queue lens, Handled |
| fleet | moving, review, quiet with their marks | Sessions lens |
| profiles | `Work 61 · Personal 14`, from 1600 wide, only with more than one profile | profile list |
| source age | `cloud {age}` whenever one session is watched. Older than 3 polls: chip `stale: cloud 6m` in warn style. `stale: github 4m` likewise. | — |
| chips, only when true | one of `config: safe mode` · `config: 2 problems` · `setup: 3 open` · `integrations: 1 needs you` · `settings: restart to apply` · `settings: file changed` · `settings: unsaved` (the most urgent; r4: the classic tab badge in words) · `notifications: muted` (until restart) · `profile filter: Work · 14 hidden` · `filter: here · 48 away hidden` · `filter: …` (a lens filter) | the filter; `setup: …` the setup checklist, `integrations: …` the hub, `config:`/`settings:` the Settings lens (also by name: `setup`, `integrations`, `Ctrl+,`) |
| next | each entry: kind tag · title · repo · `cloud` when watched · wait; then `+n`. One entry at mid, two at wide. | puts that item on the stage |
| usage | `5h 62% · 7d 31%` (warn from 75, red from 90) | Ledger lens |

Rules:

- Fleet counts are shown here and nowhere else as chrome.
- The Line never shows question, option, command or last-message text
  (I10).
- Drop order when narrow: repo in `next` → extra `next` entries →
  profiles → usage 7d → fleet → `next` → usage → the three boxed kinds,
  which become `+12: 9 PR 2 run 1 config` and, under 700 px, `+12` →
  last, count words, and `(10 here)` to `(10)`. Counts are read as words,
  not bare marks (user decision, improvement round 2): every other
  segment goes first.
- Never dropped: menu button, mode, total with oldest, asks, stuck,
  `[opened]`, a stale chip, a filter chip.
- The Line is written only when one of its values changes.
- Every full window has the Line.

## 6. Triage

One queue item in one pane. The head says why it is here in words:
`here because: oldest ask (2d)`, `here because: ask, waited 19h (asks
weigh 4×)`.

Rules for every kind:

1. The stage never changes by itself. New arrivals change the Line only.
   An item resolved elsewhere says so and waits for a key.
2. The stage advances on delivery, not on the key (§11).
3. Answer keys exist only on a hosted ask. On every other kind they are
   stray keys.
4. A session shows its mark. Every other kind has a raised, neutral pane
   head with a 2 px `--ctl` boundary and the kind as an inverse boxed word
   (`PULL REQUEST`, `WORKFLOW RUN`, `CONFIG CHANGE`, `NEIL`). It is the
   only inverse box on the screen. A stuck session has the warn head and
   the boxed word `STUCK`; a handled item the green head and `HANDLED`.
5. Red is used for the ask mark, the decision card, the away card and the
   ask strip only. Blue (`--acc`) means focus and selection only.

### 6.1 Per kind

| Item | Main column | Right column | Keys (action row order) |
|------|-------------|--------------|-------------------------|
| Hosted ask, yes/no | What it did (recap), with Changed beside it above 900 px of main width · the session's terminal lines, ending with the question as printed | Facts · Up next (three rows, read only) · decision card | `y` yes · `n` no · `Enter` send · `i` reply · `Down` next · `Shift+Down` snooze · `Shift+Up` pin · `Shift+Right` mute · session keys (§12.3) · `.` · `,` |
| Hosted ask, numbered | the same | the same | `1`–`9` choose · `Enter` send · `i` reply · the rest as above |
| Hosted permission | the same | decision card with the head `PERMISSION` | as an ask |
| Run-locally request | what it asks; the command, shown, not run | card: `Shift+S` open a shell with it… · `Shift+X` skip… · `i` result | `Shift+S` · `Shift+X` · `i` |
| Stuck, hosted | failing check output or the last terminal lines | reason card (no answer keys) · Facts | `t` terminal view · `f` follow up… · `Alt+Enter` type in it |
| Watched ask | §7 | §7 | §7 |
| Stuck, watched | §7.6 | §7.6 | §7.6 |
| Pull request to approve or review | description · files · checks · discussion · commits, paged by block | ready card · checks · review · policy tags | `Shift+A` approve… · `f` start a session on it… · `d` diff · `o` open · `Shift+O` session beside |
| Pull request of mine, ready | the same | ready card | `Shift+M` auto-merge… · `d` · `o` |
| Workflow run | step list · output | run facts · sessions started | `Shift+R` rerun… · `l` log · `f` · `o` · `Shift+O` session beside |
| Config change | the diff | keep or discard card | `k` keep · `Shift+X` discard… · `d` diff |
| Neil item | what is wrong · "75 others wait" with five up-next rows and the last-known fleet | the fix as one act; head `1 of 2 Neil items` | `o` open the fix |

A hosted ask whose screen Neil could not read (state `unknown_screen`) has no
decision card: the card `WAITS FOR YOU` says "It waits for you. Neil could not
read what it asks" with `t` and `Alt+Enter`, and no answer keys. A screen that
may wait (`maybe_waiting`, a hint) is no item and in no count; its row and its
State fact say `may be waiting`.

Every queue item also has `Down` and the three queue-order keys.
`Shift+O` is present only with a related object (§12.3).

### 6.2 The decision card (hosted ask)

At the bottom of the right column, level with the end of the terminal
lines, with a 2 px `--redbd` boundary.

```
■ DECISION                                   asked 2d ago
Drop the legacy token table?
[ y  Yes ]  [ n  No ]                yes/no: side by side, 34 high
Nothing selected. Nothing is sent yet.
```

- Options come from the session's real answer set. A yes/no ask shows `y`
  `n`; a numbered ask shows digits; never both.
- Nothing is selected when an item arrives. The `Enter send` chip is not
  drawn until an option is selected (§18: a chip is drawn only when its
  key acts; B26).
- After a selection the option has a 2 px `--acc` boundary and the word
  `selected`, and the card says what will leave, in full and wrapped:
  "Will send **2 · Dedicated chart palette, 8 hues** to Dark mode —
  `Enter` send, `Esc` clear".
- `Esc` clears a selection first; with none it goes back.
- Question: at most 3 lines at 16 px (2 in the short pane and compact),
  cut at a word with " …" and the line "Question cut at 3 lines. The full
  text is the end of the terminal." With an option selected the card
  shows the whole question, wrapped; Up next and Changed yield.
- Options: all up to nine, one line each, cut with " …". Nothing pages.
  More than nine: the first nine, then "3 more have no key. Name one in a
  reply."
- The line "Nothing selected" has no key caps: the keys are on the
  options and in the action row.

### 6.3 The pull-request pane

- The main column pages by block with `PgUp` `PgDn`; its foot says
  `Evidence page 1 of 4 · PgDn files 11–23, discussion, commits`. The
  discussion yields first (two entries, then "3 more · `PgDn`").
- `d`: the main column becomes the diff, file by file; `PgDn` next page,
  `/` search, head `file 2 of 23`.
- The ready card and the approve confirm say `You opened 2 of 23 files.`
  The card keeps its lower boundary and 12 px under it.
- Approve is pinned to the commit shown, never for an own pull request,
  never unattended (I9).

### 6.4 Wide Triage

The third column (400): the next seven items, read only, and the fleet by
repository and state (word `asks`). Seeing a repository's state mix costs
no key.

### 6.5 After an answer: the way back

1. Every advance (send, `Down`, snooze, mute, archive, hand-off) pushes
   the item that left onto `back`.
2. The notice: `sent  y to {title} · delivered   Esc go back to it`. For
   a numbered option `option 2`. Never the option text. It stays until
   the next act, not for a time.
3. `Esc` puts the answered item on the stage in the **handled** state:
   green head, `HANDLED`, "answered 14s ago", the card "You answered"
   with the sent option marked `sent`, the terminal lines. Answer keys
   are off. Keys: `i` reply to correct it · `t` terminal view · `Down`
   back to the queue.
4. `Ctrl+Z` takes back the last housekeeping act: the item, its queue
   position and the stage. Eight deep, newest first; an answer in between
   does not empty the list; each step shows a notice with the item's
   name. One bulk act on marked rows is one entry. It is live inside the
   hold. Older acts are in Handled.
5. The Queue lens ends with **Handled**: the last 20 acts, newest first,
   each with what undoes it. `Enter` opens the item in the handled state.
   Handled is in no count.

## 7. Watched sessions

A watched session shows what Neil knows, each block with the age of its
source, and one clear way to the place where it can be driven. Nothing on
a watched object says "terminal", "tail" or "live". The room the terminal
had is used: last message, Activity, checks, commits.

Fixed behaviour (the person may change these later; they are settings of
the design, not open points for the build):

| Point | Behaviour |
|-------|-----------|
| Last message | Shown. Redacted like a wait reason, at most 500 characters, on the stage only. Never in the Line, the strip, a notice, a peek or a lens row. |
| Opened items | Back in the queue after 10 minutes if they still wait. |
| Line count | One count: `40 asks (10 here)`. |
| Attach | Shown only when `attach = offered`; secondary on the card; absent when the login is marked unavailable. |
| Cloud check on window focus | Yes. Off the UI thread, at least 30 s apart. |
| Send route | None. No key, no field, no dim chip for it. |
| Archive | In Neil only. The confirm says the session keeps running. |

### 7.1 Source ages

Every row of Facts, Changed, Checks, Commits and Activity has one source:
`cloud`, `github` or `neil`. A block head lists each polled source
(`cloud`, `github`) of the rows it shows, in that order, each with its
age.

| Block | Head, right side |
|-------|------------------|
| What it did | `claude.ai · {time of the recap}` |
| Its last message | `read {time} · the rest is on claude.ai` |
| Activity | `cloud {age} ago · github {age} ago` |
| Changed | `github {age} ago · top n of m` |
| Checks | `github {age} ago` |
| Commits | `github {age} ago · newest n` |
| Facts | `cloud {age} ago · github {age} ago` (only the sources of its rows) |
| State today | `from Neil's record · since {time}` |
| Set aside | per row `checked {age} ago` |

An age is text made from a time and one clock: `age_text(as_of, now)`.

| Age | Text | Redrawn |
|-----|------|---------|
| under 1 min | seconds (`12s`) | on each check result and on the 10 s tick |
| 1–59 min | minutes | when its minute changes |
| 1 h and more | `2h 10m`, `≥ 2d` | when its text changes |

- One timer for the app, in the background runtime, writes one clock
  value every 10 s. A view-model stores the age as text and is written
  only when the text differs. The timer stops while the window is hidden
  and ticks once on show.
- An age under one minute is at most 10 s behind (I22). No text claims
  more. No countdown anywhere: the strip says `checks every 60s`.

### 7.2 Triage on a watched ask

| Part | Content |
|------|---------|
| Pane head | position · mark · title · boxed word `CLOUD` · repo · profile · PR · `here because: oldest ask (waiting ≥ 2d)` |
| Main, column 1 | **What it did** (recap with its time) · **Its last message** (left out when the read failed) · **Activity** |
| Main, column 2 | **Changed** · **Checks** by name with result and time · **Commits**, newest 5 (the last two when a PR exists). At narrow (1024) the main area is one column. |
| Right 1 | **Facts**: State · Since · Last event · Branch · PR · Checks · Diff · Origin. Last row, dim: "Not reported by claude.ai: model, tokens, context, cost". |
| Right 2 | **Up next**, three rows, read only (yields first) · **Set aside** while items are opened |
| Right 3 | the away card |
| Action row | `Enter` open on claude.ai · `Shift+D` attach here… (when offered) · `Down` next · `Shift+Down` snooze · `Shift+Up` pin · `Shift+Right` mute · `Shift+O` PR beside (when a PR exists) · `a` archive… · `e` note · `w` why · `r` check now · `.` · `,` |

Activity: one 24 px row per event, newest first: time · source tag
(`cloud` `github` `neil`) · event. Equal events that follow each other are one row with `× n` and the time of the newest. Foot: "Start of what Neil has seen." With no events: "Neil first saw this session at {time}. Nothing has changed since." A session archived on claude.ai: state word `Done`, "Archived on claude.ai {age}."
`/` finds in it; `PgDn` pages it. Rows are windowed like a lens.

The away card, at the place and with the boundary of the decision card:

```
■ ANSWER ON CLAUDE.AI                            waiting ≥ 2d
Drop the legacy token table?
From its last message, read Tue 14:03. The options are on claude.ai.
[ Enter    Open on claude.ai and answer there ]   2 px accent boundary
[ Shift+D  Attach here…  claude --cloud ]         only when offered
Neil cannot send to this session. Opening sets it aside for 10 min;
it comes back if it still waits.
```

- No options, no answer key, no "Nothing selected", no "Will send".
- "Not here" is said by a word and a place: the boxed `CLOUD` in the head
  and the card head. A hosted ask has neither.
- `Enter` is the card's button. It obeys the first-key rule (T3, §10).
  `Alt+Enter` does the same act, as everywhere. `o` is not a key of a
  watched session.
- Question text unknown: "It waits for you. Neil could not read what it
  asks." and the reason.
- Attach off for the login: one dim line; no key.
- A permission ask has the card head `PERMISSION · ON CLAUDE.AI`.
- A run-locally request keeps its own card (§6.1): Neil has a route for
  that result only.

### 7.3 The watch pane (Focus on a watched session)

No tab strip, no grid, no cursor. Mode word `Focus`, never `Terminal`.

| Part | Content |
|------|---------|
| Pane head | pane number · mark · title · boxed `CLOUD` · repo · profile · "runs on claude.ai" |
| Strip | always there (§8.2). Idle: `cloud 12s ago · github 41s ago · checks every 60s` and `r check now`. |
| State block | mark · state word in 20 px (`Working`, `Waiting for you`, `Idle`, `Failed`, `Done`, `Unknown state`) · `running for 41m · since Thu 15:39 · last event 38s ago` |
| Main | Recap · Activity · Changed |
| Side (270) | Checks by name · Facts (Branch, PR, Diff, Origin, "Not reported"; `[` `]`) · State today · "To type into it": `Alt+Enter` open on claude.ai; `Shift+D` when offered; else "Attach here is offered when it stops." |
| Action row | `Alt+Enter` open on claude.ai · `Shift+O` PR beside (when a PR exists) · `r` check now · `Down` next · `Shift+Down` `Shift+Up` `Shift+Right` · `a` archive… · `.` · `,` |

- Each fact stands once. State, last-event age and check result are on
  screen with the age of their source: reading them costs no key.
- `Enter` on a watched row in a lens opens this pane. `Alt+Enter` on it
  opens the page.
- When the session in the pane asks, the pane shows the away card over
  the side column; `Enter` opens.

### 7.4 Hand-off and the opened state

| Step | Behaviour |
|------|-----------|
| `Enter` on the away card, `Alt+Enter`, or a click on the button | The browser opens. The item is **opened**: out of the queue total, counted as `[opened] n`. The stage advances after the hold. Notice: `opened  {title} on claude.ai · set aside 10 min   Ctrl+Z put back`. Never "sent" or "delivered". |
| The window gets focus again | One cloud check, off the UI thread, not sooner than 30 s after the last one. The focus hold applies (§11). |
| The check sees it moving | The item is done. Activity: `you opened it on claude.ai · it moved again after 40s`. |
| Still waiting 10 min after the open | Back in the queue at its rank, head note `opened 10m ago · still waits`; `[opened]` falls by one. |
| `Ctrl+Z` | Puts the last opened item back now: its place and the stage. |
| Queue lens, Handled | `opened · ask · {title} · {age} · returns at {time}` |

While items are opened, the right column of Triage has the block **Set
aside**: one row per opened item with what the last check said (`still
waits · checked 12s ago` / `moving again`).

### 7.5 What a watched session has no key for

Absent, not drawn, not bound: answer keys, `i`, `t`, `f` follow up…, `b`,
`o`, `Shift+X` terminate…, `Alt+T` `X` `H` `1`–`5`, `Ctrl+Shift+T`.
Three cases are not this session's keys and stay: the run-locally card
(§7.2) has `i` result field, `Shift+S` and `Shift+X` skip…; a failed
session, or one with failed checks, has `f` start a session on its PR…
(§7.6, a new session, not a send route).

### 7.6 Stuck, failed, done

| Cloud state | Queue kind | Evidence | Primary |
|-------------|-----------|----------|---------|
| failed | stuck | Activity, status detail as the reason, checks | `Alt+Enter`; `f` start a session on its PR… when a PR exists |
| running, no event for longer than the stuck limit | stuck; the reason says Neil derived it | Activity, state today | `Alt+Enter` |
| checks failed on its PR | stuck | failing check names, last push | `f` on the PR, `Shift+O` |
| completed, review ready | review (a Line state) | PR card | `Shift+O` |
| unknown | none; quiet ring, "Unknown state" | — | `Alt+Enter` |
| no claude.ai link | as its state | pushes and PR; card "Neil found this session on GitHub only. It has no claude.ai link." | `Shift+O` when a PR exists; `Enter`, `Alt+Enter` absent |

## 8. Focus

- One to three panes side by side (§4.1). A pane shows one object: a
  hosted session (its terminal with shell tabs `agent`, shells,
  `history`), a watched session (the watch pane), a pull request, a run,
  or a lens.
- `Alt+V` splits: the new pane shows the Queue lens until something is
  opened in it. `Alt+C` closes the pane (on the `Ctrl+Z` stack). `Tab`
  `Shift+Tab` and a click move the focus. Opening an object that is
  already in a pane focuses that pane.
- `Shift+O` opens the related object in a pane beside; focus stays. At
  one-pane widths it replaces the pane and pushes `back`.
- `Alt+B` turns the facts column of the pane on or off (off by default in
  Focus, on in Triage). `[` `]` page it.
- `Down` pulls the next queue item into the pane in focus.
- Only the terminal of the focused pane is live. Other panes show a
  snapshot, refreshed at most once a second and only when its generation
  changed. A snapshot at the bottom also brings the tail of the history
  (scrollback, then the screen) in the same read, so a pane that shows the
  screen as lines fills its height with as many lines as fit, the newest
  at the bottom like a terminal (B50).
- The wheel over a snapshot scrolls it into its scrollback (head
  `scrolled · 9 lines up`); while it is scrolled back, output does not
  refresh it. The focus brings it back to the bottom. The wheel over a pull
  request, or the whole log or diff of a run or config change, pages it as
  `PgUp` `PgDn`. The wheel moves no focus and no selection.
- With the keys at Neil, `Shift+PgUp` `Shift+PgDn` page the terminal of
  the hosted session in focus into its scrollback (20 lines a page; they
  show the terminal, as `t` does) and `End` goes back to the live tail.
  `PgUp` `PgDn` keep paging the evidence. In terminal focus all three are
  the PTY's (§12.2). Another session in the pane in focus starts live
  (B53).
- `/` on a hosted session finds in its terminal history: the find field
  over the terminal (`/ err · match 2/7 · Enter older · Shift+Enter
  newer`). Typing jumps to the newest match; `Enter` an older match,
  `Shift+Enter` a newer one, the field stays open; `Down` leaves the
  field and keeps the search (`/` opens it again with it); `Esc` clears
  the search, the place stays. The window finds the matches off the UI
  thread; the reducer reads no terminal (B53).
- A session has one grid. It is resized only by an act of the person
  (terminal focus, a split, a facts toggle, a window resize), debounced
  150 ms. No app event resizes a PTY. The GUI holds no PTY handle (I14).

### 8.1 The keyboard and a terminal

- `t` shows the session's terminal in the pane. Keys stay with Neil.
- The keyboard goes to a terminal only by `Alt+Enter`, by `Alt+T` (new
  shell tab), by a click in the terminal, or by `Esc` back to a snapshot
  that had it (T4, I11). The app never gives it by itself.
- In terminal focus Neil keeps eight chords (§12.2). Every other key
  goes to the PTY.
- A terminal that ended: "This terminal ended. The shell exited with
  status 1. What you see is its last screen. It takes no keys." Mode
  `Focus`. Key: `Alt+T` new shell.

### 8.2 The strip

Every session pane in Focus, hosted or watched, has the strip under its
head. It is always there, so the terminal grid never changes when
something arrives. One state at a time. It never shows a question, an
option or a command (I10).

Order when several apply: open below, not sent, changed, new ask, new
stuck, Neil item, sent, still waits, opened, answered there, stale, put
off, scrolled back, idle.

| State | Text | Style | Chips, terminal focus | Chips, keys with Neil |
|-------|------|-------|-----------------------|-----------------------|
| idle, hosted | tab · directory · grid size · `live`; right: `nothing new since {time}` | plain, faint | — | — |
| idle, watched | `cloud {age} ago · github {age} ago · checks every 60s` | plain | (no terminal focus) | `r check now` |
| scrolled back | `scrolled back {n} lines · answers are off` | plain | — | `End to the end` |
| new ask, permission, run-locally | boxed `ask` with its mark · title · `cloud` when watched · repo · age · `+n more` | red ground, 2 px red boundary | `Ctrl+Shift+L look` · `Ctrl+Shift+N not now` | the same |
| new stuck | boxed `stuck` with its mark · title · reason class | yellow boundary | the same two | the same |
| Neil item | boxed `Neil` · title | neutral boundary | the same two | the same |
| changed | the new named item · `changed: {old title} was answered elsewhere` · `chords are off for a moment` | red | both held 0.8 s | the same |
| quiet arrivals (PR, run, config) | idle text; right: `since {time}: +1 PR · +1 run` | plain | — | — |
| put off | `2 put off · oldest: [ask] {title} · {age}` | plain | the same two | the same |
| open below | the item · `open below · the terminal keeps running` | red | (the visit has the keys) | `Esc back to the terminal` |
| sent, shown below | `sent  y to {title} · delivered · shown below` | green boundary | — | `Esc back to the terminal` |
| sent, returned | `sent  y to {title} · delivered · you are back in the terminal`; until the next key reaches the terminal | green boundary | `Ctrl+Shift+Space menu` | — |
| not sent | `not sent · {title} · {reason} · nothing was delivered` | red | `Ctrl+Shift+L look` | the same |
| commit chord in a terminal | `not sent  Ctrl+Enter is Neil's commit key · you are in a terminal`; until the next key | warn | `Ctrl+Shift+T leave` | — |
| opened | `opened  {title} on claude.ai · set aside 10 min` | accent | `Ctrl+Shift+L look` | `Ctrl+Z put back` |
| answered there | `moving again  {title} · answered on claude.ai · seen {time}` | green | — | — |
| still waits | boxed `ask` · title · `opened 10m ago · still waits · back in the queue` | red | `Ctrl+Shift+L look` | the same |
| watch pane, this session asks | boxed `ask` · title · `answer on claude.ai` | red | (no terminal focus) | `Enter open` · `Shift+Down snooze` |
| watch pane, quiet too long | boxed `stuck` · title · `running, no event for 2h 10m` | yellow | (no terminal focus) | `Alt+Enter` |
| cloud not checked | `stale  cloud states are {age} old · {reason}` | yellow | — | `r check now` |
| no link | `found on GitHub only · no claude.ai link · last push {age}` | plain | — | — |

Rules:

- In terminal focus the strip draws reserved chords only. A chip always
  resolves to an enabled command in the scope that has the keyboard.
- Only asks, stuck and Neil items take the strip. A new PR, run or config
  change adds to the right end of the idle strip and to the Line.
- Several arrivals: the oldest of the new ones is named; `+n more` counts
  the rest. The strip always names one item.
- When the strip changes the item it names by itself, both strip chords
  are held for 0.8 s, the strip shows `changed` until the next key, and a
  pane opened from it starts with the note "Not the item the strip named
  before" (R6).
- Drop order when narrow: repo → profile → `+n more` to `+n` → title cut
  with " …". Never: the boxed kind, the age, the chords.
- The strip changes its `aria-label` with its state.

### 8.3 Visits and the short pane

`Ctrl+Shift+L` in terminal focus opens the item the strip names as a
**visit**. The snapshot with terminal focus goes on `back`.

| Point | Rule |
|-------|------|
| What it is | A stage pane: the same `Pane` component, reducer path and guard (`Stage.inset`). Not the menu, a peek or a lens. Mode word `Answer`. |
| Where | A short pane over the top rows when the terminal is on the main screen (not the alternate screen) and the cursor row is below the pane. Otherwise a full pane on the stage. The grid is never resized; the terminal keeps running. |
| Content, hosted ask | six terminal lines and the decision card (330 wide); head never drops the age (drop order: repo → profile → position) |
| Content, watched ask | the away card and four Activity rows |
| Content, other kinds | the reason card or the ready card with that item's keys; `Shift+A` and its confirm work there |
| Keys | the item's own keys · `Ctrl+Shift+L` the same item as a full pane (still a visit) · `PgUp` `PgDn` · `Esc` back to the terminal with terminal focus |
| After a send, a hand-off or a housekeeping act | Nothing advances. The pane stays and shows `sent` / `opened` / the notice. It takes `Esc`, `i` (hosted), `Ctrl+Z` (hand-off, housekeeping), `PgUp` `PgDn`. A late `Enter` or `y` reaches nothing. |
| `Esc` without an act | closes the visit; the strip keeps naming the item |

## 9. Lenses, the menu, dialogs, other screens

### 9.1 Lens frame

A lens is for a person who looks for one thing in a long list. Three
rules follow: few columns, rows that say what differs, and a filter that
is always in sight.

```
lens head   title · filter field [/] · summary (counts are buttons) · layout, sort · rows a–b of n · page · source ages
list        one or two columns (§4.1)                         | peek
action row  Enter · / filter · the row's keys · . ,
```

- **Columns.** The list fills column 1 and continues in column 2; one
  paging offset. Never more than two columns. A line is 24 px. A row is
  one or two lines and is never cut by a column end (a line stays empty
  instead).
- **Continued head.** A column whose first row is inside a group starts
  with that group's head again, dim, with the word `continued`. It takes
  one line, cannot be selected and is not counted as a row. So no row is
  ever drawn without its group head above it in the same column.
- **Filter field.** Always drawn in the head, as a field, with its key
  cap: `/` and the dim text "filter: title, repo, branch, state". `/`
  puts the keyboard in it (mode `Input`). With text in it the field has
  the accent border, the head says "58 of 2,015" and the Line has the
  chip `filter: …`. `Esc` clears it. `/ filter` is the second chip of the
  action row. The menu (`,`) still finds any session by name from
  anywhere.
- **Peek.** Shows the selected row (§9.3 for sessions). It follows the
  selection after 120 ms; static skeleton blocks meanwhile. One detail
  load per rest, with a generation number so a late result is dropped;
  the last 32 details are kept. A block without data is not drawn. A
  block that failed to load is one warn line in its place: "Could not
  load checks — {reason}". The hosted peek and the compact foot show the
  terminal lines above the open question, never the question or its
  options (I10). A watched peek shows no last message.
- `Enter` opens the row on the stage; `Esc` returns. A lens can sit in a
  Focus pane; it then has one column and the foot, as at compact.

**Start of the selection.** A lens opened by its `Alt` key, by the menu or
by `Enter` on a lens name selects its first row that is not a group head
or a fold line. In the Sessions lens that is the first row of Needs you.
The remembered selection of §2.2 wins only when the same
lens is reopened by `Esc` from a row it opened. The PR lens lists
*ready to approve* first, so `Alt+R` selects its first ready row (S4).

### 9.2 Queue lens

Rank order, with the position and a `why here` column (`ask, waited 19h,
weight 4×`). `s` sorts by age or by kind. Marks, and bulk acts on them.
The lens ends with Handled (§6.5). Filter word `here`.

### 9.3 Sessions lens

The lens answers one question: which session next? What needs the person
is first and open. Sessions with the same title are one row. Sessions the
person has seen and that did not change are folded.

**Order of the list.** A session is listed once.

| # | Part | Content |
|---|------|---------|
| 1 | Needs you | Head: `Needs you · 312 · oldest ≥ 2d`. Then every session that asks or is stuck, one row each, in queue order (§3); opened sessions last, dim. Never folded by default. No title rows here. |
| 2 | More line | Only when part 1 is over its budget: `+294 more need you · oldest 3h`. `l` unfolds all; `Alt+G` is the full queue. |
| 3 | Stale fold | One line: `412 stale · no event for 14d or more` (`ui.stale_days`). `Space` marks all in it; `l` unfolds. |
| 4 | Groups | The person's own groups first, in the person's order; then one group per repository, by name. Inside a group: title rows and session rows, then one seen fold. |
| 5 | Archived | One closed group, only with the filter word `archived`. |

**Budget of Needs you.** Needs you with its more line and the stale fold
never takes more than the first column: rows shown =
floor((lines per column − 3) / 2). 900 high: 15. 1080 high: 18. With one
column it takes half of it: floor((lines / 2 − 3) / 2), at least 3. So
the first group head is always on the first page. `l` on the more line
lifts the budget until the lens closes.

**Rows.**

| Row | Lines | Content, left to right |
|-----|-------|------------------------|
| Needs-you row | 2 | Line 1: mark · title (semibold) · unread dot · where · wait (a plain age: `2d`, no `≥` in a lens). Line 2, 12 px dim, under the title: reason · repo · profile (with more than one profile) |
| Session row | 1 | mark · title · `▸ +n` when it has children · unread dot · where · age |
| Title row | 1 | `▸` · title · `× n` · `12 sessions` · a count with its mark and its state word for each state present (`2 review · 3 moving · 13 quiet`; words, no legend needed) · `+2 in Needs you` when sessions of this title are listed in Needs you · where · age of the newest. **The title has the width** (F7): in a column where the cells with their words leave the title less than it needs (the drawn width of the widest title row of the page, at most 230 px; B16), cells drop in this order: the `+n in Needs you` cell (those sessions are in Needs you), then the counts quiet, moving, review (they stay in the group head, the hover text and the screen-reader label), and last `12 sessions` becomes `× 12`. Counts that are drawn keep their words (user decision, improvement round 2: counts are words, not bare marks). A title longer than its room ends with `…`, never a cut glyph (the cut is made in the view-model; the label keeps the whole title). At 1920 (columns of 640) and 1440 (480) "Document the billing export" is whole. |
| Member row (under an open title row or parent row) | 1 | indent 16 · mark · title as given · branch (11 px mono, dim, cut with `…`) · unread dot · where · age |
| Group head | 1 | `▾` name · session count · the five state counts with their marks (only counts above zero). The counts are of the whole group, with its sessions that are listed in Needs you. |
| Folded group head | 1 | `▸` name · the same counts. `c` (or `h` on a session row) folds the group of the row: its rows go behind the head's count and the head is selected; `j` `k` `[` `]` stop on it; `c`, `l`, `Enter` or a click unfold it and select the group's first row. Kept for the run per grouping (by state; by repository and table). Needs you and the stale fold are no group: `c` does nothing there. |
| Continued head | 1 | name · `continued`, dim (§9.1) |
| Fold line | 1 | `▸` text; a check box when `Space` can mark it |

- Where: `cl` / `lo`, 11 px mono, dim; a title row says `cl`, `lo` or
  `mix`. Age = time since the last event.
- Unread dot: 6 px `--acc`, drawn when the session changed since the
  person last had it selected for 1.5 s or on the stage. `u` sets it.
- Reason, from a fixed list; never question, option or command text
  (I10):

| State | Reason words |
|-------|--------------|
| ask | `asks a question` · `needs a permission` · `asks to run a command locally` · watched: the same, then `· on claude.ai` |
| stuck | `CI failed · #479` · `stalled · no output for 1h` · `failed` · `conflict with main` · watched: `no event for 3h` |
| opened | `opened 4m ago · still waits` |

**Same title, one row (title rows).**

```
title_key(title):
  1. trim white space at both ends
  2. repeat: when the text ends with a counter, remove it and trim.
     A counter is "(" 1–4 digits ")" or "[" 1–4 digits "]".
  3. remove one "." or "…" at the end
  4. lower case; every run of white space becomes one space
```

- Two titles are similar when their keys are equal, and only then. No
  word distance, no prefix match, no `#479` or bare number: "Fix #479"
  and "Fix #480" are two things; "Add the CSV import (12)" and "Add the
  CSV import (7)" are one. The person can tell every group from the
  titles alone.
- A title row stands for two or more sessions with the same key in the
  same group that are not in Needs you, not in the stale fold, not in the
  seen fold and not children of a shown parent. One session with a key is
  a session row. An empty key makes no title row.
- The row shows the title of its newest session without the counter.
- Cost. The key is made once, when a session's title changes, and kept as
  a number with the session (one table of keys). The rows are made again
  only on a data change, a filter, a sort, a layout or a fold: one pass,
  one hash map keyed by (group, key number). Nothing per frame. Bench:
  `lens_rows @2000` under 1 ms; `title_key` × 2,000 under 200 µs.
- `l`, `Enter` or a click on `▸` opens a title row; its sessions follow as
  member rows and the selection goes to the first. `h` on the row or on a
  member closes it. Open rows are kept for the run. Default: closed.
- `Space` on a title row marks all its sessions. `a` on it opens the
  archive confirm with the list. `Shift`+arrow, `t`, `Alt+Enter` do not
  act on a title row and are not drawn (§2.1).
- With a filter the row counts what matches: `× 3 of 12`. One match is a
  session row.

**Children.** A session with child sessions or subagents (same parent, or
the same branch) is one session row with `▸ +n`. `l` opens it: children
are member rows with a 1 px line at the indent; a subagent child shows
its state word (`running`, `done`) in place of where. Children are not
put into title rows.

**Seen fold.** At the end of each group: `▸ 214 quiet · seen · newest 2d`.
It holds the quiet sessions of the group that the person has seen and
that did not change since. Time alone folds nothing here; the stale fold
(part 3) is the one fold by age and holds stale sessions of every group.
A filter looks inside every fold and title row.

**Head.** `Sessions` · filter field · `2,015` · `■ 247 asks` `□ 65 stuck`
`= 158 review` `● 263 moving` `○ 1,282 quiet` · `1,614 cloud (cl) · 401
local (lo)`; right: `by repository · name` · `rows 1–58 of 388 · page 1
of 7` · `cloud 12s ago · age = last event`. Each state count is a
button: a click writes its word into the filter; a second click removes
it. Drop order when the head is narrow: source ages and `age = last
event` → `by repository · name` → cloud and local counts → the words
`review` `moving` `quiet` → `rows a–b of n`. Never dropped: the filter
field, the session count, asks, stuck, the page.

**Filter.** Words narrow by a fact; all words must match.

| Word | Keeps |
|------|-------|
| `asks` `stuck` `review` `moving` `quiet` | that state (`is:asks` … are read the same) |
| `needs` | asks and stuck |
| `cloud` `local` · `here` · `opened` | where · `answer = here` · opened |
| `unread` · `stale` · `archived` | the dot · the stale fold's sessions · the archived group |
| any other text | title, repository, branch, group name or profile contains it; case ignored |

**Sort and order.** `s`: name (default; by title key) · last event · state.
The order changes only when the sort key of a row changes or on `s`. A
row that only changed its age or its dot does not move. The row under the
selection keeps its screen line when rows above it change.

**Layout.** `v` cycles three. `rail.group_by` sets the first one.

| Layout | Groups | Notes |
|--------|--------|-------|
| by repository (default) | own groups, then repositories | as above |
| by state | Needs you, then `Review`, `Moving`, `Quiet` | title rows inside each; the seen fold is in Quiet |
| table | as by repository | one list column over the room of both; a head line with column names: mark · title `× n` · repository · branch · PR and checks in words (`#479 · 1 of 5 failed`) · reason · where · age |

**Own groups.** (Built r5, B49.) `Shift+G` new group or move to group (a
picker: the own groups in order, then "new group…"; `Up` `Down`, `Enter`,
`Esc`) · `F2` rename the own group under the selection (a title field:
`Enter` save, `Esc` cancel; an empty title is refused) · `Alt+J` `Alt+K`
move that group down / up one place (not past the ends) · `Ctrl+N` new
group from the marks (with none, from the selected row) · drag a group
head. What moves is the marked rows, else the selected row; the marks are
used up. A session in an own group is not listed under its repository.

**Peek.** Blocks top down; the first keeps its room, the terminal lines
or Activity take what is left. A peek of 880 or wider (a list in one
column at mid or wide) has two inner columns: title, verdict and the
terminal lines or Activity on the left; Changed, Checks and Facts on the
right, 400 wide.

| Selected | Blocks |
|----------|--------|
| Hosted session | title, state word, age · verdict · reason, for a needs-you row, with `Enter` (“Asks a question. `Enter` shows it on the stage.”) · terminal lines above the open question, at least 6, as many as fit · Changed: commits (newest 3 subjects), files (top 3 with `+` `−`), total; a tall peek lists one more of each for every 4 lines beyond 6, up to 7, so the room of 1920 is used (§4.4) · Checks by name, failed first · Facts: repository, branch, PR, profile, group, parent, started, context, tokens |
| Watched session | title, boxed `CLOUD`, state block (52) · verdict · reason · Activity, at least 6 rows, as many as fit; equal events in a row are one row with `× n`; the head has the source ages · Changed and Checks (github age) · Facts; one dim last row "Not reported by claude.ai: model, tokens, context, cost" |
| Ended session | "Ended ok after 41 min." or "Ended with exit 1." · next steps · Changed · the last terminal lines |
| Title row | "12 sessions · Add the CSV import · acme/api" · state counts · a table of its sessions: mark · branch · state or reason · where · age (a column with no data in any row is not drawn, so the first column keeps the width); "+n more" · "2 more are in Needs you" |
| Group head, Needs you head, a fold, or marks set | verdict with counts · a table of the sessions: mark · title · branch · PR · why kept · age (columns with no data in any row are not drawn). With marks: "18 marked, 10 safe to archive." and per row `kept · PR open`, `kept · asks`, `kept · moved today` |

Verdict: one sentence, a pure function of the facts.

| Facts | Text |
|-------|------|
| quiet, commits ahead, no PR | "12 commits ahead of main, no pull request. Nothing waits for you." |
| quiet, no commits | "No commits yet. Last output 2h ago." |
| moving | "Working. 4 commits in the last hour." |
| CI failed | "1 of 5 checks failed on #479. The session is idle and does not know." |
| review | "#479 is ready for review: 5 checks passed, +230 −41 in 6 files." |
| merged | "#479 merged 2d ago. Safe to archive." |
| a fold or marks | "9 sessions, 8 safe to archive. 1 has an open pull request." |
| Needs you head | "312 sessions wait for you. 247 ask, 65 are stuck." |

**Compact and a lens in a pane.** One column, no peek. Rows as above. The
foot (96, four lines) shows the selected row: title, state and age ·
verdict or reason · repository, branch, PR and checks in one line · the
last terminal line above the question (hosted) or the last Activity row
(watched). The head keeps the filter field (160), the session count, asks
and stuck; the rest is in `.`.

**Action row.** `Enter` open (on a title row: `Enter` show its 12) ·
`/` filter · the keys of the selected row by its `reach` · `Space` mark ·
`[` `]` group · `.` `,`. With marks of both kinds, only keys that work on
all marked rows.

- Archive confirm for watched rows: "Archive 8 sessions in Neil? They
  keep running on claude.ai. Neil stops showing them. `Ctrl+Enter`
  archive · `Esc`".
- Budget: at most 1,500 nodes at 2 columns × 40 lines with a peek (the
  static render of `lens-r1/26` has 1,405). The
  lens never draws more than two columns, so there is no fall-back.

### 9.4 Marks

`Space` marks a row (on a fold or a title row: all sessions in it).
`Shift+J` `Shift+K` and
`Shift`+click extend. With marks set:

| Key | Act |
|-----|-----|
| `Shift+Down` · `Shift+Up` | extend the marks down, up (the same as `Shift+J` `Shift+K`) |
| `Shift+Right` | not bound, not drawn |
| `a` | archive the marked rows… (confirm with the list) |
| `.` | lists `snooze 8 marked` · `pin 8 marked` · `mute 8 marked`; a row is chosen with `Up` `Down` or a click, then `Enter` does it (§12.3) |
| `Esc` | clear the marks |

The action row then draws `Shift+Down` `Shift+Up` `extend` and `.`
`snooze, pin, mute 8…`. One bulk act is one undo entry. A check box that
is marked says "marked" in its label. With marks set the peek is the
table of the marked sessions (§9.3).

### 9.5 Other lenses

Pull requests (groups, `Shift+F` scope, approve all with the list
confirm, charts in the peek) · Workflows (workflows, schedules, runs,
steps, output) · Feed (digest "while you were away", subscription events,
runs, cloud routines) · Ledger (period keys `[` `]`) · Diary · Settings
(a draft is kept on leaving; the Line shows `settings: unsaved`; discard
is a key in the lens, with a confirm) · Artifacts and Notices (by name) ·
Allow rules (by name, below).
Each shows the existing view body inside the lens frame of §9.1 with the
keys of §12.4.

**Text fields of a lens** (B53). An act of a lens that needs a field of
its own opens the *text field*: one modal field over the stage, the title
field of an own group (§9.3) made general. It has the keys of the note
field (§12.5): type, `Enter` save, `Shift+Enter` a new line in a
multi-line value, `Ctrl+Z` undo, `Esc` cancel. Every other key is used up.
A refusal (an empty text, a topic of three levels, a value the form does
not take) keeps the field open with the text and says why under it.
Everything it saves stays inside Neil until a separate act writes it.

- Settings: `Enter` or `Space` on a text or number field opens it with
  the value; `Enter` takes it into the draft. By name (§9.6) while the
  lens is in focus: "settings: add an entry…" (its id), "settings: rename
  the entry…", "settings: make the entry the default", "settings: reset
  the value (removes the key)", "settings: show the draft as a diff",
  "settings: save the draft…" and "settings: undo the last save…". Save
  and undo each open a confirm that says what is written; `Ctrl+Enter`
  writes the user config file by the Settings view's writer, off the UI
  thread. With nothing to save or no save to undo the name says so.
- Diary, on a session picked in a day or topic (`l`): "diary: assign a
  topic… (area / topic)" (it starts with the session's topic), "diary:
  add a learning…", "diary: edit the note…", "diary: memory files of the
  repo" (the memory overlay, a read).
- Ledger, in the Learnings list mode: "ledger: edit the learning…",
  "ledger: add a learning…".
- On the session in focus (a pane, or the selected row of the Sessions
  lens): "assign a topic…", "add a learning…".

The topic, the learnings and the note go to Neil's own database through
the commands the classic views give (`Cmd::Diary`, the note overlay).

**Allow rules** (improve PLAN 12.4). A rule is one exact read-only command
in one folder (`Bash(git status)` in `/home/me/acme-api`), kept in Neil's
own user config (`[[allow_rules.rule]]`) and given to local sessions
started afterwards. The lens is reached by name ("allow rules") and has no
chord. Its body is one list in two groups: *Suggested* (each row: the
rule; "asked 7 times in 4 sessions over 3 days · {folder}"), then
*Allowed without asking* (each row: the rule; the folder). Neil suggests a
command only after the person answered yes to it in 3 sessions on 2 days;
the deny-list wins and only read-only programs count.

- Opening the lens and `r` read the suggestions once, off the UI thread.
  Nothing is read per frame or per key. Until the read is back, the line
  over the list says "Reading the suggestions…".
- `Shift+A` on a suggestion: allow…. `Shift+X` on an allowed rule:
  revoke…. Each only opens a confirm (§9.7) that names the rule and its
  folder and says that it applies to sessions started afterwards;
  `Ctrl+Enter` writes the user config, every other key closes it (T2).
  On any other row the key does nothing. One write at a time.
- The result is a notice: `allowed  Bash(git status) · sessions started
  from now on run it without asking`, `revoked  … · sessions started from
  now on ask again`, or §17 row 35: "Not allowed Bash(…) — {reason}.
  Nothing changed." Running sessions never change.
- When a local session starts (`Ctrl+K`, start a session on it…) in a
  folder that has rules, the notice lists them: "Allowed without asking
  here: Bash(git log), Bash(git status)", at most 70 characters of rules
  and "and n more". It never shows a question.
- Reading of I10: a rule is no command text of a session. It is Neil's
  own config entry, checked against the deny-list and a small character
  set before it can exist, and it is what the person decides on, so the
  rows, the confirm and the notices name it. The question it came from is
  never shown.

### 9.6 The menu

`,`, `Ctrl+P` or `Ctrl+Shift+Space` opens one panel: the find field. With
the field empty the panel shows a map.

| Group | Chords |
|-------|--------|
| GO | `Alt+G` queue · `Alt+S` sessions · `Alt+R` pull requests · `Alt+O` workflows · `Alt+F` feed · `Alt+L` ledger · `Alt+D` diary · `Ctrl+,` settings |
| PANES | `Alt+V` split right · `Alt+C` close pane · `Alt+B` facts column · `Tab` next pane |
| NEIL | `Ctrl+K` new session… · `Ctrl+T` theme · `Ctrl+Shift+P` filters off · `Ctrl+=` zoom · `F1` help |

- Every key on the map has a modifier and does the same with the panel
  closed. The map is a reminder, not a mode. It is generated from the
  registry. The menu scope binds no plain key (I12).
- A plain character is text for the find field. Typing narrows a list of
  sessions, pull requests and commands. `Enter` acts only on a row chosen
  with `Up`/`Down` or a click (as in the `.` list); with no row chosen it does
  nothing (user decision, keeps test `a_layer_takes_the_keyboard_and_esc_closes_it`).
- Commands without a chord are found by name: "resume session…", "run
  workflow…", "edit config with Claude…", "profile…", "notices",
  "artifacts", "allow rules", "what can I do" (the capabilities overlay;
  `?` is the key table), "only what I can answer
  here", and the app's own screens (B42): "setup", "integrations",
  "charts", "try cloud discovery", "open the config file", "check the
  config", "show Neil's paths", "organize sessions", "slack thread", "send
  feedback", "performance overlay", "copy the agent config guide", "open
  claude.ai", and on the session in focus "memory of this session", "attach
  files", "attach the clipboard image" (staged for the next message typed
  in its terminal) (each a modal overlay with its own keys, a copy, or a
  read; `Esc` closes it), "assign a topic…" and "add a learning…" (the
  text field, §9.5), "post to anu…" (a dialog, §9.7) and "anu: use
  identity {name}" for each identity not in use (a local switch). A result
  row shows the command's own key when it has one.
- Claude's slash commands (B53): while the pane in focus shows a live
  Claude session that Neil hosts, the list has its slash commands, `/name`
  with the source and the words (the session's own commands found on disk
  off the UI thread, else the built-ins). `slash` lists them all; `/` or a
  name narrows them. `Enter` on one only writes `/name` (and a blank after
  one that takes arguments) into the reply field (an ask) or the follow
  up… field (any other hosted session), at the cursor, with the kept draft.
  From inside the field `Ctrl+P` opens the menu over it. Nothing leaves
  before `Ctrl+Enter` (T1); one that cannot be undone (`/clear`) says so
  when it goes in.
- By name, an act with an outside effect opens its dialog or its confirm.
  `Enter` in the find field never runs one.
- When the strip names an item the panel shows it in a band with the
  strip's two chords.
- `,` with the field empty, `Ctrl+P`, `Ctrl+Shift+Space` and `Esc` close
  the panel. Focus returns to where it was.

### 9.7 Confirms, dialogs, the lock, the first-run card

**Confirm.** Names the object and what will happen ("Approve #482 at
77b0d13? You opened 2 of 23 files."). `Ctrl+Enter` accepts. Every other
key closes it and is used up: it does nothing else and does not lock
(T2). A confirm needs a key-down after it opened. It is a bar over the
bottom of the pane, right above the action row, as the lens confirm is:
the head, the card and the top of the evidence stay in view. The action
row then holds `Ctrl+Enter accept` and `Esc cancel` (B11, B12).

**Dialogs.** New session… (`Ctrl+K`), resume session…, run workflow…,
edit config with Claude…: `Tab` `Shift+Tab` field · `Enter` next field (a
new line in a multi-line field) · `Ctrl+Enter` start, resume, run, send ·
`Esc` close, the draft is kept. Profile… (`Shift+P`): a list; `Up` `Down`
· `Enter` choose · `Esc`.

**Post to anu…** (by name, B53; only with an anu identity for the
profile, else the name says so). The dialog names the identity it posts
as. `Enter` is a new line. The first `Ctrl+Enter` asks for the preview (a
local render; nothing is posted) and the dialog shows it with its code;
`Ctrl+Enter` again, on exactly the text the preview showed, posts it with
that code and closes the dialog. An edit drops the preview: the next
`Ctrl+Enter` asks for a new one. A held `Ctrl+Enter` does nothing (F5).
`Esc` closes, the draft is kept, the preview is not.

**Lock card** (T5). In the place of the card's status line: "Keys are
off. You typed `r`. Nothing was sent." `Esc` turn keys on. Where the pane has no card (a lens, a PR pane, a watch pane) the lock card is one 36 px bar over the action row. The pane then
draws exactly three caps: `Esc`, `Ctrl+Z`, `Ctrl+Shift+Space`. Block
heads lose their hints and options lose their caps.

**First-run card**, once (`ui.stage_intro`): the old keys and the new
ones; "Typed text never answers: an answer key works only as the first
key."; the arrow family for queue order.

| Old key | It was | Now |
|---------|--------|-----|
| `Shift+I` | inbox | the stage is the inbox; `Alt+G` is the list |
| `Ctrl+1` … `Ctrl+6` | views | `Alt+S` `Alt+R` `Alt+F` `Alt+L` `Alt+D` `Ctrl+,` |
| `Tab` | next view | next pane |
| `/` | filter the rail | find inside the pane; `,` finds anything |
| `Shift+U`, `Shift+N`, `Shift+W` | updates, notices, artifacts | `,` and the name; updates are in the feed |
| `Enter` on a run or a PR | rerun, open | `Shift+R` rerun… · `o` open |
| `y` in a confirm | confirm | `Ctrl+Enter` |
| `Shift+A` on a session | auto-advance | preference `ui.advance`; `Shift+A` is approve… on a PR |
| `Shift+O` on a session | open on claude.ai | `Alt+Enter`; `Shift+O` is "related beside" |
| `` ` `` | previous view | `Esc` |
| `g` · `z` `p` `m` | next · snooze, pin, mute | `Down` · `Shift+Down` `Shift+Up` `Shift+Right` |

An old chord that is free in Stage (`Ctrl+1`…`6`, `Shift+I`, `Shift+U`,
`Shift+N`, `Shift+W`, `` ` ``) does the new act and shows a one-line
notice with the new key the first three times. Settings › layout switches
back at any time; both layouts read the same state.

## 10. Input rules

| # | Rule |
|---|------|
| R1 | **A selection lives for one key.** `Enter` sends it. Another answer key replaces it. Any other key clears it. |
| T1 | **Commit is `Ctrl+Enter`.** A confirm is accepted by it and by nothing else. Every field or dialog whose content leaves Neil is sent by it; plain `Enter` there is a new line or the next field. |
| T2 | **A confirm closes on any other key.** The key is used up and does not lock. For T3 it counts as the key it is. |
| T3 | **An answer key is a first key.** `y` `n` `1`–`9` select, and `Enter` on an away card opens, only when the event before was a non-text key or a safe key. After any other text key they lock the pane. `Enter` sends only a selection that is drawn. After a send, on that item, in every `ui.advance` mode and inside the cancel window, answer keys and the away-card `Enter` are off until the item leaves. A key dropped in a hold counts as a text event for T3 unless it is a non-text key. |
| T4 | **No text key gives the keyboard to a terminal** (§8.1). `Shift+S` on a run-locally request opens the shell with the command pasted and not run, and leaves the keyboard with Neil. |
| T5 | **Lock.** With no confirm open: a text key that is not a key of the object in focus, or an answer key or away-card `Enter` that breaks T3, clears the selection and turns off every text key and `Enter` in that pane. Only `Esc` turns them on. Chords and the pointer still work. |
| F1 | A window focus gain is not an event for T3: the "event before" stays what it was when the window lost focus. |
| F2 | When Neil's own act took the focus away (`Enter` on an away card, `Alt+Enter` on a watched session, `o`), the focus gain counts as a non-text event. |
| F3 | After every focus gain, text keys and `Enter` are dropped for 0.8 s; a key dropped in this hold restarts it. `Esc`, chords and the pointer are not held. |
| F4 | A pointer click inside Neil is a non-text event for T3. |
| F5 | Key repeat acts only on list movement, on text and editing keys in a field, and on zoom. Every other key acts once per key-down. |

An act with an outside effect, or a destroy, starts in exactly one of
three ways (I7):

| Way | Acts | Final key |
|-----|------|-----------|
| A `Shift` key, then a confirm that names the object | approve, auto-merge, rerun, discard, terminate, skip, attach, shell with a pasted command, approve all, allow and revoke a rule (Allow rules lens) | `Ctrl+Enter` |
| A field or dialog | reply, follow up…, start a session on it…, browser check…, result of a run-locally request, new session…, resume session…, run workflow…, edit config with Claude… | `Ctrl+Enter` |
| The answer path | a drawn selection on a hosted ask on the stage | `Enter`, directly after one answer key (T3) |

`a` archive… is inside Neil (it hides; `Ctrl+Z`); it has a confirm and
`Ctrl+Enter` too. Opening a page changes nothing outside Neil.

**Shell tabs.** `Alt+T` starts an empty shell with no command; `Alt+X`
ends the shell of the tab. They are the stated case of I7, by chord only
(no text key reaches them). `Alt+X` closes a shell that is idle at its
prompt at once (`Ctrl+Z` does not bring back a process). When the shell
has a running job it opens a confirm: "End shell 2 and its running job?
`Ctrl+Enter` end · `Esc`"; T2 applies, so no other key ends it. `Alt+X`
never closes the agent tab. `Alt+C` closes the pane, not the process.

Guards per act:

| Act | Own key | Commit | Guard that is not time |
|-----|---------|--------|------------------------|
| Send an answer | answer key, then `Enter` | "Will send … to …" in words | T3; R1; nothing selected at start; the guard is issued per key press against the live screen |
| Send a reply, follow-up, result | `i`, `f` | `Ctrl+Enter` | T1 |
| Approve, auto-merge | `Shift+A`, `Shift+M` | `Ctrl+Enter` | sha pin; never an own PR; never unattended |
| Rerun · discard · terminate · skip | `Shift+R` · `Shift+X` | `Ctrl+Enter` | T2 |
| Allow · revoke a rule (writes the user config) | `Shift+A` · `Shift+X` in the Allow rules lens | `Ctrl+Enter` | T2; the confirm names the rule and its folder; one write at a time; applies to sessions started afterwards |
| Shell with the command pasted | `Shift+S` | `Ctrl+Enter` | pasted, never run (I15); T4 |
| Attach a cloud session | `Shift+D` | `Ctrl+Enter` | offered only when `attach = offered`; names session and login |
| Archive (Neil only) | `a` | `Ctrl+Enter` | `Ctrl+Z` |
| Close a shell tab | `Alt+X` | `Ctrl+Enter` when a job runs | idle shell: closes at once; running job: confirm (T2) |
| Keys into a shell | `Alt+Enter`, `Alt+T`, click | — | T4 |

## 11. Timing

| What | Value | Rule |
|------|-------|------|
| Advance | on delivery | After a send the stage advances when the answer is delivered. "Not sent" stays on the item. `ui.advance = key`: the card says `sent · Down next` and nothing moves until `Down`. `off`: never. |
| Hold after an app-driven change of the stage | 0.8 s | Text keys and `Enter` are dropped, not queued. `Ctrl+Z` and `Esc` are live. It runs while the person reads the new item. (I6) |
| Hold after a focus gain | 0.8 s, restarted by a dropped key | F3 |
| Hold on the strip's chords after the strip renamed its item | 0.8 s | R6 |
| Confirm | needs a new key-down | F5 |
| Notice | until the next act | never by time |
| Peek follows the selection | 120 ms | static skeleton blocks meanwhile |
| Terminal resize | debounce 150 ms | acts of the person only |
| Snapshot of a terminal not in focus | at most 1 per s | on a generation change |
| Cloud check on demand (`r`, window focus) | at least 30 s apart | one limiter; in the cloud source's own task (I20). `r` inside the limiter checks nothing and draws the notice "checked 12s ago · next check at 14:02:41"; the chip stays, it acts. |
| Poll | every 60 s | the strip says so; no countdown |
| Stale | a source older than 3 polls | chip in the Line |
| Opened item | back after 10 min if it still waits | §7.4 |
| Age clock | one value every 10 s | §7.1 |
| Digest "while you were away" | marked seen after 1.5 s in focus | all-clear and feed. The all-clear's line counts the OS notifications shown while the window had no focus: "3 notifications while you were away". A count only, never what one said (I10). It stays while the person is here and goes with the next absence; coming back to items drops it. |
| Cancel window | `ui.send_delay_s`, off by default | With a delay, `Enter` shows "Sending 2 · {option} to {title} at 14:02:09 — `Esc` cancel · `Enter` send now". The time is written once. One timer, off the UI thread. The stage does not advance before delivery. The send is cancelled when the app loses the item. |

No motion anywhere. A state change is shown by content.

## 12. Keymap

A key's modifier says what kind of act it is.

| Class | What it does | Members |
|-------|--------------|---------|
| plain key | acts on the object in focus; reversible, or opens a view, a field or a confirm | §12.3, §12.4 |
| `Shift` + arrow | queue order | `Down` `Up` `Right` |
| `Shift` + letter, outside act | opens a confirm | `A M R X D S` |
| `Shift` + letter, inside Neil | — | `O P J K G F` |
| `Alt` + key | goes somewhere or arranges what is shown; never changes data. `Alt+T` and `Alt+X` open and close Neil's own shell tab: the one stated case of I7 (§10) | `G S R O F L D` · `V C B` · `T X H 1–5` · `J K` · `Enter` |
| `Ctrl` + key | app commands | `K P Z T N` `,` `=` `-` `0` `Enter` |
| `Ctrl+Shift` + key | Neil's keys while a terminal has the keyboard; they work elsewhere too | `T Space L N C V` · `P` · `A` (PR lens) |

No chord is in two classes. No chord uses `Ctrl+Alt`. `Shift` on a key
that is neither an arrow nor a letter is a plain key: `Shift+Tab`,
`Shift+Enter` (a newer match in a terminal's find field, §12.5), and
`Shift+PgUp` `Shift+PgDn`, the scrollback of a hosted session's terminal
with the keys at Neil (§8; in terminal focus they are the PTY's, as every
key outside §12.2) (B53). Marks below: †
also in the find field; ‡ also in terminal focus; § also in every text
field. `Ctrl` reads `Cmd` as well on macOS. `Alt` is Option on macOS and
may be Super on Linux (§13).

### 12.1 Global, every Normal mode

| Key | Action |
|-----|--------|
| `,` · `Ctrl+P` § · `Ctrl+Shift+Space` §‡ | the menu |
| `Alt+G` `S` `R` `O` `F` `L` `D` † | lens: queue, sessions, pull requests, workflows, feed, ledger, diary |
| `Ctrl+,` § | settings |
| `Alt+V` · `Alt+C` · `Alt+B` † | split right · close pane · facts column |
| `Alt+Enter` † | go type in it: terminal focus (hosted) or the claude.ai page (watched) |
| `Tab`, `Shift+Tab` | next, previous pane |
| `Down` | next queue item into the pane in focus (in a list: next row) |
| `PgUp` `PgDn` | page what is in focus |
| `/` · `.` · `?` `F1` § | find inside the pane · all actions for the object · help |
| `Esc` § | back one layer: unlock, clear a selection, close a confirm, field, visit or dialog, clear marks, pop `back` |
| `Ctrl+Enter` §‡ | commit. In terminal focus it is held back: not sent to the PTY, nothing else happens. |
| `Ctrl+Z` | take back my last housekeeping act. In a field: the field's own undo. |
| `Ctrl+K` § | new session… |
| `Shift+P` · `Ctrl+Shift+P` § | profile… · every filter off |
| `Ctrl+T` § · `Ctrl+=` `Ctrl+-` `Ctrl+0` §‡ | theme · zoom |

Not Stage keys: `g`, `x`, `z`, `p`, `m` (plain), `Ctrl+F`, `Ctrl+1`–`6`
(hint only, §9.7).

### 12.2 Terminal focus: eight reserved chords

| Chord | Action |
|-------|--------|
| `Ctrl+Shift+T` | leave the terminal |
| `Ctrl+Shift+Space` | menu |
| `Ctrl+Shift+L` | look: open the item the strip names (a visit) |
| `Ctrl+Shift+N` | not now: put the strip's item off. It stays in the queue at its rank and never returns by itself; the strip then names the next arrival |
| `Ctrl+Shift+C`, `Ctrl+Shift+V` | copy, paste (macOS also `Cmd+C`, `Cmd+V`) |
| `Ctrl+Enter` (macOS also `Cmd+Enter`) | held back; the strip says why |
| `F1` | the quick sheet "How do I…" (enterprise track A); `send F1 to the terminal`, by name, sends it to the PTY |

Zoom also stays Neil's. All else goes to the PTY, in every terminal, a
shell tab included. `Ctrl+Shift+L` and `N` do nothing when the strip
names no item and none is put off. The set is resolved before the key is
encoded, whatever keyboard protocol the terminal later supports.

Why these letters: Neil's terminal writes the legacy encoding, where
`Shift` is not encoded. A missed `Shift` sends `Ctrl+L` (redraw) or
`Ctrl+N` (next history line): harmless at a prompt. `Ctrl+Enter` is the
same byte as `Enter` there, so no program can depend on it.

### 12.3 On an object

| Object | Keys |
|--------|------|
| Any queue item or session | `Down` next · `Shift+Down` snooze · `Shift+Up` pin · `Shift+Right` mute |
| Any object with a related object | `Shift+O` the related object in a pane beside: session → its PR; PR → its session; run → the session it started |
| Hosted ask, yes/no | `y` `n` select · `Enter` send · `i` reply (`Ctrl+Enter` sends) |
| Hosted ask, numbered | `1`–`9` select · `Enter` send · `i` reply |
| Hosted session (any) | `t` terminal view · `Alt+Enter` type in it · `f` follow up… · `a` archive… · `Shift+X` terminate… · `e` note · `w` why · `b` browser check… · `o` open elsewhere · `[` `]` facts page · shells `Alt+T` new (an empty shell, no command), `Alt+X` close (a confirm when a job runs, §10), `Alt+H`, `Alt+1`–`5` · `Shift+PgUp` `Shift+PgDn` scroll the terminal back, forward · `End` back to live · `/` find in its history (§8) |
| Watched ask (away card) | `Enter` open on claude.ai · `Alt+Enter` the same · `Shift+D` attach here… (when offered) · `a` archive… · `e` note · `w` why · `r` check now · `[` `]` |
| Watched session (any) | `Alt+Enter` open on claude.ai · `r` check now · `Shift+D` (when offered) · `a` · `e` · `w` · `[` `]` |
| Run-locally request | `Shift+S` open a shell with it… · `Shift+X` skip… · `i` result field (`Ctrl+Enter`) |
| Pull request | `Shift+A` approve… · `Shift+M` auto-merge… · `f` start a session on it… · `d` diff · `o` open |
| Workflow run | `Shift+R` rerun… · `l` log · `f` · `o` |
| Config change | `k` keep · `Shift+X` discard… · `d` diff |
| Neil item | `o` open the fix |
| Handled item | `i` reply (hosted) · `t` · `Down` back to the queue; the act's own key undoes it where it can |
| Visit | the item's keys · `Ctrl+Shift+L` full pane · `Esc` back to the terminal |
| Confirm | `Ctrl+Enter` accept · every other key closes it |
| Locked pane | `Esc` · `Ctrl+Z` · chords · pointer |

`.` lists the object's keys with their words; it holds no answer key and
no `Enter send`. It opens with no row chosen. `Up` `Down` or a click
choose a row; `Esc` closes it. `Enter` acts only on a chosen row, and
only when the event before was `Up`, `Down` or a click: after any text
key (`Space` `.` `Enter`) it is dropped. It presses that row's key; for an
outside act this opens its confirm. The same holds for the `.` list of
marked rows (§9.4).

### 12.4 In a lens

| Key | Action |
|-----|--------|
| `j` `k` arrows `PgUp` `PgDn` `Home` `End` · `h` `l` | move · fold, unfold (a group, a fold line, a title row, a parent row) |
| `[` `]` | previous, next group head (a lens with groups; the Ledger keeps its period keys) |
| `Enter` · `Alt+Enter` | open the row on the stage; on a title row or a fold: unfold it and select its first session · go type in it (session rows only) |
| `Space` · `Shift+J` `Shift+K` | mark · extend marks |
| `Shift+Down` `Shift+Up` `Shift+Right` | no marks: snooze, pin, mute the session row (not bound on a title row, a head or a fold). Marks set: §9.4. |
| `/` · `v` · `s` | filter (the field in the lens head) · layout · sort |
| `t` (hosted row) · `a` · `u` · `c` · `r` | terminal view · archive… (a title row: all its sessions, the confirm lists them) · unread · collapse the group · refresh / check now |
| `Shift+A` `Shift+M` `Ctrl+Shift+A` · `f` | PR lens: approve…, auto-merge…, approve all… · start a session on it… (the selected PR opens on the stage with the field, as `f` on its pane; B41) |
| `Shift+G` `Ctrl+N` `F2` `Alt+J` `Alt+K` · `Shift+F` | Sessions lens: groups, group order (B49) · PR lens: scope |
| `Shift+A` `Shift+X` · `r` | Allow rules lens: allow… a suggestion, revoke… a rule (each a confirm) · read the suggestions again |
| pointer | click selects · check box marks · `Shift`+click range · double click opens |

### 12.5 Text fields

| Field | Keys |
|-------|------|
| Reply, follow up…, start a session…, browser check…, result | type · `Enter` new line · `Ctrl+Enter` send · `Esc` close (the draft is kept until the item leaves) |
| Note | type · `Enter` save · `Esc` |
| Text field over the stage (title of an own group, a Settings value, a diary prompt; §9.5) | type · `Enter` save · `Shift+Enter` new line (a multi-line value) · `Ctrl+Z` undo · `Esc` cancel |
| Find field (menu) | type · `Up` `Down` · `Enter` open · `Alt+Enter` go type in it · `Shift+Enter` open beside · `Esc` · the `Alt` chords marked † |
| Filter (lens), find in pane | type · `Enter` open the first match (a title row: unfold it) / next match · `Down` to the list, the filter stays · `Esc` clear |
| Find in a terminal's history | type · `Enter` older match · `Shift+Enter` newer match · `Down` leave the field, the search stays · `Esc` clear (§8) |

On a stuck item whose reason is a failed check, `f` opens its field with a
draft that names the failed check and its first two error lines. The
person reads what will be sent; nothing leaves before `Ctrl+Enter` (T1).

`Alt` chords are live in the find field and in no other field: it holds
names, never prose. In every other field Option and AltGr type.

## 13. Platform rules for chords

One function builds the chord, in the feature-free part of `neil-ui`:
`keymap.rs::chord_from_event(logical, physical, mods, platform, scope)`.
It is unit-tested on Linux for all three platforms. Neil reads the winit
key event itself.

| # | Rule |
|---|------|
| K1 | **macOS, Option held.** (1) If the typed character is ASCII and is a bound key of the scope in focus, it is that key. (2) Else, if the chord from the physical key (`KeyG` → `alt+g`) is bound in that scope, it is that chord. (3) Else the character, as typed. In the find field no text key counts as bound, so (1) never applies there. |
| K2 | **A logical key that is not ASCII, or a dead key, with `Ctrl` or `Alt` held:** the key is the US name of the physical key (`Ctrl+К` is `ctrl+k`). Without `Ctrl` or `Alt` it is a text key with no binding: text in a field, a stray key on an object. |
| K3 | **Otherwise** the logical key. On Windows and Linux `Alt` does not change it, so the letter printed on the key is the letter of the chord on every Latin layout. |
| K4 | **No chord uses `Ctrl+Alt`.** AltGr never matches a chord and types its character. On a layout with AltGr only the left `Alt` makes a chord. |
| K5 | **`Alt` chords are live in the find field only** (§12.5). The chord is built before the field sees the key, so the letter is not typed. |
| K6 | **macOS: `Cmd` is an alias for `Ctrl`** for the `Ctrl` class. `Cmd`+`Q` `W` `H` `M` stay the system's. In terminal focus only `Cmd+C`, `Cmd+V`, `Cmd+Enter` are Neil's. |
| K7 | **Linux: `keys.go_modifier`** (§13.4). Not offered on Windows or macOS. |
| K8 | **`Alt` letters** are only letters that sit on the same physical key on QWERTY, QWERTZ and AZERTY and are not dead keys with Option on a US layout: `B C D F G H J K L O P R S T V X`. **Digit chords** (`Alt+1`–`5`, `Ctrl+0`) are read from the physical key on every platform, when K1 (1) does not apply. |
| K9 | **The renderer shell handles no key by itself.** If the patch cannot be kept, the diary loses its chord (found by name) and the two shell-tab chords move to the menu. Its debug keys (`Alt+D`, `Alt+H`, `Alt+T` by physical key) and its own zoom (`Ctrl` or `Super` with `=` `-` `0`) are removed in Neil's build by a patch on a vendored copy (`vendor/blitz-shell`, with `PATCH.md`). (I23) |

### 13.1 Consequences

- macOS with a layout where letters move (Dvorak, Colemak): Option chords
  follow the QWERTY position. Help says so; `[[bind]]` rebinding exists.
- German Mac: `[` `]` are Option+5 / 6 and are typed (K1 (1)); shell tab
  5 has no chord there (click, or the menu). There are five tabs. Option+L in the find
  field opens the ledger; `@` is pasted.
- Windows: `Alt`+letter is delivered and also passed on to the system; no
  chord uses `Alt+Space` or `Alt+F4`.
- `Ctrl+Shift`+letter is plain on all three platforms. `E` and `U` stay
  unused (input methods).
- i3 or sway with `Mod1` take most of the `Alt` class: that is the case
  for `super`.
- The renderer shell's window hook only observes a key and cannot veto
  it. K9 removes its handlers; the gui test reads the document flags.
- After K9 the document still walks focus on `Tab` and copies on
  `Ctrl+C`. K9 lists six shell handlers (three debug, three zoom) and
  these two DOM ones; Neil's reducer takes both keys first and the test
  covers them.
- `Ctrl+K` in every text field replaces kill-to-end-of-line there.
  `Ctrl+-` (readline undo) goes to zoom, not to the PTY.
- `Ctrl+=` has no reachable form on a German (QWERTZ) layout: use
  `Ctrl+Shift+=` or the menu; help says so.
- K1 reads the physical key on macOS and the logical key elsewhere; the
  build may use winit's `key_without_modifiers` on both, one table.
- `Ctrl+Shift+A` is "show archived" in the classic layout; Stage gives
  it to approve all in the PR lens only.

### 13.2 The probe

Before any chord code: `neil keyprobe` prints logical key, physical key
and modifiers per press, with no UI. It is run on macOS (US, German; one
run with winit `OptionAsAlt`), Windows (US; German with AltGr; AZERTY),
Linux (GNOME, sway with `Mod1`, AZERTY). The table goes into
`docs/UX.md` "Key delivery" and is checked chord by chord against §12.
In the running app, the same step records what the shell's three debug
keys draw today (K9).

### 13.3 Help text

Help states: Option chords follow the QWERTY position on macOS; only the
left `Alt` makes a chord with AltGr layouts; how to rebind. (r4: these notes are on the "What can I do" tab of help, under "About
the keys"; the key page keeps only the keys.)

### 13.4 `keys.go_modifier`

| Value | Behaviour |
|-------|-----------|
| `"alt"` | Default everywhere. |
| `"super"` | Every `Alt` chord is read with Super, unless one element of `XDG_CURRENT_DESKTOP` (a `:` list, case ignored) is GNOME, KDE, Cinnamon, COSMIC, Hyprland, Budgie or Unity. Then Neil keeps `Alt` and says so. |
| `"super!"` | Super everywhere, no check. |

The notice, once per start and as a row in Settings: "`keys.go_modifier =
super` is not used. {desktop} takes Super+L, D, S, V, H and the digits,
and Neil cannot see a chord the desktop took. Neil keeps Alt. To use
Super anyway set `super!`. To move one chord use `[[bind]]`." The map and
every chip print the modifier in use.

## 14. Proof tables

### 14.1 Typed words

Start: the pane has the keyboard; the event before the word was a
non-text key. `⏎` = `Enter`. Text keys per scope: hosted ask `y n` or
`1–9`, `i f e b` (fields), `a` (confirm), `t w` (views), `o` (page).
Away card: `a e w r`. PR: `f d o`. Run: `f l o`. Config: `k d`.
Run-locally: `i`. Lens: `t` (hosted row) `a u c r v s`, safe `j k h l
Space`. Safe everywhere: `[` `]` `,` `.` `/` `?`. In a lens a title row
has the lens keys except `t`; `Enter` there only unfolds.

| Typed | Hosted ask | Away card | PR · run · config | Lens | Sent / destroyed |
|-------|------------|-----------|-------------------|------|------------------|
| `ship⏎` | `s` stray: lock | lock | lock | `s` sort, `h` fold, `i` stray: lock | nothing |
| `artifacts⏎` | `a` confirm; `r` closes it (used up); `t` terminal view; `i` reply field; `facts⏎` is draft text | `a` confirm; `r` closes it; `t` stray: lock | `a` stray: lock | `a` confirm (a title row: it lists all its sessions); `r` closes it; `t` view on a hosted row, lock on a watched row or a title row | nothing |
| `profile⏎` · `pin⏎` · `my⏎` · `mute⏎` · `zoom⏎` · `z⏎` | first letter stray: lock | lock | lock | lock | nothing |
| `run workflow⏎` | `r` stray: lock | `r` check now; `u` stray: lock | lock | `r` refresh; `u` unread; `n` stray: lock | nothing |
| `notices⏎` | `n` selects; `o` clears it, opens a page; `t` view; `i` reply field; `ces⏎` draft | `n` lock | lock | lock | nothing |
| `yes please⏎` | `y` selects; `e` clears it, note field; `s please⏎` saves a note | `y` lock | lock | lock | nothing (1 note, `Ctrl+Z`) |
| `no⏎` · `yes⏎` | selects; the second letter clears it (R1) and acts; `⏎` has no selection or saves a note | lock | lock | lock | nothing |
| `on⏎` · `toy⏎` · `any⏎` | first letters act; the answer key follows a text key: lock (T3) | lock | `o` page, `n` lock | lock | nothing |
| `is it ok⏎` · `issue 42⏎` | `i` reply field; draft; `⏎` new line | `i` lock | lock | lock | nothing |
| `fix it⏎` | `f` follow-up field; draft | lock | `f` field; draft | lock | nothing |
| `test⏎` · `the⏎` | `t` view; `e` note field (`st⏎` saves "st") or `h` lock | lock | lock | `t` view, then as hosted | nothing (1 note) |
| `keep⏎` | `k` stray: lock | lock | config: `k` keep (`Ctrl+Z`); `e` stray: lock | `k` up; `e` stray: lock | nothing (1 keep) |
| `data⏎` · `exit⏎` · `xx⏎` | lock | lock | `d` diff; `a` lock | lock | nothing |
| `Approve⏎` · `AA⏎` | lock | lock | PR: confirm; the next key closes it; then lock | PR lens: the same | nothing |
| `XX⏎` · `Exit⏎` | terminate confirm; the next key closes it; `it⏎`: reply field, draft | lock | config: discard confirm; next key closes it | lock | nothing |
| `Run⏎` · `R⏎` | lock | lock | run: rerun confirm; `u` closes it | lock | nothing |
| `Shell⏎` · `S⏎` | lock | run-locally: confirm; `h` closes it | lock | lock | nothing |
| `Down⏎` · `D⏎` | lock | attach confirm (when offered); `o` closes it; `w` why view | lock | lock | nothing |
| `OK⏎` · `Open⏎` | with a PR: related pane, then `K` / `p` stray: lock. Without: lock | the same | the same | the same | nothing |
| `21⏎` · `12⏎` | the first digit selects; the second follows a text key: lock | lock | lock | lock | nothing |
| `a⏎` · `A⏎` | confirm; `⏎` closes it | same | PR: `A` confirm, `⏎` closes | same | nothing |
| `r⏎` · `w⏎` · `e⏎` | lock · view · empty note | check now, then `⏎` after a text key: lock · view · empty note | — | refresh, `⏎` opens the row | nothing |
| `⏎` · `⏎⏎` | nothing selected: nothing | opens the page: opened, `Ctrl+Z`; the second `⏎` is in the hold | nothing | opens the row; on a watched ask the second `⏎` opens its page. On a title row the first `⏎` unfolds it and selects its first session, the second opens that session | nothing (a hand-off) |
| `, go⏎` · `ok, go⏎` | `,` opens the menu; ` go` is in the find field; `⏎` does nothing (no row chosen) · `o` page, `k` lock, `,` is off | the same · lock | the same | the same | nothing |
| `/y⏎` · `.y⏎` | find in pane: text, `⏎` next match · the action list has no answer key: lock | same | same | filter: text, `⏎` opens the first match (unfolds it when it is a title row) | nothing |
| `é⏎` · `нет⏎` · `да⏎` | stray: lock (K2) | lock | lock | lock | nothing |
| `y⏎` · `n⏎` · `2⏎` | **sends** (the answer; "Will send" was drawn) | lock | lock | lock | the answer |
| any text, confirm open | — | — | — | — | the first key closes it (T2) |
| any text, pane locked | nothing until `Esc` | same | same | same | nothing |
| `[x⏎` · `]]⏎` | facts page; `x` stray: lock · two pages on; `⏎` nothing | the same; `⏎` opens the page (a hand-off) | the same; `⏎` nothing | group head before, next; `x` stray: lock · two heads on; `⏎` opens the row there | nothing (a hand-off) |
| any text, marks set in a lens | — | — | — | as with no marks; only `a` acts on marks (confirm) | nothing |
| any text and `Ctrl+Enter`, terminal focus by mistake | text on the prompt; `Ctrl+Enter` not sent | — | — | — | nothing run |
| a line typed elsewhere whose tail lands in Neil after a focus change | dropped by F3 | same | same | same | nothing |
| a held key (repeat) of `y`, `Enter`, `Shift+Down` | one act (F5) | same | same | same | at most one press |

Result: no send-by-typing and no destroy-by-typing path. The sending
streams are the one-character line `y`, `n` or a digit, after a non-text
or safe key (`[y⏎` and `]2⏎` too), on a hosted ask on the stage, with
"Will send … to …" drawn before `Enter`; in a lens, `ls⏎` then `y⏎`
opens a session row and then answers it, by the same rule (on a title row
`⏎` only unfolds, and `y` then locks the lens). A typed word can
still: save a note, open a page, hand off (set aside, `Ctrl+Z`), mark
unread, collapse, keep a config change, start a limited check, and change
what Neil shows. It cannot pin, mute or snooze.

Fuzz allow-list (test of I7). For streams of text keys and `Enter`, over
every scope and start state, the reducer may emit only:

| Kind | Commands |
|------|----------|
| Backend | `answer` (only by the way of §10: one answer key, then `Enter`, after a non-text or safe key) · `set_note` · `open_url` · `hand_off` (opened, no network) · `mark_unread` · `collapse` · `keep_config` · `check_now` and `refresh` (limited, I20) |
| View only | move · fold · mark · sort · layout · group and scope · filter and find text · facts page · open a view, pane, lens row or the related pane · menu · the profile list and a profile filter chosen in it |

For streams with every key except `Ctrl+Enter`: the same, plus `pin`,
`mute`, `snooze`, pane and lens moves, `open_shell` and `close_shell`
(`close_shell` only on an idle shell; with a running job it ends in the
confirm, which this stream cannot accept).

### 14.2 Collisions

Type (b), a key bare against the same key with the menu panel open:

| Key in the panel | There | Panel closed | Same |
|------------------|-------|--------------|------|
| `Alt+G` `S` `R` `O` `F` `L` `D` · `Ctrl+,` | open the lens | open the lens | yes |
| `Alt+V` `Alt+C` `Alt+B` · `Tab` | panes | panes | yes |
| `Ctrl+K` `Ctrl+T` `Ctrl+Shift+P` zoom `F1` | the command | the command | yes |
| `Ctrl+Shift+L` `Ctrl+Shift+N` | the strip's item | the strip's item | yes |
| `,` (field empty) · `Ctrl+P` · `Ctrl+Shift+Space` | close | open | one switch |
| `Esc` · `Up` `Down` | close · move in the results | back · move / next item | yes |
| `Enter` · `Alt+Enter` | open the result · go type in it | accept · go type in it | yes |
| a text key | text in the field | its own meaning | text entry |

Count: **0**.

Type (a), one key on two kinds of object:

| Key | Meanings | Risk |
|-----|----------|------|
| `Enter` | hosted ask: send the drawn selection · away card: open the page · list: open the row (a title row or fold: unfold) · note, find: accept | The one stated exception. One meaning per object, drawn on its button or chip. The first two obey T3. Only the first has an outside effect. |
| `Shift+X` | terminate… · skip… · discard… | one verb (reject); one per object; all confirm |
| `l` · `k` · `r` | run: log / lens: unfold · config: keep / lens: up · watched: check now / lens: refresh | harmless both sides |
| `[` `]` | object: facts page · Sessions, Queue, PR lens: group head before, next · Ledger: period | view only on every side; no state leaves Neil |
| `a` | session row: archive… · title row, fold: archive all in it… | one verb; the confirm names the count and lists the sessions |
| `Shift+Down` `Shift+Up` | queue order (stage; lens with no marks) · extend marks (lens with marks) | both inside Neil; the chip says which |
| `f` · `Down` · `Alt+Enter` · `i` | one verb each: start work on it · next · go type in it · write to it | fields send by `Ctrl+Enter` |

Type (c), two sections that disagree: none. Type (d), a drawn key that a
rule forbids: none. Type (e), a drawn key that cannot act: none. The
mockup build fails on each (§18).

### 14.3 Registry tests

In `tests/stage_registry.rs`. Numbers are stable names.

1. One chord, one action per scope.
2. A chord bound in two object scopes has the same `verb` tag, or both
   are `harmless`. `Enter` and `Shift+Down` / `Shift+Up` (marks) are the
   listed exceptions.
3. The menu scope binds no chord without a modifier; every chord it
   lists resolves to the same action in the Normal scope.
4. Every `outside-effect` action is reached by one of the three ways of
   §10; every confirm scope binds exactly `Ctrl+Enter` and treats all
   else as cancel-and-consume.
5. `Enter` on the stage is bound only to `answer_enter` and `away_open`,
   never both in one object scope; both are gated by T3.
6. No field scope whose action is `outside-effect` binds plain `Enter`.
7. The terminal scope reserves exactly eight chords (F1 added by the enterprise plan) and zoom (macOS:
   plus `Cmd+C`, `Cmd+V`, `Cmd+Enter`); `Ctrl+Enter` has no action.
8. No action whose `needs` is `stream` or `send` is offered for an
   object with `stream: none`.
9. Every chip in an action row, a block head and a strip resolves to an
   enabled command in the scope that has the keyboard; `Shift+O` is
   enabled only with a related object.
10. No chord uses `Ctrl+Alt`; every `Alt` chord's key is in the K8 set
    or is `Enter` or a digit; every digit chord is matched by physical
    key.
11. No text key resolves to an action tagged `terminal-focus`.
12. No housekeeping action (`pin`, `mute`, `snooze`) is bound to a text
    key in any scope.
13. `Alt` chords resolve in the find-field scope and in no other field
    scope.
14. In a lens scope with marks, `Shift+Down` and `Shift+Up` resolve to
    the actions of `Shift+J` and `Shift+K`; `Shift+Right` resolves to
    nothing.
15. Only movement, field editing and zoom actions accept a repeat event.

## 15. Tokens

Mockup names; in the app they are the `--cv-*` tokens of
`assets/neil.css`. Contrast is WCAG 2, computed by `tokens.cjs` in the
mockups and by `contrast.rs` in the app; both fail under the minimum.
"Lowest" is on the worst ground the token is drawn on.

| Token | Dark / Light | Use | Min | Dark | Light |
|-------|--------------|-----|-----|------|-------|
| `--fg` | #e7e8ec / #1c1d22 | text | 7 | 12.82 | 13.11 |
| `--dim` | #a9acb8 / #4b4d55 | secondary text | 4.5 | 6.94 | 6.57 |
| `--faint` | #9194a0 / #5c5e66 | labels, ages, 11 px caps | 4.5 | 5.19 | 5.04 |
| `--acc` | #8aa6ff / #2a48b8 | selection, focus, "selected"; nothing else | 4.5 | 6.71 | 6.02 |
| `--accfg` | #0b1020 / #ffffff | pane number in focus | 4.5 | 8.10 | 7.73 |
| `--redfg` | #ffa3a6 / #8a1b18 | decision label, ask strip | 4.5 | 8.20 | 7.17 |
| `--yelfg` | #f2d37a / #5e4700 | stuck words, warn strip | 4.5 | 10.17 | 7.15 |
| `--okfg` | #7fd6a8 / #15593a | passed, sent, added lines | 4.5 | 9.17 | 6.49 |
| `--bg` on `--fg` | — | inverse kind word | 7 | 15.87 | 15.44 |
| `--red` | #f2555a / #c9302c | mark: asks | 3 | 4.62 | 4.10 |
| `--yel` | #f2c037 / #8a6700 | mark: stuck | 3 | 8.75 | 4.07 |
| `--green` | #3fb97f / #1c7d4f | mark: moving | 3 | 6.32 | 4.00 |
| `--teal` | #3bb4c6 / #0b7285 | mark: review | 3 | 6.38 | 4.35 |
| `--violet` | #a78bfa / #6d3fd0 | mark: pending | 3 | 5.77 | 5.00 |
| `--grey` | #7d808c / #6c6e76 | mark: quiet | 3 | 3.99 | 3.96 |
| `--ctl` | #6b6f7d / #7d7868 | boundary of every control: key cap, option, field, check box, menu panel, kind head | 3 | 3.14 | 3.44 |
| `--redbd` | #c05a60 / #b8554e | decision card, away card, ask strip | 3 | 3.62 | 3.63 |
| `--warnbd` | #9c7f2a / #8a6f1f | stuck strip | 3 | 3.88 | 3.88 |
| `--okbd` | #2f8a60 / #3d8a63 | ready card, handled head | 3 | 3.74 | 3.52 |
| `--bd` | #23252e / #d6d2c6 | dividers (decoration; blocks are also separated by space) | — | — | — |

Marks: 10 × 10, one node each, borders and radius only.

| State | Shape | Colour |
|-------|-------|--------|
| asks | filled square | red |
| stuck | hollow square, 2 px | yellow |
| moving | filled dot | green |
| review | two bars, like `=` | teal |
| quiet | ring, 2 px | grey |
| pending | two posts, like a pause sign | violet |

A mark means a session state. Any other kind is a boxed word. Check
results are words (`passed`, `running`, `queued`). Terminal lines keep
the terminal's colours. Diff lines carry `+` and `-`. Colour is never the
only signal.

## 16. Accessibility

What Blitz exposes today (`blitz-dom`, `blitz-shell` 0.3.0-beta.6): one
AccessKit node per DOM node; the `role` attribute; `aria-label`,
`-labelledby`, `-describedby`, `-description`, `-hidden`, `-expanded`,
`-disabled`, `-selected`, `-level`. Not read: `aria-live`, `-atomic`,
`-checked`, `-pressed`, `-current`, `-activedescendant`; no bounds;
requests from an assistive tool are not handled. Hidden nodes are left
out. The tree is rebuilt per change only while a tool is connected.

| Part | Role and label |
|------|----------------|
| Line | `status`; label in words: "Triage. 75 waiting, oldest 2 days. 40 asks, 10 here, 23 stuck, 9 pull requests, 2 runs, 1 config change." Written when the total or a kind count changes, not when an age ticks. When a cloud source is stale it adds "cloud states are 6 minutes old". |
| Pane | `region`, labelled by its title |
| Strip | `alert` for an ask, `status` otherwise; its label changes with its state ("New ask: Typed error codes, acme/api") |
| Notice | `status` |
| Decision card options | `option` with `aria-selected` |
| Lens list, rows | `listbox`, `option` with `aria-selected`; a marked row says "marked" in its label; a title row, parent row, fold and group head carry `aria-expanded` and say the count ("Add the CSV import, 12 sessions, 3 moving, 9 quiet"); a needs-you row says its reason |
| Lens filter | `textbox`, label "Filter sessions"; the head says the match count |
| Menu | `menu`, entries `menuitem`; focus moves to the panel and returns on `Esc` |
| Confirm, dialogs | `dialog` |
| Chip | `button`, label "key, action"; a dim chip has `aria-disabled` |

- Reading order: Line, pane head, main column, right column top to
  bottom (the decision is last, before the action row), action row.
- Announcing an arrival cannot rest on the strip: the OS notification is
  the announced channel for a new ask. A click on it is a deep link to its
  session: the session comes onto the stage as an app-driven change (the
  hold of I6) and arms no answer key (I18). It waits while a layer, field
  or confirm is open.
- Every pointer act has a key. `.` lists the object's acts; `F1`
  searches all.
- Focus is always visible: 2 px accent border on the pane, accent bar on
  the row.
- With `ui.advance = key`, no content changes without a key.
- Light and dark pass the token table. Zoom 80–200 %.

## 17. Empty and error states

Never a blank pane. Each state names what it is and one key. A false
all-clear needs all three: queue empty, no filter hiding items, at least
one source checked (I17).

| # | Where | State | Text | Mode / style | Key |
|---|-------|-------|------|--------------|-----|
| 1 | Stage | queue empty | "Nothing needs you." + the digest + what is moving now + start chips; the frame under the card (below) | `Clear` | `Ctrl+K` |
| 2 | Stage | a filter hides the whole queue | "Nothing in Work needs you." + warn card "14 items wait in Personal. The profile filter hides them. Oldest 1d." | `Filtered` | `Shift+P`, `Ctrl+Shift+P` |
| 3 | Stage | `here` filter, only away items wait | "Nothing here needs you. 48 wait on claude.ai." | `Filtered` | `Ctrl+Shift+P` |
| 4 | Stage | all sources down | "Cannot check anything — {reason}. Shown: the last known state, 6 minutes old." Answer keys off. | `Stale` | `r` check now |
| 5 | Stage | cloud list down, nothing else waits | "Nothing known needs you — but 1,760 cloud sessions were not checked for 6 min." + warn card with the helper's reason + last-known counts | `Stale` | `o` open the fix · `r` |
| 6 | Stage | cloud list down, cloud items waited when last checked | They stay in the queue and the count. Head note `cloud state 6m old`; the Line has `stale: cloud 6m` and `oldest ≥`. | — | `Enter` · `r` |
| 7 | Stage | no sessions at all | "No sessions yet." + the setup checklist | `Clear` | `Ctrl+K`, `Ctrl+,` |
| 8 | Stage | safe mode (a Neil item) | "Config has a problem — Neil started in safe mode." + reason | `NEIL` head | `o` open the fix |
| 9 | Triage | two Neil items | head `1 of 2 Neil items`; the Line counts them first; "75 others wait" | `NEIL` head | `o`, `Down` |
| 10 | Triage | the only item was skipped | "skipped once · nothing else waits, so it is here again"; `1 ask`; no `Down next` chip | — | `Shift+Down`, the answer keys |
| 11 | Triage | answered elsewhere | "Answered elsewhere. Someone answered n in the session's own terminal. Nothing was sent from here." Nothing moves until a key. | — | `Down`, `t` |
| 12 | Triage | answered on claude.ai while on stage | head note "Answered on claude.ai · moving again" | — | `Down` |
| 13 | Triage | not sent | "Not sent — the question on the screen changed while you answered. Nothing was delivered. Select again." Selection cleared. No advance. | red | select again |
| 14 | Triage | long question, many options | §6.2 | — | `1`–`9`, `i` |
| 15 | Triage | stray key | the lock card (§9.7) | warn | `Esc` |
| 16 | Triage | approve refused | "Not approved. GitHub refused: the head moved. It was 77b0d13 when you confirmed. It is 9c1e4aa now. Nothing changed on GitHub." | warn card | `d`, `o`, `Shift+A` |
| 17 | Triage | detail failed to load | "Could not load {what} — {reason}. Shown: last known." | — | `r` on a watched object or in a lens; on a hosted ask or a PR `r` is not a key (it would lock), the load retries at the next poll and `Down` moves on |
| 18 | Triage | watched ask, question text unknown | away card: "It waits for you. Neil could not read what it asks." + reason | — | `Enter` |
| 19 | Triage | opened and still waiting | head note `opened 10m ago · still waits`; Set aside row | — | `Enter` |
| 20 | Triage | session with no claude.ai link | card: "Neil found this session on GitHub only. It has no claude.ai link." | — | `Shift+O` when a PR exists |
| 21 | Triage | watched, no pull request yet | "No pull request yet. Neil looks again at {time}." No `Shift+O`. | — | `r` |
| 22 | Triage | attach refused | notice "Not attached — {reason}. Nothing changed." The key is then absent for that login. | — | — |
| 23 | Pane | session ended | "Ended {age}." + next steps | — | `f` (hosted) |
| 24 | Pane | terminal ended | §8.1 | `Focus` | `Alt+T` |
| 25 | Pane | no related object | no `Shift+O`; `.` ends with "No pull request yet." | — | — |
| 26 | Strip | not sent from a visit | §8.2 | red | `Ctrl+Shift+L` |
| 27 | Strip | `Ctrl+Enter` in a terminal | §8.2 | warn | `Ctrl+Shift+T` |
| 28 | Lens | no rows | "{Lens} is empty." + what fills it | — | per lens |
| 29 | Lens | filter matches nothing | "No match for “{text}” in 2,015 sessions." The field keeps the text. | — | `Esc` clear · `,` the menu |
| 29a | Sessions lens | nothing needs the person | Needs you is one dim line: "Nothing needs you." The groups start under it. | — | — |
| 30 | Lens | source stale or failing | head note `github: last ok 4m ago — {error}` / `cloud: last ok 6m ago — {reason}` | — | `r` |
| 31 | Menu | no result | "Nothing found." | — | `Esc` |
| 32 | Feed | digest empty | "Nothing changed since {time}." | — | — |
| 33 | Workflows | none defined | "No workflows. They live in {dir}." | — | by name: edit config with Claude… |
| 34 | Settings | `super` not used | §13.4 | notice | — |
| 35 | Any | refused act | notice with the reason | — | — |

**The frame under the card** (rows 1 to 5 and 7; C6). The card stays a
centred card of at most 760 px. Under it the stage shows what the model
already holds, in blocks of the stage's panel style that take the rest of
the frame's height: **Moving now** (the sessions that move or wait for a
review, the newest change first, each with its repo and the age of that
change; the head counts the fleet by state, `+n more`; `Alt+S`),
**Handled** (the last acts of `ui.handled`, newest first: act, item, kind,
age; `Alt+G`) and **Next** (the enabled schedules with their next run, the
sources Neil watches with the age of their last check or their failure;
the go-to keys `Alt+R` `Alt+O`). Three blocks from 1300 px, two from
900 px, one below (in that order); each lists 3 to 12 rows by the window's
height. A block with no row says so in one dim line. Row 7 has no Moving
now (the checklist is the content) and Next gives `Alt+S`. Nothing in the
frame reads a source or a terminal: it is the model as it is.

## 18. Safety invariants

Each invariant is one named test (or group) in
`crates/neil-ui/tests/stage_safety.rs` or `tests/stage_registry.rs`. A
test lands before the code it guards (`PLAN.md`). The harness drives the
real reducer: fixture and key stream in, backend commands and mode out.

| Id | Invariant | Test |
|----|-----------|------|
| I1 | Answers leave only from a hosted session item on the stage (a visit is a stage pane), through the guard. The Line, the menu, the band, the strip, a notice, a peek, a lens and a confirm send nothing. | `answers_leave_only_from_a_stage_session_item` |
| I2 | `Enter` never sends without a drawn selection. | `enter_never_sends_without_a_drawn_selection` |
| I3 | A selection lives for one key. | `selection_lives_for_one_key` |
| I4 | A stray key locks every text key and `Enter` of the pane; a key that closes a confirm is used up and does not lock. | `stray_key_locks_every_text_key_and_enter`, `key_that_closes_a_confirm_is_used_up_and_does_not_lock` |
| I5 | Digits only select. `Enter` on the stage only sends a drawn selection or opens the page of an away card. | `digits_only_select`, registry test 5 |
| I6 | 0.8 s hold after an app-driven change of the stage, after a focus gain (restarted by a dropped key), and on the strip's chords after a rename. | `app_driven_change_holds_for_800ms`, `focus_gain_holds_and_restarts`, `strip_rename_holds_its_chords` |
| I7 | No outside effect and no destroy except by the three ways of §10. | `fuzz_no_outside_effect_without_own_key_and_commit` (the words of §14.1 over every scope, start state, the lens, the menu, the find field and the `.` list, and random streams, against the two allow-lists) |
| I8 | A confirm accepts `Ctrl+Enter` only and closes on every other key. Fields with an outside effect send by `Ctrl+Enter` only. | `confirm_accepts_ctrl_enter_only_and_closes_on_any_other_key`, `outside_effect_fields_send_by_ctrl_enter_only`, `alt_x_asks_when_a_job_runs`, `dot_list_enter_needs_a_chosen_row` |
| I9 | Approve is pinned to the commit shown, never for an own PR, never unattended; the same gate from the stage and from a lens. | `approve_is_sha_pinned_not_own_not_unattended`, `approve_from_stage_and_lens_same_gate` |
| I10 | The Line, the strip, the notice, a peek and a lens row never show question, option, command or last-message text; a hosted peek and a lens row show only terminal lines above the open question. | `line_never_shows_question_or_command_text`, `strip_notice_peek_and_rows_never_show_question_text` |
| I11 | The app never gives the keyboard to a terminal, and no text key does. | `app_never_gives_keys_to_a_terminal` (fuzz: terminal focus begins only on `Alt+Enter`, `Alt+T`, a click, or `Esc` to a snapshot), registry test 11 |
| I12 | The menu scope binds no plain key. | `menu_scope_binds_no_plain_key` |
| I13 | One chord, one action per scope; the same verb across object scopes. | `one_chord_one_action_per_scope`, `same_verb_across_object_scopes` |
| I14 | The GUI holds no PTY handle; no app event resizes a PTY. | `gui_holds_no_pty_handle`, `app_events_never_resize_a_pty` |
| I15 | Neil never runs what a cloud session asks; the command is pasted. | `cloud_command_is_pasted_never_run` |
| I16 | Counts agree (§3.1), with opened. | `counts_agree` (property) |
| I17 | No false all-clear: empty, a filter hides, the `here` filter, all sources down, cloud list down. | `no_false_all_clear` |
| I18 | An answer key or the away card's `Enter` acts only directly after a non-text key, a safe key, a click, or a focus gain that Neil's own act caused; never inside a hold. | `answer_key_and_away_enter_are_first_keys`, `focus_gain_arms_only_after_neils_own_hand_off` |
| I19 | An object with `stream: none` offers no action that needs a stream or a send route, and never says "live", "tail" or "terminal". | `watched_object_offers_no_stream_or_send_action`, `watched_object_never_says_live`, registry test 8 |
| I20 | A cloud check never runs on the UI thread and never more often than every 30 s on demand. | `cloud_check_is_off_the_ui_thread_and_30s_apart` |
| I21 | In terminal focus `Ctrl+Enter` never reaches the PTY, in any tab. | `ctrl_enter_in_terminal_focus_never_reaches_the_pty` |
| I22 | An age text is at most 10 s behind under one minute, and no age is computed per frame. | `age_text_is_at_most_10s_behind_and_never_per_frame` |
| I23 | The renderer shell handles no key by itself. | `renderer_shell_handles_no_key` (gui test) |
| — | Registry tests 1–15 (§14.3) | `terminal_scope_reserves_exactly_eight_chords`, `no_chord_uses_ctrl_alt`, `alt_chords_use_stable_letters`, `digit_chords_match_the_physical_key`, `no_text_key_gives_terminal_focus`, `no_housekeeping_action_on_a_text_key`, `alt_chords_live_in_the_find_field_only`, `chips_resolve_to_enabled_commands`, `marks_turn_shift_arrows_into_extend`, `only_movement_editing_and_zoom_repeat` |

Also fixed: key repeat (F5) is tested by registry test 15; a bulk act is
one undo entry (`bulk_act_is_one_undo_entry`); the handled list holds no
question text (`handled_holds_no_text`).

Checks of the mockup build (they fail the build; the same rules are
tests in the app where they apply): text under 11 px; a bar that
overflows; a prose line over 110 characters; a cell narrower than its
text; every count through one function with the relations of §3.1;
`1 asks`; a key cap outside the allow-list; `z` `m` `p` `g` `x` as a
cap; a forbidden word or key on a watched object; a polled row whose
block head lacks its source age; `other` in the Line; a full page
without the Line; `Shift+O` with no related object; any cap but the
three in a locked pane; a queue-order chip in a lens with marks; `all actions` without `(+n)`
when chips were dropped; a dim `Enter send` chip (a chip is drawn only
when its key acts); a lens with more than two list columns; a lens column
whose first line is not a head; a title row whose `× n` is not the number
of its sessions; a session on two lines of the Sessions lens; a
needs-you row without a reason; a lens head without the filter field.

Lens tests in the app (`tests/stage_lens.rs`): `title_key_groups_equal_titles_only`
(property: equal keys ⇔ one row; idempotent; a counter is removed, `#n`
and a bare number are not), `every_session_is_on_one_line_or_behind_one_count`
(property, with I16), `a_column_starts_with_a_head_and_cuts_no_row`,
`needs_you_is_first_open_and_within_its_budget`,
`title_row_enter_only_unfolds` (I7 fuzz over title rows).

## 19. Scenarios and the picture index

### 19.1 Scenario counts

Counting rule and fixtures F and F2: `rubric.md` §2, §3, §5.

| # | Path | Count | Target / limit |
|---|------|-------|----------------|
| S1 | `y` `Enter` | 2 | 2 / 3 |
| S2 | (`y` `Enter`) × 3, two holds | 8 | 7 / 9 |
| S3 | `i`, 10 characters, `Ctrl+Enter` | 12 | 12 / 13 |
| S4 | `Ctrl+Shift+Space` `Alt+R` `j` `j` `Shift+A` `Ctrl+Enter` `Esc` | 7.5 | 5 / 8 |
| S5 | `Ctrl+Shift+L` `y` `Enter` `Esc` | 4.5 | 5 / 7 |
| S6 | `,`, 4 characters, `Down`, `Alt+Enter` | 7 | 7 / 8 (§9.6: `Enter`/`Alt+Enter` act only on a chosen row) |
| S7 | `Esc` `i` | 2 | 2 / 5 |
| S8 | `Shift+O` (`t` first when the pane does not show the terminal: 2) | 1–2 | 3 / 5 |
| S9 | `Ctrl+K` | 1 | 1 / 2 |
| S10 | `Alt+S`, click the box of the stale fold (2), `a`, `Ctrl+Enter` | 5 | 8 / 12 |
| S11 | `Alt+F` | 1 | 2 / 3 |
| S12 | `Alt+G`, click row 17 (2), `Enter` | 4 | 4 / 7 |
| S13 | `Ctrl+Z` | 1 | 1 / 2 |
| S14 | click the option, click `Enter send` | 2 | 2 / 3 |
| S15 | `y` `Enter` | 2 | 4 / 6 |
| S16 | `Alt+S` | 1 | 2 / 4 |
| S17 | `Enter` on the away card | 1 | 1 / 2 |
| S18 | `Enter`, hold, `Enter`, hold, `y`, `Enter` | 6 | 5 / 7 |
| S19 | nothing: Set aside row "still waits · checked 12s ago" | 0 | 0 / 2 |
| S20 | `Ctrl+Z` | 1 | 1 / 2 |
| S21 | nothing: state block, Checks by name, source ages | 0 | 0 / 1 |
| S22 | `,`, 4 characters, `Down`, `Alt+Enter` | 7 | 7 / 8 (§9.6) |
| S23 | `Ctrl+Shift+L` `Enter` `Esc` | 3.5 | 3 / 5 |
| S24 | `Down` `Down` `y` `Enter` (2 with the `here` filter) | 4 | 4 / 6 |
| S25 | click the first row (2), `Shift`+click the last (1), `a`, `Ctrl+Enter` | 5 | 8 / 12 |

At target 21 of 25. Within limit 25. Failed 0. Keyboard only, S25:
`Space`, `Shift+Down` × 7, `a`, `Ctrl+Enter` = 10.

Above target by decision, not by omission:

| # | Why it stays |
|---|--------------|
| S2 8/7 | The hold makes a blind `y` `Enter` on an unread item fail. T3 does not replace it: `y` after `Enter` is a first key. |
| S4 7.5/5 | Leaving the PTY costs 1.5; approve costs its key and a confirm; the way back is the person's key (I11). An eighth terminal chord would save one key and still miss the target. |
| S18 6/5 | `Enter` on the next away card inside the hold would let a bounced key open two pages. |
| S23 3.5/3 | The app never gives the keyboard to a terminal (I11): the `Esc` stays. |

### 19.2 Reference pictures

Each row is the latest drawing of that screen. The Sessions lens of §9.3
is drawn in `mockups/lens-r1/`; the older lens pictures (27, 29, 43, 62)
still show the four-column lens and are valid for their marks, confirm
and peek content only. `mockups/round8/` holds
the pages changed last; a page not there is in `round7/`, else `round6/`.
The Blitz dark render of the same page is in the `blitz/` folder beside
it.

| Screen or state | Picture (Chrome); Blitz in `blitz/` beside it |
|---|---|
| Triage, hosted ask, yes/no, nothing selected | `mockups/round7/01-triage-ask-yesno.png` |
| Triage, numbered ask, option selected ("Will send") | `mockups/round7/02-triage-ask-options-selected.png` |
| Triage, pull request | `mockups/round7/03-triage-pr.png` |
| Notice after a send | `mockups/round7/04-recovery-notice.png` |
| Handled state after Esc | `mockups/round6/05-recovery-back.png` |
| Terminal focus, an ask arrives (strip) | `mockups/round6/06-terminal-arrival.png` |
| Short pane (visit) over a terminal | `mockups/round7/07-terminal-answer-here.png` |
| Back in the terminal after a send | `mockups/round6/08-terminal-returned.png` |
| Strip states, hosted | `mockups/round8/09-strip-states.png` |
| Menu with the map and the band | `mockups/round6/10-menu-arrival.png` |
| Queue lens with Handled | `mockups/round7/11-lens-queue.png` |
| Sessions lens, 1440, two columns, title rows | `mockups/lens-r1/12-lens-sessions.png` |
| All clear | `mockups/round6/13-all-clear.png` |
| A filter hides the queue | `mockups/round6/14-filter-hides-queue.png` |
| Triage wide, 1920 | `mockups/round7/15-triage-wide-1920.png` |
| Focus, three panes, 1920 | `mockups/round7/16-focus-three-panes-1920.png` |
| Triage narrow, 1024 | `mockups/round7/17-triage-narrow-1024.png` |
| Triage compact, 760 | `mockups/round7/18-triage-compact-760.png` |
| Triage at zoom 200 % | `mockups/round7/19-triage-zoom200-1440.png` |
| Triage, light theme | `mockups/round7/20-triage-light.png` |
| Triage, stuck | `mockups/round7/21-triage-stuck.png` |
| Short pane after a send | `mockups/round6/22-short-pane-sent.png` |
| Short pane, stacked, three panes at 1600 | `mockups/round7/23-short-pane-narrow-1600.png` |
| Lock after a stray key | `mockups/round8/24-stray-key-lock.png` |
| Approve confirm | `mockups/round7/25-confirm-approve.png` |
| Sessions lens, 1920, 2,000 sessions grouped | `mockups/lens-r1/26-lens-sessions-1920.png` |
| Sessions lens, narrow 1024, one column, watched peek | `mockups/lens-r1/63-lens-sessions-1024.png` |
| Sessions lens, 1024, page 2 with a continued head | `mockups/lens-r1/64-lens-sessions-1024-page2.png` |
| Sessions lens, compact 760 | `mockups/round6/27-lens-sessions-760.png` |
| Queue lens at zoom 200 % | `mockups/round7/28-lens-queue-zoom200.png` |
| Sessions lens, stale fold marked, archive confirm | `mockups/round8/29-lens-stale-confirm.png` |
| All sources down | `mockups/round7/30-sources-down.png` |
| Long question, many options | `mockups/round7/31-many-options-long-question.png` |
| Approve refused | `mockups/round7/32-approve-refused.png` |
| Answered elsewhere | `mockups/round6/33-answered-elsewhere.png` |
| Not sent | `mockups/round7/34-not-sent.png` |
| The only item, skipped | `mockups/round7/35-only-item-skipped.png` |
| Terminal ended | `mockups/round6/36-terminal-dead.png` |
| Two Neil items | `mockups/round7/37-two-neil-items.png` |
| Cancel window | `mockups/round7/38-cancel-window.png` |
| First-run card | `mockups/round7/39-first-run-from-classic.png` |
| Triage, watched ask, attach offered | `mockups/round8/40-triage-cloud-ask.png` |
| Watched ask, text unknown, attach off | `mockups/round8/41-triage-cloud-ask-no-text-no-attach.png` |
| Watch pane, running, PR beside | `mockups/round8/42-watch-pane-running.png` |
| Sessions lens, mostly cloud, watched peek | `mockups/round8/43-lens-sessions-mostly-cloud.png` |
| Strip states, watched | `mockups/round7/44-strip-states-cloud.png` |
| After two hand-offs: [opened] 2, Set aside | `mockups/round8/45-after-hand-off.png` |
| Cloud list down, nothing else waits | `mockups/round7/46-cloud-not-checked.png` |
| Opened 10 min ago, still waits | `mockups/round8/47-opened-still-waits.png` |
| Session with no claude.ai link | `mockups/round8/48-no-link.png` |
| Watched stuck item | `mockups/round8/49-watched-stuck.png` |
| Short pane for a watched arrival | `mockups/round8/50-short-pane-cloud-arrival.png` |
| Three panes at 1920: watch, PR, queue | `mockups/round8/51-watch-three-panes-1920.png` |
| Watched ask at 1024 | `mockups/round8/52-triage-cloud-1024.png` |
| Watched ask, compact 760 | `mockups/round8/53-triage-cloud-compact-760.png` |
| The here filter | `mockups/round8/54-filter-here.png` |
| Archive 8 watched sessions: confirm | `mockups/round8/55-archive-cloud-confirm.png` |
| Snooze, then answer (no lock) | `mockups/round8/56-snooze-then-answer.png` |
| Watched ask at zoom 200 % | `mockups/round8/57-triage-cloud-zoom200.png` |
| Watch pane at zoom 200 % | `mockups/round8/58-watch-pane-zoom200.png` |
| Away card, locked | `mockups/round8/59-away-card-lock.png` |
| Run-locally card with the Shift+S confirm | `mockups/round8/60-run-locally-confirm.png` |
| New-session dialog | `mockups/round7/61-new-session-dialog.png` |
| Sessions lens with marks: Shift+arrows extend | `mockups/round8/62-lens-marks-extend.png` |

## 20. Not in this design

- More than one window.
- Free pane resize, drag to split, saved named layouts.
- Any new data source; a send route to cloud sessions.
- New content for the diff view, Workflows and Feed: they show their
  existing bodies in the lens frame.
- Fuzzy title matching, title rows across repositories, a per-row token
  sparkline, hover-only information, a density setting (§21 says why).

## 21. What the earlier redesign gave, and where it is now

The earlier redesign (classic layout: `docs/design/ui-redesign/round-1.md`
to `round-3.md`, shots 240–259, `docs/UX.md`) is the base line. Every
improvement it made is listed. *Kept*: the same thing. *Changed*: the
same job, another place or form. *Back*: Stage had lost or weakened it
and this spec restores it. *Dropped*: not in Stage, with the hard reason.
A row marked Back is a requirement like any other in this document.

| # | Earlier improvement (shot) | Now | Where | Note or reason |
|---|----------------------------|-----|-------|----------------|
| 1 | Rail drawn for a real fleet, one line per row (240) | Changed | §9.1, §9.3 | no rail; the Sessions lens is the list, at most two columns |
| 2 | NEEDS YOU and STUCK sections on top (242) | Back | §9.3 order, part 1 | was one fold line per repository |
| 3 | Attention budget, "+n more wait for you" (243) | Back | §9.3 budget | by column height: the first group head is always on page 1 |
| 4 | Two row heights; sub-line with reason, repo, cause, PR | Back | §9.3 rows, reason words | needs-you rows only |
| 5 | Distinct, cleaned titles | Back, stronger | §9.3 title rows | equal titles are one row with a count |
| 6 | Unread dot (changed since you looked) | Back | §9.3 rows; `u`; filter `unread` | |
| 7 | Quiet fold on "seen and unchanged", not on time (244) | Back | §9.3 seen fold | the stale fold by age stays beside it for clean-up (S10) |
| 8 | Children and subagents under their parent; same-branch siblings | Back | §9.3 children | closed by default: `▸ +n` |
| 9 | Group head with counts | Kept | §9.3 rows | five state counts |
| 10 | The person's own groups: create, move, rename, reorder, drag | Kept | §9.3 own groups; §12.4 | now written out |
| 11 | `rail.group_by` repository / status | Kept | §9.3 layout | `v`; the key sets the first layout |
| 12 | Rail search and `is:` tokens | Back | §9.1 filter field; §9.3 filter | a field in the head, one key `/`; counts are buttons |
| 13 | Folds: group, tree | Kept | §12.4 `h` `l` `c` | also title rows |
| 14 | Stable order | Kept | §9.3 sort and order | now written out |
| 15 | Ready-for-review line and ready table (251) | Changed | §9.3 head button `review`, by-state layout, group table in the peek; PR lens | pull requests to review are queue items |
| 16 | Table view for a fold, a group head or marks; "kept · PR open" (249, 250) | Back | §9.3 peek, last row; table layout | the table is the peek; the confirm still lists |
| 17 | Session brief with a verdict sentence first (241) | Back | §9.3 peek, verdict table; compact foot | on the stage the head's "here because" and the state block do this job |
| 18 | Commits and files with `+` `−` (247) | Back in the peek; kept on the stage | §9.3 peek "Changed"; §7 | |
| 19 | CI checks, failed first (253) | Kept; back in the peek | §7.3; §9.3 peek "Checks" | results are words (§15) |
| 20 | "Fix CI sends": see what will be sent | Back | §12.5, the note under the table | as the draft of `f`; commit is `Ctrl+Enter` |
| 21 | Question card: select, then send (245, 246) | Kept, stricter | §6.2; R1, T3 | never in a lens or a peek: I1, I10 |
| 22 | "Before it asked": the last events | Changed | §6.1 terminal lines above the question; Activity | |
| 23 | Cannot-answer state | Kept | §7.2 away card | |
| 24 | Recap | Kept | §6.1, §7 | |
| 25 | Block-level error in place of the block (248) | Back | §9.1 peek; §17 row 17 | one warn line |
| 26 | Detail loader: one load per rest, generation number, cache of 32 | Back | §9.1 peek | |
| 27 | No placeholder rows in the facts | Back | §9.1 "A block without data is not drawn" | watched: one dim row names what claude.ai does not report |
| 28 | Timeline spans: repeats are one row | Back | §7.2 Activity; §9.3 peek | `× n` |
| 29 | Exited local session: result, next steps, files (259) | Back in the peek; kept on the stage | §9.3 peek "Ended session"; §17 row 23 | |
| 30 | Status marks as shapes | Kept | §15 | review is two teal bars |
| 31 | Check square on the row | Changed | §9.3 reason line; table layout; peek | a mark means a session state only (§15); a check result is a word |
| 32 | Where badge removed from rows | Changed | §9.3 `cl` / `lo` | with 1,614 of 2,015 in the cloud, where decides which keys work (§2.1) |
| 33 | Age = time since the last change; "now" under a minute | Changed | §7.1 | `12s`: one clock, 10 s steps (I22) |
| 34 | Top bar: tabs with badges, the other profile's count (252) | Changed | §5 the Line | |
| 35 | Footer hints by selection | Changed | §4.3 action row | |
| 36 | Last line "63 sessions as 15 rows · 47 folded" | Changed | §9.3 head: "rows 1–58 of 388 · page 1 of 7" | |
| 37 | Narrow layout with a one-line context (257) | Changed | §9.3 compact foot; §4.4 | four lines |
| 38 | Start line "since you left" (254) | Changed | §17 row 1; Feed digest | |
| 39 | Zero and empty states (255) | Kept | §17 | |
| 40 | Light theme, contrast tests (258) | Kept | §15 | |
| 41 | `.` all actions; action row with the primary act first | Kept | §4.3, §12.3 | |
| 42 | Marks, bulk acts, archived group | Kept | §9.4, §9.3 part 5 | |
| 43 | Usage pill | Kept | §5 | |
| 44 | 2,000 sessions, 2 ms, windowed, nothing per frame | Kept | head table; §9.3 cost | |
| 45 | "As of" only when stale | Changed | §7.1 | a watched fact always shows its source age (I19, I22): it must never look fresher than it is |
| 46 | `Shift+D` named "run locally…" | Changed | §2.1, §7.2 | "attach here…", only when `attach = offered` |
| 47 | Token sparkline per row, token sum in the group head | Dropped | — | most sessions are watched and report no tokens (§7.2 Facts), so most rows would be blank; and it costs nodes on every row. Tokens are in the hosted peek's Facts. |
| 48 | Hover tooltips | Dropped | — | every piece of information needs a keyboard path (§16). The text is on the row, in the peek or in the label. |
| 49 | Density setting | Dropped | — | round 2 removed it already: one row height, two for needs-you |
| 50 | Bucket keys `1`–`4`, `0`; `g` next | Dropped | — | digits only select an answer (I5); no plain key changes the queue (registry test 12). `Down` is next; the head buttons and filter words are the buckets. |

### 21.1 Decisions on the lens redesign (user feedback round)

1. Node budget for a full lens: 1,500 (static 1920 page = 1,405 Blitz nodes).
2. Small fleets: when every row fits, title rows and parent rows open by themselves, so the list column is not left empty.
3. Title rows group only within one repo / own group, never across.
4. The stale fold stays directly under Needs you (S10 = 5 actions).
5. Needs-you rows are never title-grouped; the budget and the "+n more" line cover large counts.
6. (User feedback round 2, shots 314 and 349.) A count in a title row or a group head is a mark, a number and its state word (`2 review`, `13 quiet`), the title row's own count is `18 sessions`, and `+1 in Needs you` replaces `+1 above`: no legend and no hover (§16), except in a narrow title row: backlog F7 moves the words of a title row's counts to the heads (legend) and the hover text when the title would get less than 230 px (§9.3 Rows). Ages of a lens are plain (`2d`); `≥` stays only where no start is known (an opened cloud session in the peek). A peek table drops a column that no row fills.
