> Superseded by `stage-spec.md`.

# Redesign round 5 — Stage, round 4 gaps closed

Where this differs from round4.md or round3.md, this wins.

Status: design only. Input: `scores.md` "Round 4" (67/100, gaps H1–H12) and
`rubric.md` (not changed). Mockups: `mockups/round5/` (demo data; 39 pages,
each as a Chrome PNG, a Blitz PNG in `blitz/` and a light Blitz PNG in
`blitz-light/`). Plan: `PLAN.md` (rewritten). This round does not score
itself.

Everything not named here keeps its round 4 design.

## 0. What changed, in one table

| Gap | Criterion | Decision | Section |
|-----|-----------|----------|---------|
| H1 | C5 | The menu has no key set of its own. It is the find field with a map of chords that mean the same with the map closed. Lenses are `Alt` chords. The three section conflicts are removed. | §1 |
| H3 | C2 | A selection lives for one key. A key that is not a key of the item turns the answer keys off. A confirm takes the key that asked, again. Neil never gives the keys to a terminal by itself. The strip's chords are held after the strip changes. | §2 |
| H7 | C4 | New terminal chords `Ctrl+Shift+L` and `Ctrl+Shift+N`, chosen from the protocols. The short pane stays after a send, never covers the cursor row, and is not used over a full-screen program. S4 has a stated floor. | §3 |
| H6 | C3 | Every printed count goes through one function in the mockup build; the build fails on a disagreement. One word (`asks`). A skipped item still counts. | §4 |
| H4 | C6 | Prose is capped at 620 px (measured: at most 104 characters). Table head fixed. Lenses drawn at 1920, 760 and 200 %. The short pane is drawn under 560 px. | §5 |
| H8 | C12 | All ten check states are drawn, in Chrome and in Blitz. A long question has a rule. Options never page. | §6 |
| H2 | C1 | S10, S12 and S13 have a specified path. S2 and S4 are explained. | §11 |
| H10 | C7 | Opt-in cancel window. `Ctrl+Z` steps back through eight acts. Leaving settings keeps the draft. | §7 |
| H9 | C10 | What Blitz 0.3.0-beta.6 exposes to a screen reader, from its source. Hit height of Line segments. Every page rendered light. | §8 |
| H11 | C8 | A first-run card and a table old key → new key. The two profile chords are in the key table. Every pane has the `,` chip. | §9 |
| H12 | C9 | Blue means focus only. The kind head is neutral with an inverse boxed word. The review mark is teal. The question's keys are shown twice, not three times. | §10 |
| H5 | C11 | PLAN.md rewritten: three phases to daily use, a named test for each safety invariant before the code that could break it. | §14, `PLAN.md` |

## 1. H1 — one key set

### 1.1 The problem, measured

Round 4 had a second key set after `,`. The lower-case letters were all in
use on some object: of `a`–`z`, only `q` had no meaning on any object or in
any lens. So a letter after `,` had to differ from the bare letter. The
scorer counted 18 such keys.

Three structures were weighed:

| Structure | Collisions of type (b) | Cost | Learnability |
|-----------|------------------------|------|--------------|
| A. Menu letters that are free everywhere | impossible: one free letter for 20 entries | — | — |
| B. The menu is a list: type, then `Enter` | 0 | every menu act costs one more key (S11, S16 leave their target) | good: one habit, as in a command palette |
| C. A key class of its own for "go", which works with or without the menu | 0 | none: a lens is one chord from any Normal mode | good, when the class has one meaning |

Decision: C for the eleven things that need speed, B for the rest. Both are
one panel.

### 1.2 Key classes

A key's modifier says what kind of act it is. This is the whole model.

| Class | What it does | Members |
|-------|--------------|---------|
| plain key | acts on the object in focus. Reversible, or opens a dialog or a confirm. | `y` `n` `1`–`9` `i` `t` `f` `a` `x` `p` `m` `z` `e` `w` `b` `o` `d` `l` `k` `g` `.` `/` `[` `]`, lens movement |
| `Alt` + key | goes somewhere or arranges what is shown. Never changes data. | lenses `Alt+Q` `S` `R` `A` `F` `L` `D` `,` · panes `Alt+V` `C` `I` · shell tabs `Alt+T` `W` `H` `1`–`5` (as today) · `Alt+J` `K` group order (as today) · `Alt+Enter` |
| `Shift` + letter, for an act | every act with an effect outside Neil that Neil cannot undo has one, and a confirm | `Shift+A` `Shift+M` `Shift+R` `Shift+X` |
| `Ctrl` + key | app commands. They work in every Normal mode and in Neil's text fields. | `Ctrl+K` `Ctrl+P` `Ctrl+Z` `Ctrl+T` `Ctrl+F` zoom |
| `Ctrl+Shift` + key | Neil's keys while a terminal has the keyboard. They work in the other modes too. | `T` `Space` `L` `N` `C` `V` |
| `Enter`, `Esc`, `Tab`, `Space` | accept, back one layer, next pane, mark | |

`Shift` + letter is not only for outside acts (`Shift+O` related beside,
`Shift+P` profile…, `Shift+J` `Shift+K` mark a range and the session keys of
today stay). The rule runs one way: an outside act always has `Shift` and a
confirm.

### 1.3 The menu

`,` opens the find field. While the field is empty the panel under it shows
a map (`10-menu-arrival.png`). `Ctrl+P` and `Ctrl+Shift+Space` open the same
panel. There is one panel, not a menu and a command field.

- Every key on the map is a chord with a modifier. It does the same thing
  with the panel closed. The map is a reminder, not a mode.
- A plain character typed in the panel is text for the find field. This is
  the same as in the reply field or a filter. Typing narrows a list of
  sessions, pull requests and commands; `Enter` opens the first match.
- Commands without a chord are found by name: "resume session…", "run
  workflow…", "edit config with Claude…", "profile…", "notices", "artifacts",
  "what can I do". The result row shows the command's own key when it has
  one.
- When the strip names an item, the panel shows it in a band with the
  strip's own two chords.
- `g` "next item" is not on the map. It is a plain key and is in every
  action row.

Map:

| Group | Chords |
|-------|--------|
| GO | `Alt+Q` queue · `Alt+S` sessions · `Alt+R` pull requests · `Alt+A` workflows · `Alt+F` feed · `Alt+L` ledger · `Alt+D` diary · `Alt+,` settings |
| PANES | `Alt+V` split right · `Alt+C` close pane · `Alt+I` facts on / off · `Tab` next pane |
| NEIL | `Ctrl+K` new session… · `Ctrl+T` theme · `Ctrl+Shift+P` profile filter off · `Ctrl+=` zoom in · `F1` help |

`Alt+R` is "pull requests" because `Alt+P` exists in the new-session dialog.
`Alt+A` is "workflows" (automation) because `Alt+W` closes a shell tab.

Cost and risk of the `Alt` class:

- In terminal focus `Alt` belongs to the shell (meta). A lens from a
  terminal is `Ctrl+Shift+Space`, then the `Alt` chord: 2.5. Unchanged from
  round 4.
- On macOS, Option types characters. The shell-tab chords (`Alt+T` and
  others) already work there; the lens chords use the same path. In Neil's
  own text fields the chord is taken before the character. To be checked on
  a Mac in phase 2 (§15).

### 1.4 Full keymap

Marks: † also in Neil's text fields; ‡ also in terminal focus.

Global, every Normal mode:

| Key | Action |
|-----|--------|
| `,` · `Ctrl+P` † · `Ctrl+Shift+Space` †‡ | menu: the find field with the map |
| `Alt+Q` `S` `R` `A` `F` `L` `D` `,` † | lens: queue, sessions, pull requests, workflows, feed, ledger, diary, settings |
| `Alt+V` · `Alt+C` · `Alt+I` † | split right · close pane · facts column on / off |
| `Tab`, `Shift+Tab` | next, previous pane |
| `/` | find inside the pane in focus |
| `.` | all actions for the object in focus |
| `g` | next queue item, into the pane in focus. The item that leaves goes to the end of the queue (§4). |
| `Esc` | back one layer: clear a selection or the lock, close a short pane or dialog, pop `back` |
| `Ctrl+Z` | take back my last housekeeping act; again: the one before it (eight deep) |
| `Shift+O` | the related object in a pane beside |
| `?` · `F1` † | help |
| `Ctrl+K` † | new session… |
| `Shift+P` · `Ctrl+Shift+P` † | profile… · profile filter off |
| `Ctrl+T` † · `Ctrl+=` `Ctrl+-` `Ctrl+0` †‡ | theme · zoom |

Terminal focus. Neil keeps six chords; all other keys go to the terminal:

| Chord | Action |
|-------|--------|
| `Ctrl+Shift+T` | leave the terminal |
| `Ctrl+Shift+Space` | menu |
| `Ctrl+Shift+L` | look: open the item that the strip names, here |
| `Ctrl+Shift+N` | not now: put the strip's item off |
| `Ctrl+Shift+C`, `Ctrl+Shift+V` | copy, paste |

On a stage object (changes from round 4 §5.4 in bold):

| Object | Keys |
|--------|------|
| Session question, yes/no | `y` `n` select · `Enter` send · `Esc` clear · `i` reply |
| Session question, numbered | `1`–`9` select · `Enter` send · `Esc` clear · `i` reply |
| Run-locally request | `Shift+R` open a local shell with the command pasted, not run · `Shift+X` skip… · `Ctrl+Enter` send the result |
| Session (any) | `t` terminal · `f` follow up… · `a` archive… · `x` terminate… · `p` pin · `m` mute · `z` snooze · `e` note · `w` why · `b` browser check… · `o` open elsewhere · `Shift+O` its PR beside · `[` `]` facts page · `PgUp` `PgDn` evidence page · shells `Alt+T/W/H/1-5` |
| Pull request | `Shift+A` approve… · `Shift+M` auto-merge… · `f` start a session on it… · `d` diff · `o` open on GitHub · `Shift+O` its session beside · `p` `m` `z` · `PgUp` `PgDn` |
| Workflow run | `Shift+R` rerun… · `l` log · `f` start a session on it… · `o` open file · `Shift+O` its session beside · `p` `m` `z` |
| Config change | **`k` keep** · `Shift+X` discard change… · `d` diff · `z` |
| Neil item | `o` open the fix · `z` |
| Handled item | `i` reply · `t` terminal · `g` back to the queue; the key of the act undoes it where it can |
| Short pane | the item's keys · **`PgDn` full pane** · `Esc` back to the terminal |
| Confirm dialog | **the key that asked, again** · `Esc` cancel · every other key is ignored |

In a lens (round 4 §5.5, plus):

| Key | Action |
|-----|--------|
| `j` `k` arrows `PgUp` `PgDn` `End` | move |
| `h` `l` | fold, unfold; column in the by-state layout |
| `Enter` | open the row on the stage |
| `Space` | mark. **On a fold line: mark all rows in the fold.** |
| `Shift+J`, `Shift+K` | extend the marks down, up |
| `/` · `v` · `s` | filter · layout · sort |
| `t` `a` `z` `m` `p` `u` `c` `r` | terminal, archive, snooze, mute, pin, unread, collapse, refresh |
| `Shift+A`, `Shift+M`, `Ctrl+Shift+A` | PR lens: approve…, auto-merge…, approve all… |
| `Shift+G`, `Ctrl+N`, `F2`, `Alt+J/K` | Sessions lens: groups |
| `Shift+F` | PR lens: scope |
| pointer | click selects · click on a check box marks (on a fold: the fold) · `Shift`+click marks the range · double click opens |

Text fields:

| Field | Keys |
|-------|------|
| Reply | type · `Enter` send · `Esc` cancel |
| Find field (menu) | type · `Up` `Down` move · `Enter` open · `Alt+Enter` open in its terminal · `Shift+Enter` open beside · `Esc` close |
| Filter | type · `Enter` open the first match · `Down` to the list · `Esc` clear |

Removed since round 4: every plain menu key (`q s p w f l d , g k r u e v o
c 1 2 3 i P t ? h` after `,`), the band keys `Space` and `z`, `Shift+K`
keep, `Space` full pane, `[` `]` for options, `y` as a confirm,
`Ctrl+Shift+Enter`, `Ctrl+Shift+Z`.

### 1.5 Collision table, type (b): bare against after the menu key

Every key that does something while the panel is open:

| Key in the panel | There | With the panel closed | Same |
|------------------|-------|-----------------------|------|
| `Alt+Q` `S` `R` `A` `F` `L` `D` `,` | open the lens | open the lens | yes |
| `Alt+V` `Alt+C` `Alt+I` | split, close, facts | the same | yes |
| `Tab` | next pane | next pane | yes |
| `Ctrl+K` `Ctrl+T` `Ctrl+Shift+P` zoom `F1` | the same command | the same command | yes |
| `Ctrl+Shift+L` `Ctrl+Shift+N` | the strip's item | the strip's item | yes |
| `,` (field empty) · `Ctrl+P` · `Ctrl+Shift+Space` | close the panel | open the panel | yes: one switch |
| `Esc` | close the panel | back one layer | yes |
| `Up` `Down` | move in the result list | move in a list | yes |
| `Enter` | open the selected result | lists: open the row. Stage ask: send. | as in every list and field (below) |
| a printable character | text in the field | its own meaning | text entry, as in the reply field |

Result: no key is bound to an act in the panel with a second act outside
it. Type (b) count: 0.

One thing stays and is stated, not hidden. `Enter` accepts whatever holds
the caret or the list selection, and on a stage question it sends. This is
round 4 §1 and it is of type (a), stage against list. It is drawn where it
applies (`Enter send`, dim until something is selected; `Enter open`; the
field's own hint). §2 guards it: a typed word that should have gone into the
panel cannot send (§2.2).

### 1.6 Type (a): one plain key on two kinds of object

| Key | Stage | Lens | Risk on each side |
|-----|-------|------|-------------------|
| `l` | run: log | unfold | harmless, harmless |
| `k` | config change: keep (`Ctrl+Z`) | move up | harmless, harmless |
| `s` `u` `c` `v` `r` `h` `j` | — | sort, unread, collapse, layout, refresh, fold, down | one side only |
| `Space` | — | mark | one side only |
| `a` | archive… with a confirm | archive, no confirm, `Ctrl+Z` | same act; the stage adds the confirm because the item also leaves the stage |
| `d` | PR, config change: diff | — | same act on two kinds |
| `f` | follow up… / start a session on it… | — | same verb: a dialog that gives Claude work |
| `o`, `Shift+O`, `p` `m` `z` | same act on every kind | same | — |
| `Shift+R` | run-locally: paste, not run / run: rerun… | — | one verb, both gated (round 4) |
| `Shift+X` | run-locally: skip… / config: discard… | — | one verb, both confirm (round 4) |
| `Enter` | ask: send | open the row | differs; see §1.5 and §2 |

No plain key is harmless on one kind and acts on another, except `Enter`.

### 1.7 Type (c) and (d): the named conflicts

| Conflict in round 4 | Now |
|---------------------|-----|
| Menu `z` "later" against bare `z` snooze | No menu `z`. "Not now" is `Ctrl+Shift+N` everywhere, also in the panel's band. `z` is snooze only. |
| Rule 5 and registry test 3 against menu `1` `2` `3` and `i` | No plain key is bound in the panel. Go to a pane with `Tab`. Facts with `Alt+I`. Test 3 becomes "the menu scope binds no plain key" (I12). |
| `[` `]` page facts and page options | Options never page (§6.2). `[` `]` page facts only. |
| `Shift+K` keep against `Shift+K` mark range | Keep is `k`. |
| `Space` in the band, in the short pane, in a lens | `Space` is mark only. The band shows the strip's chords. Full pane is `PgDn`, the "more evidence" key. |
| Panes 2 and 3 without the `,` chip | Every pane's action row ends with `.` and `,` (`06`, `16`, `23`). |
| `Ctrl+P find` chip next to `, menu` | One chip, `, menu`. `Ctrl+P` is the same panel and is in the table. |

Chips in all 39 pages are generated from one list per object kind in
`build.cjs`; the tables above were written from that list.

### 1.8 Registry tests (replace round 4 §5.7)

1. One chord, one action per scope.
2. A chord bound in two object scopes has the same `verb` tag, or both
   bindings are of class `harmless`. `Enter` is the one listed exception.
3. The menu scope binds no chord without a modifier, and every chord it
   lists resolves to the same action in the Normal scope.
4. Every action of class `outside-effect` has a `Shift` chord and a confirm
   whose accept chord is the same chord.
5. `Enter` is bound on the stage only to `answer_enter`.
6. No confirm scope binds `y`, `n`, `Enter` or a digit.
7. The terminal scope reserves exactly the six chords of §1.4 and zoom.

## 2. H3 — no answer by one slip

### 2.1 Rules added

| # | Rule | Why |
|---|------|-----|
| R1 | A selection lives for one key. `Enter` sends it. Another answer key replaces it. Any other key clears it. | `Enter` then always follows the key that selected. Nothing typed in between survives. |
| R2 | Stray-key lock. A key that is not a key of the item on the stage (and not global) turns the answer keys off and clears the selection. The card says "`r` is not a key here. Answer keys are off." `Esc` turns them on. (`24-stray-key-lock.png`) | A person who types letters that mean nothing here believes to be somewhere else: in the find field, a filter or a reply. |
| R3 | A confirm takes the key that asked, again. `a` then `a`. `Shift+A` then `Shift+A`. `y`, `n`, `Enter` and digits are ignored in a confirm. The dialog needs a new key-down after the first key-up; auto-repeat is ignored. (`25`, `29`) | `y` is the most used answer key. A confirm that opens by a slip must not be closed by the habit that follows. |
| R4 | Neil never gives the keyboard to a terminal by itself. Terminal focus starts only from a key or click of the person: `t`, `Alt+Enter`, a click in the terminal, or `Esc` to a snapshot that had terminal focus. | Replaces the 0.8 s hold on the shell after a short-pane send. |
| R5 | After a short-pane send the pane stays, shows `sent`, and takes only `Esc` (back to the terminal), `i` and `PgDn`. (`22-short-pane-sent.png`) | R4 applied. A late `Enter` or `y` reaches nothing. |
| R6 | When the strip changes the item it names by itself, both strip chords are held for 0.8 s, the strip shows the word `changed` and what happened to the old item until the next key, and a pane opened from it starts with a one-line note "Not the item the strip named before". (`09-strip-states.png`, row "changed") | The chord meant the item the person read. |
| R7 | The 0.8 s hold after an app-driven change of the stage stays (UX.md). It also covers `Enter`. `Ctrl+Z` and `Esc` are not held. | Audited rule; unchanged. |

### 2.2 Slip table

Each row is one mistake. "Result" is the worst outcome.

| Intended | Slip | What the keys do now | Result |
|----------|------|----------------------|--------|
| `,` `2` `Enter` (round 4: go to pane 2, open) | `,` missed | This sequence no longer exists; panes are `Tab`. | — |
| `,` `r` `u` `n` `Enter` (find "run") | `,` missed, yes/no ask on stage | `r` is a stray key: lock (R2). `u` `n` `Enter` do nothing. | nothing sent; `Esc` |
| `,` `s` `y` `n` `c` `Enter` | `,` missed | `s`: lock. | nothing sent |
| `,` `n` `o` `t` `i` `Enter` (find "notices") | `,` missed | `n` selects No. `o` clears it (R1) and opens the session elsewhere. `t` goes to its terminal: the rest is typed there. | nothing answered; one character and `Enter` reach the session's terminal. Not closed: see §15. |
| `i`, a reply, `Enter` | `i` missed, reply "yes please" | `y` selects. `e` clears it (R1) and opens the note field; the rest is a note. | a note; `Ctrl+Z` |
| `y` `Enter` on item A | A was answered elsewhere, B came up | 0.8 s hold (R7); then B is drawn with nothing selected | no answer by keys pressed in the hold |
| `a` (archive, lens) | pressed on the stage | confirm names the session | `a` again needed |
| `y` `Enter` | `a` hit before `y` | the confirm opens; `y` and `Enter` are ignored (R3) | nothing |
| `Ctrl+Shift+L` | `Ctrl` or `Shift` or both missed, at a shell | `Ctrl+L` redraws; `L` or `l` is typed | harmless (§3.1) |
| `Ctrl+Shift+N` | the same | `Ctrl+N` is "next history line"; `N` or `n` is typed | harmless |
| `Ctrl+Shift+L`, `y`, `Enter`, then typing | a second `Enter` | the short pane shows `sent` and ignores it (R5) | nothing |
| `Ctrl+Shift+L` on the item read | the strip renamed itself | chords held 0.8 s; `changed`; note in the pane; nothing selected; "Will send … to {title}" names the session before `Enter` (R6) | the person has three signals before a send |
| `Shift+A` `Shift+A` | head moved between the two | approval is pinned to the commit shown; GitHub refuses | "Not approved" (`32`) |

### 2.3 What is guarded by what

| Act | Own key | Confirm | Guard that is not time |
|-----|---------|---------|------------------------|
| Send an answer | select, then `Enter` | "Will send … to …" in words | nothing selected at start; R1; R2; guard issued per keypress against the live screen (UX.md) |
| Approve, auto-merge | `Shift+A`, `Shift+M` | names PR and commit; same key again | sha pin; never own PR; answer keys off on a PR |
| Rerun | `Shift+R` | names the workflow; same key again | — |
| Discard a config change | `Shift+X` | same key again | `d` shows what goes |
| Terminate | `x` | names the session; `x` again | — |
| Archive | `a` | stage and marked rows: `a` again | `Ctrl+Z` |
| Keys into a shell | the person's own key | — | R4 |

## 3. H7 — the terminal

### 3.1 The two chords, from the protocols

Facts about Neil's terminal (source read, not assumed):

- `termkeys.rs::encode_key` writes the legacy xterm encoding only. With
  `Ctrl`, a letter becomes its control code; `Shift` is not encoded.
  `Ctrl+Shift+Enter` is sent as `\r`, the same byte as `Enter`.
  `Ctrl+Shift+Z` is `0x1A`, the same as `Ctrl+Z`.
- `neil-vt/src/queries.rs` does not answer `CSI ? u` (the kitty keyboard
  query; `Query::KittyKeyboard => return None`). `InputModes` has four
  fields: cursor-key mode, bracketed paste, mouse mode, SGR mouse. There is
  no kitty flag stack and no `modifyOtherKeys` state.

So today no program in a Neil terminal can see a `Ctrl+Shift` chord as its
own key. Reserving one takes nothing away. Neil is the terminal here, and
terminals keep `Ctrl+Shift` chords for themselves (kitty calls it
`kitty_mod`).

What the round 4 chords would cost later and on a slip:

| Chord | Legacy bytes (also what a missed `Shift` sends) | kitty protocol, flag 1 | xterm `modifyOtherKeys` 2 | Verdict |
|-------|--------------------------------------------------|------------------------|---------------------------|---------|
| `Ctrl+Shift+Enter` (round 4) | `\r`: runs the half-typed command line | `CSI 13;6u`: a key that programs with the protocol do bind | `CSI 27;6;13~` | Dropped. One missed modifier pair runs a command. |
| `Ctrl+Shift+Z` (round 4) | `0x1A`: SIGTSTP, suspends the program in the foreground | `CSI 122;6u`: "redo" in programs that use the protocol | `CSI 27;6;90~` | Dropped. One missed `Shift` suspends the agent or the editor. |
| `Ctrl+Shift+L` (new) | `0x0C`: redraw or clear screen in shells, vim, emacs, Claude Code | `CSI 108;6u`: no common binding | `CSI 27;6;76~` | Kept. Every part of the chord is harmless at a prompt. |
| `Ctrl+Shift+N` (new) | `0x0E`: next history line; nothing at the end of history | `CSI 110;6u`: emacs shift-selection only | `CSI 27;6;78~` | Kept. |

Letters that were rejected for the second chord: `E` and `U` (input-method
chords on some Linux desktops), `B` (backgrounds a command in Claude Code),
`D` (end of file: closes the shell on a slip), `O` (bash runs the line),
`S` `Q` (flow control), `Z` `C` (signals), `J` `M` (`Enter`).

If Neil's terminal later implements the kitty protocol or `modifyOtherKeys`,
the six chords of §1.4 are resolved before encoding, as now. Registry test 7
pins the set. Programs lose two chords that almost none binds.

The chips on the strip read `Ctrl+Shift+L open here` and `Ctrl+Shift+N not
now` for every kind of item.

### 3.2 The short pane

Changes to round 4 §3.3:

| Point | Round 4 | Now |
|-------|---------|-----|
| After a send | closes; 0.8 s hold on the shell | stays with `sent`; `Esc` returns (R5). S5 is `Ctrl+Shift+L` `y` `Enter` `Esc` = 4.5. |
| Full pane | `Space` | `PgDn` |
| Where | over the top rows, always | over the top rows only when the terminal is on the main screen and the cursor row is below the pane. Otherwise the item opens as a full pane on the stage; `Esc` returns to the terminal with terminal focus. |
| Under 560 px | not drawn | stacked: three tail lines, then the card at full width; five chips and `all actions (+3)` (`23-short-pane-narrow-1600.png`, pane 533 px) |

Why the cursor-row rule: a full-screen program (alternate screen, DECSET
1049; the engine reports the mode) uses every row, and its top rows are a
title bar or the text being edited. A shell on the main screen has old
output at the top and the prompt at the bottom; covering the top costs
nothing. After `clear` the prompt is at the top; then the rule also gives
the full pane. In both cases the grid is not resized and the terminal keeps
running.

Heights: 28 head + 6 tail lines + 36 action row, about 320, at 560 px or
more. About 340 when stacked.

### 3.3 S4

Path: `Ctrl+Shift+Space` `Alt+R` `j` `j` `Shift+A` `Shift+A` `Esc` = 7.5.
Within the limit (8); the target is 5.

The floor under this design's safety rules is 6.5:

| Part | Keys | Can it go? |
|------|------|-----------|
| Leave the PTY | 1.5 | No. Any Neil key in a terminal has two modifiers. |
| Reach the PR lens | 1 | Only with a seventh reserved chord. Then S4 = 6.5. Not taken: one key for one lens does not pay for a chord, and a mirror for all lenses has unsafe slips (`Ctrl+D`, `Ctrl+S`). |
| Select row 3 | 2 | A digit that jumps to a row would make `3` `Enter` valid in a list and on a numbered question. Refused (§1.6, `Enter`). |
| Approve | 2 | No: own key and a confirm. |
| Back to the terminal | 1 | Not by itself (R4). |

So 5 is out of reach without dropping the confirm or R4. This is a
decision, not an omission. It stays in §15.

## 4. H6 — counts agree, and the build proves it

### 4.1 Rules

| Rule | Text |
|------|------|
| One word | `asks` is the word for sessions that ask something, in the Line, the Sessions lens, the fleet table and the legend. "need you" is no state name any more. (Phase 1 code says "need you"; PLAN 2.1 changes it.) |
| `+n` | `n` = total − items of the queue on the stage (0 or 1) − entries shown in `next`. A handled item on the stage is not in the queue: 0. |
| A skipped item | It still waits, so it still counts. `g` moves it to the end of the queue: after every item that was not skipped, in rank order among the skipped. Replaces round 3 §4.3 "out until its state changes". The Handled row says "still waits and counts: now last, position 75". |
| The only item, skipped | It is the end of the queue and its head: it is back at once, with the note "skipped once · nothing else waits" (`35`). |
| Lens size words | "99 lines: 81 sessions, 18 heads and folds". A line is 24 px. Never "rows" for lines. |
| Filter | The Line shows the filtered set: `0 waiting`, its kinds as dim zeros, the fleet of the profile, and the chip `profile filter: Work · 14 hidden` (`14`). Asks and stuck are never dropped, also at zero. |
| Why here | Words, not a formula: `here because: oldest ask (2d)`, `here because: ask, waited 19h (asks weigh 4×)`. Queue lens column: `ask, waited 19h, weight 4×`. |
| Stuck on the stage | Warn-tinted head with the boxed word `STUCK`, the hollow square, a reason card with no answer keys (`21-triage-stuck.png`). T3 holds for all six kinds. |

### 4.2 The check

`build.cjs`: every count that a page prints goes through `n(key, value)`.
`regCheck` runs for each page and fails the build when

- a key is printed with two values on one page;
- asks + stuck + PRs + runs + config (+ Neil items) ≠ total;
- asks + stuck + moving + review + quiet ≠ the session count shown;
- `+n` ≠ total − on stage − shown;
- the `m` of "n of m" ≠ total.

`line()` refuses to build without a stated number of queue items on the
stage. This found round 4's `+72` in `05` and a wrong `+75` in `07` (the
item in the short pane is on the stage). The numbers per page are in
`mockups/round5/counts.md`:

| State (pages) | Total | Asks | Stuck | PRs | Runs | Config | Neil | Moving | Review | Quiet |
|---|---|---|---|---|---|---|---|---|---|---|
| base (01–03, 08, 11, 12, 15–32, 34, 36, 38, 39) | 75 | 40 | 23 | 9 | 2 | 1 | — | 212 | 311 | 1,414 |
| one answered (04, 05, 33) | 74 | 39 | 23 | 9 | 2 | 1 | — | 213 | 311 | 1,414 |
| one arrived (06, 07, 10, 23) | 76 | 41 | 23 | 9 | 2 | 1 | — | 211 | 311 | 1,414 |
| all clear (13) | 0 | 0 | 0 | 0 | 0 | 0 | — | 230 | 330 | 1,440 |
| filter Work (14) | 0, 14 hidden | 0 | 0 | 0 | 0 | 0 | — | 150 | 220 | 1,016 |
| one item (35) | 1 | 1 | 0 | 0 | 0 | 0 | — | 231 | 330 | 1,438 |
| two Neil items (37) | 77 | 40 | 23 | 9 | 2 | 1 | 2 | 212 | 311 | 1,414 |

The same relations are a property test on `LineVm` and the queue in the
app (I16, PLAN 1b.3).

## 5. H4 — sizes

| Point | Change |
|-------|--------|
| Prose | `max-width: 620 px` for recap and description (13 px text), 560 px for card sentences and notes (12 px). The build measures every wrapped block in Chrome and fails over 110 characters on one line. Longest line in the 39 pages: 104. Tail and diff lines keep the terminal's length. |
| Fleet table (`15`) | Column word `asks`; the first column cannot overlap. The build fails when a fixed-width cell is narrower than its text. |
| Wide Triage (`15`) | Seven up-next items and a full tail. One empty block is left (right column, between the changed files and the decision): about 8 % of the screen. |
| Mid Triage (`01`) | The space between the changed files and the decision holds "Up next", three rows, read only. It yields first when the card grows. |
| Lens columns | floor((width − 360) / 330), at least 1. Lines per column: floor((height − 104) / 24). |
| `26-lens-sessions-1920.png` | 4 columns × 40 = 160 lines: 142 sessions, 18 heads and folds; peek 600. |
| `27-lens-sessions-760.png` | compact: 1 column, 29 lines, no peek; the row gains the last output line. |
| `28-lens-queue-zoom200.png` | 720 × 450 at 200 %: 11 rows, five chips and `all actions (+3)`. |
| `23-short-pane-narrow-1600.png` | three panes at 1600: 533 px each, stacked short pane. |
| Options | Rows are 34 high up to five options, 28 high for six to nine. |

Now drawn: 1024, 1440, 1600, 1920, 760, 200 % for Triage; 1440, 1920, 760
for the Sessions lens; 1440, 200 % for the Queue lens; three panes at 1600
and 1920; 2,000 sessions in every lens.

## 6. H8 — edge states

### 6.1 The ten check states

Each has text, a key and a drawing in Chrome, Blitz and Blitz light.

| # | State | Mockup | Text | Key |
|---|-------|--------|------|-----|
| 1 | Queue empty | `13` | "Nothing needs you." | `Ctrl+K` |
| 2 | A filter hides the whole queue | `14` | "Nothing in Work needs you. 14 items wait in Personal." Mode `Filtered`. | `Shift+P`, `Ctrl+Shift+P` |
| 3 | All sources down | `30` | "Cannot check anything. Shown: the last known state, 6 minutes old." Mode `Stale`. Answer keys off. Never "Nothing needs you." | `r` |
| 4 | Item resolved elsewhere | `33` | "Answered elsewhere. Someone answered n in the session's own terminal. Nothing was sent from here." Nothing moves until a key. | `g`, `t` |
| 5 | Send failed | `34`; strip row in `09` | "Not sent — the question on the screen changed while you answered. Nothing was delivered. Select again." Selection cleared. | select again |
| 6 | Long question, more than five options | `31` | §6.2 | `1`–`9`, `i` |
| 7 | The only item was skipped | `35` | "skipped once · nothing else waits, so it is here again" | `z`, the answer keys |
| 8 | Approve refused | `32` | "Not approved. GitHub refused: the head moved. It was 77b0d13 when you confirmed. It is 9c1e4aa now. Nothing changed on GitHub." | `d`, `o`, `Shift+A` |
| 9 | Terminal dead | `36` | "This terminal ended. The shell exited with status 1. What you see is its last screen. It takes no keys." Mode `Focus`, not `Terminal`. | `t` new shell |
| 10 | Two Neil-itself items | `37` | Head `NEIL`, "1 of 2"; the Line counts them first (`Neil 2`); "75 others wait". | `o`, `g` |

A false all-clear needs all three of: queue empty, no filter hiding items,
at least one source checked. Otherwise the mode word is `Filtered` or
`Stale` and the headline differs (I17).

### 6.2 Long question, many options

| Rule | Text |
|------|------|
| Question | At most 3 lines at 16 px in the card (2 in the short pane and compact). Cut at a word in the view-model, with " …" and the line "Question cut at 3 lines. The full text is the end of the tail." The tail always ends with the question as the session printed it. |
| Options | All options up to nine are shown; a digit reaches nine. One line each, cut with " …". Nothing pages. |
| More than nine | The first nine, then "3 more have no key. Name one in a reply." |
| "Will send" | Shows the selected option in full, wrapped, before `Enter`. |
| Room | The card has priority in the right column. Above it, blocks yield in this order: Up next, Changed, Facts down to three rows. In compact the tail yields down to five lines, then the recap. |

## 7. H10 — recovery

| Point | Decision |
|-------|----------|
| Cancel window | Preference `ui.send_delay_s`: `0` (default) or `2`–`5`. With a delay, `Enter` shows "Sending 2 · Dedicated chart palette, 8 hues to Dark mode at 14:02:09 — `Esc` cancel · `Enter` send now" (`38-cancel-window.png`). The time is written once; nothing counts down on screen. One timer, off the UI thread. The stage does not advance before delivery. With the preference on, S1 is 3 (`y` `Enter` `Enter`). Off by default because it delays every answer to protect a rare one. |
| `Ctrl+Z` | Steps back through the last eight housekeeping acts, newest first (snooze, mute, pin, skip, archive, hand-off, close pane, keep). An answer in between does not empty the list. Each step shows a notice with the item's name. Older acts are in Handled, where the act's own key undoes it. |
| `Ctrl+Z` in the hold | Live. It acts on what the person just did, not on the item that came up. S13 = 1. |
| Leaving settings | A draft is kept. The Line shows `settings: unsaved`. The notice says "Draft kept. `Alt+,` goes back to it." One chord back. Discarding the draft is a key in the settings lens, with a confirm. |

## 8. H9 — accessibility

### 8.1 What Blitz exposes (source: `blitz-dom` 0.3.0-beta.6, `blitz-shell` 0.3.0-beta.6)

Neil builds `dioxus-native` with the `accessibility` feature
(`crates/neil-ui/Cargo.toml`).

| Fact | Where | Consequence |
|------|-------|-------------|
| `BaseDocument::build_accessibility_tree` makes one AccessKit node per DOM node. | `blitz-dom/src/accessibility.rs` | The tree exists. |
| The `role` attribute is mapped by `role_from_name`: 58 names, among them `alert`, `status`, `region`, `listbox`, `option`, `menu`, `menuitem`, `button`, `dialog`, `tab`, `tablist`, `tabpanel`, `group`, `heading`, `list`, `listitem`, `search`, `toolbar`. | same | Every role of round 3 §8 has a mapping. |
| Read attributes: `aria-label`, `aria-labelledby`, `aria-describedby`, `aria-description`, `aria-hidden`, `aria-expanded`, `aria-disabled`, `aria-selected`, `aria-level`. | same | Enough for labels, the selected row, a dim `Enter` chip. |
| Not read: `aria-live`, `aria-atomic`, `aria-checked`, `aria-pressed`, `aria-current`, `aria-activedescendant`. No node gets bounds. | same (no call to `set_live`, `set_bounds`) | A strip with `role=alert` has the Alert role, but whether a screen reader speaks a change depends on the platform adapter; it is not asked for. Marks (check boxes) must carry their state in the label ("marked"). |
| Hidden nodes (`display: none`, `visibility`) are left out. | same | Folded rows are not read. |
| The whole tree is rebuilt after every resolve while an assistive tool is connected (`update_if_active`). | `blitz-shell/src/accessibility.rs` | A cost only with a screen reader on: about 900–1,300 nodes per change. Not per frame. |
| Requests from the assistive tool are not handled (`ActionRequested => // TODO`). | `blitz-shell/src/application.rs` | A screen reader cannot press a chip. The keyboard does everything, so no function is lost. |

What follows for the design:

- Roles are written as planned. The strip also changes its `aria-label`
  ("New ask: Typed error codes, acme/api"), so a reader that polls the
  Alert node gets the words.
- Announcing an arrival cannot rest on the strip alone. The existing
  OS notification (`os-notify`) is the announced channel for a new ask.
- A test in the headless DOM asserts role and label of the Line, the
  strip, the decision card, the options and the confirm (PLAN 1b.6). A
  screen reader test on a real desktop is still open (§15).

### 8.2 Line segments

Every Line segment is a button 24 px high across the segment's width; the
18 px kind tag is drawn inside it. The row is 32 px. Chips are 24 px. No
target is under 24 px.

### 8.3 Light theme

All 39 pages were rendered light through Blitz; two are kept in `blitz-light/` (rebuild with `build.cjs` for the rest). The token
table (§10) passes in both themes.

## 9. H11 — moving over from the classic layout

First start with `layout = "stage"` after a classic start: one card
(`39-first-run-from-classic.png`), stored as seen in `ui.stage_intro`.

| Old key | It was | Now |
|---------|--------|-----|
| `Shift+I` | inbox | the stage is the inbox; `Alt+Q` is the list |
| `Ctrl+1` … `Ctrl+6` | views | `Alt+S` `Alt+R` `Alt+F` `Alt+L` `Alt+D` `Alt+,` |
| `Tab` | next view | next pane |
| `/` | filter the rail | find inside the pane; `,` finds anything |
| `Shift+U`, `Shift+N`, `Shift+W` | updates, notices, artifacts | `,` and the name; updates are in the feed (`Alt+F`) |
| `Enter` on a run or a PR | rerun, open | `Shift+R` rerun… · `o` open |
| `y` in a confirm | confirm | the key that asked, again |
| `Shift+A` on a session | auto-advance on / off | preference `ui.advance`; `Shift+A` is approve… on a PR |
| `Shift+O` on a session | open on claude.ai | `o`; `Shift+O` is "related beside" |
| `` ` `` | back to the previous view | `Esc` |
| `Ctrl+Shift+T` | leave terminal | the same |

Rules:

- An old chord that is free in Stage (`Ctrl+1`…`6`, `Shift+I`, `Shift+U`,
  `Shift+N`, `Shift+W`, `` ` ``) does the new act and shows a one-line
  notice with the new key, the first three times. Then it only works.
- An old chord that means something else now is on the card and in `F1`.
- `Shift+P` (profile…) and `Ctrl+Shift+P` (profile filter off) are
  unchanged and are in §1.4.
- Settings › layout switches back at any time; nothing is migrated, both
  layouts read the same state.

## 10. H12 — colour and repetition

| Token | Use | Min | Dark | Light |
|-------|-----|-----|------|-------|
| `--teal` #3bb4c6 / #0b7285 (new) | mark: review | 3 | 6.38 | 4.35 |
| `--bg` on `--fg` (new pair) | kind word, inverse box | 7 | 15.87 | 15.44 |
| `--ctl` | also the boundary of the kind head and of the Neil strip | 3 | 3.14 | 3.44 |

Removed: `--blue`, `--infofg`, `--infobg`, `--infobd`. All other tokens are
round 4 §8.1 unchanged; `tokens.cjs` computes the table and fails under a
minimum.

- Blue (`--acc`) means focus and selection, nothing else.
- A non-session item has a raised, neutral pane head with a 2 px boundary
  and the kind as an inverse boxed word (`PULL REQUEST`, `NEIL`). It is the
  only inverse box on the screen. A stuck session has the warn head and
  `STUCK`; a handled item the green head and `HANDLED`.
- The card's "Nothing selected" line has no key caps. The keys are on the
  options and in the action row: twice, not three times.

## 11. Scenario recount

Rule: rubric §2. Fixture F.

| # | Path in round 5 | Round 4 | Round 5 | Target / limit |
|---|-----------------|---------|---------|----------------|
| S1 | `y` `Enter` | 2 | 2 | 2 / 3 |
| S2 | (`y` `Enter`) × 3, two 0.8 s holds | 8 | 8 | 7 / 9 |
| S3 | `i`, 10 characters, `Enter` | 12 | 12 | 12 / 13 |
| S4 | `Ctrl+Shift+Space` `Alt+R` `j` `j` `Shift+A` `Shift+A` `Esc` | 7.5 | 7.5 | 5 / 8 |
| S5 | `Ctrl+Shift+L` `y` `Enter` `Esc` | 4.5 | 4.5 | 5 / 7 |
| S6 | `,`, 4 characters, `Alt+Enter` | 6 | 6 | 6 / 8 |
| S7 | `Esc` `i` | 2 | 2 | 2 / 5 |
| S8 | `Shift+O` (after `t`, when the pane does not show the terminal: 2) | 1 | 1–2 | 3 / 5 |
| S9 | `Ctrl+K` | 1 | 1 | 1 / 2 |
| S10 | `Alt+S`, click the check box of the stale fold (2), `a`, `a` | ≥ 12 ? | 5 | 8 / 12 |
| S11 | `Alt+F` | 2 | 1 | 2 / 3 |
| S12 | `Alt+Q`, click row 17 (2), `Enter` | 6 | 4 | 4 / 7 |
| S13 | `Ctrl+Z` (live in the hold, §7) | 1 ? | 1 | 1 / 2 |
| S14 | click the option, click `Enter send` | 2 | 2 | 2 / 3 |
| S15 | `y` `Enter` (facts are on screen at 1024) | 2 | 2 | 4 / 6 |
| S16 | `Alt+S` (0 at wide) | 2 | 1 | 2 / 4 |

Notes:

- S2. The second and third answer each wait one hold. The hold is the
  audited rule of UX.md. Not changed.
- S4. §3.3.
- S5. No forced wait any more; the fourth key is the person's `Esc`.
- S6. `,` and `Ctrl+P` are the same panel. `Alt+Enter` in the find field is
  "open in its terminal" (§1.4, Text fields).
- S10. A fold "n stale · quiet 14d or more" exists per repository
  (`ui.stale_days`, default 14). `Space` or a click on its check box marks
  the whole fold; `a` asks with the list; `a` again archives
  (`29-lens-stale-confirm.png`). Keyboard only: `Alt+S`, moves to the fold
  line, `Space`, `a`, `a` = 4 + moves. When the eight rows are not a fold:
  click the first, `Shift`+click the last, `a`, `a` = 1 + 2 + 1 + 2 = 6.
  The fixture does not say which case holds; all three paths are specified,
  and the two pointer paths are 5 and 6 when the rows or the fold line are
  on the page. In `12` every repository's fold lines are on page 1.
- S12. Row 17 is on the first page of the Queue lens (24 rows at 1440).
  Keyboard only: `Alt+Q` and 16 moves, or `,` and four characters and
  `Enter` = 6.

## 12. Blitz

All 39 pages go through `target/release/blitz-shot` in the build: dark as
drawn, and light. One cold frame each, CPU paint, static HTML. Full table:
`mockups/round5/stats.md`.

| Page | Size | Elements (Chrome) | Nodes (Blitz) | Layout ms | Paint ms |
|------|------|-------------------|---------------|-----------|----------|
| 01 triage ask | 1440 × 900 | 236 | 438 | 11.5 | 16.1 |
| 10 menu | 1440 × 900 | 297 | 556 | 7.3 | 15.7 |
| 12 Sessions lens | 1440 × 900 | 518 | 884 | 9.3 | 15.1 |
| 16 three panes | 1920 × 1080 | 501 | 918 | 7.7 | 19.0 |
| 23 three panes, short pane | 1600 × 900 | 499 | 905 | 10.1 | 25.5 |
| 26 Sessions lens, 160 lines | 1920 × 1080 | 771 | 1,267 | 10.5 | 22.1 |
| 28 Queue lens, 200 % | 720 × 450 × 2 | 141 | 265 | 4.0 | 7.9 |
| 29 lens with a confirm | 1440 × 900 | 573 | 960 | 7.3 | 16.3 |

The heaviest screen is now the 4-column lens at 1920: 1,267 nodes. PLAN
1c.2 asserts a node budget for it (1,400) and falls back to three columns
if a frame in the app does not hold 2 ms.

New in this round and drawn right by Blitz: the dialog (absolute, 2 px
border), the find field with a caret (a 2 px block), the lock and "not
sent" rows, the inverse kind word, the light theme on every page. The
round 4 rule stays: a key cap is a flex child, never inline in a sentence.

The CSS still uses flex, absolute position, borders and radius only.

## 13. Safety review

Round 3 §10 holds. Each invariant has a name; `PLAN.md` puts the test with
that name in the phase before the code that could break it.

| Id | Invariant | This round |
|----|-----------|-----------|
| I1 | Answers leave only from a session item on the stage, through the guard. | The panel, the band, the strip, the notice, a peek, a lens and a confirm send nothing. The short pane is a stage pane. |
| I2 | `Enter` never sends without a drawn selection. | Unchanged. |
| I3 | A selection lives for one key. | New (R1). |
| I4 | A stray key turns the answer keys off. | New (R2). |
| I5 | Digits only select. | Unchanged; digits are bound nowhere else. |
| I6 | 0.8 s hold after an app-driven change. | Also on the strip's chords (R6). |
| I7 | No outside effect without its `Shift` key and the same key again. | Fuzz: no approve, merge, rerun, discard, terminate from any key stream that does not contain the pair. |
| I8 | A confirm ignores `y`, `n`, `Enter` and digits. | New (R3). |
| I9 | Approve is pinned to the commit shown, never for an own PR, never unattended. | Unchanged; refused state drawn. |
| I10 | The Line, the strip and the notice never show question or command text. | Unchanged. |
| I11 | The app never gives the keyboard to a terminal. | New (R4). Replaces "keys after a return to a terminal are held". |
| I12 | The menu scope binds no plain key. | New. |
| I13 | One chord, one action per scope; same verb across object scopes. | Registry tests 1, 2. |
| I14 | The GUI holds no PTY handle; no app event resizes a PTY. | The short pane and the strip do not change the grid. |
| I15 | Neil never runs what a cloud session asks. | Unchanged. |
| I16 | Counts agree: Line total = queue length = lens head; kinds and states sum. | New as a test. |
| I17 | No false all-clear. | §6.1. |

## 14. Plan

`PLAN.md` is rewritten against this document. Phase 1 (switch, width
classes, `LineVm`, the Line, tokens) is done and stays. Then three phases
to daily use: 1b Triage, 1c Queue and Sessions lens with the menu, 1d two
panes with the strip. The other lenses, the other queue kinds, parity and
the default flip follow. The removed parts of round 3 (kind banner, double
hold, `sent ✓` on the card, `/` as the command field, `StagePrev`, menu
letters) are out of the plan.

## 15. Open for round 6

1. Nothing here ran in the app. The 16 counts, the lock, the confirm and
   the short pane need a replay in the running app with a live PTY (C1,
   C2, C4 top levels).
2. S4 is 7.5 against 5 and cannot reach 5 under R4 and the confirm (§3.3).
   A seventh terminal chord for the PR lens would give 6.5. Decide.
3. S2 is 8 against 7 because of the hold. A change needs a safety review.
4. A slip that is not closed: a missed `,` followed by a word whose
   letters are all keys of the item and which contains `t` puts the rest
   of the word, and `Enter`, into the session's terminal ("notices").
   Also: a two-letter word of a housekeeping key and an answer key ("my"),
   typed slower than the hold, then `Enter`. Both need exactly that text.
   A fix would be a lock on any second plain key within one item; it would
   also hit `p` then `m`. Not designed.
5. `Alt` chords on macOS (Option types characters) and under Linux window
   managers that take `Alt`+letter. To be tried in phase 1c; the fallback
   is the same letters after `Ctrl+Alt`.
6. Screen reader: the tree and the roles exist in Blitz; live regions and
   actions from the reader do not (§8.1). No test with a real reader yet.
7. The stale fold assumes one rule for "stale" (quiet for `ui.stale_days`
   days). Whether that matches what people archive is not known.
8. S10 and S12 are at target only with the pointer. Keyboard-only paths
   are 4 + moves and 6.
9. Frame time in the app for Triage, the 4-column lens with a live peek
   and the short pane over a live terminal (C11) is still not measured.
   1,267 nodes is a static number.
10. The diff view (round 4 §9) and the Workflows, Feed and by-state lens
    layouts are still drawn only in round 2 style.
11. The cancel window is specified and drawn but its timer path (reducer,
    cancel after the app lost focus) is not.
12. `37` (Neil item) leaves about a third of the stage empty; an edge
    state, but it is the first thing a person sees when Neil is broken.
