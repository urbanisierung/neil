# Stage without a terminal — cloud sessions Neil cannot follow

Status: design only. Evaluates `round3.md` + `round4.md` (round 4 wins) for one
case and proposes changes for round 6. It does not edit the rounds, the
rubric, the plan or the scores. Mockups: `mockups/no-terminal/` (demo data;
Chrome PNGs, Blitz PNGs in `blitz/`).

The case: a Claude Code session that runs on claude.ai. Neil did not start
it and has no PTY for it. There is no terminal output to draw, no tail, and
no way to send it a message. With many such sessions this is the normal
session, not an edge.

Term used below: a **watched** session = a session with no terminal stream
in Neil. A **hosted** session = a session whose terminal Neil holds.

## A. Facts: what Neil knows about a watched session

Sources are the code on this branch. "Fresh" = worst case in normal work.

### A.1 By source

| Source | How | Fresh | What it gives |
|--------|-----|-------|---------------|
| Cloud list | the local `claude` program as a helper, request `list_cloud_sessions`; one helper process per poll (`neil-backend/src/cloud_host.rs`, `neil-core/src/cloud_api.rs`, `apps/neil-desktop/src/cloud_api_source.rs`) | 60 s poll; on failure 60 s doubling to 30 min; 5 min after a refusal the person must fix | id · title (does not follow a rename) · lifecycle (`active`, `archived`, `paused`) · worker (`idle`, `running`, `working`, `requires_action`) · connected · origin · parent · repo · branch · created at · last event at · status category (`blocked`, `waiting`, `completed`, `review_ready`, `failed`) · needs action · status detail (≤ 500 chars) · recap · pending action · routine id · completed at |
| Neil's own log | event `session.cloud_status`, written at each state change, redacted | as the list | the history of states with times: the only way to know **since when** it waits |
| Transcript read | request `get_cloud_session_transcript`, newest 50 entries; only for a waiting row that is selected or in the inbox (6 rows); once per (session, last event) | once, at the state change | the last assistant message. Today it is used only to detect a "run this locally" request; the text is then dropped |
| GitHub | `gh`, source `github_pr`; PR found by a search for the session id | 60 s once the PR is known; finding the PR: 60 s doubling to 30 min | PR number, title, stage, draft, checks by name and result, approved, review asked, auto-merge, mergeable, +/− lines, head ref; commit and file lists (detail loader) |
| GitHub discovery (fallback) | commits with a `Claude-Session:` trailer | 60 s, but GitHub events can lag by hours | push activity only: active / quiet / stale. A row can have **no** claude.ai id |
| Derived | — | — | claude.ai link (from the id) · Neil state: `cloud_waiting`, `cloud_busy`, `cloud_idle`, `cloud_failed`, `cloud_done`, `cloud_unknown`, `cloud_pr` |

### A.2 What does not exist

| Missing | Effect on Stage |
|---------|-----------------|
| Terminal output, tail, scrollback | Triage evidence, peek tail, terminal pane, `t`, tab strip, tail search have nothing to show |
| A send route (`SendCloud` is in the gate but not built; Remote Control not built) | `y` `n` digits `Enter` `i` `f` cannot deliver. The only answer path is claude.ai |
| The answer options as data | Neil may know the question sentence (last message); it never knows a list of options it could send |
| Model, tokens, context, cost | Facts rows "Context" and "Tokens" are empty. (The raw list row has `model`; Neil does not parse it) |
| Wait time | `inbox_waits` uses terminal decision events only. A cloud ask has wait "unknown" and sorts last. "Asked" in the brief is the session's age |
| Sub-second state | State is up to 60 s old; when the helper fails, older, and nothing on screen says so |
| Attach on demand | `claude --cloud <id>` (`Shift+D`): only when the session is not running, per account, hidden for the profile after one refusal; a real attach is not verified. Teleport: command field only, needs a checkout |

### A.3 What exists but is not shown today

1. The **last assistant message** (transcript read): the question in the
   session's own words. This is the best evidence there is.
2. **Status detail** (≤ 500 chars) and **pending action**: stored, no reader.
3. **Time of each state change** in Neil's log: gives "waiting since".
4. The age of the last successful cloud check.

## B. Evaluation of round 3 + round 4 for a watched session

Short verdict: the design names the case in two lines (round 3 §9 "This
session can only be answered on claude.ai · `o` open (hands off)"; round 2
rule 5) and draws it nowhere. Every drawn session has a tail and answer
keys. All 16 scenarios and T1 assume a hosted session ("Terminal focus
means the keys go to the PTY of a local session").

### B.1 Screen by screen

| Screen (round 4) | What happens with a watched session | Class |
|------------------|-------------------------------------|-------|
| Triage, main column (`01`, `02`) | "Session tail · live" is the largest block, about 60 % of the screen. For a cloud ask it is empty. The head says `live` for data that is 60 s old or absent | empty space, false "live" |
| Triage, decision card | Built "from the item's answer set". A cloud ask has no answer set. The card, "Nothing selected", `y` `n`, `Enter send`, "Will send … to" are all undefined. Round 3 gives one sentence and `o` | broken evidence, undefined |
| Triage, facts | `Context`, `Tokens` have no value. `Checks`, `Diff`, `PR` are valid. No row says how old the state is | wrong facts |
| Triage, action row | `y` `n` `Enter` `i` `t` `f` are drawn for every session. `t` opens a terminal that does not exist; `i` types a reply that cannot leave; `f` follow up… has no route | dead keys |
| Triage, pane head | `asked 2d ago` / `waited 19h × 4`: the wait of a cloud ask is unknown, so the rank (wait × 4) is undefined; today it sorts last, so "first: oldest ask" is false for the fleet | wrong order, wrong age |
| Advance, notice | `sent y to {title} · delivered`. After `o` nothing was sent or delivered. "Handed off" is in the lists of round 4 §2 and G13 but has no text, no state, no way to see it again | misleading state |
| Hand-off rule (round 2 rule 5) | "leaves the queue until the session changes state". If the person opens the page and does not answer, the state never changes: the ask is out of the queue for good while the Line says fewer wait | wrong count, lost item |
| Handled state (`05`) | "the live tail", `i` reply, `t` terminal | dead keys, no tail |
| Focus pane (`06`–`08`, `16`) | A session pane is a terminal: tab strip, strip, grid, `Ctrl+Shift+T`. A watched session has none. Round 3 §9 "Not attached. `t` attach" is wrong for a running cloud session (attach is refused while it runs) | empty pane, dead key |
| Status strip | Defined for "every pane that shows a terminal". A watched pane has no strip, so an arrival has no place in the pane. The idle text (`zsh 1 · 132 × 41 · live`) does not apply | missing signal |
| Short pane ("answer here") | Opens the item with "6 tail lines, decision card", answer keys live. For a cloud arrival: no tail, no answer | broken |
| Sessions lens, peek (`12`) | "Terminal tail · live", facts `Context`, `Tokens`. Empty for most rows of a cloud fleet. `t` in the action row for every row | empty space, dead key |
| Sessions lens, rows | No sign of which rows can be typed into. `age` is undefined for cloud (session age? last event?) | missing scent |
| Line | `40 asks` mixes asks that take 2 keys with asks that need the browser. "moving" is last-known for cloud. No sign of how old cloud data is, except a `stale:` chip that round 3 names and no round draws | misleading count |
| Mode word `Terminal` | Never true for a watched pane; `Alt+Enter` "open in its terminal" (command field) has no target | dead key |
| All clear (`13`) | "Nothing needs you." is said from last-known data when the cloud list fails. Round 4 covers "all sources down", not "one source down, and it holds 88 % of the fleet" | false all-clear |
| `/` find in pane | "search a session's tail or terminal": nothing to search | dead key |
| Tokens, marks, sizes, menu | No change needed | fine |

### B.2 Per rubric scenario (the item or session is a watched cloud session)

| # | Round 4 path | With a watched session |
|---|--------------|------------------------|
| S1 | `y` `Enter` | No path. The answer cannot be delivered from Neil. Best case `o` (1 key) ends at "page open", not "delivered" |
| S2 | (`y` `Enter`) × 3 | No path; and the 3 oldest asks cannot be found: cloud wait is unknown |
| S3 | `i` + 10 + `Enter` | No path |
| S4 | terminal → approve → back | Works (the PR is on GitHub). Not affected |
| S5 | `Ctrl+Shift+Enter` `y` `Enter` | The short pane has no answer path. Unspecified |
| S6 | `Ctrl+P` 4 chars `Alt+Enter` | No terminal to focus. Unspecified what `Alt+Enter` does |
| S7 | `Esc` `i` | No answer was sent by Neil; "reply field or terminal" does not exist. The real need is "open it again": unspecified |
| S8 | `Shift+O` | Works, but the left pane is an undefined session pane |
| S9 | `Ctrl+K` | Not affected |
| S10 | lens, mark, `a` | Works (archive is local to Neil). Not affected |
| S11 | `,` `f` | Not affected |
| S12 | `Ctrl+P` 4 chars `Enter` | Works; the stage then shows the broken Triage |
| S13 | `Ctrl+Z` | Works for snooze. For hand-off: named, not specified |
| S14 | click option, click send | No path |
| S15 | facts, then `y` `Enter` | Facts half empty; no path |
| S16 | `,` `s` | Works; the state mix is last-known with no age |
| T1 | strip in the terminal pane | A watched pane has no strip: fails there |
| T2 | count + oldest | Count is right; "oldest" is wrong when the oldest ask is cloud |
| T3 | kind readable | "ask" is readable; "can I answer it here" is not |
| T4 | guard | Holds. `o` opens a browser: no outside effect, no confirm needed |

Result: with fixture F made mostly cloud, S1, S2, S3, S5, S7, S14, S15 have
no path or an unspecified one. Under rubric rule 1 ("not written down or
drawn scores as absent") C1 would fall to the 25 % band and C12 loses its
"no false all-clear" clause. The rubric does not see it because its fixture
has only hosted sessions.

## C. Design

Principle: **a watched session is a first-class object with its own
evidence, not a session with a hole in it.** Neil shows what it knows, with
the age of each fact, and one clear way to the place where the session can
be driven. Nothing on screen names a terminal.

### C.1 Model

Each session has a `reach`, computed in the view-model from data Neil
already has. Panes, cards and key sets are built from it, not from
"cloud" / "local".

| Field | Values | From |
|-------|--------|------|
| `stream` | `live` (Neil hosts a terminal) · `none` | terminal frame exists |
| `answer` | `here` (hosted, guard path) · `away` (claude.ai link exists) · `none` (no link) | hosted terminal; valid cloud id |
| `attach` | `offered` · `when_stopped` · `off` (profile marked `attach_unavailable`) | existing attach preconditions |
| `as_of` | time of the last good check per source (`cloud`, `github`) | sources |

A cloud session that the person attaches (`Shift+D`) becomes `stream: live,
answer: here` and gets the round 4 design unchanged. So the two designs
never mix in one pane.

Key rule (extends round 4 §5.1): **a key that cannot act on the object is
not drawn and is not bound.** The action row, `.`, the menu band and the
registry scope are built from `reach`. `.` ends with one dim line that says
why keys are missing ("No terminal: this session runs on claude.ai") so the
absence is explained once and not per key.

### C.2 Wait time and order

- `wait` of a cloud ask = now − time of the `session.cloud_status` event
  that first recorded the current waiting state. It is shown with `≥`
  (`waiting ≥ 2d`, `seen Tue 14:02`), because the true start is up to one
  poll earlier (or more, if Neil was not running).
- With that, cloud asks rank with the same formula (wait × 4). "Oldest" in
  the Line is true again.
- Lens `age` for a watched row = age of its last event. The lens head says
  so (`age = last event`).

### C.3 Triage on a cloud ask

Mockups: `01-triage-cloud-ask.png`, `02-triage-cloud-ask-no-text-no-attach.png`.

| Part | Content |
|------|---------|
| Pane head | position · mark · title · boxed word `cloud` · repo · profile · PR · `first: oldest ask · waiting ≥ 2d` |
| Main 1 | **What it did** — the recap from claude.ai, with its time |
| Main 2 | **Its last message** — the last assistant message from the transcript read, redacted, at most 500 characters, with `read {time} · the rest is on claude.ai`. On the stage only. Left out when the read failed |
| Main 3 | **Activity** — replaces the tail. One 24 px row per event, newest first: time · source tag (`cloud`, `github`, `neil`) · event. Events: state changes, recap updates, pushes with the first commit title, checks results per head, PR opened / ready, "you opened it on claude.ai". Foot: "Start of what Neil has seen." `/` finds in it. `PgDn` pages it |
| Main 4 | **Checks** by name with words and times; **Commits** newest 5. Both from the PR. Shown when a PR exists; they fill the space the tail had |
| Right 1 | **Facts**: State · Since · Last event · Branch · PR · Checks · Diff · Origin. Head: `cloud checked 12s ago · github 41s ago`. Last row, dim: "Not reported by claude.ai: model, tokens, context, cost" |
| Right 2 | **Changed**: top files from the PR |
| Right 3 | **Decision · on claude.ai** (the away card), below |
| Action row | `o` open on claude.ai · `Shift+D` attach here… (only when offered) · `g` next · `z` snooze · `Shift+O` PR beside · `a` archive… · `m` · `p` · `.` · `,` · `Ctrl+P` |

The away card (same place, same red boundary as the decision card, so the
eye lands where it always does):

```
■ DECISION · ON CLAUDE.AI                       waiting ≥ 2d
Drop the legacy token table?
From its last message, read Tue 14:03. The options are on claude.ai.
[ o   Open on claude.ai and answer there ]      2 px accent boundary
[ Shift+D   Attach here…  claude --cloud ]      only when offered
Neil cannot send to this session. It is set aside when opened and
returns if it still waits after 10 min.
```

- No options, no `y` `n`, no `Enter send`, no "Nothing selected". The label
  `on claude.ai` in the card head and the boxed `cloud` in the pane head
  answer T3's new half ("can I answer it here") without the action row.
- When the question text is unknown: "It waits for you. Neil could not read
  what it asks." and the reason. The rest of the screen is unchanged.
- When attach is off for the login: one dim line says so; no key.
- A permission ask (`pending action` set) shows the card head `Permission ·
  on claude.ai`. A "run this locally" request keeps the round 4 card
  (`Shift+R`, `Shift+X`, `Ctrl+Enter`).

### C.4 Hand-off

`o` is the primary key. It opens the session's page in the browser and puts
the item into the **opened** state. `o` has no confirm: it changes nothing
outside Neil.

| Step | Behaviour |
|------|-----------|
| `o` | Browser opens. The item leaves the queue total and is counted in the Line as `[opened] n`. The stage advances (push `back`). Notice: `opened  {title} on claude.ai · set aside 10 min   Ctrl+Z put back`. Never "sent" or "delivered" |
| Window gets focus again | Neil runs one cloud check at once (not waiting for the 60 s tick), at most once per 10 s |
| The check sees it moving | The item is done. Activity gets `you opened it on claude.ai · it moved again after 40s`. If it is on stage: head note "Answered on claude.ai · moving again", key `g` |
| Still waiting 10 min after `o` | It returns to the queue at its rank with the head note `opened 10m ago · still waits`. A hand-off is not an answer |
| `Ctrl+Z` | Puts the last opened item back now (queue place and stage) |
| Queue lens, Handled bucket | Entry `opened · ask · {title} · {age} · returns at {time} or o again` |

`06-after-hand-off.png`: two asks opened, the Line says `73 waiting …
[opened] 2`, the stage is on the next item (a hosted ask with its tail and
its `y` `n`), and a "Set aside" block lists what was opened and what the
last check said about each.

The 0.8 s hold after an app-driven advance stays. `o` is harmless on every
kind (round 4 §5.7: "open, nothing changes"), so a habit `o` `o` `o` opens
three pages and acts on nothing.

### C.5 Focus: the watch pane

Mockup: `03-focus-cloud-running.png`.

A watched session in a Focus pane is a **watch pane**. It has no tab strip,
no grid, no cursor.

| Part | Content |
|------|---------|
| Pane head (28) | pane number · mark · title · boxed `cloud` · repo · profile · "no terminal: it runs on claude.ai" |
| Strip (26) | Always there, as in a terminal pane. Idle: `cloud · running · last event 38s ago · checked 12s ago`; right: `nothing new since {time}` |
| State block (52) | mark · state word in 20 px (`Working`, `Waiting for you`, `Idle`, `Failed`, `Done`) · "running for 41m · last event 38s ago" · "claude.ai at {time} · next check in 48s" |
| Recap | "What it did so far", with its time |
| Activity | as in Triage |
| Changed | top files from the PR |
| Side column (270) | Checks by name · Facts (`[` `]` pages) · State today (how long in each state) · "To type into it": `o`, and when attach is possible |
| Action row | `o` open on claude.ai · `Shift+O` PR beside · `r` check now · `z` · `m` · `a` archive… · `.` · `,` |

- Mode word in the Line: `Focus`. Never `Terminal`. Keys are Normal keys;
  nothing is captured, so no `Ctrl+Shift+T`.
- `r` asks for one cloud check now (same limit as in C.4). The state block
  shows the two ages at all times, so data is never drawn as live.
- While the session runs, attach is not offered (the CLI refuses it). The
  side block says "Attach here is offered when it stops."
- `Enter` on a watched row in a lens, and `Alt+Enter` in the command field,
  open this pane. The command field labels the row's second action from
  `reach`: "open in its terminal" or "open on claude.ai" (`Alt+Enter`).

### C.6 Status strip (replaces the scope sentence of round 4 §3.1)

The strip is under the head of **every session pane in Focus**, hosted or
watched. Sheet: `05-states-sheet.png`.

| State | Text | Style | Keys |
|-------|------|-------|------|
| watch, idle | `cloud · {state} · last event {age} · checked {age}` | plain | — |
| watch, quiet too long | boxed `stuck` · title · `running, but no event for 2h 10m` | yellow | `o` |
| watch, this session asks | boxed `ask` · title · `cloud · asked now · answer on claude.ai` | red | `o` open · `z` later (plain keys: no terminal holds the keyboard) |
| arrival of another item | as round 4, plus `cloud` after the repo when it is a watched session | red | `Ctrl+Shift+Enter` · `Ctrl+Shift+Z`; the label is `open here`, not `answer here`, when the item cannot be answered here |
| opened | `opened  {title} on claude.ai · set aside 10 min · returns if it still waits` | blue | `Ctrl+Z` |
| answered there | `moving again  {title} · answered on claude.ai · seen {time}` | green | — |
| still waits | boxed `ask` · title · `opened 10m ago · still waits · back in the queue` | red | `o` |
| cloud not checked | `stale  cloud states are {age} old · {reason}` | yellow | `r` |
| no link | `cloud · found on GitHub only · no claude.ai link · last push {age}` | plain | none; `o` is absent |

The short pane for a watched arrival shows the away card and 4 Activity
rows in place of 6 tail lines. In a hosted terminal pane `o` in the short
pane opens the browser; on return to the window, terminal focus is restored
(`term_focus` of the snapshot), with the hold.

The strip still never shows question text.

### C.7 Sessions lens

Mockup: `04-lens-sessions-mostly-cloud.png` (1,760 of 2,000 are cloud).

- Row: mark · title · where (`cl` / `lo`, 11 px mono, dim) · age. The where
  column costs 18 px and answers "can I type into it" per row.
- Head: `2,000 · 1,760 cloud (cl) · 240 local (lo) · …states…`; right:
  `cloud checked 12s ago · age = last event`.
- Peek of a watched row: title · boxed `cloud` · meta · state block (44) ·
  Activity (all that fits) · Checks summary · Facts with "Not reported".
  No block is titled "terminal".
- Action row follows the selected row: `Enter` open · `o` open on claude.ai
  · `Space` · `a` · `z` · `h l` · `/` · `.` · `,` · `Esc`. `t` is drawn only
  on a hosted row. When marked rows mix both kinds, only the keys that work
  on all marked rows are drawn.
- New filter words for `/`: `cloud`, `local`, `opened`. `s` sort gains "last
  event".

### C.8 The Line

```
Neil ▾  Triage | 75 waiting · oldest 2d  ■ 40 asks (10 here)  □ 23 stuck  [PR] 9 [run] 2 [config] 1
       [opened] 2 | ● 212  = 311  ○ 1,414 | next [■ ask] Bump dependencies · web · cloud · 1d › +73 | 5h 62%
```

| Rule | Text |
|------|------|
| Asks | `{n} asks ({h} here)`. `h` = asks with `answer: here`. Shown when `h` ≠ `n`. Drop order: after the count words |
| Opened | `[opened] n`: asks set aside by `o`. Not in the total. Zero is hidden (it is not a kind) |
| `next` entry | adds `cloud` after the repo for a watched session |
| Stale | when the last good cloud check is older than 3 polls: chip `stale: cloud 6m`, and `oldest ≥ {age}`. The label read by a screen reader adds "cloud states are 6 minutes old" |
| Sum | asks + stuck + moving + review + quiet + opened = sessions |

### C.9 Stuck, failed, done

| Cloud state | Queue kind | Evidence | Primary |
|-------------|-----------|----------|---------|
| `cloud_failed` | stuck | Activity, status detail as the reason text, checks | `o`; `f` start a session on its PR… when a PR exists |
| running, no event for longer than the stuck limit | stuck (derived by Neil; the reason says so) | Activity, state today | `o` |
| checks failed on its PR | stuck | failing check names, last push | `f` on the PR, `Shift+O` |
| `completed` / `review_ready` | review (Line state) | PR card | `Shift+O` |
| `cloud_unknown` | none; row mark = quiet ring, state word "Unknown state" | — | `o` |

`f` follow up… on a watched session is absent (no send route). `x`
terminate… is absent (Neil cannot stop a cloud session). `a` archive…
stays and its confirm says "Archives it in Neil only. It keeps running on
claude.ai."

### C.10 Keys: what a watched session has

| Key | Hosted session | Watched session |
|-----|----------------|-----------------|
| `y` `n` digits `Enter` `i` | answer path | absent |
| `t`, `Alt+T/W/H/1-5`, `Ctrl+Shift+T` | terminal, shells | absent |
| `f` follow up… | dialog | absent |
| `x` terminate… | confirm | absent |
| `b` browser check… | dialog | absent |
| `o` | open elsewhere | **open on claude.ai** (primary; opened state for an ask) |
| `Shift+D` | — | attach here… (only when offered); confirm names the session and the login |
| `r` | refresh (lens) | check now |
| `/` | search tail | find in Activity |
| `g` `z` `m` `p` `a` `e` `w` `Shift+O` `[` `]` `PgUp` `PgDn` `.` `,` `Esc` `Ctrl+Z` `Ctrl+P` | as round 4 | same |

No key changes meaning. `o` already means "open, nothing changes" on every
kind; `Shift+D` and `r` are the existing bindings. Registry tests to add:
(6) no action whose `needs` is `stream` or `send` is offered for an object
with `stream: none`; (7) every chip in an action row resolves to an enabled
command for the object on stage.

Note for the move from the classic layout: today `Shift+O` is "open on
claude.ai". Round 4 gives `Shift+O` to "related beside" and `o` to "open".
This document follows round 4.

### C.11 Empty and error states

| Where | State | Text | Key |
|-------|-------|------|-----|
| Stage | cloud list fails, nothing else waits | "Nothing known needs you — but {n} cloud sessions were not checked for {age}." + warn card with the reason from the helper ("Not signed in: run claude and /login.", "Your organization turned cloud sessions off for this login.", "This claude version does not list cloud sessions. Update it.", "The cloud service did not answer. Neil tries again at {time}.") + last-known counts. Mode word `Stale`. `07-cloud-not-checked.png` | `o` open the fix · `r` |
| Triage | question text unknown | away card, text variant (`02`) | `o` |
| Triage | attach off for the login | one dim line in the card | — |
| Triage | answered on claude.ai while on stage | head note "Answered on claude.ai · moving again" | `g` |
| Triage | opened, still waits | head note `opened 10m ago · still waits` | `o` |
| Triage / pane | no claude.ai link (GitHub-only row) | card: "Neil found this session on GitHub only. It has no link." Evidence: pushes and PR | `Shift+O` if a PR exists; `o` absent |
| Pane | no PR yet | Checks / Changed / Commits blocks are replaced by one line: "No pull request yet. Neil looks again at {time}." | `r` |
| Pane | no events yet | Activity: "Neil first saw this session at {time}. Nothing has changed since." | — |
| Pane | session archived on claude.ai | state word `Done`, "Archived on claude.ai {age}." | `a` |
| Pane | attach refused | notice "Not attached — {reason from claude}. Nothing changed." The key is then absent for that login | `o` |
| Lens | cloud stale | head note `cloud: last ok 6m ago — {reason}`; marks keep the last state | `r` |

### C.12 Safety and privacy

- Invariant 1 (answers leave only from a session item on the stage through
  the guard) is untouched: a watched session has no answer keys at all.
- The last message is shown on the stage and never in the Line, the strip,
  the notice or a lens row. It is redacted like a wait reason. Peek: not
  shown (a peek is read-only context; the stage is where a decision is
  read).
- `Shift+D` starts a process and connects it to the session: `Shift` key
  and a confirm, by round 4 rule 2.
- The away card never draws option keys, so a habit `y` `Enter` after an
  advance from a hosted ask does nothing.

### C.13 Density check

| Mockup | What fills the place of the terminal | Empty area |
|--------|--------------------------------------|-----------|
| `01` | last message, 14 activity rows, 5 checks, 5 commits | right column gap above the card (as in round 4 `01`) |
| `03` | state block, recap, 13 activity rows, files; side: checks, facts, state today | under the side blocks; pane 2 as in round 4 |
| `04` | 84 rows + peek with 13 activity rows | peek foot |
| `07` | by design: an error state | large; acceptable for an error state, to be reviewed |

Blitz: all 7 pages rendered through `tools/blitz-shot` (release build).
Nodes 154–1,191; layout 3.5–13 ms; paint 5.5–15.5 ms (one cold frame, static
HTML, CPU). `01` and `03` were compared with Chrome by eye: same layout. The
CSS adds 9 classes to round 4's sheet and stays in its subset (flex,
absolute, borders, radius).

## D. Proposed rubric additions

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
| S22 | Find cloud session X among 2,000 and get to where it can be typed into | Triage, F2 | its page opened | 6 | 8 |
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

## E. For the round-6 designer

1. Add `reach` (C.1) to the model section. Build cards, action rows, `.`
   and registry scopes from it. Add registry tests 6 and 7.
2. Split the session pane in two drawn variants: terminal pane (round 4)
   and watch pane (C.5). Move the strip rule from "pane that shows a
   terminal" to "every session pane in Focus" (C.6).
3. Replace round 3 §9 "cloud item, cannot answer here" and round 2 rule 5
   with the away card (C.3) and the opened state (C.4): counted in the
   Line, returns after 10 min, `Ctrl+Z`, Handled entry, check on window
   focus.
4. Define wait for cloud asks from Neil's own state-change event and show
   `≥` (C.2). PLAN.md step 2.1 (`queue.rs`) must take it; today cloud waits
   are "unknown" and sort last.
5. Show the last assistant message and status detail on the stage (C.3).
   This needs a reader for data that is already fetched and stored, not a
   new source. Keep it out of the Line, strip, notice, peek.
6. Activity timeline as a component (`Activity`, one row model for cloud,
   GitHub and Neil events). It replaces the tail in Triage, watch pane,
   peek and short pane.
7. The Line: `(n here)`, `[opened] n`, `cloud` in `next`, `stale: cloud`
   (C.8). Extend the count check of the fixture: + opened.
8. Facts: every facts head carries source ages; "Not reported by
   claude.ai" replaces empty `Context` / `Tokens` rows.
9. Sessions lens: where column, action row from the selected row's reach,
   filter words, `age = last event` (C.7).
10. States of C.11, at least `07` and the no-text card drawn in Blitz.
11. Draw the watch pane at 1920 (three panes: watch, PR, queue), at 1024
    and compact; the light theme; a watched stuck item; the short pane for
    a cloud arrival. Not drawn here.
12. Recount S1–S16 on F and S17–S25 on F2.

## F. Open questions for the user

1. **Show the session's last message in Neil?** The data is fetched today
   and dropped. Showing it (stage only, redacted) is the largest gain in
   this document. It is text from claude.ai on a screen people share.
2. **Opened items: 10 min, then back in the queue?** Or stay out until the
   state changes (round 2), or a setting.
3. **`(n here)` in the Line**, or two kinds (`asks` and `asks away`) with
   two marks? One count keeps round 4's sum rule; two kinds make S24 a
   filter.
4. **Should Triage offer "only what I can answer here"** as a queue filter
   (S24 = 2 instead of 4)? It hides the oldest items by choice.
5. **Attach (`Shift+D`) as the second key on the card**: it is unverified
   on a real account and refused while the session runs. Keep it on the
   card, or only in `.` until verified?
6. **Check on window focus** starts one helper process per return to the
   window. Acceptable cost?
7. **Is a send route planned** (`SendCloud`, Remote Control)? If yes, the
   away card becomes the round 4 card for sessions that get it, and `reach`
   already models that. If no, parse `model` from the list row at least, so
   Facts has one more true row.
8. **Archive of a cloud session**: Neil-only, as assumed here, or should it
   archive on claude.ai too?
