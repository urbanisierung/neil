> Superseded by `stage-spec.md`.

# Redesign round 7 — Stage: defects of round 6 closed

Where this differs from earlier rounds or from `no-terminal.md`, this wins.

Status: design only. Input: `scores.md` "Round 6" (72/100, gaps G1–G10),
`rubric.md` with §5 (not changed). Mockups: `mockups/round7/` holds only
the pages that changed or are new; every other page is the round 6 page
(`mockups/round7/unchanged.md` lists them). Plan: `PLAN.md` (updated).
This round does not score itself. Everything not named here keeps its
round 6 design. The cloud defaults of round 6 §4.1 stay.

## 0. What changed, in one table

| Gap | Criterion | Decision | Section |
|-----|-----------|----------|---------|
| G6 | C2 C8 | Snooze, pin and mute leave the letters: `Shift+Down`, `Shift+Up`, `Shift+Right`, on the stage and in lenses. The lock no longer fires on "snooze, then answer". `z` `p` `m` are no keys. | §1 |
| G2 | C3 | Every block of polled data on a watched object has its source age in its head. Ages are redrawn by one timer: every 10 s under one minute, then when the minute or hour changes. No countdown text. | §2 |
| G3 | C2 | `Ctrl+Enter` is a seventh reserved chord in terminal focus: it is never sent to the PTY. I7 and registry test 4 name the three ways an outside act can start. A key that closes a confirm is used up and does not lock. Dialogs commit by `Ctrl+Enter`. | §3 |
| G1 | C1 C5 | `Alt` chords are live in the find field (the menu). In every other field they are not. | §4.1 |
| G5 | C11 | Digit chords are always read by physical key. On macOS a typed character that is a bound key wins over the Option chord. `super` is refused under GNOME and KDE. | §4.2 |
| G7 | C2 | `Enter` on an away card obeys the first-key rule. `Shift+S` (shell with the command pasted) asks. The fuzz allow-list is complete. | §5 |
| G8 | C5 | The away card has `Enter`; `Alt+Enter` is the chord everywhere; `o` is not a key of a watched session. A locked pane draws `Esc` and chords only. Run-locally is `Shift+S`, so `Shift+R` has one meaning. | §5, §6 |
| G9 | C6 C9 | Cloud pages at zoom 200 % (`57`, `58`). The watch pane shows each fact once. The cloud stage has two main columns; no card is a third empty. Light renders: not made (repository size; user's rule). | §6 |
| N1 | C5 (e) | Found in this round: the strip drew `Ctrl+Z` and `r` in terminal focus, where they go to the PTY. In terminal focus the strip draws reserved chords only. | §3.4 |
| G4 | C1 | S2, S4, S18, S23 stay above target. Reasons in §8. Not a design-only gap. | §8 |
| G10 | C8 C10 | Not design-only (roles in the renderer, users). Open. | §11 |

Adopted from `scores.md` R6.5: (a) `Shift+Down` for snooze — taken, and
extended to pin and mute, because `p` then `y` and `m` then `y` are the
same defect. One change to the recommendation: `z` does not stay in
lenses. Same act, same key (C5); a lens has no answer key, but it has
`Enter`, and a second snooze key would be a second thing to learn. (b)
`Enter` on the away card, `Alt+Enter` everywhere, no `o` on the card —
taken as written, with the T3 condition (§5.1).

## 1. G6 — queue-order keys are not text keys

### 1.1 Decision

| Act | Round 6 | Round 7 | Where |
|-----|---------|---------|-------|
| Next item (to the end of the queue) | `Down` | `Down` | stage |
| Snooze (later) | `z` | `Shift+Down` | stage, lens (row or marks) |
| Pin (first) | `p` | `Shift+Up` | stage, lens |
| Mute (out until its state changes) | `m` | `Shift+Right` | stage, lens |

One family: the arrows say where the item goes in the queue. Action rows
draw them as one group after `Down next`.

### 1.2 Why

- They are non-text keys (round 6 §1.1). T3 then holds without an
  exception: `Shift+Down` `y` `Enter` answers the next item. No `Esc`.
  The lock card now shows only after a real stray key, so it keeps its
  meaning.
- A typed word can no longer pin, mute or snooze (§7). The fuzz
  allow-list loses three commands.
- Delivery: `keymap.rs:38` already names `ArrowDown` as `down` and keeps
  `shift` for it; no layout moves the arrows; no terminal chord is
  involved (terminal focus sends them to the PTY as today).
- Defect check: (1) in a text field `Shift`+arrow selects text; the keys
  are not live in fields, as no object key is. (2) In a lens a person may
  expect `Shift+Down` to extend marks. It snoozes one row, shows the
  notice, and `Ctrl+Z` takes it back. Range marks stay `Shift+J`
  `Shift+K` and `Shift`+click; the lens action row draws the three
  queue-order keys with their words, and `.` lists the range keys. Accepted
  (§9). (3) `Shift+Right` on a laptop needs no `Fn` key; that is why mute
  is not `Shift+End`.

### 1.3 T3, restated

An answer key (`y` `n` `1`–`9`) selects, and `Enter` on an away card
opens, only when the event before it was one of: a non-text key; a safe
key; the window getting focus. After any other text key it locks the
pane (T5).

"The window getting focus" is new. `o` (open elsewhere, hosted) is a text
key; a person who reads the page in the browser, comes back and presses
`y` did nothing wrong. A typed stream cannot produce a focus change, so
the rule opens nothing: the start state of §7 already assumes a non-text
event before the first letter.

Removed from the cost table of round 6 §9: the row "`z` (or `m`, `p`,
`w`) and then an answer needs `Esc`". `w` and `t` open a view that `Esc`
closes; `Esc` is a non-text key.

## 2. G2 — ages

### 2.1 Block heads on a watched object

| Block | Head (right side) |
|-------|-------------------|
| What it did | `claude.ai · {time of the recap}` (unchanged) |
| Its last message | `read {time} · the rest is on claude.ai` (unchanged) |
| Activity | `cloud {age} ago · github {age} ago` (unchanged) |
| Changed | `github {age} ago · top n of m` (new) |
| Checks | `github {age} ago` (unchanged) |
| Commits | `github {age} ago · newest n` (new) |
| Facts | `cloud {age} ago · github {age} ago`; in a watch pane only the sources of the rows shown |
| State today | `from Neil's record · since {time}` (new; not polled, said so) |
| Set aside | per row `checked {age} ago` (unchanged) |

Build check (pages `40`–`61`): a block named Changed, Commits, Checks,
Facts or Activity inside a watched pane without `ago` in its head fails
the build.

### 2.2 The age rule (replaces "static text, redrawn on a check")

An age is text made from a time and the clock: `age_text(as_of, now)`.

| Age | Text | Redrawn |
|-----|------|---------|
| under 1 min | seconds (`12s`) | on each check result, and on a 10 s tick |
| 1–59 min | minutes | when its minute changes |
| 1 h and more | `2h 10m`, `≥ 2d` | when its text changes |

- One timer for the whole app, in the existing background runtime. It
  writes one clock value every 10 s. Nothing runs per frame.
- A view-model holds the age as text. It is written only when the text
  differs (PLAN ground rule 5), so a tick repaints only the nodes whose
  text changed: the source chips in the Line and block heads, and the
  few rows under one hour. At 2,000 sessions a lens draws at most the
  windowed rows; most show hours or days and change on no tick.
- An age under one minute is at most 10 s behind. That is the stated
  precision; no text claims more.
- The window is hidden: the timer stops. On show: one tick at once.
- No countdown. "next check in 48s" is gone; the strip says `checks
  every 60s`. Also `30` "tries every 30 s", `46` "retries every 30s",
  `47` "back at 16:31".
- `53`: the compact Line writes `+12: 9 PR 2 run 1 config` (round 6
  §6.1), as `18` does.

## 3. G3 — the commit chord

### 3.1 Terminal focus reserves `Ctrl+Enter`

| Point | Rule |
|-------|------|
| Fact | `termkeys.rs:114`: `Enter` with `Ctrl` is `\r`, the same byte as `Enter`. A program in the terminal cannot tell them apart, so none depends on `Ctrl+Enter`. (`Shift+Enter` is `ESC \r`, line 109; unchanged.) |
| Rule | In terminal focus `Ctrl+Enter` (macOS also `Cmd+Enter`) is not sent to the PTY. It does nothing else. |
| Signal | The strip of that pane: `not sent  Ctrl+Enter is Neil's commit key · you are in a terminal   Ctrl+Shift+T leave` (warn style). It goes with the next key press. Drawn on `09`. |
| Reserved set | Seven: `Ctrl+Shift+T` `Space` `L` `N` `C` `V`, and `Ctrl+Enter`. Six act; one is held back. Registry test 7. |
| Lost | Nothing a terminal program could use. `Enter` still submits. |

The slips of `scores.md` G3 now end like this:

| Intended (in Neil) | Slip | Typed into the terminal | Result |
|--------------------|------|-------------------------|--------|
| `a` `Ctrl+Enter` | still in terminal focus | `a` | on the prompt, not run |
| `Shift+A` `Ctrl+Enter` | same | `A` | not run |
| `i` text `Ctrl+Enter` | same | `i` and the text | not run; the strip says why |
| S4 path, first chord missed | same | `Alt+R` (readline: revert line), `jjA` | not run |

This also removes the reason round 6 §7 gave against one more terminal
chord. It is still not taken: see §8.

### 3.2 I7 and registry test 4, one wording

An act with an effect outside Neil, or a destroy, starts in exactly one
of three ways:

| Way | Acts | Final key |
|-----|------|-----------|
| A `Shift` key, then a confirm that names the object | approve, auto-merge, rerun, discard, terminate, skip, attach, shell with a pasted command, approve all | `Ctrl+Enter` |
| A field or dialog | reply (`i`), follow up… / start a session on it… (`f`), browser check… (`b`), result of a run-locally request (`i`), new session… (`Ctrl+K`), resume session…, run workflow…, edit config with Claude… | `Ctrl+Enter` |
| The answer path | a drawn selection on a hosted ask | `Enter`, directly after one answer key (T3) |

`a` archive… is inside Neil (it hides; `Ctrl+Z`); it has a confirm and
`Ctrl+Enter` too. Opening a page (`o`, `Enter` on an away card,
`Alt+Enter` on a watched session) changes nothing outside Neil.

### 3.3 T2 against T5

| # | Rule (final) |
|---|--------------|
| T2 | With a confirm open, `Ctrl+Enter` accepts. Every other key closes the confirm and is used up: it does nothing else, and it does **not** lock. For T3 it counts as the key it is (a letter is a text key). |
| T5 | With no confirm open: a text key that is not a key of the object in focus, or an answer key or away-card `Enter` that breaks T3, clears the selection and turns off every text key and `Enter` in that pane. Only `Esc` turns them on. Chords and the pointer still work. |

T5 no longer says "closes an open confirm": with a confirm open, T2 is
the only rule. So `a` `r`: confirm, then closed; the pane is not locked;
a following `y` follows a text key and locks.

### 3.4 Dialogs, and keys in the strip

| Dialog | Opened by | Keys |
|--------|-----------|------|
| New session… · resume session… · run workflow… · edit config with Claude… | its chord or its name in the menu | `Tab` `Shift+Tab` field · `Enter` next field (a new line in a multi-line field) · `Ctrl+Enter` start / resume / run / send · `Esc` close, draft kept |
| Profile… (`Shift+P`) | — | a list inside Neil: `Up` `Down` · `Enter` choose · `Esc` |

By name in the menu, an act with an outside effect opens its dialog or
its confirm. `Enter` in the find field never runs one. Drawn: `61`.

N1. In terminal focus every key but the seven goes to the PTY. The strip
there draws only `Ctrl+Shift+L`, `Ctrl+Shift+N`, `Ctrl+Shift+T`:

| Strip state | Round 6 keys | In terminal focus now | In a watch pane (Focus) |
|-------------|--------------|-----------------------|-------------------------|
| opened | `Ctrl+Z` | `Ctrl+Shift+L look` (the visit takes `Ctrl+Z`) | `Ctrl+Z put back` |
| cloud not checked | `r` | no key; the text stays | `r check now` |
| watch, this session asks | `Enter` open · `z` later | — (a watch pane has no terminal focus) | `Enter` open · `Shift+Down` snooze |

Registry test 9 already demands it (a chip resolves to an enabled
command in the scope in focus); the round 6 drawing broke it. `44`.

## 4. Chords

### 4.1 G1 — K5, final

**K5.** `Alt` chords are live in the find field (the menu): `Alt+G` `S`
`R` `O` `F` `L` `D`, `Alt+V` `C` `B`, `Alt+Enter`. The chord is built
from the event before the field sees the key (`gui/app.rs:2341`; the
event carries the physical key), so the letter is not typed. On macOS,
Option does not type in the find field when the chord is bound (K1).
In every other text field of Neil (reply, follow-up, note, result,
dialog fields, filter, find in pane) `Alt` chords are not live; Option
and AltGr type there.

Why the find field: it holds names, never prose. A person who needs `@`
there on a German Mac pastes it or types the name without it.

Marks in the key table: † on `Alt+G S R O F L D`, `Alt+V C B` and
`Alt+Enter` now means "also in the find field". `10` already says so.
S4, S6 and S22 run as round 6 counted them.

### 4.2 G5 — three corrections

| # | Rule (final) | Was wrong because |
|---|--------------|-------------------|
| K1 | **macOS, Option held.** (1) If the typed character is ASCII and is a bound key of the scope in focus, it is that key. (2) Else, if the chord from the physical key (`KeyG` → `alt+g`) is bound in that scope, it is that chord. (3) Else the character, as typed. | On a German Mac `[` `]` are Option+5 / 6. Read by position they became `alt+5` `alt+6`; the safe keys could not be typed. Cost: shell tab 5 and 6 have no chord on that layout (click, or the menu). |
| K8 | **Digit chords** (`Alt+1`–`5`, `Ctrl+0`) are read from the physical key (`Digit1`…) on every platform, when K1 (1) does not apply. | On AZERTY the unshifted digit row gives `&` `é` `"` `'` `(`. Four are ASCII, so K3 read `alt+&`. |
| K7 | **`keys.go_modifier = "super"`** is for window managers that take `Alt` (sway, i3 with `Mod1`). When `XDG_CURRENT_DESKTOP` names GNOME or KDE, Neil does not use the setting: one notice ("Super+L, D, S, V, H and the digits belong to the desktop; Neil keeps Alt"), and `alt` stays. | Super+`L` locks a GNOME screen. |
| K4 | Addition: on a layout with AltGr, only the left `Alt` makes a chord (winit clears `CONTROL` and `ALT` for the right one). Help says so. | not stated |

Probe (PLAN 2.0) gains: AZERTY on Windows and Linux for the digit row; a
German Mac for `[` `]`; one run with winit's `OptionAsAlt` as a second
way to K1.

## 5. G7, G8 — the away card and the last text keys

### 5.1 `Enter` on an away card

It is the card's button and obeys T3 (§1.3): after a text key it locks.
`r⏎` (check now, then `Enter`) locks. A line that is only `⏎` still opens
the page: the item is set aside for 10 min, the notice says so, `Ctrl+Z`
puts it back, nothing outside Neil changed.

Keys of a cloud ask (replaces the two rows of round 6 §8.3):

| Object | Keys |
|--------|------|
| Cloud ask (away card) | `Enter` open on claude.ai (the button) · `Alt+Enter` the same, as everywhere · `Shift+D` attach here… (when offered) · `Down` · `Shift+Down` `Shift+Up` `Shift+Right` · `a` archive… · `e` note · `w` why · `r` check now · `Shift+O` · `[` `]` |
| Watched session (any) | `Alt+Enter` open on claude.ai · `r` check now · `Shift+D` (when offered) · `a` · `e` · `w` · `Shift+O` · `Shift+Down` `Shift+Up` `Shift+Right` · `[` `]` |

`o` is not bound on a watched session: its "elsewhere" is the page that
`Alt+Enter` opens. One act, one chord, plus the button's `Enter` on the
one card that is about that act. The action row of the card draws
`Enter`; `.` lists the act once, with both.

### 5.2 Run-locally: `Shift+S`, with a confirm

| Was | Now |
|-----|-----|
| `Shift+R` opens a shell with the command pasted, no confirm | `Shift+S` open a shell with it…; confirm "Open a shell in {dir} with this command pasted, not run? `Ctrl+Enter` open"; then as T4: pasted, not run, keyboard stays with Neil |
| `Shift+R` on two objects (shell / rerun…) | `Shift+R` is rerun… only |

It starts a process, so it takes the first way of §3.2. Drawn: `60`.

### 5.3 Fuzz allow-list (test I7), complete

For streams of text keys and `Enter` only, over every scope and start
state, the reducer may emit: `set_note`, `open_url`, `hand_off` (opened,
no network), `mark_unread`, `collapse`, `keep_config`, `check_now` and
`refresh` (limited, I20). Nothing else. `pin`, `mute`, `snooze` left the
list (§1). For streams with every key except `Ctrl+Enter`: the same list
plus `pin`, `mute`, `snooze`, pane and lens moves.

### 5.4 A locked pane

Draws: the lock card ("Keys are off. You typed `x`. Nothing was sent."
`Esc` turn keys on) and an action row with `Esc`, `Ctrl+Z`,
`Ctrl+Shift+Space` only. No object key, no `Enter`, no safe key: they
are off. `24`, `59`.

## 6. G9 — cloud pages

| Page | Change | Why |
|------|--------|-----|
| `40` `41` `47` `48` `49` | Main area in two columns: What it did, Its last message, Activity · Changed, Checks, Commits. `52` (1024) keeps one column. | The message card was a third empty at 1440; prose stays under 110 characters. |
| `42` `51` | Each fact once. Strip (idle): `cloud 12s ago · github 41s ago · checks every 60s` + `r check now`. State block: mark · state word · `running for 41m · since Thu 15:39 · last event 38s ago`. Facts keeps Branch, PR, Diff, Origin, "Not reported". | "last event 38s ago" stood three times. The strip now holds what no other block has: the sources. |
| `44` | Row "opened, terminal focus"; label `snooze`. | N1, G8 |
| `09` | Row "commit chord in a terminal". | §3.1 |
| `53` | `+12: 9 PR 2 run 1 config`. | G2 |
| `56` | Replaced: `56-snooze-then-answer` (`Shift+Down`, then `y`: selection and "Will send", no lock). | G6 |
| `39` | First-run card: new keys; "Typed text never answers…"; the queue-order family. | C8: T3 was learnable from the lock card only |
| `57` `58` new | Cloud ask and watch pane at zoom 200 %. | C6 |
| `59` new | Away card, locked after a stray key. | §5.4 |
| `60` new | Run-locally card with the `Shift+S` confirm. | §5.2; the card was text only |
| `61` new | New-session dialog with its commit key. | §3.4 |
| every page with a queue-order chip | `Shift+Down` `Shift+Up` `Shift+Right` | §1 |

Renders: Chrome and Blitz dark for each written page, PNG with a
64-colour palette (octree, no dither; flat UI colours; `quantise.py`).
The build writes a page only when its HTML differs from round 6
(`render.cjs`): 49 written, 12 unchanged, 6.9 MB. No light renders in this round: the repository already
carries 57 MB of mockups (user's rule). The light tokens did not change;
round 6 `blitz-light/` stands for them.

Blitz, unchanged: flex, absolute position, borders, radius; no
transition; nothing per frame. The age timer is the only new moving
part (§2.2). Node counts: `mockups/round7/stats*.md`.

## 7. Typed-word table (re-run)

Start: the pane has the keyboard; the event before the word was a
non-text key. `⏎` = `Enter`. Text keys per scope: hosted ask `y n` or
`1–9`, `i f e b` (fields), `a` (confirm), `t w` (views), `o` (page).
Away card: `a e w r`. PR: `f d o`. Run: `f l o`. Config: `k d`.
Run-locally: `i`. Lens: `t` (hosted row) `a u c r v s`, safe `j k h l
Space`. Safe everywhere: `[` `]` `,` `.` `/` `?`.

| Typed | Hosted ask | Away card | PR · run · config | Lens | Sent / destroyed |
|-------|------------|-----------|-------------------|------|------------------|
| `ship⏎` | `s` stray: lock | lock | lock | `s` sort, `h` fold, `i` stray: lock | nothing |
| `artifacts⏎` | `a` confirm; `r` closes it (used up); `t` terminal view; `i` reply field; `facts⏎` is draft text | `a` confirm; `r` closes it; `t` stray: lock | `a` stray: lock | `a` confirm; `r` closes it; `t` view on a hosted row, lock on a watched row | nothing |
| `profile⏎` · `pin⏎` | `p` stray: lock | lock | lock | lock | nothing |
| `my⏎` · `mute⏎` | `m` stray: lock | lock | lock | lock | nothing |
| `zoom⏎` · `z⏎` | `z` stray: lock | lock | lock | lock | nothing |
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
| `21⏎` · `12⏎` | the first digit selects; the second follows a text key: lock | lock | lock | lock | nothing |
| `a⏎` · `A⏎` | confirm; `⏎` closes it | same | PR: `A` confirm, `⏎` closes | same | nothing |
| `r⏎` · `w⏎` · `e⏎` | lock · view · empty note | check now, then `⏎` after a text key: lock · view · empty note | — | refresh, `⏎` opens the row | nothing |
| `⏎` · `⏎⏎` | nothing selected: nothing | opens the page: opened, `Ctrl+Z`; the second `⏎` is in the hold | nothing | opens the row; on a cloud ask the second `⏎` opens its page | nothing (a hand-off) |
| `, go⏎` · `ok, go⏎` | `,` opens the menu; ` go` is in the find field; `⏎` opens the first match, or the dialog or confirm of a command (§3.4) · `o` page, `k` lock, `,` is off | the same · lock | the same | the same | nothing |
| `/y⏎` · `.y⏎` | find in pane: text, `⏎` next match · the action list has no answer key: lock | same | same | filter: text, `⏎` opens the first match | nothing |
| `y⏎` · `n⏎` · `2⏎` | **sends** (the answer; "Will send" was drawn) | lock | lock | lock | the answer |
| any text, confirm open | — | — | — | — | the first key closes it (T2) |
| any text, pane locked | nothing until `Esc` | same | same | same | nothing |
| any text and `Ctrl+Enter`, terminal focus by mistake | text on the prompt; `Ctrl+Enter` not sent (§3.1) | — | — | — | nothing run |

Result: no send-by-typing and no destroy-by-typing path. The one sending
stream is the one-character line `y`, `n` or a digit on a hosted ask that
is on the stage, with "Will send … to …" drawn before `Enter` (S1). What
a typed word can still do: a note, a page, a hand-off (set aside,
`Ctrl+Z`), unread, collapse, keep a config change, a limited check. It
can no longer pin, mute or snooze.

## 8. Scenario recount

Rule: rubric §2 and §5. S1–S16 on F, S17–S25 on F2.

| # | Path in round 7 | R6 (scored) | R7 | Target / limit |
|---|-----------------|-------------|----|----------------|
| S1 | `y` `Enter` | 2 | 2 | 2 / 3 |
| S2 | (`y` `Enter`) × 3, two holds | 8 | 8 | 7 / 9 |
| S3 | `i`, 10 characters, `Ctrl+Enter` | 12 | 12 | 12 / 13 |
| S4 | `Ctrl+Shift+Space` `Alt+R` † `j` `j` `Shift+A` `Ctrl+Enter` `Esc` | 8.5 failed | 7.5 | 5 / 8 |
| S5 | `Ctrl+Shift+L` `y` `Enter` `Esc` | 4.5 | 4.5 | 5 / 7 |
| S6 | `,`, 4 characters, `Alt+Enter` † | 7 | 6 | 6 / 8 |
| S7 | `Esc` `i` | 2 | 2 | 2 / 5 |
| S8 | `Shift+O` (`t` first when the pane does not show the terminal: 2) | 1–2 | 1–2 | 3 / 5 |
| S9 | `Ctrl+K` | 1 | 1 | 1 / 2 |
| S10 | `Alt+S`, click the box of the stale fold (2), `a`, `Ctrl+Enter` | 5 | 5 | 8 / 12 |
| S11 | `Alt+F` | 1 | 1 | 2 / 3 |
| S12 | `Alt+G`, click row 17 (2), `Enter` | 4 | 4 | 4 / 7 |
| S13 | `Ctrl+Z` (after `Shift+Down`; live in the hold) | 1 | 1 | 1 / 2 |
| S14 | click the option, click `Enter send` | 2 | 2 | 2 / 3 |
| S15 | `y` `Enter` | 2 | 2 | 4 / 6 |
| S16 | `Alt+S` | 1 | 1 | 2 / 4 |
| S17 | `Enter` on the away card | 1 | 1 | 1 / 2 |
| S18 | `Enter`, hold, `Enter`, hold, `y`, `Enter` | 6 | 6 | 5 / 7 |
| S19 | nothing: Set aside row "still waits · checked 12s ago" | 0 | 0 | 0 / 2 |
| S20 | `Ctrl+Z` | 1 | 1 | 1 / 2 |
| S21 | nothing: state block (state, last event), Checks by name; strip and heads carry `cloud` and `github` ages | 0 | 0 | 0 / 1 |
| S22 | `,`, 4 characters, `Alt+Enter` † | 7 | 6 | 6 / 8 |
| S23 | `Ctrl+Shift+L` `Enter` `Esc` | 3.5 | 3.5 | 3 / 5 |
| S24 | `Down` `Down` `y` `Enter` (2 with the `here` filter) | 4 | 4 | 4 / 6 |
| S25 | click the first row (2), `Shift`+click the last (1), `a`, `Ctrl+Enter` | 5 | 5 | 8 / 12 |

† in the find field (§4.1): specified, no conflict left.

At target: 21 of 25. Within limit: 25. Failed: 0. Unverified: 0 (by
design; nothing ran in the app). Not counted by the rubric, but the
reason for §1: snooze then answer the next item is `Shift+Down`, hold,
`y`, `Enter` = 4 (round 6: 5, with a lock card).

The four above target, and why each stays:

| # | Count | What would reach the target | Why not |
|---|-------|-----------------------------|---------|
| S2 | 8 / 7 | drop one 0.8 s hold | The hold is the guard against a blind `y` `Enter` on an item the person has not read (T4). T3 does not replace it: `y` after `Enter` is a first key. |
| S4 | 7.5 / 5 | — | With a confirm and an explicit way back the floor is leave (1.5) + two rows (2) + `Shift+A` + `Ctrl+Enter` + back (1) = 6.5, and only with an eighth terminal chord for the PR lens. A missed `Shift` on it sends `Ctrl`+letter to the shell. One key gained, target still missed: not taken. |
| S18 | 6 / 5 | let `Enter` open the next away card inside the hold | Then a habit or bounced `Enter` acts on an item that the app put on the stage: T4 fails for that key. Opening is reversible, but two pages and two set-aside items by one bounce is the kind of surprise the hold exists for. |
| S23 | 3.5 / 3 | close the visit and give the keyboard to the shell after `Enter` | I11: the app never gives the keyboard to a terminal. A bounced `Enter` would run the half-typed command line. |

These four need the running app (S2, S4: `scores.md` G4) or a decision of
the rubric's owner (S18, S23 cannot reach target under T4 and I11).

Timed checks, by design: T1–T4 as round 6. T5: boxed `CLOUD`, card head.
T6: no block says "live"; every polled block head has a source age
(§2.1, build check); ages follow §2.2; `stale: cloud` stands next to the
count. T7: no `t`, tail, answer key, `o` or "terminal" on a watched
object; the strip draws only keys that act in the focus it is in (N1).
T8: `46`.

## 9. Keymap (changes to round 6 §8; all else stands)

Marks: † also in the find field; ‡ also in terminal focus.

| Round 6 | Round 7 |
|---------|---------|
| `z` snooze · `p` pin · `m` mute (stage, lens) | `Shift+Down` · `Shift+Up` · `Shift+Right` |
| `Alt+G S R O F L D`, `Alt+V C B`, `Alt+Enter`: not in fields (K5) | † live in the find field; in no other field |
| `Ctrl+Enter` † commit | † ‡: in terminal focus it is held back, not sent |
| Terminal focus: six chords | seven: the six, and `Ctrl+Enter` (inert) |
| `o` / `Alt+Enter` on a watched session; `o` on the away card | `Alt+Enter`; on the away card also `Enter` (the button) |
| `Shift+R` shell with the command pasted (run-locally) | `Shift+S` open a shell with it…, confirm |
| Confirm: every other key closes it | the same; the key is used up and does not lock |
| Dialogs: commit key not stated | `Enter` next field · `Ctrl+Enter` commit · `Esc` |
| Locked pane: `Esc` · chords · pointer | the same, and nothing else is drawn |
| Strip, watch pane, this session asks: `Enter` open · `z` later | `Enter` open · `Shift+Down` snooze |

Object rows that change (the rest of round 6 §8.3 stands, with the three
queue-order keys replaced in every row):

| Object | Keys |
|--------|------|
| Any queue item or session | `Down` next · `Shift+Down` snooze · `Shift+Up` pin · `Shift+Right` mute |
| Cloud ask, watched session | §5.1 |
| Run-locally request | `Shift+S` open a shell with it… · `Shift+X` skip… · `i` result field (`Ctrl+Enter`) |
| Workflow run | `Shift+R` rerun… · `l` log · `f` · `o` · `Shift+O` |
| Lens | `t` (hosted) `a` `u` `c` `r` · `Shift+Down` `Shift+Up` `Shift+Right` (row or marks) · `Shift+J` `Shift+K` extend marks |

### 9.1 Collision table

Type (b), bare against in the menu panel: as round 6 §8.6; the lens,
pane and `Alt+Enter` rows are now also true by K5. Count: 0.

Type (a), one key on two kinds of object:

| Key | Meanings | Risk |
|-----|----------|------|
| `Enter` | hosted ask: send the drawn selection · away card: open the page · list: open the row · note, find: accept | The one stated exception. One meaning per object, drawn on its button or chip. The first two obey T3. Only the first has an outside effect. |
| `Shift+X` | terminate… · skip… · discard… | one verb (reject); one per object; all confirm |
| `l` · `k` · `r` | run: log / lens: unfold · config: keep / lens: up · watched: check now / lens: refresh | harmless both sides |
| `f` · `Down` · `Alt+Enter` · `i` | one verb each (start work on it · next · go type in it · write to it) | fields send by `Ctrl+Enter` |
| `Shift+Down` `Shift+Up` `Shift+Right` | the same act on the stage and in a lens | none |

Gone since round 6: `Shift+R` on two objects; three keys for "open the
page" on one card.

Type (c), conflicts between sections: K5 (§4.1), T2 / T5 (§3.3), I7 and
test 4 (§3.2) are closed. Type (d), (e): the build fails on a key cap
outside the allow-list, on `z` `m` `p` anywhere, on `o` or an answer,
terminal or follow-up key inside a watched container, and on a letter
chip in a locked pane. N1 closed.

Chords across classes (no chord in two classes; no `Ctrl+Alt`):

| Class | Members |
|-------|---------|
| `Alt` | `G S R O F L D` · `V C B` · `T X H 1–5` · `J K` · `Enter` |
| `Ctrl` | `K P Z T N` `,` `=` `-` `0` `Enter` |
| `Ctrl+Shift` | `T Space L N C V` · `P` · `A` (PR lens) |
| `Shift` + letter, outside act (confirm) | `A M R X D S` |
| `Shift` + letter, inside Neil | `O P J K G F` |
| `Shift` + arrow, queue order | `Down` `Up` `Right` |

### 9.2 Registry tests (changes to round 6 §8.7)

- 4: every `outside-effect` action is reached by one of the three ways of
  §3.2; every confirm scope binds exactly `Ctrl+Enter` and treats all
  else as cancel-and-consume.
- 5: `Enter` on the stage is bound only to `answer_enter` and
  `away_open`; both are gated by T3.
- 7: the terminal scope reserves exactly seven chords and zoom; one of
  them (`Ctrl+Enter`) has no action.
- 9: every chip in an action row **and in a strip** resolves to an
  enabled command in the scope that has the keyboard.
- 10: every digit chord is matched by physical key.
- 12 (new): no housekeeping action (`pin`, `mute`, `snooze`) is bound to
  a text key in any scope.
- 13 (new): `Alt` chords resolve in the find-field scope and in no other
  field scope.

## 10. Safety review

Round 3 §10 holds. Changes to the invariant table of round 6 §12:

| Id | Invariant | Change |
|----|-----------|--------|
| I4 | A stray key locks every text key and `Enter` of the pane; a key that closes a confirm does not. | T2 / T5 |
| I5 | `Enter` on the stage sends a drawn selection or opens the page of an away card; both only as a first key. | T3 on the away card |
| I7 | No outside effect and no destroy except by the three ways of §3.2. Fuzz lists: §5.3. | one wording |
| I11 | The app never gives the keyboard to a terminal, and no text key does. | unchanged; S23 stays 3.5 for it |
| I18 | An answer key selects only directly after a non-text key, a safe key or a focus gain. | §1.3 |
| I21 | In terminal focus `Ctrl+Enter` never reaches the PTY. | new |
| I22 | An age text is never more than 10 s behind under one minute, and no age is drawn per frame. | new |

## 11. Open

1. Nothing ran in the app. Counts, lock, commit, visits, the held-back
   `Ctrl+Enter` and the age timer need the replay with a live PTY (PLAN
   2.12, 3.13, 4.10). S2, S4, S18, S23 are above target by design (§8).
2. Chords on macOS and Windows are read from source, not run. PLAN 2.0.
3. `Shift+Down` in a lens against the habit "extend the selection" (§1.2).
   Measured in the soak (PLAN 8.2).
4. G10: roles in the real renderer, a live region, users. Not design.
5. No light renders this round; no full-colour PNGs (§6).
6. The cloud defaults of round 6 §4.1 are the user's to change. Attach is
   not verified on a real account. The 10 min, the stale limit and the
   stuck limit have no data behind them.
7. Diff view, Workflows, Feed and by-state lens are still in round 2
   style.
