> Superseded by `stage-spec.md`.

# Redesign round 6 — Stage: typing cannot act, chords that arrive, cloud sessions

Where this differs from earlier rounds or from `no-terminal.md`, this wins.

Status: design only. Input: `scores.md` "Round 5" (75/100, gaps J1–J12),
`rubric.md` with the §5 addendum (F2, S17–S25, T5–T8; not changed), and
`no-terminal.md` (§C design, §E items; all folded in here). Mockups:
`mockups/round6/` (demo data; Chrome PNG and Blitz dark PNG per page; two
light pages). Plan: `PLAN.md` (updated). This round does not score itself.

Everything not named here keeps its round 5 design.

## 0. What changed, in one table

| Gap | Criterion | Decision | Section |
|-----|-----------|----------|---------|
| J2 | C2 | Four rules. Nothing typed as text can send or destroy: written text and every confirm are committed by `Ctrl+Enter` only; an answer key works only as the first text key after a non-text key; no text key gives the keyboard to a terminal; a stray key locks every text key. Proved by a table of typed words. | §1 |
| J4 | C11 | `Alt` chords are matched on the physical key on macOS and on the logical key elsewhere. Letters are chosen so that this is right on QWERTY, QWERTZ and AZERTY and never needs a dead key. No chord uses `Ctrl+Alt`. `Cmd` is an alias for `Ctrl` on macOS. Linux tiling: one setting, `super`. A key probe runs before the first chord code. | §2 |
| cloud | C1 C3 C5 C6 C12 | A watched session is a first-class object: `reach`, the away card, the opened state, Activity in place of the tail, the watch pane, source ages everywhere. 17 pages drawn on fixture F2. | §4 |
| J3 | C5 | Eight section conflicts removed; one table, generated from the chip list. | §5 |
| J5 | C3 | The strip and the short-pane head drop the repository before the age. `1 ask`. `+12` keeps its kinds. | §6.1 |
| J6 | C4 | A pane opened by `Ctrl+Shift+L` is a visit: after its act nothing moves and `Esc` returns to the terminal. Same in the short and in the full pane. | §6.2 |
| J7 J10 J12 | C9 C6 C12 | The ready card in `03` has its boundary and room; the recap shares its row with Changed above 900 px; `37` is filled; `31` shows the whole question once an option is selected. | §6.3 |
| J1 | C1 | S2 and S4 stay (8 and 7.5). No seventh terminal chord. Reasons stated. Scenario replay moves to the end of phase 3. | §7, `PLAN.md` |

## 1. J2 — nothing typed can send or destroy

### 1.1 Terms

- **Text key**: a key that types a character when no `Ctrl`, `Alt` or
  `Cmd` is held. Letters, digits, punctuation, `Space`; with or without
  `Shift`. A capital from Caps Lock is the plain letter: the chord is built
  from the modifier state, not from the case (`keymap.rs` `normalized()`
  does this today).
- **Non-text key**: `Enter`, `Esc`, `Tab`, arrows, `PgUp` `PgDn` `Home`
  `End`, function keys, and every chord with `Ctrl`, `Alt` or `Cmd`.
- **Safe keys**: text keys that only move or open Neil's own lists:
  `[` `]` `,` `.` `/` `?` everywhere; `j` `k` `h` `l` `Space` in a lens.
- **Commit**: `Ctrl+Enter`. One chord, one meaning: do what the open
  dialog or field says.

### 1.2 The four rules

Rules R1, R4, R5, R6, R7 of round 5 §2.1 stay. R2 and R3 are replaced.

| # | Rule | Replaces |
|---|------|----------|
| T1 | **Commit is `Ctrl+Enter`.** A confirm is accepted by `Ctrl+Enter` and by nothing else. Every field whose content leaves Neil (reply, follow up…, start a session on it…, browser check…, the result of a run-locally request) is sent by `Ctrl+Enter`; plain `Enter` in such a field is a new line. A confirm needs a key-down after it opened; auto-repeat is ignored. | R3 "the key that asked, again" |
| T2 | **A confirm closes on any other key.** `Esc` or any key that is not `Ctrl+Enter` cancels it. The key is used up: it does nothing else. | "every other key is ignored" |
| T3 | **An answer key is a first key.** `y` `n` `1`–`9` select only when the key press before them was a non-text key or a safe key. After any other text key they lock the pane (T5). `Enter` sends only a selection that is drawn, and a selection lives for one key (R1). | — |
| T4 | **No text key gives the keyboard to a terminal.** `t` shows the session's terminal in the pane; keys stay with Neil (mode `Focus`). The keyboard goes to a terminal only by `Alt+Enter`, by `Alt+T` (new shell tab), by a click in the terminal, or by `Esc` back to a snapshot that had it. `Shift+R` on a run-locally request opens the shell with the command pasted and not run, and leaves the keyboard with Neil. | R4's list (`t` was in it) |
| T5 | **Lock.** A text key that is not a key of the object in focus, or an answer key that breaks T3, clears the selection, closes an open confirm and turns off every text key and `Enter` in that pane. The card says which keys were typed. Only `Esc` turns them on. Chords and the pointer still work. | R2 (which left `i` `t` `f` `e` `a` `x` live) |

Other changes that follow:

- Terminate is `Shift+X` terminate… (I7: every outside act has a `Shift`
  key). Plain `x` is no key.
- `a` archive… always asks, on the stage and in a lens, for one row or for
  marked rows. Same act, same key, same confirm. `Ctrl+Z` still takes it
  back.
- Next queue item is `Down` (a non-text key), not `g`. A skip then never
  stands between the person and the first answer key. `g` is no key.
- The `.` list holds no answer key and no `Enter send`. `Enter` on a row
  presses that row's key; for an outside act this opens its confirm.
- Reply: `i`, text, `Ctrl+Enter`. The count of S3 does not change (12).

### 1.3 Why this is enough (the proof)

An act with an effect outside Neil, and every destroy, starts in exactly
one of these ways:

| Act | Final key | Can a typed stream contain it? |
|-----|-----------|-------------------------------|
| Send written text (reply, follow up, new session on an object, result) | `Ctrl+Enter` | No. It is not a text key and not `Enter`. |
| Approve, auto-merge, rerun, discard, terminate, archive, attach, approve all | `Ctrl+Enter` in the confirm | No. |
| Send a selected option | `Enter` directly after one answer key that came directly after a non-text or safe key | Only as the line `y`, `n` or one digit. No word of two or more characters ends that way: its last letter follows a letter (T3). |
| Keys into a session's terminal | after `Alt+Enter`, `Alt+T`, a click | No (T4). |
| Open the browser (`o`, `Enter` on an away card) | — | Yes. It changes nothing outside Neil. |

So a stream of text keys and `Enter` can send only the one-character lines
`y`, `n`, `1`–`9`, on a hosted ask, with "Will send … to …" drawn before
`Enter`. That is the answer path itself (S1). It cannot archive, terminate,
approve or type into a session. No rule above uses time.

What a typed word can still do: the housekeeping keys among its leading
letters (pin, mute, snooze, note, open a page). Each shows a notice and is
on the `Ctrl+Z` stack. It stops at the first stray letter, answer key,
field or confirm.

### 1.4 Typed-word table

Start: the pane has the keyboard; the key before the word was a non-text
key. `⏎` = `Enter`. "Sent / destroyed" is the worst outcome.

Keys per scope (text keys only): hosted ask `y n` or `1–9`, `i f e b`
(fields), `a` (confirm), `t w o` (views), `p m z` (housekeeping). Away
card: `o a e w p m z`. PR: `f d o p m z`. Run: `f l o p m z`. Config:
`k d z`. Lens: `t a z m p u c r v s`. Safe keys as §1.1.

| Typed | Hosted ask (y/n or numbered) | Away card (cloud ask) | PR · run · config | Lens | Sent / destroyed |
|-------|------------------------------|-----------------------|-------------------|------|------------------|
| `ship⏎` | `s` stray: lock | lock | lock | `s` sort, `h` fold, `i` stray: lock | nothing |
| `artifacts⏎` | `a` confirm; `r` closes it, stray: lock | same | `a` stray: lock | `a` confirm; `r` closes it (used up); `t` shows a terminal; then as a hosted session: `i` reply field, rest is draft text | nothing |
| `profile⏎` | `p` pin; `r` lock | same | same | `p` pin; `r` refresh; `o` page; `f` stray: lock | nothing (1 pin) |
| `run workflow⏎` | `r` lock | lock | lock | `r` refresh; `u` unread; `n` stray: lock | nothing |
| `notices⏎` | `n` selects; `o` clears it, opens a page; `t` terminal view; `i` reply field; `ces⏎` is draft text | `n` lock | `n` lock | `n` lock | nothing (draft "ces") |
| `yes please⏎` | `y` selects; `e` clears it, note field; `s please⏎` saves a note | `y` lock | `y` lock | `y` lock | nothing (1 note, `Ctrl+Z`) |
| `my⏎` | `m` mute, next item; `y` after a letter: lock (T3) | `m` mute; `y` lock | same | `m` mute; `y` lock | nothing (1 mute) |
| `on⏎` · `toy⏎` · `pony⏎` · `any⏎` | first letters act; the answer key follows a letter: lock | `o` page / lock | lock | lock | nothing |
| `no⏎` · `yes⏎` | selects; second letter clears it (R1) and acts or locks; `⏎` has no selection | lock | lock | lock | nothing |
| `is it ok⏎` · `issue 42⏎` | `i` reply field; all of it is draft text; `⏎` is a new line | `i` lock | `i` lock | `i` lock | nothing |
| `fix it⏎` | `f` follow-up field; draft text | `f` lock | `f` field (start a session…); draft text | lock | nothing |
| `test⏎` · `the⏎` · `terminal⏎` | `t` terminal view, no keyboard; then `e` note or `h` lock | lock | lock | `t` view; then as hosted | nothing |
| `zoom⏎` | `z` snooze; `o` page; `o` page; `m` mute | same | same | same; `⏎` opens the row | nothing (2 acts, 2 pages) |
| `data⏎` · `exit⏎` · `xx⏎` | stray: lock | lock | lock (`d` diff on PR, config; then `a` stray) | lock | nothing |
| `Approve⏎` · `AA⏎` | `Shift+A` stray: lock | lock | PR: confirm; the next key closes it | PR lens: confirm; next key closes it | nothing |
| `XX⏎` · `Exit⏎` | terminate confirm; next key closes it | lock | config: discard confirm; next key closes it | lock | nothing |
| `Run⏎` · `R⏎` | lock | run-locally: shell shown, command pasted, keyboard stays with Neil; `u` stray: lock | run: rerun confirm; `u` closes it | lock | nothing |
| `21⏎` · `12⏎` | first digit selects; second follows a text key: lock | lock | lock | lock | nothing |
| `a⏎` · `A⏎` | confirm; `⏎` closes it | same | same | same | nothing |
| `⏎` · `⏎⏎` | no selection: nothing | opens the page (hand-off; §4.4) | nothing | opens the row | nothing |
| `y⏎` · `n⏎` · `2⏎` | **sends** (the answer; "Will send" was drawn) | lock | lock | lock | the answer |
| any text, confirm open | — | — | — | — | first key closes it (T2) |
| any text, pane locked | nothing until `Esc` | same | same | same | nothing |
| `test⏎` after a missed `,` then `Alt+Enter` (S6 slip) | `t` view; `e` note field; `Alt+Enter` is not a field key: nothing | — | — | — | nothing |

The same table is the word list of the fuzz test (I7, I18): every word,
every scope, every start state; assert no backend command except
`set_note`, `pin`, `mute`, `snooze`, `open_url`.

### 1.5 Slip table (changes to round 5 §2.2)

| Intended | Slip | What happens now | Result |
|----------|------|------------------|--------|
| `,` `n` `o` `t` `i` … | `,` missed | §1.4 `notices` | nothing in a terminal |
| `i`, reply, `Ctrl+Enter` | `i` missed | first letter acts or locks; `Ctrl+Enter` has no field: nothing | nothing sent |
| `i`, reply, `Ctrl+Enter` | `Ctrl` missed | a new line in the draft | nothing sent; chip says `Ctrl+Enter send` |
| `Shift+X` `Shift+X` (round 5 discard) | `Shift` dropped | `x` is no key: lock | nothing |
| `a` … `a` (round 5 confirm) | habit | second `a` closes the confirm | nothing |
| `Shift+A` `Ctrl+Enter` | `Ctrl` missed | `Enter` closes the confirm | nothing approved |
| `z`, then `y` `Enter` on the next item | — (intended) | `y` follows a letter: lock. The card says "`z` then `y`. `Esc`, then answer." | one more key (`Esc`); cost accepted, §9 |
| `y` `Enter` | bounce on `Enter` | second `Enter`: next item, nothing selected (and in the hold) | nothing |

### 1.6 Guard table (replaces round 5 §2.3)

| Act | Own key | Commit | Guard that is not time |
|-----|---------|--------|------------------------|
| Send an answer | answer key, then `Enter` | "Will send … to …" in words | T3; R1; nothing selected at start; guard per keypress against the live screen |
| Send a reply or follow-up | `i`, `f` | `Ctrl+Enter` | T1 |
| Approve, auto-merge | `Shift+A`, `Shift+M` | `Ctrl+Enter` | sha pin; never own PR |
| Rerun · discard · terminate | `Shift+R` · `Shift+X` · `Shift+X` | `Ctrl+Enter` | T2 |
| Archive (Neil only) | `a` | `Ctrl+Enter` | `Ctrl+Z` |
| Attach a cloud session | `Shift+D` | `Ctrl+Enter` | offered only when `reach.attach = offered` |
| Keys into a shell | `Alt+Enter`, `Alt+T`, click | — | T4 |

## 2. J4 — chords that arrive on macOS, Windows and Linux

### 2.1 Facts (source read; not run on macOS or Windows)

| Fact | Where |
|------|-------|
| Neil reads winit `WindowEvent::KeyboardInput` itself; it does not use the dioxus keyboard event. | `gui/app.rs:2341` |
| The chord name comes from `event.logical_key`. `Key::Dead` and other kinds return early: the press is dropped. | `gui/app.rs:2342–2346` |
| `event.physical_key` (`KeyCode`) is in the same event and is already used for zoom (`Equal`, `Minus`, `Digit0`). | `gui/app.rs:2350–2358` |
| A `meta` signal (Cmd / Super) exists. Today every Cmd chord returns early, except five editing chords in a text field (`textfield::cmd_chord`) and Cmd+V in a terminal. | `gui/app.rs:2337, 2365–2400` |
| `KeyChord` has `ctrl`, `shift`, `alt`, `key`. No meta. The parser has no `cmd` / `super` token. | `keymap.rs:11–16, 99–119` |
| In a terminal, Alt is the shell's meta key except on macOS. | `gui/app.rs:2607` |
| Versions: winit 0.31.0-beta.4, blitz-shell 0.3.0-beta.6, dioxus-native 0.8.0-alpha.4. Their sources are not in this checkout's registry: what winit delivers for Option+key on macOS is **not verified here**. | `Cargo.lock` |
| Checked on Linux X11 only: `Ctrl+1…6`, `Alt+1`, `Ctrl+,`, `Tab`. | `docs/UX.md` "Key delivery" |

Known platform behaviour the scheme must survive:

| Platform | Behaviour |
|----------|-----------|
| macOS | Option+letter is a character (`ß`, `@` on a German layout) or a dead key (US: `E` `I` `N` `U` and the backquote). Cmd+`Q` `W` `H` `M` belong to the system. |
| Windows | AltGr arrives as `Ctrl+Alt`. On a German layout AltGr+`Q` is `@`. |
| Linux | i3 and sway with `Mod1` take `Alt`+letters and `Alt+Enter`; with `Mod4` they take `Super`. An input method takes `Ctrl+Shift+E` and `U`. |
| All | A non-Latin layout (Cyrillic, Greek) gives a logical key that matches no chord. |

### 2.2 The scheme

One function builds the chord, in the feature-free part of `neil-ui`
(`keymap.rs::chord_from_event(logical, physical, mods, platform)`), so it
is tested on Linux for all three platforms.

| # | Rule |
|---|------|
| K1 | **macOS, Option held:** the key is the US name of the physical key (`KeyG` → `g`). The logical key is not read. So Option+G matches `alt+g` whatever character it types. |
| K2 | **Any platform, logical key is not ASCII or is a dead key:** the key is the US name of the physical key. (`Ctrl+К` on a Russian layout is `ctrl+k`.) |
| K3 | **Otherwise** the logical key, as today. On Windows and Linux `Alt` does not change it, so the letter printed on the key is the letter of the chord on every Latin layout. |
| K4 | **No chord uses `Ctrl+Alt`.** AltGr never matches a chord and types its character. Registry test. |
| K5 | **`Alt` chords are not live in Neil's text fields.** There Option and AltGr type. (Round 5's † on the lens chords is dropped.) The `Ctrl` class is live in fields where marked †. |
| K6 | **macOS: `Cmd` is an alias for `Ctrl`** for the `Ctrl` class (`Cmd+K`, `Cmd+P`, `Cmd+Z`, `Cmd+,`, `Cmd+Enter`, zoom), by the mapping `textfield::cmd_chord` already uses. `Cmd`+`Q` `W` `H` `M` stay the system's. In terminal focus only `Cmd+C`, `Cmd+V` are Neil's. |
| K7 | **Linux:** setting `keys.go_modifier = "alt"` (default) or `"super"`. With `super` every `Alt` chord of this document is read with Super. One registry constant; the map and the chips print the modifier in use. Not offered on Windows or macOS. |
| K8 | **Go letters** are only letters that sit on the same physical key on QWERTY, QWERTZ and AZERTY, and are not dead keys with Option on a US layout: `B C D F G H J K L O P R S T V X`. Not used: `A Q W Z M Y E I N U`, punctuation, and digits with a meaning that needs their character (`Alt+1`–`5` are read by physical key under K1/K2 and are stable). |

Consequences:

- macOS with Dvorak or another layout where letters move: Option chords
  follow the QWERTY position. Stated in help; `[[bind]]` rebinding exists.
- A chord never depends on a dead key arriving as text. If winit does not
  deliver a key-down for Option+dead-key at all, K8 already avoids those
  four letters.
- `Ctrl+Shift`+letter (terminal class) is plain on all three platforms.
  `E` and `U` stay unused (input methods).

### 2.3 The go class, renamed to stable letters

| Round 5 | Round 6 | Why |
|---------|---------|-----|
| `Alt+Q` queue | `Alt+G` queue | `Q` moves on AZERTY. `G` = go to the queue. |
| `Alt+A` workflows | `Alt+O` workflows | `A` moves on AZERTY. |
| `Alt+,` settings | `Ctrl+,` settings | exists today, checked on Linux; `Cmd+,` on macOS is the platform's own key for it. |
| `Alt+I` facts on / off | `Alt+B` facts column (side bar) | Option+I is a dead key. |
| `Alt+W` close shell tab | `Alt+X` close shell tab (`Alt+W` still bound where it arrives) | `W` moves on AZERTY. |
| `Alt+S` `R` `F` `L` `D` · `Alt+V` `C` · `Alt+T` `H` `1`–`5` · `Alt+J` `K` | unchanged | stable |
| `Alt+Enter` open in its terminal (find field only) | `Alt+Enter` **go type in it**: everywhere; the terminal for a hosted session, the claude.ai page for a watched one | T4; S22 |
| `g` next item | `Down` | §1.2 |

### 2.4 Probe before code

`PLAN.md` task 2.0: a key probe (`neil keyprobe`, prints logical key,
physical key and modifiers per press, no UI) is run on macOS (US and
German layout), Windows (US, and German with AltGr) and Linux (GNOME,
sway with `Mod1`). The table of §8.1 is checked chord by chord. Task 3.1
(registry) does not start before the probe table is in `docs/UX.md`. If a
chord of the go class does not arrive on one platform, K7's setting is
offered there too; the scheme has no other fallback and needs none that
is AltGr.

## 3. Model additions

### 3.1 `reach` (from `no-terminal.md` C.1)

Computed in the view-model per session, from data Neil already has. Cards,
action rows, `.`, the menu band and registry scopes are built from it, not
from "cloud" / "local".

| Field | Values |
|-------|--------|
| `stream` | `live` (Neil hosts a terminal) · `none` |
| `answer` | `here` · `away` (a claude.ai link exists) · `none` (no link) |
| `attach` | `offered` · `when_stopped` · `off` (login marked unavailable) |
| `as_of` | time of the last good check, per source (`cloud`, `github`) |

**Hosted** = `stream: live`. **Watched** = `stream: none`. A cloud session
that the person attaches becomes hosted and gets the hosted design.

Key rule: **a key that cannot act on the object is not drawn and not
bound.** `.` ends with one dim line that says why keys are missing ("No
terminal: this session runs on claude.ai").

### 3.2 Wait of a cloud ask

`wait` = now − time of Neil's own `session.cloud_status` event that first
recorded the current waiting state. Shown with `≥` (`waiting ≥ 2d`).
Cloud asks rank by the same formula (wait × 4). Lens `age` of a watched
row = age of its last event; the lens head says `age = last event`.

## 4. Cloud sessions: no terminal, by design

### 4.1 The user's defaults (may be overridden later)

| Question (`no-terminal.md` §F) | Default taken here |
|--------------------------------|--------------------|
| Show the session's last message | Yes. Redacted, at most 500 characters, on the stage only. Never in the Line, the strip, a notice, a peek or a lens row. |
| Opened items | Return to the queue after 10 minutes if they still wait. |
| Line count | One count: `40 asks (10 here)`. |
| "Answerable here" | Yes, as a filter (`here`), §4.9. |
| Attach | Shown only when `attach = offered`; secondary on the card; absent when the login is marked unavailable. |
| Cloud check on window focus | Yes. Off the UI thread, at least 30 s apart. |
| Send route | None planned. No key, no field, no dim chip for it. |
| Archive | Neil only. The confirm says the session keeps running. |

### 4.2 Principle

A watched session shows what Neil knows, each block with the age of its
source, and one clear way to the place where it can be driven. Nothing on
screen says "terminal", "tail" or "live". The space the tail had is used:
last message, Activity, checks, commits.

### 4.3 Triage on a cloud ask (`40`, `41`, `52`, `53`)

| Part | Content |
|------|---------|
| Pane head | position · mark · title · boxed word `CLOUD` · repo · profile · PR · `here because: oldest ask (waiting ≥ 2d)` |
| Main 1 | **What it did** — recap from claude.ai with its time. Above 900 px the block **Changed** stands beside it. |
| Main 2 | **Its last message** — redacted, ≤ 500 characters, `read Tue 14:03 · the rest is on claude.ai`. Left out when the read failed. |
| Main 3 | **Activity** — one 24 px row per event, newest first: time · source tag (`cloud` `github` `neil`) · event. Foot: "Start of what Neil has seen." `/` finds in it; `PgDn` pages it. |
| Main 4 | **Checks** by name with result and time; **Commits**, newest 5. Shown when a PR exists. |
| Right 1 | **Facts**: State · Since · Last event · Branch · PR · Checks · Diff · Origin. Head: `cloud 12s ago · github 41s ago`. Last row, dim: "Not reported by claude.ai: model, tokens, context, cost". |
| Right 2 | **Up next**, three rows, read only (yields first). |
| Right 3 | The away card. |
| Action row | `Enter` open on claude.ai · `Shift+D` attach here… (only when offered) · `Down` next · `z` snooze · `Shift+O` PR beside · `a` archive… · `m` · `p` · `.` · `,` |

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

- No options, no `y` `n`, no "Nothing selected", no "Will send".
- T5: the boxed `CLOUD` in the head and the card head `ANSWER ON
  CLAUDE.AI` say "not here" by word and place. A hosted ask has neither.
- `Enter` on the stage does one of two things, by the card that is drawn:
  it sends the drawn selection (hosted ask), or it presses the away
  card's button. Never both on one object. `o` is the same act (open the
  page) and is in `.`; the chip shows `Enter`, because `Enter` is a
  non-text key and so the next item's answer keys are live after it (T3).
- Question text unknown (`41`): "It waits for you. Neil could not read
  what it asks." and the reason.
- Attach off for the login: one dim line; no key.
- A permission ask has the card head `PERMISSION · ON CLAUDE.AI`.
- A run-locally request keeps its card: `Shift+R` shell with the command
  pasted (T4) · `Shift+X` skip… · result field, `Ctrl+Enter`. Neil has a
  route for that result only.

### 4.4 Hand-off and the opened state (`45`, `47`)

| Step | Behaviour |
|------|-----------|
| `Enter` (or `o`, or a click on the button) | The browser opens. The item is **opened**: out of the queue total, counted in the Line as `[opened] n`. The stage advances after the 0.8 s hold. Notice: `opened  {title} on claude.ai · set aside 10 min   Ctrl+Z put back`. Never "sent" or "delivered". |
| The window gets focus again | One cloud check, off the UI thread, not sooner than 30 s after the last one. |
| The check sees it moving | The item is done. Activity: `you opened it on claude.ai · it moved again after 40s`. |
| Still waiting 10 min after the open | It is back in the queue at its rank, head note `opened 10m ago · still waits`, and the Line's `[opened]` count falls by one (`47`). |
| `Ctrl+Z` | Puts the last opened item back now: its place and the stage (S20). |
| Queue lens, Handled | `opened · ask · {title} · {age} · returns at {time}` |

While items are opened, the right column of Triage has the block **Set
aside**: one row per opened item with what the last check said (`still
waits · checked 12s ago` / `moving again`). S19 is 0 keys.

### 4.5 The watch pane (Focus on a watched session; `42`, `51`)

No tab strip, no grid, no cursor.

| Part | Content |
|------|---------|
| Pane head | pane number · mark · title · boxed `CLOUD` · repo · profile · "runs on claude.ai" |
| Strip (26) | always there (§4.6) |
| State block (52) | mark · state word in 20 px (`Working`, `Waiting for you`, `Idle`, `Failed`, `Done`) · "running for 41m · last event 38s ago" · "cloud checked 12s ago · next check in 48s" (static text, redrawn on a check) |
| Main | Recap · Activity · Changed |
| Side (270) | Checks by name, head `github 41s ago` · Facts (`[` `]`) · State today · "To type into it": `Alt+Enter` open on claude.ai; `Shift+D` when offered; else "Attach here is offered when it stops." |
| Action row | `Alt+Enter` open on claude.ai · `Shift+O` PR beside · `r` check now · `Down` next · `z` · `m` · `a` archive… · `.` · `,` |

- Mode word `Focus`, never `Terminal`. Nothing is captured.
- S21 = 0: state, last-event age and check result are on screen, each
  with the age of its source.
- `Enter` on a watched row in a lens opens this pane. `Alt+Enter` on it
  opens the page (S22: `,`, 4 characters, `Alt+Enter` = 6).
- When the session in the pane asks, the pane shows the away card over
  the side column; `Enter` opens.

### 4.6 The strip, for every session pane in Focus (`09`, `44`)

Replaces the scope "every pane that shows a terminal". Never question
text. Chips read `Ctrl+Shift+L look` and `Ctrl+Shift+N not now` for every
kind and in every state (§5, row 5).

| State | Text | Style | Keys |
|-------|------|-------|------|
| watch, idle | `cloud · {state} · last event {age} · checked {age}` | plain | — |
| watch, quiet too long | boxed `stuck` · title · `running, no event for 2h 10m` | yellow | `Alt+Enter` |
| watch, this session asks | boxed `ask` · title · `answer on claude.ai` | red | `Enter` open · `z` later |
| arrival of another item | boxed kind · title · `cloud` when watched · age · repo (dropped first) | red | `Ctrl+Shift+L` · `Ctrl+Shift+N` |
| opened | `opened  {title} on claude.ai · set aside 10 min` | accent | `Ctrl+Z` |
| answered there | `moving again  {title} · answered on claude.ai · seen {time}` | green | — |
| still waits | boxed `ask` · title · `opened 10m ago · still waits · back in the queue` | red | `Ctrl+Shift+L` |
| cloud not checked | `stale  cloud states are {age} old · {reason}` | yellow | `r` |
| no link | `found on GitHub only · no claude.ai link · last push {age}` | plain | — |

The short pane for a watched arrival in a hosted terminal (`50`): the
away card and four Activity rows in place of six tail lines. `Enter`
opens the page; the pane stays and shows `opened`; `Esc` returns to the
terminal; `Ctrl+Z` puts the item back (§6.2). S23 = `Ctrl+Shift+L`
`Enter` `Esc` = 3.5.

### 4.7 Sessions lens (`43`, `55`)

- Row: mark · title · where (`cl` / `lo`, 11 px mono, dim) · age.
- Head: `2,000 · 1,760 cloud (cl) · 240 local (lo) · …states…`; right:
  `cloud 12s ago · age = last event`.
- Peek of a watched row: title · boxed `CLOUD` · state block · Activity ·
  checks summary · Facts with "Not reported". No last message (§4.1).
- Action row follows the selected row's `reach`: `Enter` open ·
  `Alt+Enter` open on claude.ai (watched) or type in its terminal
  (hosted) · `t` terminal view (hosted only) · `Space` · `a` · `z` ·
  `h` `l` · `/` · `.` · `,`. With marks of both kinds, only keys that
  work on all marked rows.
- Filter words for `/`: `cloud`, `local`, `opened`, `here`. `s` gains
  "last event".
- Archive confirm for watched rows (`55`, S25): "Archive 8 sessions in
  Neil? They keep running on claude.ai. Neil stops showing them.
  `Ctrl+Enter` archive · `Esc`".

### 4.8 The Line on F2

```
Neil ▾ Triage | 75 waiting · oldest ≥ 2d  ■ 40 asks (10 here)  □ 23 stuck  [PR] 9 [run] 2 [config] 1
      [opened] 2 | ● 208  = 300  ○ 1,427 | cloud 12s | next [■ ask] Bump dependencies · web · cloud · ≥ 1d › +73
```

| Rule | Text |
|------|------|
| Asks | `{n} asks ({h} here)`; `h` = asks with `answer: here`; shown when `h` ≠ `n`. `1 ask`, never `1 asks`. |
| Opened | `[opened] n`, not in the total, hidden at zero. |
| Source age | `cloud {age}` is always shown when at least one session is watched. Older than 3 polls: chip `stale: cloud 6m` in warn style, and `oldest ≥ {age}`. |
| `next` | adds `cloud` after the repo for a watched session. |
| Sum | asks + stuck + moving + review + quiet + opened = sessions. The build asserts it. |
| Drop order when narrow | repo in `next` → `(n here)` words to `(10)` → fleet counts → `next`. Never: total, oldest, asks, stuck, `[opened]`, a stale chip. |

### 4.9 The `here` filter (`54`)

A queue filter like the profile filter. On: the stage and the Queue lens
hold only items that can be acted on in Neil (`answer: here`, and every
non-session kind). The Line shows the filtered total and the chip
`filter: here · 48 away hidden`; the mode word is `Filtered`; an empty
result never says "Nothing needs you" (I17). Set by the word `here` in
the Queue lens filter, by a click on `(10 here)`, or by name in the menu.
`Ctrl+Shift+P` clears every filter. S24 is 4 with the filter off (`Down`
`Down` `y` `Enter`) and 2 with it on.

### 4.10 Stuck, failed, done, and what a watched session has no key for

| Cloud state | Queue kind | Evidence | Primary |
|-------------|-----------|----------|---------|
| failed | stuck (`49`) | Activity, status detail as the reason, checks | `Alt+Enter`; `f` start a session on its PR… when a PR exists |
| running, no event for longer than the stuck limit | stuck; the reason says Neil derived it | Activity, state today | `Alt+Enter` |
| checks failed on its PR | stuck | failing check names, last push | `f` on the PR, `Shift+O` |
| completed / review ready | review (Line) | PR card | `Shift+O` |
| unknown | none; quiet ring, "Unknown state" | — | `Alt+Enter` |

Absent on a watched session, not drawn, not bound: `y` `n` digits, `i`,
`t`, `f` follow up…, `b`, `Shift+X` terminate…, `Alt+T` `X` `H` `1`–`5`,
`Ctrl+Shift+T`. Registry tests 8 and 9 (§8.4).

### 4.11 Empty and error states

| # | State (rubric C12 addendum in bold) | Mockup | Text | Key |
|---|-------|--------|------|-----|
| 11 | **Cloud list down**, nothing else waits | `46` | "Nothing known needs you — but 1,760 cloud sessions were not checked for 6 min." + warn card with the helper's reason + last-known counts. Mode `Stale`. | `o` open the fix · `r` |
| — | Cloud list down, cloud items were waiting when last checked | text | They stay in the queue and in the count. Their head note is `cloud state 6m old`; the Line has `stale: cloud 6m` and `oldest ≥`. `Enter` still opens the page. The all-clear text of row 11 is used only when no last-known item waits. | `Enter` · `r` |
| 12 | **Ask with unknown question text** | `41` | away card, "Neil could not read what it asks." | `Enter` |
| 13 | **Opened and still waiting** | `47` | head note `opened 10m ago · still waits`; Set aside row | `Enter` |
| 14 | **Session with no link** | `48` | card: "Neil found this session on GitHub only. It has no claude.ai link." Evidence: pushes and PR. | `Shift+O`; `Enter`, `o`, `Alt+Enter` absent |
| — | answered on claude.ai while on stage | `44` row | head note "Answered on claude.ai · moving again" | `Down` |
| — | no PR yet | text | "No pull request yet. Neil looks again at {time}." | `r` |
| — | attach refused | text | notice "Not attached — {reason}. Nothing changed." The key is then absent for that login. | — |
| — | lens, cloud stale | text | head note `cloud: last ok 6m ago — {reason}` | `r` |

### 4.12 Safety and privacy

- I1 is untouched: a watched session has no answer keys.
- The last message is redacted like a wait reason and is on the stage
  only (I10 extended, I19).
- `Shift+D` starts a process: `Shift` key and a confirm that names the
  session and the login.
- The cloud check on focus and `r` share one limiter (30 s) and run in
  the cloud source's own task. The UI thread only reads the result.

## 5. J3 — section conflicts removed

| # | Conflict in round 5 | Now |
|---|---------------------|-----|
| 1 | I7 "every outside act has a `Shift` key"; terminate was `x` | `Shift+X` terminate… |
| 2 | §1.2 lists `Ctrl+F`; §1.4 has no row | `Ctrl+F` is not a Stage key. Find inside a pane is `/`. |
| 3 | `Ctrl+Z` "also in text fields", no mark | Outside a field: take back my last housekeeping act. In a field: the field's own undo. One row each in §8.1. |
| 4 | R4's list of ways into a terminal missed `Shift+R`, `t` new shell, `Alt+T` | T4 is the whole list: `Alt+Enter`, `Alt+T`, a click, `Esc` to a snapshot. `36` shows `Alt+T new shell`. |
| 5 | Strip "put off": `open the oldest here` against "the item the strip names" | The strip always names one item. Put off: `2 put off · oldest: [ask] {title} · {age}`. `Ctrl+Shift+L` opens the named item. |
| 6 | `PgDn`: evidence page, full pane, lens page | `PgUp` `PgDn` page what is in focus, everywhere. The short pane grows to a full pane with `Ctrl+Shift+L` again ("look closer"). |
| 7 | Chip `open here` can open a full pane | The chip is `Ctrl+Shift+L look`. Where it opens is §6.2. |
| 8 | Phases 1b, 1c, 1d and tasks 1b.3 … in `round5.md`, not in `PLAN.md` | This document names only `PLAN.md` ids. |
| 9 | `a` `a` on the stage, plain `a` in a lens | `a` always asks (§1.2). |
| 10 | `g next` drawn on the only item, where it does nothing (`35`) | A chip is drawn only when it can act: no `Down next` on the only item. Registry test 9. |

The chips of pages `01`–`39` come from one list per object kind in
`build.cjs`; the build prints them (`mockups/round6/keys.md`) and fails on
a key cap that is not on the allow-list of §8.

## 6. Remaining gaps

### 6.1 J5 — age when narrow

| Place | Drop order |
|-------|-----------|
| Strip | repo → profile → `+n more` words to `+n` → title cut with " …". Never: the boxed kind, the age, the two chords. |
| Short-pane head | repo → profile → position. Never the age. |
| Line, compact | `+12 other` names its kinds: `+12: 9 PR 2 run 1 config`; under 700 px `+12`. |

`23` is redrawn at 533 px per pane: `[ask] Typed error codes … · 12s`.

### 6.2 J6 — a visit

A pane that `Ctrl+Shift+L` opened from terminal focus is a **visit**. The
snapshot with terminal focus is on `back`.

| Point | Rule |
|-------|------|
| Where | Short pane over the top rows when the terminal is on the main screen and the cursor row is below the pane; otherwise a full pane on the stage. The grid is never resized. |
| After a send, a hand-off or a housekeeping act in the visit | Nothing advances. The pane shows `sent` / `opened` / the notice, and takes `Esc`, `i` (hosted), `Ctrl+Z` (hand-off, housekeeping), `PgUp` `PgDn`. |
| `Esc` | Back to the terminal, with terminal focus (the person's key; T4). |
| `Ctrl+Shift+L` in the short pane | The same item as a full pane; still a visit. |
| Counts | S5 = `Ctrl+Shift+L` `y` `Enter` `Esc` = 4.5 in both branches. |

### 6.3 J7, J10, J12 — drawing

| Page | Change |
|------|--------|
| `03` | The discussion block yields (two entries, then "3 more · `PgDn`"); the ready card has its lower boundary and 12 px under it. Light render kept. |
| `01`, `15` | Above 900 px of main column, Changed stands right of the recap; the right column gains Up next rows. Empty area at 1440 and 1920 under 10 %. |
| `37` | Under the Neil card: "75 others wait" with five up-next rows and the last-known fleet. |
| `31` | With an option selected the card shows the whole question, wrapped; Up next and Changed yield. |
| `35` | `1 ask`; no `Down next` chip. |

## 7. J1 — S2 and S4

| Scenario | Count | Decision |
|----------|-------|----------|
| S2 | 8 (target 7) | Stays. One of the two holds would have to go. The hold is what makes a blind `y` `Enter` on the next item fail, and T3 does not replace it: `y` after `Enter` is a first key. No change without a new audit. |
| S4 | 7.5 (target 5) | Stays. `Ctrl+Shift+Space` `Alt+R` `j` `j` `Shift+A` `Ctrl+Enter` `Esc`. A seventh terminal chord for the PR lens would give 6.5; not taken. A missed `Shift` on any candidate letter leaves the person in the shell, and the path then ends with `Ctrl+Enter`, which a legacy terminal reads as `Enter`: with `Ctrl+R` or `Ctrl+P` before it, that runs a line from history. The six reserved chords stay six. |

`PLAN.md` 3.13 replays the scenarios that exist after phase 3 in the
running app, not in phase 7.

## 8. Full keymap

Marks: † also in Neil's text fields; ‡ also in terminal focus. `Ctrl`
reads `Cmd` as well on macOS (K6). `Alt` is Option on macOS and may be
Super on Linux (K7).

### 8.1 Global, every Normal mode

| Key | Action |
|-----|--------|
| `,` · `Ctrl+P` † · `Ctrl+Shift+Space` †‡ | menu: the find field with the map |
| `Alt+G` `S` `R` `O` `F` `L` `D` | lens: queue, sessions, pull requests, workflows, feed, ledger, diary |
| `Ctrl+,` † | settings |
| `Alt+V` · `Alt+C` · `Alt+B` | split right · close pane · facts column on / off |
| `Alt+Enter` | go type in it: terminal focus (hosted) or the claude.ai page (watched) |
| `Tab`, `Shift+Tab` | next, previous pane |
| `Down` | next queue item into the pane in focus; the item that leaves goes to the end of the queue |
| `PgUp` `PgDn` | page what is in focus |
| `/` · `.` · `?` `F1` † | find inside the pane · all actions for the object · help |
| `Esc` † | back one layer: unlock, clear a selection, close a confirm, field, visit or dialog, pop `back` |
| `Ctrl+Enter` † | commit: accept the open confirm; send the open field |
| `Ctrl+Z` | take back my last housekeeping act (eight deep). In a field †: the field's undo. |
| `Shift+O` | the related object in a pane beside |
| `Ctrl+K` † | new session… |
| `Shift+P` · `Ctrl+Shift+P` † | profile… · every filter off |
| `Ctrl+T` † · `Ctrl+=` `Ctrl+-` `Ctrl+0` †‡ | theme · zoom |

### 8.2 Terminal focus: six chords, all else to the terminal

| Chord | Action |
|-------|--------|
| `Ctrl+Shift+T` | leave the terminal |
| `Ctrl+Shift+Space` | menu |
| `Ctrl+Shift+L` | look: open the item the strip names (a visit) |
| `Ctrl+Shift+N` | not now: put the strip's item off |
| `Ctrl+Shift+C`, `Ctrl+Shift+V` | copy, paste (macOS also `Cmd+C`, `Cmd+V`) |

### 8.3 On an object

| Object | Keys |
|--------|------|
| Hosted ask, yes/no | `y` `n` select · `Enter` send · `i` reply (`Ctrl+Enter` sends) |
| Hosted ask, numbered | `1`–`9` select · `Enter` send · `i` reply |
| Hosted session (any) | `t` terminal view · `Alt+Enter` type in it · `f` follow up… · `a` archive… · `Shift+X` terminate… · `p` · `m` · `z` · `e` note · `w` why · `b` browser check… · `o` open elsewhere · `Shift+O` · `[` `]` facts page · shells `Alt+T` `X` `H` `1`–`5` |
| Cloud ask (away card) | `Enter` open on claude.ai · `Shift+D` attach here… (when offered) · `a` · `p` `m` `z` · `e` · `w` · `Shift+O` · `[` `]` |
| Watched session (any) | `Alt+Enter` / `o` open on claude.ai · `r` check now · `Shift+D` (when offered) · `a` · `p` `m` `z` · `e` · `w` · `Shift+O` · `[` `]` |
| Run-locally request | `Shift+R` shell with the command pasted · `Shift+X` skip… · result field, `Ctrl+Enter` |
| Pull request | `Shift+A` approve… · `Shift+M` auto-merge… · `f` start a session on it… · `d` diff · `o` · `Shift+O` · `p` `m` `z` |
| Workflow run | `Shift+R` rerun… · `l` log · `f` · `o` · `Shift+O` · `p` `m` `z` |
| Config change | `k` keep · `Shift+X` discard… · `d` diff · `z` |
| Neil item | `o` open the fix · `z` |
| Handled item | `i` reply (hosted) · `t` · `Down` back to the queue; the act's own key undoes it where it can |
| Visit (short or full) | the item's keys · `Ctrl+Shift+L` full pane · `Esc` back to the terminal |
| Confirm | `Ctrl+Enter` accept · every other key closes it |
| Locked pane | `Esc` · chords · pointer |

### 8.4 In a lens

| Key | Action |
|-----|--------|
| `j` `k` arrows `PgUp` `PgDn` `End` · `h` `l` | move · fold, unfold |
| `Enter` · `Alt+Enter` | open the row on the stage · go type in it |
| `Space` · `Shift+J` `Shift+K` | mark (on a fold: the fold) · extend marks |
| `/` · `v` · `s` | filter · layout · sort |
| `t` (hosted) `a` `z` `m` `p` `u` `c` `r` | terminal view, archive…, snooze, mute, pin, unread, collapse, refresh / check now |
| `Shift+A` `Shift+M` `Ctrl+Shift+A` | PR lens: approve…, auto-merge…, approve all… |
| `Shift+G` `Ctrl+N` `F2` `Alt+J` `Alt+K` · `Shift+F` | Sessions lens: groups · PR lens: scope |
| pointer | click selects · check box marks · `Shift`+click range · double click opens |

### 8.5 Text fields

| Field | Keys |
|-------|------|
| Reply, follow up…, start a session…, browser check…, result | type · `Enter` new line · `Ctrl+Enter` send · `Esc` close (the draft is kept until the item leaves) |
| Note | type · `Enter` save · `Esc` |
| Find field (menu) | type · `Up` `Down` · `Enter` open · `Alt+Enter` go type in it · `Shift+Enter` open beside · `Esc` |
| Filter | type · `Enter` open the first match · `Down` to the list · `Esc` clear |

Removed since round 5: `g`; plain `x`; `Alt+Q` `Alt+A` `Alt+,` `Alt+I`
(renamed, §2.3); "the asking key again"; `PgDn` full pane; `t` as
terminal focus; `Ctrl+F`.

### 8.6 Collision table

Type (b), bare against in the menu panel:

| Key in the panel | There | Panel closed | Same |
|------------------|-------|--------------|------|
| `Alt+G` `S` `R` `O` `F` `L` `D` · `Ctrl+,` | open the lens | open the lens | yes |
| `Alt+V` `Alt+C` `Alt+B` · `Tab` | panes | panes | yes |
| `Ctrl+K` `Ctrl+T` `Ctrl+Shift+P` zoom `F1` | the command | the command | yes |
| `Ctrl+Shift+L` `Ctrl+Shift+N` | the strip's item | the strip's item | yes |
| `,` (field empty) · `Ctrl+P` · `Ctrl+Shift+Space` | close | open | one switch |
| `Esc` · `Up` `Down` | close · move in the results | back · move / next item | yes: back; move in the list in focus |
| `Enter` · `Alt+Enter` | open the result · go type in it | accept · go type in it | yes |
| a text key | text in the field | its own meaning | text entry |

Type (b) count: 0.

Type (a), one key on two kinds of object:

| Key | Meanings | Risk |
|-----|----------|------|
| `Enter` | hosted ask: send the drawn selection · away card: open the page · list: open the row · note, find: accept | The one stated exception. One meaning per object; each is drawn on its button or chip. Only the first has an outside effect, and only with a selection (T3, R1). |
| `Shift+X` | hosted session: terminate… · run-locally: skip… · config: discard… | one verb (reject); each object has one; all confirm |
| `Shift+R` | run-locally: shell, pasted · run: rerun… | as round 5; both gated |
| `l` · `k` · `r` | run: log / lens: unfold · config: keep / lens: up · watched: check now / lens: refresh | harmless both sides; `r` is one verb |
| `f` | follow up… / start a session on it… | one verb; both are fields with `Ctrl+Enter` |
| `Down` | stage: next item · list: next row | one verb: next |
| `Alt+Enter` | terminal · claude.ai page | one verb: go type in it |

Type (c): §5. Type (d), (e): the build fails on a key cap outside the allow-list (pages `01`–`39`) and
on an answer, terminal or follow-up key inside a watched container
(pages `40`–`56`).

Chords across classes (no chord in two classes; no `Ctrl+Alt`):

| Class | Members |
|-------|---------|
| `Alt` | `G S R O F L D` · `V C B` · `T X H 1–5` · `J K` · `Enter` |
| `Ctrl` | `K P Z T N` `,` `=` `-` `0` `Enter` |
| `Ctrl+Shift` | `T Space L N C V` · `P` · `A` (PR lens) |
| `Shift` + letter, outside act | `A M R X D` |
| `Shift` + letter, inside Neil | `O P J K G F` |

### 8.7 Registry tests (replace round 5 §1.8)

1. One chord, one action per scope.
2. A chord bound in two object scopes has the same `verb` tag, or both
   are `harmless`. `Enter` is the one listed exception.
3. The menu scope binds no chord without a modifier; every chord it lists
   resolves to the same action in the Normal scope.
4. Every `outside-effect` action has a `Shift` chord and a confirm; every
   confirm scope binds exactly `Ctrl+Enter` (accept) and treats all else
   as cancel.
5. `Enter` on the stage is bound only to `answer_enter` and `away_open`,
   never both in one object scope.
6. No field scope whose action is `outside-effect` binds plain `Enter`.
7. The terminal scope reserves exactly the six chords of §8.2 and zoom
   (macOS: plus `Cmd+C`, `Cmd+V`).
8. No action whose `needs` is `stream` or `send` is offered for an object
   with `stream: none`.
9. Every chip in an action row resolves to an enabled command for the
   object in focus.
10. No chord uses `Ctrl+Alt`; every `Alt` chord's key is in the K8 set or
    is `Enter` or a digit.
11. No text key resolves to an action tagged `terminal-focus`.

## 9. What the rules cost

| Cost | Where | Why accepted |
|------|-------|--------------|
| `z` (or `m`, `p`, `w`) and then an answer on the next item needs `Esc` first | Triage | It is the same stream as the typed word "my". The lock card names the two keys. Measured in the soak (PLAN 8.2). |
| A reply is sent with `Ctrl+Enter` | reply field | `Enter` in a field that a text key opened would send the tail of a typed word. Same count (S3 = 12). |
| `t` and then `Alt+Enter` to type | hosted session | `Alt+Enter` alone does both (1 key). `t` is for looking. |
| One archive in a lens is two keys | lens | Same act, same key, same confirm as on the stage. |
| macOS: Option chords follow the QWERTY position on layouts where letters move | Dvorak, Colemak | Rebinding exists; no modifier on macOS is free of this except `Ctrl`, which is the command class. |

## 10. Scenario recount

Rule: rubric §2 and §5. S1–S16 on fixture F, S17–S25 on F2.

| # | Path in round 6 | Round 5 | Round 6 | Target / limit |
|---|-----------------|---------|---------|----------------|
| S1 | `y` `Enter` | 2 | 2 | 2 / 3 |
| S2 | (`y` `Enter`) × 3, two holds | 8 | 8 | 7 / 9 |
| S3 | `i`, 10 characters, `Ctrl+Enter` | 12 | 12 | 12 / 13 |
| S4 | `Ctrl+Shift+Space` `Alt+R` `j` `j` `Shift+A` `Ctrl+Enter` `Esc` | 7.5 | 7.5 | 5 / 8 |
| S5 | `Ctrl+Shift+L` `y` `Enter` `Esc` (short and full pane) | 4.5 | 4.5 | 5 / 7 |
| S6 | `,`, 4 characters, `Alt+Enter` | 6 | 6 | 6 / 8 |
| S7 | `Esc` `i` | 2 | 2 | 2 / 5 |
| S8 | `Shift+O` (`t` first when the pane does not show the terminal: 2) | 1–2 | 1–2 | 3 / 5 |
| S9 | `Ctrl+K` | 1 | 1 | 1 / 2 |
| S10 | `Alt+S`, click the box of the stale fold (2), `a`, `Ctrl+Enter` | 5 | 5 | 8 / 12 |
| S11 | `Alt+F` | 1 | 1 | 2 / 3 |
| S12 | `Alt+G`, click row 17 (2), `Enter` | 4 | 4 | 4 / 7 |
| S13 | `Ctrl+Z` (live in the hold) | 1 | 1 | 1 / 2 |
| S14 | click the option, click `Enter send` | 2 | 2 | 2 / 3 |
| S15 | `y` `Enter` | 2 | 2 | 4 / 6 |
| S16 | `Alt+S` | 1 | 1 | 2 / 4 |
| S17 | `Enter` on the away card | — | 1 | 1 / 2 |
| S18 | `Enter`, hold, `Enter`, hold, `y`, `Enter` | — | 6 | 5 / 7 |
| S19 | nothing: Line `[opened] 1`, Set aside row "still waits", head note when it returns | — | 0 | 0 / 2 |
| S20 | `Ctrl+Z` | — | 1 | 1 / 2 |
| S21 | nothing: state block, strip, Checks head, each with its age | — | 0 | 0 / 1 |
| S22 | `,`, 4 characters, `Alt+Enter` | — | 6 | 6 / 8 |
| S23 | `Ctrl+Shift+L` `Enter` `Esc` | — | 3.5 | 3 / 5 |
| S24 | `Down` `Down` `y` `Enter` (2 with the `here` filter on) | — | 4 | 4 / 6 |
| S25 | click the first row (2), `Shift`+click the last (1), `a`, `Ctrl+Enter` | — | 5 | 8 / 12 |

At target: 21 of 25. Within limit: 25. Above target: S2 (8/7), S4
(7.5/5), S18 (6/5, the two holds), S23 (3.5/3, the `Esc` of §6.2).

Notes:

- S18. Each hand-off advances the stage, and the hold follows every
  app-driven advance. `Enter` on the next away card inside the hold is
  dropped.
- S23. 2.5 would need the visit to close by itself after `Enter` and hand
  the keyboard to the shell. A bounced `Enter` would then run the
  half-typed command line. Not taken (T4).
- S25. Keyboard only from the first of the eight rows: `Space`,
  `Shift+J` × 7, `a`, `Ctrl+Enter` = 10. With a stale fold: click its
  box (2), `a`, `Ctrl+Enter` = 4.
- S10, S12: pointer paths as in round 5; keyboard-only paths unchanged.

Timed checks, by design: T1–T4 as round 5 (T4 now also by T3 and T5).
T5: boxed `CLOUD` and the card head. T6: no block says "live" for a
watched session; every block head carries a source age; `stale: cloud`
is in the Line next to the count. T7: registry tests 8 and 9; the build
check of §8.6. T8: `46`.

## 11. Mockups and Blitz

`mockups/round6/`: pages `01`–`39` are the round 5 pages rebuilt with the
round 6 keys and the changes of §6; pages `40`–`56` are the cloud pages on
F2. Each page is a Chrome PNG and a Blitz dark PNG (`blitz/`). Light, in
`blitz-light/`: `03` and `40` only. Build checks, all failing the build:
text under 11 px; a bar that overflows; a prose line over 110 characters;
a cell narrower than its text; every count through `n()` with the sums of
round 5 §4.2 **plus opened** (§4.8); `1 asks`; a chip key cap that is not on the allow-list of §8 (pages `01`–`39`; the list is printed to `keys.md`); a forbidden word (`live`, `tail`, `terminal`) on a watched
object. Node counts and times: `stats.md`, `stats-cloud.md`.

| Page | Shows |
|------|-------|
| `40` | Triage, cloud ask, question known, attach offered (F2) |
| `41` | Triage, cloud ask, text unknown, attach off |
| `42` | Watch pane, running, with its PR beside |
| `43` | Sessions lens, 1,760 of 2,000 cloud, watched peek |
| `44` | Strip states for watched sessions |
| `45` | After two hand-offs: `[opened] 2`, Set aside, hosted ask on stage |
| `46` | Cloud list down, hosted queue empty (T8) |
| `47` | Opened 10 min ago, still waits, back on stage |
| `48` | Session with no link (GitHub only) |
| `49` | Watched stuck item (failed) |
| `50` | Short pane for a cloud arrival in a hosted terminal |
| `51` | Three panes at 1920: watch, PR, queue |
| `52` | Triage cloud ask at 1024 |
| `53` | Triage cloud ask, compact 760 |
| `54` | `here` filter on |
| `55` | Archive 8 watched sessions: confirm |
| `56` | Lock after `z` then `y` |

The CSS stays in the subset: flex, absolute position, borders, radius.
No transition, no animation, nothing per frame. The Activity list is
rows of fixed height, windowed like a lens; a watch pane at 1920 holds
fewer nodes than a terminal pane with its grid.

## 12. Safety review

Round 3 §10 holds. Changes to the invariant table of round 5 §13:

| Id | Invariant | Change |
|----|-----------|--------|
| I4 | A stray key locks every text key and `Enter` of the pane. | Was: answer keys only. |
| I5 | `Enter` on the stage only sends a drawn selection or opens the page of an away card. | Extended (§4.3). |
| I7 | No outside effect and no destroy without its own key and `Ctrl+Enter`. Fuzz over text streams: §1.4. | Was: the same key again. |
| I8 | A confirm accepts `Ctrl+Enter` only and closes on every other key. | Was: ignores. |
| I10 | The Line, the strip, the notice, a peek and a lens row never show question, command or last-message text. | Extended. |
| I11 | The app never gives the keyboard to a terminal, and no text key does. | Extended (T4). |
| I16 | Counts agree, with opened. | Extended. |
| I17 | No false all-clear, also with one source down or a filter on. | Extended (`46`, `54`). |
| I18 | An answer key selects only directly after a non-text or safe key. | New (T3). |
| I19 | An object with `stream: none` offers no action that needs a stream or a send route, and shows no "live". | New. |
| I20 | A cloud check never runs on the UI thread and never more often than every 30 s on demand. | New. |

## 13. Open

1. Nothing ran in the app. Counts, the lock, commit and visits need a
   replay with a live PTY (PLAN 2.12, 3.13, 4.10).
2. Key delivery on macOS and Windows is read from Neil's code and from
   known platform behaviour, not from a run. PLAN 2.0 is the probe.
   Whether winit delivers a key-down for Option+dead-key is unknown; the
   scheme does not need it.
3. `z` then `y` costs an `Esc` (§9). If the soak shows it hurts, the only
   safe relief is a non-text key for snooze; none is designed.
4. S2, S4, S18, S23 are above target by design (§7, §10).
5. The cloud defaults of §4.1 are the user's to change. Attach is not
   verified on a real account.
6. "Stale" for the fold, the 10 min of the opened state and the stuck
   limit of a watched session are single numbers without data behind
   them.
7. Screen reader: unchanged from round 5 §15.6.
8. Diff view, Workflows, Feed and by-state lens are still in round 2
   style.
