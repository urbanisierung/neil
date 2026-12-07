> Superseded by `stage-spec.md`.

# Redesign round 8 — Stage: last design round, round 7 gaps closed

Status: design only. Input: `scores.md` "Round 7" (73.35/100, gaps H1–H9,
R7.5), `rubric.md` with §5 (not changed). This round closes the
design-only gaps and then stops: the complete design is `stage-spec.md`,
the build order is `PLAN.md`. Mockups: `mockups/round8/` holds only the
pages that changed or are new (Chrome and Blitz dark). This round does not
score itself.

## 0. What changed, in one table

| Gap | Criterion | Decision | § |
|-----|-----------|----------|---|
| H1 | C1 C5 | `Shift+O` is drawn and bound only when the object has a related object. No pull request: no chip, no key. Build check. | 1 |
| H2 | C3 C6 | A block head names every polled source of the rows it shows; the check is per row, not per block name. The compact Line never writes `other`. Every full page has the Line. Compact watched pages keep at least three Activity rows. | 2 |
| H3 | C5 | A locked pane draws three caps only, also in block heads and on options. The terminal strip draws no `End`. | 3 |
| H4 | C5 C8 | In a lens with marks set, `Shift+Down` and `Shift+Up` extend the marks. Queue order for marked rows is in `.` and on the pointer. Each bulk act is one undo entry. | 4 |
| H5 | C2 | A focus gain does not arm an answer key unless Neil's own act took the focus away. A hold follows every focus gain; a key dropped in it restarts it. Key repeat acts on movement and field text only. | 5 |
| H6 | C11 | The renderer shell's own debug and zoom keys are removed in Neil's build (vendored patch, as `vendor/blitz-net`). Checked in PLAN 2.0 before any chord code. | 6 |
| H8 | C2 C11 | K2 needs `Ctrl` or `Alt`. In the find field Option makes the chord. `Ctrl+Enter` is inert in every terminal, shell tabs included. The fuzz allow-list names every command. | 7 |
| R7.5 | C11 | `super` is a default that yields, not a refusal: a desktop table, a notice that says what to do, and `"super!"`. | 8 |
| H7 H9 | C1 C4 C8 C10 | Not design-only: the running app, a live PTY, roles in the renderer, users. In `PLAN.md`. | 14 |

## 1. H1 — `Shift+O` needs a related object

| Object | Related object | Chip |
|--------|----------------|------|
| Session with a pull request | the pull request | `Shift+O PR beside` |
| Pull request started by a session | the session | `Shift+O session beside` |
| Workflow run that started a session | the session | `Shift+O session beside` |
| Any object without one | none | no chip, no key, no row in `.` |

`Shift+O` leaves the global table. It is an object key. On an object
without a related object it is a stray key (T5), like every key that is not
drawn. `.` ends with the dim line "No pull request yet." The notice "No
pull request for this session yet" (round 4) is gone.

Build check, all pages: a pane or block whose data has no related object
and draws a `Shift+O` cap fails the build. Pages `45` `54` `56` are redrawn.

## 2. H2 — source ages per row, the Line when compact

| Rule | Text |
|------|------|
| Row source | Every row of Facts, Changed, Checks, Commits and Activity has one source: `cloud`, `github` or `neil`. |
| Block head | Lists each polled source (`cloud`, `github`) of the rows shown, in that order, each with its age. Facts on `42` `51` `58`: `cloud 12s ago · github 41s ago`. |
| Build check | A row with a polled source inside a watched pane whose block head lacks `{source} {age} ago` fails. This replaces the check by block name. |
| Compact Line | 700 px and wider: `+12: 9 PR 2 run 1 config`. Under 700 px: `+12`. The word `other` is not used. Build check on every `.line`. |
| Line present | Every full-window page has the Line. Build check. `58` gains it. |
| Compact watched (`57`) | The away card's two buttons share one row (primary 2 parts, attach 1 part). Block order: card, Activity (at least 3 rows), facts row, last message, recap. |
| Compact watch pane (`58`) | State block, Activity (at least 4 rows), then Checks as one summary row (`3 passed · 1 running · 1 queued`); `PgDn` shows them by name. |

## 3. H3 — the lock and the strip

- **Locked pane.** The pane draws exactly `Esc`, `Ctrl+Z`,
  `Ctrl+Shift+Space`. Block heads lose their hints (`/` `]` `Shift+O`
  `Down`), options lose their caps. Build check: any other cap inside a
  locked pane fails. `24`, `59`.
- **Strip, scrolled back.** In terminal focus: `scrolled back {n} lines ·
  answers are off`, no chip. `End` goes to the terminal like every key but
  the seven. In a terminal view without the keyboard (after `t`) the strip
  draws `End to the end`, and `End` is bound there. `09`.

## 4. H4 — marks in a lens

| State of the lens | `Shift+Down` | `Shift+Up` | `Shift+Right` |
|-------------------|--------------|-----------|---------------|
| No marks | snooze the row | pin the row | mute the row |
| Marks set | extend the marks down (= `Shift+J`) | extend up (= `Shift+K`) | not bound, not drawn |

With marks set the action row draws `Shift+Down` `Shift+Up` `extend` and
`.` `snooze, pin, mute 8…`. In `.` the three rows read `snooze 8 marked`,
`pin 8 marked`, `mute 8 marked`; `Enter` on a row does it. The chips are
clickable. `Esc` clears the marks. One bulk act (snooze, pin, mute, archive
of marked rows) is **one** entry on the `Ctrl+Z` stack and comes back
whole. New page `62`.

Why: with a selection on screen, `Shift`+arrow means "more of the
selection" in every list a person knows. Without marks nothing is selected,
and the key keeps the meaning it has on the stage. The exception "`Down` is
`j`, but `Shift+Down` is not `Shift+J`" is gone where it could hurt.

## 5. H5 — focus, the hold, key repeat

| # | Rule |
|---|------|
| F1 | A window focus gain is **not** an event for T3. The "event before" stays what it was when the window lost focus. |
| F2 | Exception: when Neil's own act took the focus away (`Enter` on an away card, `Alt+Enter` on a watched session, `o`), the focus gain counts as a non-text event. |
| F3 | After every focus gain, text keys and `Enter` are dropped for 0.8 s. A key dropped in this hold restarts it. `Esc`, chords and the pointer are not held. |
| F4 | A pointer click inside Neil is a non-text event. |
| F5 | Key repeat (the OS auto-repeat of a held key) acts only on list movement (`j` `k` arrows `PgUp` `PgDn`), on text and editing keys in a field, and on zoom. Every other key acts once per key-down. So repeat never fires `Shift`+arrow, an answer key, `Enter`, `Ctrl+Z` or `Ctrl+Enter`. |

A typed stream that crosses a focus change (focus follows the pointer, or
another window closes) is dropped whole by F3: every character restarts the
hold. `git log -n 2⏎` and `npm run⏎` send nothing.

## 6. H6 — keys the renderer shell takes

Fact (`scores.md` H6): `blitz-shell` acts on `Alt+D`, `Alt+H`, `Alt+T` by
physical key (layout overlay, hover highlight, tree dump) and zooms the
document on `Ctrl` or `Super` with `=` `-` `0`, before Neil's handler and
without a feature flag. Neil binds all of them; `Alt+T` and `Alt+H` are
bound today.

Decision: **K9.** In Neil's build the shell handles no key by itself. The
five handlers are removed by a patch on a vendored copy
(`vendor/blitz-shell`, with `PATCH.md`, as `vendor/blitz-net` is today; no
new dependency). PLAN 2.0 first checks in the running app what the three
toggles draw today and records it. A gui test presses the three chords and
both zoom chords and asserts that the document's debug flags and its own
zoom did not change. If the patch cannot be kept, the diary loses its chord
(found by name) and the two shell-tab chords move to the menu; no other
letter is free in K8.

## 7. H8 — chord rules, small

| # | Rule (final) |
|---|--------------|
| K2 | A logical key that is not ASCII, or a dead key, is read by its physical key **only when `Ctrl` or `Alt` is held**. Without one it is a text key with no binding: text in a field, a stray key on an object. So `é⏎`, `нет⏎`, `да⏎` lock and send nothing. |
| K1 | In the find field no text key is a "bound key": clause (1) never applies there, and Option+letter is the chord (K5). On a German Mac Option+L in the find field opens the ledger; `@` is pasted. |
| I21 | `Ctrl+Enter` is held back in **every** terminal focus, a shell tab included. The classic meaning "send the local result" does not exist in Stage: the result of a run-locally request is sent from its result field (`i`, text, `Ctrl+Enter`). |

Fuzz allow-list (test I7), complete. For streams of text keys and `Enter`:

| Kind | Commands |
|------|----------|
| Backend | `set_note` · `open_url` · `hand_off` (opened, no network) · `mark_unread` · `collapse` · `keep_config` · `check_now` and `refresh` (limited, I20) |
| View only (nothing leaves Neil, no stored data changes) | move · fold · mark · sort (`s`) · layout (`v`) · group and scope (`Shift+G`, `Shift+F`) · filter and find text · facts page · open a view, pane, lens row or the related pane (`t` `w` `d` `l` `Enter` `Shift+O`) · menu · the profile list and a profile filter chosen in it (`Shift+P`, `Enter`) |

For streams with every key except `Ctrl+Enter`: the same, plus `pin`,
`mute`, `snooze`, pane and lens moves.

## 8. R7.5 — `keys.go_modifier`

| Value | Behaviour (Linux only) |
|-------|------------------------|
| `"alt"` | Default everywhere. |
| `"super"` | Used, unless one element of `XDG_CURRENT_DESKTOP` (a `:` list, case ignored) is in the table: GNOME, KDE, Cinnamon, COSMIC, Hyprland, Budgie, Unity. Then Neil keeps `Alt` and says so. |
| `"super!"` | Used everywhere, no check. For a person who freed the keys, or runs a tiling manager inside such a session. |

The notice, once per start and as a row in Settings: "`keys.go_modifier =
super` is not used. {desktop} takes Super+L, D, S, V, H and the digits, and
Neil cannot see a chord the desktop took. Neil keeps Alt. To use Super
anyway set `super!`. To move one chord use `[[bind]]`." Chips and the map
print the modifier in use.

## 9. Typed-word table (re-run)

The table of round 7 §7 stands row by row. Checked again against §1–§7:

| Stream | Result | Sent / destroyed |
|--------|--------|------------------|
| every row of round 7 §7 | unchanged | as there |
| `Shift+O` in a word (`OK⏎`, `Open⏎`) on an object with no related object | stray: lock | nothing |
| `é⏎` · `нет⏎` · `да⏎` (K2) | stray: lock; in a field: text | nothing |
| a line typed elsewhere whose tail lands in Neil after a focus change | dropped by F3 | nothing |
| a held key (repeat) of `y`, `Enter`, `Shift+Down` | one act, then nothing (F5) | at most what one press does |
| any text in a lens with marks set | as with no marks; no text key acts on marks except `a` (confirm) | nothing |

Result: no send-by-typing and no destroy-by-typing path. The one sending
stream is still the one-character line `y`, `n` or a digit on a hosted ask
on the stage, with "Will send … to …" drawn before `Enter`.

## 10. Collision tables (re-run)

Type (b), bare against in the menu panel: 0 (round 6 §8.6; no key changed).

Type (a), one key on two kinds of object:

| Key | Meanings | Risk |
|-----|----------|------|
| `Enter` | hosted ask: send the drawn selection · away card: open the page · list: open the row · note, find: accept | the one stated exception; first two obey T3 |
| `Shift+X` | terminate… · skip… · discard… | one verb (reject); one per object; all confirm |
| `l` · `k` · `r` | run: log / lens: unfold · config: keep / lens: up · watched: check now / lens: refresh | harmless both sides |
| `Shift+Down` `Shift+Up` | queue order (stage; lens, no marks) · extend marks (lens, marks set) | both inside Neil; the chip says which; one undo entry |

Type (c): none. Type (d), a drawn key the rules forbid: none (`24`, `09`
redrawn). Type (e), a drawn key that cannot act: none (`Shift+O`).

## 11. Scenario recount

No path changed. S18 and S24 end on a page without a dead chip.

| | Count |
|---|-------|
| At target | 21 of 25 |
| Within limit | 25 of 25 |
| Failed | 0 |
| Above target, by design | S2 8/7 · S4 7.5/5 · S18 6/5 · S23 3.5/3 |

Timed checks by design: T1–T8 pass; T6 now by the per-row check.

## 12. Registry tests and invariants (changes)

- Test 9: also for block-head hints, and for `Shift+O` (enabled only with a
  related object).
- Test 14 (new): in a lens scope with marks, `Shift+Down` and `Shift+Up`
  resolve to the actions of `Shift+J` and `Shift+K`; `Shift+Right` resolves
  to nothing.
- Test 15 (new): only movement, field editing and zoom actions accept a
  repeat event.
- I18: an answer key or the away card's `Enter` acts only directly after a
  non-text key, a safe key, a click, or a focus gain that Neil's own act
  caused; and never inside the focus hold.
- I23 (new): the renderer shell handles no key by itself.

## 13. Mockups

`mockups/round8/`: 23 pages written (22 changed, `62` new), Chrome and
Blitz dark, 64-colour PNG; 39 pages unchanged (`unchanged.md` points to
their round 7 or round 6 file). Both builds pass every check, with six
new ones: `Shift+O` without a related object; source age per row; `other`
in the Line; a full page without the Line; a cap in a locked pane; a
queue-order chip in a lens with marks. Blitz: `57` 175 nodes, `58` 186,
`62` 1,209 (layout 8.5 ms, paint 16.7 ms, one cold frame).

## 14. Open (not design)

1. Nothing ran in the app: counts, lock, commit, visits, the held-back
   `Ctrl+Enter`, the age clock, the focus hold (PLAN 3.13, 4.10).
2. Chords on macOS and Windows are read from source (PLAN 2.0).
3. Roles in the real renderer, a live region, users.
4. S2, S4, S18, S23 are above target by design; S18 and S23 cannot reach
   it under T4 and I11.
5. The cloud defaults, the 10 min, the stale limit and the stuck limit are
   the user's to change.
