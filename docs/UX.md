# Neil — UX design

> **The Stage is the only layout** (PLAN phase 17). The chapter [Stage](#stage) is the
> current window. The chapters before it describe the classic window (rail, inspector,
> footer, top bar), which was removed; they stay as the record of the shared models,
> keys and overlays that the Stage reuses.

Companion to `SPEC.md` §9 and `PLAN.md`. Scope: the desktop GUI (`neil-ui`, feature `gui`).
Safety invariants (`PLAN.md` §7) outrank everything here: answers only through a fresh
guard, no write paths beyond compiled shapes, secrets never shown or logged.

## 1. Who uses it and for what

One developer supervising 3–20 cloud sessions while doing other work. They glance, act, leave.

| # | Workflow | Entry | Today |
|---|---|---|---|
| W1 | **Triage**: which sessions need me? | top-bar pills, red rows, `g`, inbox `Shift+I` | done (it. 1); inbox ordered by wait with answer-and-next (it. 5) |
| W2 | **Answer a prompt** (yes / no / confirm / option N) | `y` `n` `Enter`, `1`–`9` for numbered menus, or the card | done: card + "sent ✓ / not sent — why" toast; numbers since it. 3 |
| W3 | **Send a line** to a session | `i`, type, `Enter` | done (prompt bar) |
| W3b | **Type into the session** like a terminal (menus, `Esc`, `Ctrl+C`, arrows) | `t` or click the terminal; `Ctrl+Shift+T` leaves | done (terminal focus, see below) |
| W4 | **Spawn** a session (a centered dialog: repo, where, agent, directory, prompt) | `Ctrl+K`, palette, empty-fleet button | done: dimmed backdrop, every field visible, first match preselected, `↑`/`↓`/`Tab`/`→`, click; `Enter` next / start, `Ctrl+Enter` start with defaults, `Shift+Enter` new line in the prompt, `Backspace` on an empty field steps back, `Esc` closes; folder browser + recents for the directory; `Alt+P` profile. The bottom-bar wizard is gone (new-session dialog work package) |
| W5 | **Read the terminal** of a session | select row | snapshot sized to the pane, tail pinned; scrollback with `PgUp` / `PgDn` / wheel, `End` = live (it. 4) |
| W6 | **Inspect PRs / review flow** | right pane | stage stepper on the configured flow, problem tags, age (it. 2) |
| W7 | **Filter**: unread only, archived, text | `u`, `Ctrl+Shift+A`, `/`, chips | done (it. 2) |
| W8 | **Learn the keys** | `?`, footer hints, empty states | done (it. 1) |
| W9 | **Housekeeping**: compact, archive, terminate, pin/mute/snooze/note | `Ctrl+Shift+M`, `a`, `x` (both ask first), `p` `m` `z` `e`, chips in the inspector | done (it. 3) |
| W10 | **Why is it in this state?** (`neil explain`) | `w`, inspector | timeline + rule trace (it. 3) |
| W10b | **Session info**: environment, context use, connectors, linked PR | `Shift+S`, palette "Session info", `GET /api/session/{id}/info` | replaces the inspector while on (`90-session-info`) |
| W11 | **Notifications** (OS) → jump to session | bridge, `Shift+N`, `notices` chip | trace of what was sent, Enter jumps; the desktop notification carries the question (it. 4) |
| W12 | **Command palette**: every action and session by name | `Ctrl+P` | done (it. 3): fuzzy, never offers answers |

## 2. Principles

1. **Attention is the product.** Red ("needs you") is the only loud thing on screen. Everything
   else is quiet until it matters.
2. **Keyboard first, pointer complete.** Every action has a key; every key is discoverable
   (footer shows what works *right now*, `?` shows all, both generated from the live keymap).
3. **Never a blank pane.** Every empty state says what it is and the one key that fills it.
4. **Always a selection.** With any session on the board, one is selected (first needs-you,
   else first row), so `y`/`n`/`i` work without a preliminary keystroke.
5. **Honest state.** Not-live, queued, failed are stated in words. Refusals (stale guard, no
   prompt) surface as a toast, never silently.
6. **Logic is testable.** The GUI shell only maps view-model structs (`neil_ui::view`) to
   elements; decisions live in feature-free modules with unit tests.

## 3. Visual system (`crates/neil-ui/assets/neil.css`)

Dark, low-chroma surfaces; colour is reserved for meaning. Tokens are `--cv-*` custom properties.

| Group | Tokens | Notes |
|---|---|---|
| Surfaces | `bg` `#0c0d10` < `bg-panel` `#121318` < `bg-raised` `#191b22` < `bg-hover`; `sel` `#1c2333` | center pane darkest so the terminal reads as the stage |
| Lines | `border` `#23252e`, `border-strong` `#343744` | 1px only |
| Text | `fg` `#e7e8ec`, `fg-dim` `#a3a6b3`, `fg-faint` `#828590` (all text pairs are checked, see §5 Contrast) | three levels, no more |
| Accent | `accent` `#7c9cff` | selection bar, mode badge, prompt bar, active filter |
| Type | UI: Inter → DejaVu Sans, 13px; mono: JetBrains Mono → DejaVu Sans Mono; sizes 13/12/11 | section labels 11px uppercase, +0.08em |
| Space | `s1..s5` = 4/8/12/16/24; radius 6 / 4; bars 40px (top, header), 28px (footer); rows 30px | |

**Light semantics** (dot shape *and* colour, so it survives colour-blindness and grey-scale):

| Light | Meaning | Dot |
|---|---|---|
| red | needs you (decision pending / failed checks) | solid; plus a "needs you" tag on the row and header |
| blue | review / info waiting | solid |
| yellow | stalled | solid |
| green | working | solid |
| pending | spawning / queued | hollow ring, violet |
| grey | done | hollow ring, grey |
| unknown | lost contact | ring with muted fill |

Unread count is a blue badge at the row's right edge (never adjacent to the title).
ANSI 16-colour palette for the terminal is tuned to the same surfaces (`.vt-fg-N` / `.vt-bg-N`).

## 4. Layout

```
┌ top bar 40 ── Neil · [2 need you][1 stalled][2 working][7 sessions] ········ (unread only)(archived) ┐
├ fleet 280 ────┬ session header 40: ● title [state]  ··· repo · status · age ┬ inspector 300 ────────┤
│ GROUP      n  │                                                              │ SESSION  key/value    │
│ ▌● row  tag 2 │ terminal snapshot  /  empty state                           │ PULL REQUESTS cards   │
│   ● child     │                                                              │                       │
│               ├ prompt bar (line input / filter / snooze / note …) ─────────┤                       │
├ footer 28 ── [MODE] key hints for the current context ··················· toast ───────────────────┤
```

Default window 1400×900 (min 480×320). Responsive (`view::fit`, rendered conditionally — not
media queries, see log it. 2): `≤ 1100px` no inspector; `≤ 760px` the rail narrows to 200px and
hint labels / header meta drop. Help is a centered modal. Session rows are two lines (42px):
title, then `state · age · #PR stage`; children hang off a guide line. The inspector stacks
Session → Pull requests → Timeline.

### Stage layout: the Sessions lens

The Stage (`global.layout = "stage"`, the only layout) replaces the Sessions screen above with a
lens: one list of sessions, a peek of the selected one, and a filter field that is always in
the head. Reference shots: `313` (1440), `314` (2000 at 1920), `315` (760), `347` (1024), `348`
(filter), `349` (title row open), `316` (marks), `317` (archive confirm), `336` (mostly cloud).

**Columns.** Never more than two. From 1320 px wide the list has two columns when it is longer
than one. From 900 to 1319 it has one column and the peek beside it. Under 900 px it has one
column and a four-line foot under the list, with the selected row. A row is never cut by a
column end; a line stays empty instead. A column that starts inside a group repeats the group
head with the word `continued`. That line is dim and cannot be selected.

**Order of the list.** A session is listed once.

1. **Needs you.** Head: `Needs you · 312 · oldest ≥ 2d`. Every session that asks or is stuck,
   one row each, in queue order. Opened sessions come last, dim. It is never folded and has no
   title rows.
2. **More line**, only when Needs you is over its budget: `+294 more need you · oldest 3h`.
   `l` unfolds all of them until the lens closes. `Alt+G` opens the full queue. Needs you shows
   floor((lines per column − 3) / 2) rows with two columns: 15 at 900 high, 18 at 1080 high.
   With one column it shows half of that, at least 3.
3. **Stale fold**: `412 stale · no event for 14d or more` (`ui.stale_days`). `Space` marks all
   of it, `l` unfolds it. It holds stale sessions of every group.
4. **Groups.** Your own groups first, in your order. Then one group per repository, by full
   name (`acme/api`). A group has its head with the session count and the state counts above
   zero. Its rows are title rows and session rows, then one seen fold at the end:
   `▸ 214 quiet · seen · newest 2d`. The seen fold holds quiet sessions you have seen that did
   not change since.
5. **Archived**: one closed group, shown only with the filter word `archived`.

**Rows.**

- *Needs-you row*, two lines. Line 1: mark, title, unread dot, where, wait (`≥` when watched).
  Line 2: the reason from a fixed list, then the repository or your own group, then the profile
  when there is more than one. Reasons: `asks a question`, `needs a permission`,
  `asks to run a command locally`, `CI failed · #479`, `stalled · no output for 1h`, `failed`,
  `conflict with main`, `opened 4m ago · still waits`. A reason is never the question, an option
  or a command of the session.
- *Session row*, one line. `▸ +n` when it has child sessions.
- *Title row*, one line: `▸` title, `× n`, the state counts (review, moving, quiet), `+2 above`
  when sessions of this title are in Needs you, where, and the age of the newest. With a filter
  it counts what matches: `× 3 of 12`. One match is a session row.
- *Member row*, under an open title row or parent row: indented, with its branch.
- *Subagent*, under an open parent row: its state word (`running`, `done`) where the place is.
- *Fold line*: `▸` and the text. It has a check box when `Space` can mark it.

**Title rows.** Sessions with the same title key, in the same group, are one row. The key is
made from the title in four steps: trim the spaces at both ends; remove a counter at the end,
`(n)` or `[n]` with one to four digits, again and again; remove one `.` or `…` at the end; then
lower case and one space for each run of spaces. So `Add the CSV import (12)` and
`Add the CSV import (7)` are one row. `Fix #479` and `Fix #480` are two rows, and so are bare
numbers. Title rows group only inside one repository or one own group, never across. Needs-you
rows are never grouped. A key is made when a title changes; the rows are made again only when
the data, the filter, the sort, the layout or a fold changes.

**Keys in the lens.** `j` `k`, the arrows, `PgUp` `PgDn`, `Home` `End` move. `h` `l` fold and
unfold a group, a fold line, a title row or a parent row.

- `l`, `Enter` or a click on `▸` on a title row unfolds it and selects its first session. `h`
  closes it. Open rows stay open for the run. On a small fleet, where every row fits, title rows
  and parent rows are open from the start.
- `Enter` on a session row opens it on the stage; `Esc` goes back.
- `[` and `]` go to the previous and next group head.
- `Space` marks a row. On a title row or a fold line it marks all of its sessions.
  `Shift+J` and `Shift+K` extend the marks.
- `a` on a title row opens the archive confirm with all its sessions listed.
- `t`, `Alt+Enter` and the `Shift`+arrow snooze, pin and mute keys do not act on a title row,
  and they are not drawn there.
- `/` filter, `v` layout, `s` sort, `u` unread, `c` collapse the group, `r` refresh.
- `Shift+G` new group or move to group, `F2` rename, `Alt+J` and `Alt+K` move the group,
  `Ctrl+N` new group from the marks.

**Filter.** `/` puts the keyboard in the field at the head. Words are split by spaces, and every
word must match. A word that names a fact narrows the list. Every other word must be found in
the title, repository, branch, group or profile, case ignored.

| Word | Keeps |
|------|-------|
| `asks` `stuck` `review` `moving` `quiet` (or `is:asks` …) | that state |
| `needs` | asks and stuck |
| `cloud` `local` `here` `opened` | where it runs, or opened |
| `unread` `stale` `archived` | unread, the stale fold, the archived group |
| other text | title, repository, branch, group or profile |

The state counts in the head are buttons: a click writes the word into the filter, and a second
click removes it. `Enter` opens the first match and closes the field, and the filter stays.
`Down` only closes the field. `Esc` clears the filter. A filter looks inside every fold and
every title row.

**Sort and layout.** `s` sorts by name (the default, by title key), by last event, or by state
(asks first, then name). The order changes only on `s`, or when a row's own sort key changes. A
row whose age or unread dot changes does not move. `v` cycles three layouts: by repository (the
default), by state (`Needs you`, then `Review`, `Moving`, `Quiet`), and a table with the columns
mark, title, repository, branch, PR and checks, reason, where and age. `rail.group_by` sets the
first layout when it is `status`.

**Peek.** It shows the selected row and follows the selection after 120 ms. Blocks from the top:

- *Session*: title, state word and age; the verdict, one sentence from the facts (`Working.
  4 commits in the last hour.`); the reason of a needs-you row, with `Enter` to see the question
  on the stage; the terminal lines above the open question, at least six as far as they fit;
  Changed (newest commit subjects, top files with `+` and `−`, the total); Checks, failed first;
  Facts (repository, branch, PR, profile, group, parent, started, context, tokens).
- *Watched session*: the same, with a boxed `CLOUD`, and Activity in place of the terminal lines.
  The last row says what claude.ai does not report.
- *Ended session*: `Ended ok after 41 min.` or `Ended with exit 1.`, the next steps, Changed,
  and the last terminal lines.
- *Title row, group head, fold, or marks*: a title row says `12 sessions · Add the CSV import ·
  acme/api` with its state counts. A group, a fold or the marks show a verdict with counts and a
  table of their sessions.

A peek 880 px wide or more has two inner columns: title, verdict and the terminal lines on the
left, Changed, Checks and Facts on the right. A block with no data is not
drawn. A block that failed to load is one warning line, for example `Could not load checks — …`.
Neil never shows the question, an option or a command of a session in the peek or the foot.

## Views

The window has six views. Sessions is the screen described above; PRs, Feed, Ledger, Diary
and Settings use the same layout (list | detail | inspector). The top bar shows them as tabs:
`1 Sessions 3  2 PRs  3 Feed  4 Ledger  5 Diary  6 Settings !`. The digit is the key hint.
The badge of Sessions counts the sessions that need you. The badge `!` on Settings replaces
the "setup" and "Integrations" chips: it shows when the config is in safe mode, setup is
incomplete, or an integration needs you. Below 1100px the labels shorten (`1 Ses 2 PRs 3 Feed
4 Led 5 Dia 6 Set`). Below 760px only the digits and badges stay.

| Keys | Action | Works in |
|---|---|---|
| `Ctrl+1` … `Ctrl+6` | go to that view | everywhere, also terminal focus and overlays |
| `Tab` / `Shift+Tab` | next / previous view | Normal mode, no overlay, no field in edit |
| `` ` `` | back to the previous view | Normal mode |
| `Ctrl+,` | Settings | everywhere |
| `g` | next session that needs you; goes to Sessions first | every view |
| `Ctrl+P` → "Go to …" | any view | everywhere |

- Each view keeps its selection, filter, folds and list mode while Neil runs. A switch does
  not reload anything. `r` reloads the view on screen.
- The selected session is global. `Enter` on a row that belongs to a session selects it and
  goes to Sessions. `` ` `` returns.
- A go-to key in terminal focus leaves the terminal. Back in Sessions, `t` enters it again.
- `Esc` peels a layer inside a view (the filter first). At the bottom it does nothing.
- Overlays (palette, new-session dialog, notification trace, setup, integrations hub) stay
  open over a switch and close back to the view below.
- In every view: `j`/`k` and the arrows move, `h`/`l` fold a group, `Enter` opens, `o` opens
  in the browser, `/` filters, `v` cycles the list mode, `r` refreshes, `[` `]` page the
  inspector, `?` shows help with the view's keys first. Session keys (`a`, `y`, `x`, …) work
  only in Sessions.
- `[[bind]]` takes `view = "prs"` (or another view name): the chord works only in that view.
  A view chord cannot shadow a global one.
- The footer badge names the view (`PRS`, `LEDGER`, …). The view opened last comes back at
  the next start (stored as `ui.last_view`); first run and safe mode open Settings.
- `Ctrl+,` opened the integrations hub before. Now it opens Settings; the "Integrations"
  entry there (`Enter`) opens the hub. The palette still lists it.

Inbox, Notices, Updates and Feed are different things. Inbox (`Shift+I`) lists the sessions
that wait for you. Notices (`Shift+N`) lists the desktop notifications Neil sent. Updates
(`Shift+U`) is a drawer with the newest workflow results, subscription events and runs of
your cloud routines (scheduled tasks). Feed
(view 3) is the full history of your subscriptions and where you pause them. Artifacts
(`Shift+W`) is a drawer with the claude.ai pages your own sessions published or linked.

Key delivery was checked on Linux (X11, Xvfb + xdotool, 2026-12-03): `Ctrl+1` … `Ctrl+6`,
`Alt+1`, `Ctrl+,`, `` ` ``, `Tab` and `Shift+Tab` all arrive as key events with their
modifiers and are not taken by the renderer. So the defaults are `Ctrl+digit`, with no
`Alt` fallback. macOS and Windows were not checked; `Tab`, `Shift+Tab` and the palette work
on every platform. The stage chords are checked in "Key delivery" below.

## Key delivery

`neil keyprobe` opens a bare window and prints one tab-separated row per key event: state,
logical key, key without modifiers, physical key, text, location, repeat, modifiers. It uses
no renderer and no Neil code. It shows what the OS, the layout and the window system hand to
winit, which is all `keymap::chord_from_event` gets (stage-spec §13, K1 to K8). Press `Esc`
twice or close the window to stop.

```
cargo build -p neil-desktop --features gui
target/debug/neil keyprobe > keyprobe-<env>.tsv
target/debug/neil keyprobe --macos-option-as-alt        # macOS: left Option as Alt (`=both` for both)
```

Linux rows were run on Xvfb (X11, no window manager, no GNOME, no sway), 2026-12-07, winit
0.31.0-beta.4, by sending the keys with `xdotool key` (digit row and `-`/`=` by keycode, the
rest by keysym). The layouts were set by starting Xvfb with the layout as its default
(`Xvfb -xkbdir`), because `setxkbmap` exited 0 on this Xvfb and changed nothing. The rows are
replayed on `Platform::Linux` in `crates/neil-ui/tests/chords.rs` (`linux_x11_us_rows`,
`linux_x11_azerty_rows`, `linux_x11_qwertz_rows`); all give the chord of §12. GNOME and sway
with `Mod1` are not covered: see "To be run by the maintainer".

### Linux X11 (Xvfb): the same on US, French AZERTY and German QWERTZ

The last column is the chord `chord_from_event` returns on Linux.

| Pressed | Logical | Physical | Mods | Chord |
|---------|---------|----------|------|-------|
| `Alt` + `B C D F G H J K L O P R S T V X` | the letter | `KeyB` … `KeyX` | `alt` | `alt+<letter>` |
| `Alt+Enter` · `Ctrl+Enter` | `Enter` | `Enter` | `alt` · `ctrl` | `alt+enter` · `ctrl+enter` |
| `Shift+Down` `Up` `Right` | `ArrowDown` … | `ArrowDown` … | `shift` | `shift+down` … |
| `Ctrl+K` `P` `T` `N` | the letter | `KeyK` … | `ctrl` | `ctrl+<letter>` |
| `Ctrl+Shift+T` `L` `N` `C` `V` `P` | the capital (`T`) | `KeyT` … | `ctrl+shift` | `ctrl+shift+<letter>` |
| `Ctrl+Shift+Space` | `" "` | `Space` | `ctrl+shift` | `ctrl+shift+space` |
| `Super+L` | `l` (after a `Meta` press) | `KeyL` | `super` | `super+l` |

Some letters have the same logical key and a different physical key: `Ctrl+Z` is physical
`KeyZ` (US), `KeyW` (AZERTY), `KeyY` (QWERTZ); `Ctrl+Shift+A` is `KeyA` on US and QWERTZ,
`KeyQ` on AZERTY; `Ctrl+,` is `Comma` (US, QWERTZ) and `KeyM` (AZERTY). The chord is the
logical letter in all three.

### Linux X11 (Xvfb): where the layouts differ

Logical / physical, then the chord.

| Pressed | US | AZERTY (`fr`) | QWERTZ (`de`) | Chord |
|---------|----|---------------|---------------|-------|
| `Alt+1` | `1` / `Digit1` | `&` / `Digit1` | `1` / `Digit1` | `alt+1` |
| `Alt+2` | `2` / `Digit2` | `é` / `Digit2` | `2` / `Digit2` | `alt+2` |
| `Alt+3` | `3` / `Digit3` | `"` / `Digit3` | `3` / `Digit3` | `alt+3` |
| `Alt+4` | `4` / `Digit4` | `'` / `Digit4` | `4` / `Digit4` | `alt+4` |
| `Alt+5` | `5` / `Digit5` | `(` / `Digit5` | `5` / `Digit5` | `alt+5` |
| `Ctrl+0` (key 0, no Shift) | `0` / `Digit0` | `à` / `Digit0` | `0` / `Digit0` | `ctrl+0` |
| `Ctrl+=` | `=` / `Equal` | `=` / `Equal` | `Ctrl+Shift+0`: `=` / `Digit0`; or the `´` key: dead / `Equal` (K2) | `ctrl+=` |
| `Ctrl+-` | `-` / `Minus` | the 6 key: `-` / `Digit6` | the `-` key: `-` / `Slash` | `ctrl+-` |
| `Ctrl` + the key that is `-` on US | — | `)` / `Minus` | `ß` arrives as `Unidentified(0x00DF)` / `Minus` | `ctrl+)` · nothing |
| `[` | `[` / `BracketLeft` | `[` / `Digit5`, AltGr | `[` / `Digit8`, AltGr | `[` |
| `]` | `]` / `BracketRight` | `]` / `Minus`, AltGr | `]` / `Digit9`, AltGr | `]` |
| `,` | `,` / `Comma` | `,` / `KeyM` | `,` / `Comma` | `,` |
| `.` | `.` / `Period` | `.` / `Comma` + `shift` | `.` / `Period` | `.` |
| `/` | `/` / `Slash` | `/` / `Period` + `shift` | `/` / `Digit7` + `shift` | `/` |
| `?` | `?` / `Slash` + `shift` | `?` / `KeyM` + `shift` | `?` / `Minus` + `shift` | `?` |

### Linux X11 (Xvfb): German AltGr

AltGr is the right `Alt` key on `de`. Winit on X11 sends it as its own key press
(`Named(AltGraph)`, physical `Unidentified(Xkb(0x0054))`) and then the typed character with
the modifiers column empty (`-`): no `alt` flag is set, so no chord can form (K4).

| Pressed | Logical | Physical | Mods | Chord |
|---------|---------|----------|------|-------|
| `AltGr+Q` | `@` | `KeyQ` | `-` | `@` (a text key; text in a field) |
| `AltGr+8` | `[` | `Digit8` | `-` | `[` |
| `AltGr+9` | `]` | `Digit9` | `-` | `]` |
| `AltGr+7` | `{` | `Digit7` | `-` | `{` |
| `AltGr` + the `+` key | `~` | `BracketRight` | `-` | `~` |

### What the Linux rows show

- K3 and K8 hold: the letter on the key is the letter of the chord on all three layouts, and
  the digit chords read the physical key (`Alt+&` on AZERTY is `alt+1`).
- K4 holds on X11 by a different route than the flag: AltGr is never in `mods`, so no `alt`
  is set. `KeyMods.alt_graph` stays false on X11; the rows give the same chords with it set.
- §13.1 says `Ctrl+=` has no reachable form on QWERTZ. It has two: `Ctrl+Shift+0` and
  `Ctrl+´` (dead key, read as the physical `Equal`). `Ctrl+ß` gives nothing. Help may say
  `Ctrl+Shift+0` there. The `-` key (`Ctrl+-`) works.
- On AZERTY `.` and `/` need `Shift` and `[` `]` need AltGr. Shift is dropped for symbols and
  AltGr sets no flag, so all four are still the plain keys of §12. On AZERTY `Ctrl+-` is the
  6 key, and `Ctrl+0` is the 0 key without Shift (which types `à`).
- `Super+L` reaches the app: Xvfb has no window manager to take it. Desktops that take Super
  are why `keys.go_modifier = super` has the check of §13.4.
- Release rows carry the modifiers of the moment before the release. Only `Pressed` rows
  were used.

### K9: what the renderer shell did with keys

Before the vendored patch, `blitz-shell` 0.3.0-beta.6 (`src/window.rs`) handled six keys by
itself, by physical key, with no way for an app to turn them off:

| Chord | Upstream did |
|-------|--------------|
| `Alt+D` | drew a layout debug overlay |
| `Alt+H` | drew a hover highlight |
| `Alt+T` | printed the taffy layout tree to stdout |
| `Ctrl` or `Super` + `=` · `-` · `0` | zoomed the document by +0.1, -0.1, back to 1.0 |

After the patch (`vendor/blitz-shell/PATCH.md`) it handles none; the test
`renderer_shell_handles_no_key` guards it. The upstream rows come from the source, not from a
run of the unpatched shell. In the running app (patched, `neil demo`, `NEIL_LAYOUT=classic`,
Xvfb with Mesa's software Vulkan driver, 2026-12-07): `Alt+T`, `Alt+D`, `Alt+H`, `Ctrl+=`,
`Ctrl+-` and `Ctrl+0` sent with `xdotool` left stdout empty and the app running. There was no
screenshot check of the overlays and no run of the unpatched shell as a control.

### Key probe (3.2): one row per environment

Rows of the key probe in "Key delivery". A row is measured when its probe file is in the
repository and its table is above.

| Environment | Result |
|-------------|--------|
| Linux X11 (Xvfb), US, French AZERTY, German QWERTZ | measured: see "Linux X11 (Xvfb)" above |
| Linux GNOME (Wayland) | not yet measured |
| Linux sway with `Mod1` | not yet measured |
| macOS, US, German, `--macos-option-as-alt` | macOS: not yet measured |
| Windows, US, German with AltGr, AZERTY | Windows: not yet measured |

### To be run by the maintainer

Not run yet; each needs that machine. Same steps everywhere:

1. Build: `cargo build -p neil-desktop --features gui`.
2. Run: `target/debug/neil keyprobe > keyprobe-<env>.tsv` (macOS Option rows:
   `target/debug/neil keyprobe --macos-option-as-alt > keyprobe-macos-optalt.tsv`). Click the
   window so it has the focus. The first line of the file names the OS, desktop, session and
   backend.
3. Press, in this order, one at a time (the digits on the physical digit row; if a chord has
   no key on the layout, press nothing and note it): `Alt+` each of
   `B C D F G H J K L O P R S T V X` · `Alt+1` `2` `3` `4` `5` · `Alt+Enter` · `Ctrl+=` ·
   `Ctrl+-` · `Ctrl+0` · `Ctrl+Shift+T` `Space` `L` `N` `C` `V` `P` `A` · `Ctrl+Enter` ·
   `Ctrl+K` `P` `Z` `T` `N` `,` · `Shift+Down` `Up` `Right` · `[` `]` `,` `.` `/` `?` ·
   `Super+L` (the Windows key; on macOS press `Cmd` in place of `Ctrl` for the `Ctrl` chords,
   in a second pass) · then the extra presses of your row below. Press `Esc` twice.
4. Paste the logical, physical and mods columns of the `Pressed` rows (not the modifier
   keys) into a new table under the environment line: OS and version, layout, window system,
   date.
5. Check each against §12. A row that gives a different chord, or none, is corrected in the
   one stage chord table in the registry, not in `chord_from_event`; add the row to
   `crates/neil-ui/tests/chords.rs` as the Linux rows are.

Extra presses per environment. "Expected" is a guess to compare with, not a result.

| Environment | Extra presses | Look for |
|-------------|---------------|----------|
| macOS, US | `Option+` each K8 letter, `Option+1`…`5`, `Option+[`, `Option+]` | Expected: logical is the Option character (`å ∫ ç ∂ …`), physical is the letter; K1 (2) reads the physical key. `Option+E I N U` are dead keys. |
| macOS, German | `Option+5`, `Option+6` (`[` `]`), `Option+L` (`@`), `Option+Q` | K1 (1): `[` `]` are keys of the object (§13.1). |
| macOS with `--macos-option-as-alt` | the K8 letters, `Option+1`…`5` | Expected: logical is the plain letter, mods `alt`, as on Linux. |
| Windows, US | `Alt+Space` (check nothing opens) | `Alt` letters delivered. A lone `Alt` press may move focus to the system menu. |
| Windows, German with AltGr | `AltGr+Q` (`@`), `AltGr+8` (`[`), `AltGr+9` (`]`), `AltGr+7` (`{`) | Expected: AltGr is `ctrl` plus right `alt`, which K4 reads as typed (`windows_alt_gr` in `chord_from_event`). Record the mods column exactly. |
| Windows, AZERTY | the digit keys with `Alt`, `Ctrl+Shift+0` | `alt+1`…`5` from the physical key. |
| Linux GNOME (Wayland) | the whole list, `Super+L`, `Alt+Tab`, `Alt+F1` | `backend=wayland`, `XDG_CURRENT_DESKTOP=GNOME`. `Super+L` locks the screen and is not expected to arrive; the `Alt` letters must. |
| Linux sway with `Mod1` | the whole list, once with `Mod4` and once with `Mod1` as `$mod` | With `Mod1` sway takes most `Alt` chords: record which arrive. `keys.go_modifier = super` is for this case. |


## Stage

The Stage is the window layout of Neil, and the only one. The classic layout (a list of
views with a rail, an inspector and a footer) was removed in PLAN phase 17.

`global.layout = "stage"` is the default and needs no line in `neil.toml`. `NEIL_LAYOUT=stage`
does the same for one run. `classic`, in the file or in the variable, opens the Stage and
shows one notice that the classic layout is gone.

### The parts

- **Line.** The one bar at the top, 32 px high. It counts what waits for you, the oldest
  item, and the fleet: how many sessions are moving, in review or quiet. A notice sits at
  its right end and names the last act.
- **Stage.** Everything under the Line. It shows one thing at a time.
- **Triage.** The default. The oldest item that waits for you is on the stage, in one
  pane. Answer it there, or go to the next one with `Down`.
- **Focus.** One to three panes, each for one object: a session, a pull request, a run, a
  config change. Focus is what you see after you open something from a list.
- **Lens.** A full list: queue, sessions, pull requests, workflows, feed, ledger, diary and
  settings. Artifacts and notices are lenses too. `Enter` on a row opens it on the stage.
  `Esc` goes back.
- **Strip.** The status row under the head of each session pane in Focus. It names the
  session's state and the keys that act on it right now.
- **Menu.** `,` opens the menu. It has every action, grouped, with its key. A find field
  at its top filters the list. `.` lists the keys of the object in front of you.

### Words you will see

- **Waits** means the item needs you: a question, a permission, a stuck session, a review.
- **Handled** means you acted on it. Neil keeps the last 20 acts. The text of a question
  or an answer is never kept there.
- **Opened** means you opened a session on claude.ai. Neil does not know if you answered
  there, so the item is set aside, not answered.
- **Clear** means nothing waits and Neil could check every source. **Filtered** means a
  filter hides what waits. **Stale** means the sources could not be checked, so what you
  see may be old.

### Keys that answer

- A key that types text never answers by itself. An answer key (`y`, `n`, `1` to `9`)
  works only as the first key after a key that types nothing.
- A stray letter locks the pane: nothing is sent, and the card says "Keys are off". `Esc`
  turns them on again.
- `Enter` sends only what is drawn as selected.
- Things that leave Neil or cannot be undone have a confirm. `Ctrl+Enter` accepts it.
  Any other key closes the confirm and does nothing else.
- `Ctrl+Z` takes back your last act where Neil can.

### First run

The first time you start the Stage, a card lists the keys that moved from the classic
layout. It is the notice of the switch. `Esc` closes it. It does not come back.

### Keys with no object in focus

The table is generated from the key registry. Keys of an object (a session, a pull request)
are shown by `.` on that object.

<!-- stage-keymap:begin -->
| Key | Action |
|---|---|
| `,` | the menu |
| `Ctrl+P` | the menu |
| `Ctrl+Shift+Space` | the menu |
| `Alt+G` | queue |
| `Alt+S` | sessions |
| `Alt+R` | pull requests |
| `Alt+O` | workflows |
| `Alt+F` | feed |
| `Alt+L` | ledger |
| `Alt+D` | diary |
| `Ctrl+,` | settings |
| `Alt+V` | split right |
| `Alt+C` | close pane |
| `Alt+B` | facts column |
| `Tab` | next pane |
| `Shift+Tab` | previous pane |
| `Down` | next |
| `PgUp` | page up |
| `PgDn` | page down |
| `/` | find inside the pane |
| `.` | all actions |
| `?` | help |
| `F1` | help |
| `Esc` | back |
| `Ctrl+Z` | take back my last act |
| `Ctrl+K` | new session… |
| `Shift+P` | profile… |
| `Ctrl+Shift+P` | filters off |
| `Ctrl+T` | theme |
| `Ctrl+=` | zoom in |
| `Ctrl+-` | zoom out |
| `Ctrl+0` | zoom 100% |
| `Ctrl+Shift+L` | look |
| `Ctrl+Shift+N` | not now |
| `Ctrl+Shift+C` | copy |
| `Ctrl+Shift+V` | paste |
<!-- stage-keymap:end -->

Regenerate the table after a key changes: `UPDATE_DOCS=1 cargo test -p neil-ui --test docs_ux`.

## Keys per view

These tables come from the live action registry (`crates/neil-ui/src/registry.rs`) and are checked by
`crates/neil-ui/tests/docs_ux.rs`: a chord listed here must be a built-in view-scoped binding,
and every such binding must be listed. Global keys (view switching, `Ctrl+P`, `?`, `g`, …) are in
the table above and in the help overlay (`?` shows the current view's keys first). Rebind with
`[[bind]] view = "…"`.

### Sessions

The fleet. Session keys (`a`, `y`, `x`, …) work only here. Rail on the left, terminal or decision card in the center, session inspector on the right.

| Key | Action |
|---|---|
| `a` | archive / unarchive (marked: all) |
| `b` | browser UI test of a URL (Narro) |
| `c` | fold / unfold group |
| `ctrl+n` | new group from selection (marked: all) |
| `shift+g` | move to group… (marked: all) |
| `f2` | rename the group of the session |
| `alt+up` `alt+k` | move session / group up one place |
| `alt+down` `alt+j` | move session / group down one place |
| `ctrl+/` | Claude slash commands |
| `ctrl+f` | search history |
| `ctrl+g` | search: older match |
| `ctrl+shift+a` | archived drawer |
| `ctrl+shift+g` | search: newer match |
| `ctrl+shift+m` | send /compact |
| `ctrl+shift+p` | fleet: this profile only |
| `ctrl+shift+t` | leave the terminal (typing in it) |
| `alt+t` | open a plain shell for the session |
| `alt+w` | close the selected shell tab |
| `alt+h` | show the session's shell command history |
| `ctrl+shift+y` | copy the matched line of a search |
| `ctrl+y` | copy the visible page |
| `ctrl+z` | undo archive (while its toast shows) |
| `e` | edit note |
| `end` | back to live |
| `f` | ended: follow-up in the same repo |
| `i` | type a line to send |
| `m` | mute / unmute (marked: all) |
| `n` | answer no |
| `p` | pin / unpin (marked: all) |
| `pagedown` | scroll forward |
| `pageup` | scroll back |
| `s` | order by name / by urgency |
| `shift+a` | after an answer, go to the next |
| `shift+b` | screenshot of a URL (Narro) |
| `shift+d` | attach to cloud session (claude --cloud) |
| `shift+r` | cloud asks to run locally: open a local terminal with it (Enter too) |
| `shift+x` | skip the cloud session's local request |
| `ctrl+enter` | local terminal: preview its output as the result |
| `shift+i` | inbox: all that needs you |
| `shift+j` | mark and extend down |
| `shift+k` | mark and extend up |
| `shift+l` | add a learning (rule: … for a rule) |
| `shift+m` | memory: CLAUDE.md and Claude's memory files of this repo |
| `shift+n` | notification trace |
| `shift+o` | open session on claude.ai |
| `shift+p` | switch profile for new sessions |
| `shift+s` | session info panel |
| `shift+t` | assign a topic (area / topic) |
| `shift+z` | snooze for… (45m, 2h, 3d) |
| `t` | type straight into the terminal |
| `u` | unread only |
| `w` | why is it in this state? |
| `x` | terminate (asks first) |
| `y` | answer yes (guarded) |
| `z` | snooze 1 h / wake (marked: all) |

**User groups.** Groups you make sit at the top of the rail, in your order; the configured groups (repo, …) follow with the sessions that are in no group. A session is in at most one group; an empty group stays as a drop target. `ctrl+n` makes a group from the marked sessions (or the selected one) and asks for its title; `shift+g` opens "Move to group…" (every group, "New group…", "No group"); `f2` renames and the palette entry "Delete group…" removes the group of the selected session (its sessions stay). `alt+up` / `alt+down` (or `alt+k` / `alt+j`) move the session one place inside its group, or the whole group while it is folded; a session in a configured group first needs a group. Fold state is stored. Header: a small bar of needs-you (red) / working (green) / done (grey) counts, the same text on hover. Drag with the pointer: press a row, move over a header (into the group, at the end) or a row (before it; reorders), release; a configured header or row takes it out of its group; dragging a group header onto another moves the group; `Esc` or leaving the rail cancels. A click without a move still selects. Rows with LLM usage in the last 24 h (counted from local transcripts, not auth tokens) show a small sparkline when the rail is wide enough; a group header shows the sum with a compact label ("12.3k tok"); hover gives "Tokens, last 24 h". All of it goes through the orchestrator (`GroupEdit`), never inline in render. See [design/sidebar.md](design/sidebar.md).

**Cloud sessions found by Neil.** (Rows listed by the `cloud_api` source carry the `cloud` badge, not `discovered`: `discovered` only means "guessed from GitHub". A `cloud_waiting` row is red, counts in "need you" and is a stop for `g`. In the centre pane `Shift+D` runs `claude --cloud <id>` in a Neil terminal — the primary action when the session waits for you — next to `Shift+O` "open on claude.ai". The timeline shows what changed, e.g. "busy → waiting for you".) A cloud session you started on your phone or the web appears as a row with a quiet `discovered` mark (next to the `local` / `cloud` badge). Its light follows push activity, not the turn: `cloud_active` (green, last commit under 15 min), `cloud_quiet` (grey, under 24 h; not counted as review), `cloud_stale` (grey, dimmed), `cloud_pr` (PR open) and `cloud_done` (branch gone). Sessions on the same branch are drawn as children of the oldest one. Hover the indent line: "same branch (inferred)". It is a guess from the branch, not a real parent link. Every child row keeps its own light. See [CLOUD_FOLLOW.md](CLOUD_FOLLOW.md).

**A cloud session asks you to run something locally.** When a `cloud_waiting` row is opened, Neil reads the last page of its transcript once (off the UI thread; never polled again until the session's state changes). If the last answer holds a ` ```neil-run ` block, or a shell block with words such as "on your machine", the inspector shows the card **Asks you to run locally**: the question, the command, and whether it was asked for explicitly or is a guess. The guess is a hint; you decide.

| Key | What happens |
|---|---|
| **Enter** or **Shift+R** | A **local terminal** opens in the centre pane: your own `$SHELL`, in the session's checkout (checked against the profile's folders; else the profile's folder). The command is pasted into the prompt line and **not started**: you read it and press Enter. Keys go to the terminal; `Ctrl+Shift+T` leaves it, `t` goes back in. |
| **Shift+O** | Open the session on claude.ai instead. |
| **Shift+X** | Skip: the card goes away, the session keeps waiting. |
| **Ctrl+Enter** | In the local terminal: **preview the result**, the output since you pressed Enter, without control sequences, secrets masked, cut to 8 KB (first and last lines kept). The preview shows the exact text that would leave the machine. `Enter` copies it and opens the session on claude.ai; `Esc` closes the preview and sends nothing. |

Neil never runs a command a cloud session asks for: only your Enter in the terminal does. Neil reads no token; the shell gets only Neil's environment allowlist. One local terminal is open at a time; close it from its tab (`close`) or the palette. A command only a person can type (a login, a password, a one-time code) is marked on the card. See [CLOUD_FOLLOW.md](CLOUD_FOLLOW.md).

**Usage pill.** The top bar shows the active profile's plan limits, `5h 62% · 14:20  7d 31% · Thu`: quiet below 75 %, amber from 75 %, red from 90 % or when a limit was hit, grey when older than 15 minutes. Without data it reads `usage: unknown`. Click it (or `Ctrl+4`) to open the Ledger. On a narrow window a quiet pill is dropped before the profile chip; an amber or red one always stays.

**Status layer (opt-in, `status_ref = true`).** With the hook installed in the cloud environment, a busy / idle / done light (`cloud_busy` green, `cloud_idle` blue, `cloud_done` grey) replaces the commit-time one (never `cloud_pr`). Three more things appear:

- **True children.** A session the root's status names as a child hangs under it for real. Those rows carry no "inferred" hint. A same-branch session with no status ref stays an inferred child (hover: "same branch (inferred)"). A child known only by its status ref becomes a `discovered` row.
- **Subagent leaf rows.** Each subagent of a session is one row under it, its type as the label (`Explore`, `Plan`), one level deeper than the children. Running: green light and "running". Done: grey light, the whole row dimmed. A leaf is not a session: the cursor skips it, no key acts on it, and its screen-reader name is "Subagent Explore, running".
- **Branch row.** The inspector's session card has a `Branch` row (short key, so the value is never cut) once the branch is known.

In the Feed inspector the subscription of an event is labelled `SUB`.

Shots: `141-cloud-tree` (root with its true child, the inferred child and two leaves, one running and one done), `142-cloud-child-inspector` (true child, Branch row), `143-cloud-inferred-inspector`. Run `ONLY=cloud scripts/ui-shots.sh` (also regenerates `02-fleet` and `33-subtree-folded`).

### PRs

Pull requests in five groups: needs me, waiting, mine (not from Neil), review requested. Rows come from Neil's sessions (the tracker) and from the external poller (`gh`, your own and review-requested PRs). The first row of the list is a group header; the center says so until you press `j`.

| Key | Action |
|---|---|
| `s` | start a session for this pull request |
| `f` | fix the failing check of my pull request: new session |
| `a` | address the review of my pull request: new session |
| `shift+f` | other people's PRs: configured repos only / all |
| `m` | watched PRs: all / mine / others' |
| `shift+a` | approve this watched pull request (you confirm first) |
| `ctrl+shift+a` | approve every ready watched PR that is not mine (you confirm the list first) |
| `space` | mark or unmark this watched PR for approve selected (not my own) |
| `alt+a` | approve the marked watched PRs (you confirm the list first) |
| `shift+m` | enable auto-merge on my watched pull request (you confirm first) |

**Watched PRs.** A `pr_watch` source adds a "WATCHED (label)" group with the open PRs of its repositories, yours (`mine`) and others'. Each row shows `✓` when it is ready or `○` with the reasons it is not (for example `behind base, 1 required check(s) pending`); the detail pane lists the reasons, the head commit and what the repository's policy allows. `m` cycles all / mine / others for these rows. Approving is always deliberate: `shift+a` asks "Approve owner/repo#n “title” at <sha>?" and `ctrl+shift+a` lists the count and titles of every ready PR that is not yours; only `y` / `Enter` writes, `n` / `Esc` writes nothing. To approve some but not all, mark rows with `space` (`[x]` before the row; your own PRs cannot be marked) and press `alt+a`: the confirm lists the count and titles of the marked PRs it will approve, and under "Skipped" the marked ones it will not, with the reason (not ready, policy off, no longer listed). After `y` the marks are cleared and the result toast names each PR approved or skipped; `n` keeps the marks. Your own PR is never approved (`shift+a` says so; `shift+m` offers auto-merge, with its own confirm). A repository whose policy does not allow the action says "policy: approve is off" instead. Each write is pinned to the head commit you saw and is skipped if the head moved or the PR is no longer ready. Nothing approves from a schedule.

**`f` and `a` (PR to session).** Only on a PR of your own (a Neil PR, or one you authored) in a configured repository; on a PR waiting for your review they say so and do nothing. Neil reads GitHub with your `gh` login (read-only; it never sees a token): `f` takes the failing checks and the end of the log of the first failed run, `a` takes the unresolved review threads (file, line, author, first words). The text is redacted, cleaned of terminal escapes and cut to the 2000 characters of a task; the full source is named as a `gh` command in it. It then opens the normal new-session wizard on that repository with the text in the task step: you read it, edit it, and pick local or cloud on the wizard's steps. Nothing starts until you press Enter there. The text tells the session to work on that PR's branch only, to push only if the branch is yours, never to push elsewhere and never to comment on GitHub; text from GitHub is marked as data. Neil itself writes nothing to GitHub. If the PR is closed, has no failing check or no open thread, or `gh` is signed out, a toast says so and nothing opens.

### Feed

Events your subscriptions recorded, newest day first, unread marked with a dot. `Enter` opens the source on GitHub, `s` starts a session about the event.

| Key | Action |
|---|---|
| `a` | add a subscription (Settings) |
| `m` | pause / resume the subscription |
| `s` | start a session about this |
| `shift+space` | mark all read |
| `space` | mark read (this and older) |

### Ledger

What the sessions cost: by day, session, model, repository, or the learnings (`v` cycles the mode). Cost is an API-equivalent estimate (`~`). Cloud sessions have no transcript here: their cost shows as "no cost data", never a guess.

| Key | Action |
|---|---|
| `$` | show or hide the USD estimate |
| `,` | previous period |
| `.` | next period |
| `ctrl+y` | copy the learning |
| `e` | edit the learning |
| `n` | reject the learning |
| `shift+,` | shorter period |
| `shift+.` | longer period (day, week, month, all) |
| `shift+a` | apply the learning to a profile prompt |
| `shift+l` | add a learning |
| `y` | accept the learning |

### Diary

Sessions by week and day (or by area / topic), with the summary and note of each: a bold title, a muted line (topic · repo · duration · PR state · cost), the summary as an italic quote with an accent bar, the note muted, child sessions indented. A topic or summary the summariser only proposed carries "(guessed)" until you accept it (`y`) or reject it (`n`). `j` to a day, `l` into the day, then act on a session. Input (topic, learning, note) opens a prompt at the bottom of the center pane.

| Key | Action |
|---|---|
| `e` | edit the note |
| `n` | reject a proposed topic or summary |
| `shift+l` | add a learning (rule: … for a rule) |
| `shift+m` | memory files of the repo |
| `shift+s` | summarise session now (needs `profiles.<p>.summarise`) |
| `shift+t` | assign a topic (area / topic) |
| `y` | accept a proposed topic or summary |

### Settings

The config file, section by section. `Enter` goes in (sections → entries → fields), `Enter` edits a field, `Esc` drops an edit, `Ctrl+S` writes the file, `Ctrl+Z` undoes the last save. Only the user file is written; `./neil.toml` is shown but never changed.

| Key | Action |
|---|---|
| `Space` | toggle / cycle / tick |
| `*` | make the entry the default |
| `a` | add an entry |
| `c` | configure with Claude |
| `ctrl+e` | open the config file |
| `ctrl+s` | save the draft |
| `ctrl+z` | undo the last save |
| `d` | delete the entry (asks) |
| `m` | pause / resume the subscription |
| `shift+d` | show the draft as a diff |
| `shift+r` | rename the entry (references follow) |
| `t` | send a test notification (Notifications) or check cloud sync (Profiles) |
| `x` | reset the field (removes the key) |

### States and width

- **Empty.** A view without rows says why in one sentence and one key. PRs: "No open pull
  requests. Sessions that open a PR appear here." Feed: "No subscriptions. `a` adds one.",
  "Nothing unread. `v` changes the list." or "No events yet." Ledger: "No usage recorded yet" (or
  none in the period), "No learnings yet. Press shift+l to add one." Diary: "No sessions yet."
  or "No topics. Select a session and press shift+t."
- **Header selected.** PRs and Feed open on a group header; the center asks for `j`.
- **Loading and errors.** Data loads off the UI thread; a failure shows as one warning line at the
  top of the list with the key that helps (`r` refresh).
- **Width.** At 1100 px and below the inspector goes away; the list and center stay. At 760 px the
  rail narrows. Tab labels shorten as described above. Zoom (`Ctrl+=`, `Ctrl+-`) follows the same
  rules in logical pixels.
- **Demo.** `neil demo` seeds every view (ledger usage of local sessions and cloud sessions
  without cost data, external PRs incl. review requests, feed events and subscription state,
  diary topics, summaries and learnings, a cloud session with nested child sessions, memory files).
  It starts no background task and uses a config file in its own temp dir for Settings.

## 5. Interaction model

- **Modes**: `NORMAL` (keys are actions) · `INPUT` / `WIZARD` (keys are text; only `Enter`/`Esc`
  act; `WIZARD` is the new-session dialog: a modal over a dimmed backdrop, all keys are its own, so focus is
  trapped until `Esc` or the start) · `HELP` overlay. The footer badge always names the mode.
- **Keys** are read at window level (`use_window_event`), not from DOM focus — see log, it. 1.
- **Selection**: `j`/`k`/arrows, click, `g` (cycles needs-you queue). Selection auto-repairs when
  a session disappears (filter, archive).
- **Answers** go reducer → `Cmd::Answer{guard}` → orchestrator; the guard is issued at keypress
  and re-validated by the orchestrator. The GUI never writes to a PTY itself.
- **Decision card**: for a needs-you session the question and options are lifted out of the
  terminal text (`neil_ui::decision`, display only) and shown above it with `y` / `n` / `Enter` /
  `i` buttons. Buttons dispatch the same actions as the keys; nothing is offered when the
  terminal is not hosted by this window.
- **Feedback**: floating toast above the footer, typed — ok (green, 2.5 s: "Sent yes to … ✓"),
  warn (yellow, 4 s: nothing happened by design, e.g. "Terminal not attached here — nothing was
  sent"), error (red, 8 s: "Not sent — <redacted reason>"). Every command reports back.
- **Honest terminal states**: `Queued` / `Starting` / `Connecting` (only when this window hosts
  the PTY and no frame arrived yet) / `Terminal not attached` / `Session ended|failed`, each
  with the last timeline event.
- **Pointer**: top-bar count pills jump (red = next needs-you, others cycle that light), chips
  toggle filters, wizard choices and decision buttons click. Hover on all of them.
- **Filter**: `/` is a fuzzy, ranked search over title, repo, state, branch, `#PR`, group and the last output line (placeholder in the field); the best hit is selected as you type. `Enter` keeps it, `Esc` clears it;
  an active filter is a chip. `g` drops the filter if it hides something that needs you.
- **New-session dialog** (`wizard::form_view`, `gui::widgets::NewSession`): the wizard's steps as fields shown at once; the first matching choice is highlighted, `↑`/`↓`/`Tab` move, `Enter` takes it and goes on (the prompt: starts). `Ctrl+Enter` takes every open field's default and starts. The directory field is optional (empty = the repository's checkout; hidden for cloud sessions): recents when empty, `wizard::browse` folders while typing a path, `→` opens the highlighted one, a path that is no folder is refused inline. The prompt takes line breaks with `Shift+Enter`. Every field is the shared editor (`lineedit::LineEdit`, routed by `textfield::edit_key` before the keymap, drawn by `gui::widgets::TextField`): see *Text fields* below. Same validation as before (`wizard::check`, `WizardRun::submit`, the spawn path). The spawn request has no model or permission-mode field, so the dialog has none either. There is no new-session flow in the web page (`web.rs` is read-only).
- **Terminal size**: the PTY grid follows the pane (`view::term_grid` → `Orchestrator::resize`).
- **Bindings**: `[[bind]]` actions also accept `toggle_help`, `filter`, `clear_filter`,
  `palette`, `archive`, `terminate`, `toggle_pin`, `toggle_mute`, `snooze`, `edit_note`,
  `open_pr`, `toggle_collapse`, `toggle_stable_order`, `explain`, `answer_option:1`…`9`,
  `switch_profile:<name>`, `profile_picker`, `toggle_profile_filter`, `open_claude`,
  `open_claude_home`.
- **Numbered prompts**: each option of the card carries its number key and is clickable. A
  number is only offered (and only accepted by the orchestrator) for an *anchored* menu:
  options numbered exactly `1..k` (k ≤ 9), one `❯` row, and below it nothing but box borders, lines from an exact allow-list of
  hint footers and the `N% context …` line (≤ 3 rows). A hidden cursor is tolerated only for
  such a menu and only at or below the question; an option label continues on a second row
  only with the engine's wrap flag on an exactly full row, or inside one closed box. The
  digit is sent alone, without Enter. For such a card `y` / `n` buttons are not shown.
- **Pending prompts** (rule in `neil_vt::decision`, one parser for probe, card and event):
  any answer — `y` / `n` / `Enter` too — is only typed into a prompt that is *pending*: a
  y/n line ending in its marker, a menu with one cursor row and a question, or a
  `Do you want to …?` line; not quoted text (diff, log, shell line); nothing below it but
  blank lines, box borders, known key hints (`Esc to cancel · Tab to amend`) and the
  `N% context` status line; terminal cursor at or just below it. An old prompt above later
  output is not a decision: no `vt.decision`, `answer()` returns `NoDecision`.
- **Palette** (`Ctrl+P`): commands for the selected session, fleet and view commands, then all
  sessions (also ones hidden by the filter). The list is a snapshot taken when it opens;
  Enter / click run the row that is on screen, through the reducer like its key. Answers are
  never in the palette — a prompt is answered on its card, where the question is visible.
- **Confirm**: `a` (archive, ended sessions) and `x` (terminate, running sessions hosted here)
  open a modal question; only `y` / `Enter` and `n` / `Esc` do anything while it is open.
- **Overlay**: `p` pin, `m` mute, `z` snooze 1 h / wake (palette: 4 h, 24 h), `e` note. Kinds
  missing from `overlay.allow` are refused in words and absent from the palette and chips.
  Rail: `PIN` chip; muted / snoozed rows are dimmed; `muted · snoozed · note` on line two.
- **Fleet**: `c` or a click on a group header folds it (count, light and "N need you" stay);
  jumps unfold. `s` orders by name so rows never move; in urgency order a row that moved
  because its light changed is tinted and tagged "moved" for 3 s. A rail taller than the
  window is paged around the selection with `↑ n more` / `↓ n more` markers (no scroll API).
- **Key hygiene**: auto-repeat only repeats movement; behind the help overlay only `?` / `Esc`
  work; when the app itself moves the selection (the session left the board) answers are
  held for 0.8 s.
- **Tree**: `←` / `h` folds a session's children into it (the row then shows the worst light
  below, `+N`, and "N below" when one needs you); on a child it goes to the parent; on a root
  it folds the group. `→` / `l` unfolds the group, then the session, then goes to the first
  child. While a group is folded its header is the cursor (highlighted); `j` / `k` leave it
  without unfolding. A click on a group header or on the chevron of a parent row (an 18 px
  wide target, the full row height) does the same. Jumps unfold what hides their target.
- **Marks**: `Space` marks the row and walks down; `a` then archives all marked sessions that
  have ended after one question (running ones are skipped and counted in the question; the
  list is fixed when the question opens). `Esc` clears the marks.
- **Archived drawer**: `Ctrl+Shift+A` lists archived sessions in their own "Archived" group at
  the end of the rail (never mixed into the fleet, never "needs you"). `a` on one brings it
  back without a question (`Orchestrator::unarchive_by`, same gate as archive).
- **Snooze for…**: `Shift+Z` asks for a duration (`45m`, `2h`, `1h30m`, `3d`; presets as
  chips, 1 minute to 30 days; the orchestrator checks the bound again).
- **Scrolling** (no scroll containers in blitz): the wheel over the rail moves its window
  without touching the selection (any selection change returns to the selection's page);
  over the terminal it scrolls history, as do `PgUp` / `PgDn`. A header tag says how far
  back the view is; `End`, `Esc` or a click on the tag return to live. Prompts, guards and
  the decision card always read the live screen, never history.
- **Zoom** (`Ctrl+=` / `Ctrl+-` / `Ctrl+0`, also Super): blitz's shell zooms the document by
  itself on these physical keys (±0.1, unbounded, no API to read it), so `zoom.rs` replays the
  same step in whole percent in `UiState::zoom` and the window handler dispatches
  `ZoomIn/Out/Reset` from the physical key (never from the palette: it could not move the
  renderer). **One scale**: every px decision is taken in logical units at 100 % — the window
  size divided by the zoom (`zoom::logical`), pointer x likewise (`zoom::unzoom`) — and the
  constants stay the CSS ones: `view::fit`, `term_grid`, rail paging, inspector paging,
  footer fitting, wheel routing. Range 80–200 % is advisory (a toast says when outside it).
- **Footer** (`hints::fit_hints`): hints are fitted to the width with the `ellipsize` width
  estimate (calibrated on rendered shots: within ~5 % above): labels drop one at a time from
  the lowest-priority hint upward (the last hint's label goes last), only then whole hints
  from the back; the mode badge and the last hint (`?` / `Esc`) always stay. At 1100 px 9 of
  11 labels remain, at 1440 all, at 760 two plus `?`. Test over widths 480–1600, every mode.
- **Inspector paging**: the wheel over the inspector and `[` / `]` page it by whole blocks
  (session card, each trace line, each PR card, each timeline row; `view::inspector_blocks`
  estimates heights) with "↑ n more / ↓ n more" markers; the position is clamped against the
  real content and written back; a selection change returns to the top.
- **Search in history**: `Ctrl+F` opens a text prompt (every plain key is text, so `n` / `y`
  can not answer anything); matches come from `Orchestrator::vt_search`, the view jumps to the
  first, `Ctrl+G` / `Ctrl+Shift+G` go to the older / newer match (also after `Enter`, which
  keeps the place), the header says `match 2/7`; `Esc` clears. Answers stay held while history
  is shown. The matched row (the view's top row by contract) is tinted (`.vt-match`).
  `Ctrl+Y` copies the visible page as plain text (`Orchestrator::vt_text_at`) through
  `wl-copy` / `xclip` / `xsel` / `pbcopy` (argv only, text on stdin, never logged) and toasts
  "Copied N lines". Pointer selection of terminal text is not possible in blitz (no
  selection API in the DOM it paints), so it is not faked.
- **Policy on PR cards**: a quiet line of tags per card for the review-flow actions only
  (`GhAction::FLOW`): `comment ✓` when the repo's policy allows it, `auto-merge — <fixed
  reason>` (dashed) when not. Display only (`view::policy_tags` over
  `Orchestrator::policy_verdicts`); the write path decides again.
- **Contrast** (`contrast.rs`, test `both_themes_meet_contrast_thresholds`): the `--cv-*`
  values are parsed out of `neil.css` for both themes; text on every surface ≥ 7 (fg),
  4.5 (fg-dim, fg-faint on the main surfaces, accent, red / warn text on their tints,
  ANSI colours), lights ≥ 3.
- **Updates drawer** ([design](design/updates-panel.md)): `Shift+U` or the `updates N`
  chip opens a drawer on the right edge with the newest workflow results and subscription
  events (at most 100), unread ones bold. `j`/`k` move, `Enter` goes to the session a run
  started (or to the Feed), `f` filters all / workflows / subscriptions / unread, `r` marks
  all read, `Esc` closes. Read marks stay in the local database (`ui_kv`), shared with the
  Feed. A new failed run or failed subscription also shows a toast. A run that started the
  selected session shows its result in the inspector under "Workflow results". Text is
  redacted and shown as plain text.
- **Cloud routines in the drawer** ([design](design/cloud-routines.md)): runs of the claude
  login's scheduled tasks are entries too (`routine · <profile>`); a failed run is unread and
  toasts once. `f` → `routines` lists one row per routine: last run verdict and age, run count,
  trigger id. `Enter` opens the last run (its Neil row, else its claude.ai page), `o` opens
  the routine on claude.ai. Schedule, next run and on/off are not shown: the CLI gives them
  only with a token Neil does not read; they are one `o` away. The line under the title says
  `routines · updated 4m ago`, `stale (…)` after 15 min, or why routines are not available.
- **Artifacts drawer** ([design](design/artifacts.md)): `Shift+W` or the palette entry
  "Artifacts" opens a drawer on the right edge with the claude.ai artifacts that the active
  profile's sessions published or linked, newest first: title (or id), `published` / `linked`,
  local / cloud, the session, age. `j`/`k` move, `Enter` opens the page in the profile's
  browser (only the rebuilt `https://claude.ai/…artifact/<id>` URL), `Space` shows a quick look
  of a published local `.md` / `.markdown` / `.txt` source (regular file, at most 256 KB, read
  off the UI thread, redacted plain text; else `Space` opens the browser too), `g` goes to the
  session, `f` filters all / published / linked, `Esc` or `Shift+W` closes. The footer says
  that artifacts made elsewhere (claude.ai chat, other machines, shared with you) are not
  listed, and "as of" the last scan. Neil never runs artifact HTML or JS. The inspector shows
  up to 3 artifacts of the selected session in an "Artifacts" block after the pull request
  (a click opens one); no block when it has none.
- **Notification trace**: `Shift+N` or the `notices` chip (counts what was sent since you
  last looked). Rows say session, rule and channel — never terminal text.
- **Performance overlay**: `Ctrl+Shift+D` toggles one line with frame time, RSS, wakeups per second and the slowest tick (`global.perf_overlay` starts it on; screenshot 157). Off, it reads one atomic per frame and wakeup.
- **Theme**: `Ctrl+T` switches light / dark (`.app.theme-light` overrides the tokens).
- **Titles** are cut with an ellipsis in the view-model (`view::ellipsize`, width from the
  row's badges): blitz clips overflowing text but paints no ellipsis.
- **Accessible names**: fleet rows, groups, palette and notice rows carry `role` +
  `aria-label` built from the view-model (`view::row_a11y`).
- **Decision card** only offers `y` / `n` / `Enter` / numbers for a prompt the orchestrator
  would accept (pending = last content on screen); otherwise it says the terminal moved on
  and offers "reply…" only.
- **Inbox** (`Shift+I`): everything that needs you, longest waiting first (wait = time since
  the newest `vt.decision`), each row with repo, wait and the redacted question. Only the
  highlighted row — always the selected session — is expanded into the decision card with
  keys; other rows are plain text. `j` / `k` / click move. After an answer the selection
  goes on to the next waiting session ("answer and go to next"); `Shift+A` turns the same
  auto-advance on outside the inbox. Safety: the guard is issued for the selected session at
  the keypress, every app-driven move restarts the full 0.8 s hold (`UiState::mark_jumped` /
  `model::hold_step`), opening or moving returns the terminal to live, and only answer keys,
  movement and close resolve in this mode.
- **Needs-me queue** (wave 4, idea 8): under the session prompts the inbox has an **also
  waiting for you** section with everything else that waits for you, oldest first, at most 12,
  counted in the header: a cloud session that **asks you to run something locally** (its
  card, with the command as text, is under the highlighted row), a **review requested** of
  you (PRs view, drafts left out), a Neil PR whose **checks failed**, and an **unread Feed
  item** (Slack thread, mention, plugin event; not subscription errors; last 3 days; a PR
  already listed is not listed twice). `Shift+I` opens the queue also when no session
  asks a question. A click on a PR row opens it on GitHub, a click on a Feed row opens the
  Feed. Nothing here is read on the UI thread: the rows come from data the PRs and Feed
  views already hold; the transcript of a waiting cloud row is read once when the inbox opens
  (6 rows at most, off the UI thread). A cloud command is never run by a click on the queue:
  "open a local terminal" puts it on a prompt line and you press Enter. Open: keys `j` / `k`
  walk the session prompts and the cloud rows only; PR and Feed rows are clicked.
- **Inbox depth** (it. 6): opening the inbox highlights row 1 — the longest-waiting session —
  and rows are numbered, so the header ("longest waiting first") and the highlight agree. That
  open is an app-driven move: full hold, terminal back to live. Under the question the
  highlighted row shows the last ≤ 4 non-blank lines of the live screen above the prompt
  (redacted, cut in the view-model; display only). `s` skips to the next item without
  answering (wraps), `z` snoozes the highlighted session 1 h through the gated overlay verb
  and moves on (never the marks), `Ctrl+Y` copies the redacted question. Skip / snooze restart
  the hold and do not auto-repeat. The wait is tinted from 5 min (warn) and 15 min (red).
  `neil --inbox` (and `neil demo --inbox`) starts with the inbox open: the hook for a
  notification click; it dispatches the ordinary `ToggleInbox` once the board is in.
- **Copy the matched line**: `Ctrl+Shift+Y` during a history search copies the matched row
  only (same helper path as `Ctrl+Y`).
- **Preferences** (`prefs.rs`): theme, fleet order and auto-advance survive a restart in
  `<data_dir>/ui-prefs.toml` (three enumerated lines, nothing else). Loading is strict and
  fail-safe (missing, odd, oversized or not a regular file → defaults); saving happens only
  when a value changes, off the UI tick, through a fresh temp file that never follows a
  symlink, then a rename. Zoom is *not* restored: blitz has no API to set it, and a model
  zoom the renderer does not share would break the one-scale rule. `neil demo` keeps its
  prefs in its own throwaway dir.
- **Help** (`help.rs`): sections Triage / Session / Sessions / View / Terminal / Profiles (anything else
  under "More"), generated from the live keymap, two columns paged to the logical window
  height (`]` / `[`, `PgDn` / `PgUp`, "page 1/3"). Typing searches keys and labels;
  `Backspace` edits; `Esc` clears the query first, then closes. Behind help only close and
  paging resolve — every other key is query text, never an action.
- **Wizard validation** (`wizard::check`): a line under the input says what is wrong (no
  repo matches, only spaces, too long); `Enter` then refuses in the same words and the text
  stays for editing. UI-side only — `WizardRun::submit` and the spawn path still decide.
- **Follow-up note**: `f` prefills the task with `Follow-up to #88 “<title>” (merged): `
  (session title, first PR number and stage; control characters stripped, then redacted,
  then clipped). It is ordinary input: what is shown is what is sent, through the same
  spawn path. `Enter` on the untouched note is refused as an empty task.
- **Ended session → next steps**: the pane of a done / failed session shows the PR state and
  buttons: `o` open PR, `f` follow-up in the same repo (the spawn wizard at the task step with
  the repo prefilled — same spawn path), `a` archive.
- **Bulk on marks**: with marks, `p` / `m` / `z` / `Shift+Z` / `a` act on the marked sessions
  (one gated orchestrator verb per session; toast "Pinned 3 · 1 refused"); chips, palette rows
  and prompts then say "(N marked)" — the label always names the target. `Shift+J` /
  `Shift+K` mark while moving.
- **Undo archive**: the toast "Archived N · Ctrl+Z to undo" (8 s, clickable) restores exactly
  the sessions that archive archived, only while it shows.
- **Unarchive a parent**: `a` on an archived session with archived children asks: `y` with
  its N children (`unarchive_subtree_by`), `t` this one only, `n` cancel.
- **PR links**: every PR card opens its PR (`OpenPrNum`, only a PR this session tracks, through
  `PrLink`).
- **Profiles** (`profiles.rs`; several Claude logins, `[profiles.*]`): everything below only
  exists with **more than one** profile — with one there is nothing to choose, so the bar,
  rows and palette look exactly as before. A quiet top-bar chip `profile: Work` names who
  *new* sessions run as; a click or `Shift+P` opens the picker (the palette narrowed to
  "Switch profile: …", the current one marked). A switch is a `Cmd::SwitchProfile` → the
  handle's `switch_profile` → `Orchestrator::set_active_profile` (in memory, validated
  there; the reducer refuses names not in config) and toasts "New sessions run as
  Personal — running sessions keep theirs". `Ctrl+Shift+P` (or the chip "this profile
  only", next to the other fleet filters) narrows the board to the active profile's
  sessions (`profiles::narrow`, before the board is built). Rows end their second line with
  the profile label (dropped first when the row is narrow); the inspector's session card
  has a `Profile` row — the label only, never a path or variable of the profile. The spawn
  wizard spawns as the profile active when it opened (follow-up: the ended session's own),
  offers only the repositories / environments it allows (`Profile::allows_repo` /
  `allows_env`) and says so in its step tag (`1/2 · as Personal`). `group.by = "profile"`
  groups the fleet by profile (headers show the label).
- **claude.ai jump points**: `Shift+O`, the inspector chip `claude.ai` and the palette entry
  "Open session on claude.ai" open the selected session's page once it printed
  `claude.ai/code/session_…` (`SessionView::cloud_session_id`, only a valid id is carried).
  Before that: warn toast "No claude.ai link yet — it appears once the session prints it",
  nothing opened. "Open claude.ai" (palette) opens the session list. Toast: "Opened claude.ai
  — your browser's signed-in account is used (profile Work)": the browser's login decides,
  the toast says which profile the page belongs to. Links are `ClaudeLink`s (private field,
  built only by `neil_core::claude_ai`); the opener takes a `BrowserLink` (`Pr` | `Claude`),
  re-checks the URL (`checked_url`: github pull URL or `is_claude_ai_url`) and refuses
  anything else, then hands it as one argv entry to a fixed program (no shell).
- **Top bar fitting** (`hints::fit_top_bar`): blitz clips an overflowing bar mid-word, so
  whole quiet chips go first — inactive "this profile only", "archived", "unread only", the
  session count, then the profile chip. Light pills, active filters and the bell stay.
- **Modifier hygiene**: a chord with Super / Cmd held resolves to nothing (except zoom); in
  text modes only that mode's own actions are accepted from a `[[bind]]`.
- **Refresh**: the board is re-read when the event bus fires or a command finishes; 1 Hz
  fallback for changes without events (PR trackers, ages).

### Setup and safe mode

Neil never needs a config to start. No config file means built-in defaults; the GUI shows a setup plan once (never again by itself), and `NEIL_NO_SETUP=1` turns that off. The same steps exist on the command line as `neil init` and `neil doctor`.

- **Plan** (`80-setup-plan`): five lines (Claude, where sessions run, repositories, notifications, pull requests), each with the detected value. `Enter` accepts all, `c` customizes, `r` re-checks, `Esc` skips.
- **Claude** (`81-setup-claude-missing`): found path and version, or the install command and a path field with an inline check.
- **Profiles** (`82-setup-profiles`): cloud or local, and the folders local sessions may use.
- **Summary** (`85-setup-summary`): the exact file text and its path, shown before anything is written. `Enter` writes (the old file is kept as `.bak`), `Esc` writes nothing.
- **Empty fleet** (`87-setup-empty`): "No sessions yet", primary action `n`, a dismissible setup checklist, and a "Setup" group in the palette.
- **Safe mode** (`88-safe-mode`): shown when the config is invalid. A banner and every problem with file, line, key and a plain explanation. Existing sessions stay viewable and answerable; spawning, workflows, bridges, web and plugins are off. Fix the file (`e` opens it); when it is valid again Neil leaves safe mode (a restart may be needed in the GUI).

### Integrations hub

Everything Neil talks to in one list, sorted worst first (spec: [design/integrations-onboarding.md](design/integrations-onboarding.md), guide: [INTEGRATIONS.md](INTEGRATIONS.md)). Open it with `Ctrl+,`, palette "Integrations" / "Connect: <name>", or the top-bar pill "Integrations · N need you" (only while N > 0, never with `NEIL_NO_SETUP=1`). Modal like setup; re-checks and tests run off the UI thread and never block keys.

### What can I do

Every capability in one list, grouped by category: title, one-line summary, status (a word plus a shape, never colour alone), where its settings come from (`user` / `project` / `system` / `default`) and one action. Open it with `Ctrl+Shift+H` (bindable as `open_capabilities`), palette "What can I do", the `?` help footer, or `w` on the last setup page ("See everything Neil can do"). `Enter` runs the row's action, `/` filters, `c` / `Shift+C` is "Configure with Claude" for the row / everything starts a local Claude session in the Neil config folder (title "Configure: <item>") with the generated prompt, after backing up `neil.toml` to `neil.toml.bak`. When the file differs from that backup a bar says "Config changed by Claude" (plus "Restart Neil to apply it" when needed) with **View diff** (secret values hidden), **Undo** (restores the exact old bytes, or removes a file Claude created) and **Keep**; the bar also shows in safe mode. The same prompt is printed by `neil config prompt --item <id>`. Spec: [design/discoverability.md](design/discoverability.md).


- **List** (`100-integrations-hub`): header "2 need you · 7 connected · 3 off"; each row: name, what was found (mono), the purpose (dim), the status tag. `j`/`k` move, `Enter` opens (on the first missing field), `t` tests the row, `T` tests every connected one, `r` re-checks, `Esc` closes.
- **Connected card** (`101-integration-connected`): Found, each fact with its source (`PATH`, `gh auth status`, `keychain`), and the test output.
- **Needs setup** (`102-integration-token`): numbered steps to get the token, `o` opens the page where the key is made, the scopes in words, a masked field (bullets and a length, never a character; `Ctrl+V` pastes; a value with spaces is refused while typing), required fields with their one-line help and where to find the value; optional fields under "More" (`m`). `Enter` stores the secret, saves the fields and runs the test.
- **Slack** is read-only: the row says `via Claude (<server>)` when Claude has a Slack connector (agent sessions can use it), else `disabled for now` and one line on how to add it in Claude. No fields, no token, nothing to press.
- **Error** (`103-integration-error`): each problem with why it matters and its one fix; `Enter` does the first (`y` copies a command, `o` opens a page, `e` opens a file); `t` tests again. `d` turns off/on, `x` forgets the stored secret, `?` names the docs page, `Esc` goes back.
- Light theme (`104-integrations-light`), palette "connect" (`105-palette-connect`). `ONLY=integrations scripts/ui-shots.sh` makes these six on `NEIL_DEMO_INTEGRATIONS=mixed` (fixed reports, a failing fake test, nothing stored or written).

### Sessions left after a restart

When Neil stops (quit, crash, reboot) its sessions' terminals end with it. On the next start Neil keeps each such session's record (status `failed`, event `session.lost`) and marks it `resumable` or `not_resumable` with a reason:

- **Resumable:** a local Claude Code session that was started with `--session-id <its Neil id>` and whose working directory still exists.
- **Not resumable (record kept, reason shown):** cloud sessions, sessions that never started, sessions started before this feature (no stored id), opencode sessions, a missing working directory.

Offer: one stderr line at start (`neil: N session(s) from the last run can be resumed`), a toast in the window and palette entries `Resume session: <title>`. CLI: `neil sessions list [--json]` and `neil sessions resume [<id> | --all]` (no argument on a terminal asks per session; the command hosts the sessions until they end, like `neil spawn`; it needs Neil not to be running, otherwise resume from the window). Resume runs `claude --resume <id>` in the stored directory, re-checked against the profile's `work_dirs`.

Neil never kills a leftover process (a pid can be reused). It stores the pid and, on Linux, the process start time; if that same process still runs, resume is refused with the pid and you close it yourself. Where the start time is unknown (macOS, Windows) the check cannot tell, so close an old `claude` before resuming. Titles shown are the stored, redacted ones; no environment or secret is printed.

### Session info panel

`Shift+S` (or palette "Session info") swaps the inspector for a panel like Claude Code's session sidebar (`90-session-info`, `91-palette-info`). It shows only what Neil really has; anything else is `—` with the reason:

- **Environment**: the configured environment the session was started in, repository, branch (the linked PR's head branch; `—` before a PR exists), cloud or this machine.
- **Context**: `N% used`. With only the status line Neil has the percent. When the session prints Claude Code's `/context` report, Neil reads it off the screen (passively; it never types `/context`) and keeps the newest one: `used / max tokens`, a stacked bar, legend rows (tokens, %), and expandable MCP tool and memory file lists. The source line says how old it is. Deferred tool counts are not printed by `/context` in a form Neil reads: not shown.
- **Connectors**: always `—`. claude.ai does not report a session's connectors to Neil.
- **Changes**: the newest linked PR: number, title, `+adds −dels`, CI (`7 failing`, `checks running`, `checks pass`). Title and diff come from `gh pr view` (polled), failing count from `gh pr checks`; older snapshots show `—` until the next poll.

The web surface has the same data read-only as JSON at `GET /api/session/{id}/info` (token required; repository, branch and PR only when `[surface.web].fields` has `repo`, the title only with `title`; never a local path). `NEIL_DEMO_INFO=1 neil demo` adds a `/context` report to the "Paginate list endpoints" session; `ONLY=info scripts/ui-shots.sh` makes the two shots.

Setup never asks for secrets. Screenshots (generated by `scripts/ui-shots.sh`): `docs/screenshots/80-setup-plan.png`, `81-setup-claude-missing.png`, `82-setup-profiles.png`, `83-setup-repos.png`, `84-setup-notify.png`, `85-setup-summary.png`, `86-setup-agents.png`, `87-setup-empty.png`, `88-safe-mode.png`, `89-palette-setup.png` (`ONLY=setup scripts/ui-shots.sh` makes only these, on fixtures).

Picking instead of typing (spec: [design/onboarding.md §12](design/onboarding.md)): the folder step groups work folders, recent repositories and folders you added; `b` opens the OS folder picker (XDG desktop portal on Linux, native on macOS/Windows), `a` opens a path box with folder completions (`Up`/`Down`, `Tab`). The repositories step adds your GitHub repositories (`gh repo list`, loaded in the background) to the local ones and filters fuzzily. The new-session repository step is a list: recent picks of the profile first (`recent`), then configured repositories; typing filters at once, and after 250 ms of quiet a background search (work folders + `gh search repos`) adds a "Found" group; a typed `owner/name` in no list is offered too. Recents live in `recent-repos.txt` next to `ui-prefs.toml`, never in the config. `neil init` numbers its folder and repository suggestions (`--gh-repos` adds GitHub ones with `--yes`). Screenshots: `92-setup-workdirs-browse`, `93-setup-workdirs-complete`, `94-setup-repos-github`, `95-new-session-repo-search`, `96-new-session-repo-recent`, `97-setup-repos-no-gh` (`ONLY=pick scripts/ui-shots.sh`).

### Claude commands

`Ctrl+/` (palette "Claude commands", or the `/ Commands` chip in the inspector) opens the palette with `/` typed. For a live session whose agent is Claude, the palette also lists its slash commands: the built-ins (`/compact`, `/clear`, `/cost`, `/review`, ...), your commands (`.claude/commands/**/*.md` in the session's folder and in `~/.claude/commands`; a sub-folder gives `dir:name`) and skills (`.claude/skills/*/SKILL.md`). The detail column says where a command comes from. Typing `/` in the normal palette finds them too (`191-slash-picker`).

- A command is sent as a line through the same guarded path as "Send a line" (local window only); nothing new is sent that you could not type.
- A command with an argument hint (`/review [pr]`, your command's `argument-hint`) opens the line prompt filled with `/name `, the hint on its label; Enter sends (`192-slash-args`).
- `/clear` (and `/reset`, `/new`), `/exit`, `/logout` and `/rewind` ask first (`193-slash-confirm`). Commands that open a menu in the terminal (`/model`, `/config`, `/mcp`, ...) say so; use terminal focus to answer the menu.
- Plugin commands are not scanned: type the line; "Send `/…` as typed" sends any line that starts with `/`.
- Discovery reads only the front matter (first 4 KiB) of those `.md` files, at most 300 entries, on a background thread when the selection changes; settings and credentials are never read. `ONLY=sidebar scripts/ui-shots.sh` makes the shots.

### Text fields

One editor for every text input (new-session fields, palette, filters, search, notes, diary prompts, snooze, narro, anu compose, settings, help search, integrations). It takes keys before the keymap: editing keys never trigger global shortcuts.

| Key | Does |
|---|---|
| `←` `→` / `Home` `End` | caret by character / to start or end of the visual line |
| `Ctrl`/`Alt`+`←` `→` | by word |
| `↑` `↓` | by visual line (on the first / last line, or in one-line fields, they move the choice list) |
| `Ctrl+Home` `Ctrl+End` | start / end of the text |
| `Shift`+any motion, `Ctrl+A` | select |
| `Ctrl+C` `Ctrl+X` `Ctrl+V`, `Shift+Insert` | copy, cut, paste (system clipboard) |
| `Backspace` `Delete`, `Ctrl+Backspace`/`Ctrl+W`, `Ctrl+Delete` | delete char / word left / word right |
| `Ctrl+U` `Ctrl+K` | delete to line start / end |
| `Ctrl+Z`, `Ctrl+Shift+Z`/`Ctrl+Y` | undo, redo |
| `Enter` / `Shift+Enter` | commit (start) / new line in multi-line fields |
| click | place the caret (`Shift`+click selects) |

On macOS `Cmd` works as `Ctrl` for A/C/X/V/Z; `Cmd+←/→` = Home/End, `Cmd+↑/↓` = start/end, `Cmd+Backspace` = delete to line start. Text soft-wraps at the field width; the prompt shows up to 8 lines, then scrolls with the caret. Screenshots: `144-new-session-long-prompt.png`, `145-new-session-selection.png`.

## 6. Backlog (≈45 min per iteration)

1. **Foundations** — *done, see log.* Input reliability, selection, tokens, top bar / footer,
   empty states, help, prompt bar, demo + screenshot harness.
2. **Answer loop & feedback** — *done, see log it. 2.* Typed toasts, decision card, clickable
   pills / chips, PTY resize + tail pin, two-line fleet rows, live demo.
3. **Wizard & command palette** — *done, see log it. 3.* Open: inline validation.
4. **Inspector depth** — *done, see log it. 3 + 5* (rule trace, PR indicators, context pill,
   open PR on every card, policy verdicts, paging).
5. **Session lifecycle** — *done, see log it. 3 + 4* (unarchive, drawer, subtrees, custom
   snooze, bulk archive, bulk pin / mute / snooze, undo toast, next steps for ended sessions).
6. **Polish & scale** — *done, see log it. 4 + 5* (zoom, contrast checker, inspector paging,
   fitted footer). Open: masks per shot in the visual gate.
7. **Triage loop** — *done, see log it. 5* (inbox, answer-and-next). Open: see priorities.

## 7. Screenshots

`scripts/ui-shots.sh` builds the GUI, runs it under Xvfb, drives it with xdotool and writes
`docs/screenshots/*.png`. Fleet shots use `neil demo` (feature `gui`): a throwaway temp-dir DB
and in-memory sessions on `FakeBackend`, hosted by the real orchestrator. Prompts are detected
by the real probe, `y` / `i` travel the real guard path, and a scripted agent prints a reply,
so the shots show the actual answer loop. No process is spawned and nothing leaves the temp dir.
Two seeded rows have no terminal on purpose (a stalled session hosted elsewhere, a finished one).
The demo has two profiles, "Work" (default, every repository) and "Personal" (only
`acme/web`); four sessions carry a claude.ai id. `NEIL_DEMO_GROUP=profile` (demo only) groups
the fleet by profile.

| Shot | Shows |
|---|---|
| `01-empty` | real app, empty DB: onboarding in all three panes |
| `02-fleet` | needs-you session auto-selected: numbered decision card, terminal, PR indicators, session chips |
| `03-not-attached` | stalled session without a terminal here: stated in words + its history |
| `04-refused-toast` | `i` on it → warn toast "nothing was sent" |
| `05-working-pr-problem` | working session; PR card with a `checks failed` tag |
| `06-help` / `06b-help-search` | `?` overlay: grouped, paged; typed search |
| `07-wizard` / `07e-wizard-invalid` / `07b-wizard-task` / `07d-wizard-back` | `Ctrl+K`: the new-session dialog with the preselected choice; inline "no repo matches"; the prompt field; `Backspace` back to the first field |
| `07c-filter` | `/web`: fleet narrowed, filter chip, counts stay global |
| `08-unread-filter` | `u`: chip active, board filtered |
| `09-line-input` / `10-line-sent` | `i`, typed line (target named) → ok toast, agent reply, timeline entry |
| `11-decision-hover` | pointer on option 2 of the menu |
| `12-answered` | `1` → "Sent option 1 ✓", card gone, row marked "moved", timeline shows the exchange |
| `13-ended` | finished session: no terminal, last events |
| `14-narrow` / `15-compact` | 1000×700 (no inspector) and 700×520 (narrow rail, key-only hints) |
| `16-palette` / `17-palette-query` / `26-compact-palette` | `Ctrl+P`; fuzzy "sno"; a session found by name at 700 px |
| `18-note-input` / `19-pinned-muted-note` | `e` note prompt; pinned + muted row, active chips, note in the card |
| `20-why` | `w`: rule trace; context pill past the warning threshold |
| `21-confirm-terminate` / `24-confirm-archive` / `25-archived` | the two confirm questions; archive done |
| `22-stable-order` / `23-group-folded` | `s` chip "by name"; `c` folded group |
| `27-fleet-window` / `28-fleet-window-next` | 700×360: paged rail with "more" markers |
| `29-archived-drawer` / `30-unarchived` | drawer at the end of the rail; `a` brings the session back |
| `31-marks` / `32-confirm-bulk` | `Space` marks, chip "2 marked"; one question, skipped sessions counted |
| `33-subtree-folded` | `h`: children folded into the parent (`+1`) |
| `141-cloud-tree` / `142-cloud-child-inspector` / `143-cloud-inferred-inspector` | status layer: busy root, true and inferred child, subagent leaves (running, done dimmed); Branch row in the inspector |
| `147-tree-parent-folded` / `148-tree-group-folded` | `h` on a parent folds its children (`+N`); `h` again on the root folds the group, whose header is then the cursor |
| `149-cloud-scope-live` | a live capture (not from the script): sessions of `urbanisierung/neil` found on GitHub with `cloud_scope = ["urbanisierung/neil"]` and the built-in rules |
| `150-cloud-api-tree` | `cloud_api` (`NEIL_DEMO_CLOUDAPI=1`): a running root with its two real children (idle, waiting for you), a phone session that waits, a failed one, one with no state (`in the cloud`) and an idle one |
| `151-cloud-api-child-waiting` | a real child that waits for you: state, branch and the timeline in the inspector |
| `152-cloud-api-phone-session` | a session started on the phone with no commit and no branch yet |
| `153-doctor-cloud-api` | the `cloud.api` lines of `neil doctor cloud` (rendered from the tested output, not a live capture): the list works, the organization refuses it, not signed in |
| `34-snooze-prompt` / `35-snoozed` | `Shift+Z`, typed `90m`, presets; toast |
| `36-scrollback` | `PgUp`: history, header tag "scrolled back … · End for live" |
| `37-notices` | `Shift+N`: notification trace |
| `38-light` / `39-light-palette` / `40-light-why` | light theme: decision card, palette, rule trace |
| `41-inbox` / `42-inbox-skip` / `43-inbox-advanced` | `Shift+I`: opens on row 1 with terminal context; `s` skips; after `y` the next one is up |
| `159-needs-me-queue` | `Shift+I`: the queue: session prompts, then "also waiting" with the cloud request card |
| `44-ended-next-steps` / `45-follow-up-wizard` | ended session: PR state + next steps; `f` opens the wizard with the repo set |
| `46-bulk-pin` | `Shift+J` ×2 then `p`: chips say "(2 marked)", toast "Pinned 2" |
| `47-archive-undo` / `48-undone` | archive toast with `Ctrl+Z`; restored |
| `50-footer-1100` / `51-footer-760` | hint bar fitted to the width |
| `52-zoom-130` / `53-zoom-80` | zoom: layout follows (no inspector below 1100 logical px) |
| `54-inspector-why` / `55-inspector-paged` | rule trace open: inspector paged, `]` moves it |
| `56-search` / `57-copied` | `Ctrl+F` history search prompt + match tag; `Ctrl+Y` copy toast |
| `60-profile-picker` / `61-profile-switched` | `Shift+P`: palette narrowed to the profiles; switched → toast, chip says `profile: Personal` |
| `62-wizard-profile` | `Ctrl+K` as Personal: step tag `1/2 · as Personal`, only `acme/web` offered |
| `63-profile-filter` | `Ctrl+Shift+P`: fleet narrowed to Personal, chip active, `Profile` row in the inspector |
| `64-claude-opened` / `65-claude-no-link` | `Shift+O`: session opened (toast names the profile); no link yet → warn toast, nothing opened |
| `66-palette-claude` | palette "claude": open claude.ai, open the session on claude.ai |
| `67-fleet-by-profile` | `NEIL_DEMO_GROUP=profile neil demo`: groups "Personal" / "Work" |
| `90-session-info` | `Shift+S`: session info panel (environment, `/context` breakdown, connectors `—`, PR with 7 failing checks) |
| `91-palette-info` | palette "session info" |
| `100-integrations-hub` | `Ctrl+,`: integrations hub, worst first, header counts |
| `101-integration-connected` / `102-integration-token` / `103-integration-error` | cards: found facts + test; token steps, scopes, masked field with a refused bot token; problem with its fix + failed test |
| `104-integrations-light` / `105-palette-connect` | the hub in the light theme; palette "connect" |
| `120-palette-views` / `121-settings-by-chord` | the palette lists "Go to …" for every view; `Ctrl+,` opens Settings |
| `122-prs` / `123-prs-detail` | PRs: needs me / waiting / mine / review requested; a PR with a failing check |
| `124-feed` / `125-feed-read` | Feed: subscription events; `Space` marks read |
| `260-updates-closed` / `261-updates-open` / `262-updates-session-result` | Updates: `updates N` chip; the drawer (`Shift+U`) with workflow results and subscription events; a run's result under "Workflow results" in the inspector |
| `270-artifacts-closed` / `271-artifacts-open` / `272-artifacts-quicklook` | Artifacts: the inspector block after Pull request; the drawer (`Shift+W`) with published / linked rows, the note and "as of"; quick look of a published local markdown file |
| `263-updates-routines` | Updates drawer, filter `routines`: one row per cloud routine (demo data), freshness line |
| `126-ledger-days` … `128-ledger-models` | Ledger by day, session and model; cloud sessions "no cost data" |
| `129-ledger-learnings` | Ledger learnings mode: proposed (`?`) and accepted rows |
| `130-diary` … `134-diary-topics` | Diary timeline, topic and learning prompts, memory overlay (CLAUDE.md and memory files), area / topic mode |
| `136-settings` … `140-settings-undo` | Settings: sections, entries, a field edit, the draft ("1 change"), save and undo |

`CHECK=1 scripts/ui-shots.sh` is the visual regression gate: it renders into a temp dir,
masks the clock-driven regions (header age, timeline "ago" column, plus per-shot rectangles
in `MASKS[shot]`; `BUDGETS[shot]` overrides the budget for one shot) and fails when a shot
differs from the committed one by more than `CHECK_BUDGET` px (default 9000). `BIN=…` skips
the build, `KEEP=dir` keeps the failing renders. **Not in CI**, on purpose: measured over
repeated runs of one unchanged binary, clock text ("1m", "<1m ago", the 3 s "moved" tint)
moves 0.1–3 k px in most shots, and under CPU load a late key step flips a whole shot
(> 100 k px). It also depends on the exact font packages. Run it locally before a UI push
and rerun a failure once before believing it.

### Try cloud discovery (overlay)

A modal overlay, like the integrations hub: six steps, the selected one open, each with a live
chip (pending, checking, pass, fail, skipped) and its keys shown as buttons. Keys: `j k` / arrows
move, `Enter` acts, `r` recheck, `c` copy, `a` add the source (step 2), `n` new session with the
test prompt (step 4), `t` / `s` toggle `status_ref` / skip (step 5), `u` undo (10 s), `Esc` closes.
Entry points: palette "Try cloud discovery", the "What can I do" row "Cloud discovery", key `g`
on the last setup page. Logic: `neil-ui::cloud_guide` (pure); shots 144-146
(`ONLY=cloudguide scripts/ui-shots.sh`). Steps and checks: [ONBOARDING.md](ONBOARDING.md).

## 8. Iteration log

### Iteration 1 (2026-12-01)

**Done**
- *Dead input, root causes (two, both real bugs, not harness artefacts):*
  1. The refresh loop awaited `tokio::time::sleep` on the UI thread, which lives inside one
     never-returning `block_on` poll. Tokio's coop budget is never refilled there, so after
     ~128 timer polls (~5 s) the timer self-wakes forever: the UI thread spins at 100% CPU in
     dioxus `poll_tasks` and no event is ever handled again. Fix: `task::unconstrained`.
  2. blitz delivers `keydown` only to the DOM-focused node and stops delivering after a pointer
     click (winit still receives the keys). Fix: keys are handled from `use_window_event`
     (window-level), independent of DOM focus. Chord normalisation (`?` = shift+`/`, named
     keys, case) lives in `KeyChord::from_key_name` with tests.
- Click-to-select: fleet is real elements now (`view::fleet_rows` → `Fleet`), `Action::Select`.
- Auto-selection (`view::ensure_selection`), help overlay (`Action::ToggleHelp`, `?`),
  context footer hints, top-bar pills + filter chips, session header, inspector session card,
  empty states for fleet / center / terminal / inspector, prompt bar for line input and wizard
  (the wizard had no UI at all before), toast for refusals and (redacted) command errors.
- Wizard: a fragment matching exactly one configured choice selects it.
- Window 1400×900, titled "Neil", responsive breakpoints. Refresh: board 4 Hz, terminal ≤25 fps,
  signals written only on change (was: full re-render + DB read every 40 ms).
- Design tokens and the full stylesheet; lights are CSS dots (no glyph-font dependence);
  ANSI palette classes (terminal colours were unstyled before).
- `neil demo`, `scripts/ui-shots.sh`, 10 screenshots. New unit tests: `tests/view.rs` (8) plus
  additions in keymap / reduce / wizard.

**What the screenshots show** — a coherent three-pane app: nothing blank, red is the only loud
colour, selection is obvious (accent bar + tint + bold), unread badge sits at the row edge.

**Learnings**
- Under Xvfb without a WM: `xdotool windowfocus` then plain `xdotool key` (XTEST). `key --window`
  uses XSendEvent, which winit (XI2) ignores.
- blitz honours media queries, `position: absolute`, `text-overflow`, border-radius, `:hover`.
  It needs `libxkbcommon-x11` at runtime (panics without it).
- `cargo clippy -p neil-desktop --features gui` was not clean before this iteration; it is now a gate.
- The demo config has one repo, so the wizard shot shows a single choice chip.

**Top priorities for iteration 2**
1. Answer loop feedback: typed toasts with auto-dismiss, explicit "sent ✓ / refused: reason".
2. Decision card: show the extracted prompt (from `neil-vt::probe`) above the terminal with
   `y`/`n` affordances, so answering does not require reading the raw terminal.
3. Clickable pills / chips (needs-you pill = `g`, chips = filters) and hover affordances.
4. Terminal: scroll to bottom on new output, resize PTY to the pane (`Orchestrator::resize`),
   verify box-drawing alignment with the shipped mono font.
5. Fleet rows: secondary line (state · age), better child indentation guides.
6. Harness: add a shot of line-input mode and a live (fake-PTY) session so `y`/`i` paths are
   exercised end-to-end, not only the "not live" refusal.

### Iteration 2 (2026-12-01)

**Done**
- *Answer loop:* decision card above the terminal (`decision::extract` lifts question + options
  from the screen text; buttons = keys = same reducer actions → fresh guard → orchestrator).
  Typed toasts with auto-dismiss; every command now reports "… ✓" or "Not sent — reason"
  (redacted). Refusals in the reducer are warnings that say nothing was sent.
- *Honest non-live state (review finding):* "Connecting" is only shown when this window hosts
  the PTY. Otherwise "Terminal not attached" / "Session ended" / "Session failed" with the last
  event; the header gets a `not attached` tag; answer / line hints and buttons disappear.
- *Inspector (review finding):* PR stage stepper on `flow.pr.stages`, problem tags, PR age,
  event timeline from `session_events` (humanised, tone-coloured, redacted), terminal + overlay
  flags (pinned / muted / snoozed / note are displayed; editing is not wired — no orchestrator
  verb exists for the overlay yet).
- *Fleet:* two-line rows (`state · age · #PR stage`; status when not running), child guide
  lines. Top-bar pills and chips are clickable with hover. `/` text filter with a chip.
- *Terminal:* PTY grid follows the pane (`term_grid` → `Orchestrator::resize`, per session,
  only when it changes); the snapshot drops blank rows below the cursor and pins its tail when
  taller than the pane (`column-reverse` + spacer — blitz has no scroll API).
- *Wizard:* highlighted default choice, arrows / Tab, clickable chips, answered steps shown.
- *Demo + harness:* `neil demo` runs sessions on `FakeBackend` through the real orchestrator
  with a scripted agent; 17 shots including line input, answer, not-attached, narrow, compact.
- New read-only accessors: `Orchestrator::is_live`, `Orchestrator::screen_text`,
  `neil_vt::render_html_trimmed`. No new write paths; `resize` already existed.
- Tests: `neil-ui` now has 35: decision extraction, card only-when-live, timeline redaction,
  PR stepper, toasts / feedback, grid, fit, filter, wizard selection, pill jumps.

**What the screenshots show** — the supervisor loop works without reading the raw terminal:
the red card states the question, one key answers, a green toast confirms, the row turns
green and the timeline records "Asked you → You answered yes → Working". Sessions without a
terminal explain themselves. The right pane is now dense but ordered (facts → PR → history).

**Learnings**
- **blitz: never mutate a `display: none` subtree.** Hiding the inspector with a media query
  and then changing the selection panics in debug (`layout child … is not in the slab`,
  `assert_layout_parents_consistent`) — the same class of stale layout children exists in
  release. Responsive hiding must be conditional rendering (`view::fit`); CSS may only restyle
  nodes that stay.
- blitz supports `column-reverse`, `:hover` on spans, absolute toasts, `text-overflow`.
- `dioxus_native::use_window()` gives the winit window: `surface_size()` / `scale_factor()`
  can be polled from the refresh loop; no resize event plumbing needed.
- Signals written every tick re-render at 25 fps: keep countdowns (toast TTL) in the loop's
  locals and write the signal once.
- The board re-sorts by light, so a row moves when its state changes (visible in `12-answered`).
  Selection follows the session, but the jump is noticeable.
- The probe's `line` for a numbered menu is the cursor row (`❯ 1. Yes`), useless as a summary;
  the timeline hides it. Notifications built from that event have the same weakness.
- Under Xvfb a crashed app leaves a black shot — look at every shot; `ui-shots.sh` does not
  fail on a dead window (worth adding).
- apt needs `apt-get update` first in a fresh container; fonts `fonts-inter`
  `fonts-jetbrains-mono` are required for shots to match.

**Top priorities for iteration 3**
1. Session lifecycle: archive / terminate with a confirm step (orchestrator verbs exist), and
   overlay editing (pin / mute / snooze / note) — needs an orchestrator verb gated by
   `overlay.allow`; then show pin / mute in the fleet.
2. Command palette (`Ctrl+P`): every action and session by name, fuzzy; wizard back step.
3. Stable fleet order option (or animate / mark the moved row) so answering does not shuffle
   the rail; collapsible groups; keep the selected row scrolled into view for 20+ sessions.
4. Decision quality: emit the question (not the cursor row) in `vt.decision`; number keys
   `1`–`9` for numbered menus (needs a new guarded `Answer` variant — safety review first).
5. Inspector: `explain` rule trace, checks / auto-merge / policy indicators, context-% pill
   (plumb `context_pct` through `Wire::facts`), clickable PR URL (open in browser).
6. Harness: fail when the window dies, per-shot pixel diff against the committed PNGs.
7. Event-driven refresh (bus) instead of 4 Hz polling; scrollback.

### Iteration 3 (2026-12-01)

**Done** (all seven priorities)
- *Lifecycle + overlay:* archive / terminate behind a confirm modal; pin / mute / snooze /
  note through the new `Orchestrator::set_overlay` (`OverlayEdit`, local window only, each
  kind gated by `overlay.allow`, note validated + stored redacted, event logs kind only,
  never touches a PTY) and `archive_by` (gated). Marks in the rail, toggle chips in the
  inspector (pointer complete).
- *Palette + wizard back step* (`palette.rs`: fuzzy score, snapshot, search).
- *Fleet:* order by name, moved-row mark, foldable groups, paged rail around the selection.
- *Decision quality:* `vt.decision` records the question; `Answer::Option(MenuDigit)` +
  number keys / clickable options. `decision::extract` moved to `neil-vt` (shared by card,
  event and the orchestrator's check). The probe now recognises menus inside a box border.
- *Inspector:* rule trace (`w`), PR indicators (checks, review, auto-merge, mergeability,
  draft), context-% pill (`Orchestrator::context_usage`; the `/context` report is canonical, the status-line `N% context` is an estimate shown as `~N%` until a report is seen; one resolver, `neil_rules::ContextUsage`, feeds the pill, the session panel and the serialized facts), `o` opens the PR (`PrLink`: only
  `https://github.com/<owner>/<name>/pull/<n>`, one argv entry, no shell; no-op in the demo).
- *Harness:* fails when the app or its window dies or a frame is blank; per-shot pixel diff.
- *Refresh:* event bus + 1 Hz fallback instead of 4 Hz polling.
- Tests: workspace 228: `neil-ui/tests/iter3.rs` (18),
  `neil-orchestrator/tests/e2e_lifecycle.rs` (13), `neil-vt/tests/decision.rs`.

**Safety review** (adversarial subagent on the diff; every confirmed finding fixed with a test)
- *High:* `answer()` trusted the watchdog's last tick, so a prompt could be answered twice
  (key repeat) and a digit could be typed after the menu was gone. Now one lock: pump →
  generation → probe of the live screen → fingerprint → "not answered yet"; `issue_guard`
  fingerprints the live screen. This hardens `y` / `n` / `Enter` too.
- *High:* the menu parser accepted look-alikes (old menu above a shell prompt, quoted lists,
  glued lists, gaps, two cursors). Numbers now need an anchored menu (see §5).
- *Medium:* question was clipped before redaction (secret fragment at the cut) → redact first.
  Palette Enter ran "whatever is at that index now" and click matched by label → snapshot +
  index; answers removed from the palette.
- *Low:* auto-repeat walked through confirm; keys acted behind help; answer right after an
  automatic selection change. All closed in `Keymap::resolve_in` / the reducer.
- Not changed, noted: `y` / `Enter` still rely on the probe's (unanchored) prompt detection
  for *whether* a prompt is pending; only the PR link of the first card is clickable.
  (The first point is closed since: the probe reports only a *pending* prompt, see §5;
  look-alike, property and orchestrator tests in `neil-vt/tests/{probe,decision,
  anchoring_prop}.rs` and `e2e_lifecycle.rs`.)

**What the screenshots show** — the palette reads like a launcher; a numbered prompt is one
keystroke with the options spelled out; destructive actions stop at a clear question; the
right pane answers "what state, why, what about the PR" without the CLI.

**Learnings**
- Screenshots found a bug the tests missed: the boxed demo menu was "free text" to the probe,
  so the new digit path failed closed. Test fixtures should include the real boxed screens.
- A typed-text harness step is dangerous when a mode fails to open: the text runs as keys
  (it edited a note). Harness steps now select rows by click before typing.
- blitz: CSS-border triangles work for chevrons; conditional rendering for compact rows again
  (no `display: none`). Paging beats scrolling while there is no scroll API.
- A blank-frame check must use the brightest pixel, not the mean (small window, black root).
- Anything that types must be validated against the live screen at the moment of typing;
  cached watchdog state is only good for display.

**Top priorities for iteration 4**
1. Anchor the probe itself (prompt must be the last content / near the cursor) so `y` /
   `Enter` get the same guarantee as numbers; property tests over generated screens.
2. Scrollback and a real scroll container (or wheel-driven paging) for terminal and rail.
3. Archived drawer + unarchive; foldable subtrees; custom snooze; multi-select for bulk
   archive.
4. In-app notification trace (W11) and the question in OS notifications (redacted, local).
5. Visual regression as a gate (mask ages / carets), accessibility names, light theme, zoom.
6. Virtualised fleet for 100+ rows; perf budget for the refresh loop.

### Iteration 4 (2026-12-01)

**Done**
- *Anchored probe (priority 1):* one parser (`neil_vt::decision::locate`) decides what is
  pending: prompt shape, last content on screen (only blank lines, borders, known hint
  footers, the context line may follow), cursor at the prompt. `probe()` wraps it, so
  `y` / `n` / `Enter` are refused with `NoDecision` once anything follows the prompt.
  10 proptest properties (`neil-vt/tests/anchoring_prop.rs`) + look-alike fixtures +
  orchestrator e2e. The card follows the same notion (no button that would be refused).
- *Scrolling (2):* terminal scrollback (`VtEngine::scrollback_view` on a frozen copy, 2000
  lines, `Orchestrator::vt_html_at`), `PgUp` / `PgDn` / `End` / wheel; wheel-scrolled rail.
- *Lifecycle (3):* Archived drawer + unarchive, foldable subtrees, `Shift+Z` snooze prompt,
  marks + bulk archive.
- *Notifications (4):* `notify.sent` / `notify.failed` events (`{bridge, reason}` only), trace
  overlay + bell chip; the desktop notification carries the redacted, clipped question
  (local bridges only).
- *Polish (5, 6):* visual regression gate with masks, accessibility names, light theme
  (every colour is a token now), view-model ellipsis, per-frame fleet work limited to the
  visible window (`fleet_window_at` then `annotate_rows`; budget test with 2 000 sessions).
- *Parent review:* (a) titles end in "…" and make room for PIN / tags; (b) rule trace reads
  "Enter needs you — no" with the wrapped expression as fine print; (c) palette rows start
  with their kind (`SESSION` / `FLEET` / `VIEW`) or the session's light instead of a dash.
- Tests: workspace 300 (`neil-ui/tests/iter4.rs`, scrollback, storage, lifecycle e2e).

**Safety review** (adversarial subagent on the whole diff; confirmed findings fixed with tests)
- *Medium–High (older than this diff):* `y` / `n` were accepted on a numbered menu (`n⏎`
  could confirm the highlighted "Yes"). `answer()` now takes yes / no only for a y/n prompt.
- *Medium:* `>` counted as a menu cursor, so a draft in an input box or a quoted list could
  be a "pending menu". Only `❯` marks the cursor row; a menu needs ≥ 2 options and its
  question directly above.
- *Low:* quoted-text rule was per screen row (wrapped lines, numbered diffs); "already
  answered" was keyed on the whole screen, so a ticking context line re-armed a prompt —
  now keyed on the prompt rows; answer keys worked while the pane showed history — held
  with a toast until the terminal is back on live; the card's claim that a button is
  never refused was too strong (it has no cursor position) — reworded, fails closed.
- Checked and sound: guard path, unarchive (gate, CAS, no PTY), snooze bounds, `record()`
  (no rule state, no text), question only to local bridges and redacted before the cut,
  scrollback on a frozen copy with the same escaping, mode isolation of the new overlays,
  bulk confirm snapshot.

**What the screenshots show** — history is one key away and says how to get back; a fold
keeps red visible; bulk housekeeping is three keys and one question; the light theme keeps
the hierarchy (red is still the only loud thing); the trace answers "did Neil tell me?".

**Learnings**
- blitz does not paint `text-overflow: ellipsis` (it only clips) — earlier logs were wrong.
  Cut text in the view-model with a width estimate; wrap where a cut would hide meaning.
- winit here is 0.31: `PointerMoved` / `MouseWheel` arrive through `use_window_event`; the
  wheel is routed by pointer x (rail / terminal / inspector). `MouseScrollDelta` is
  non-exhaustive.
- A theme class on `.app` works because custom properties inherit; `html, body` keep the dark
  background, so `.app` must paint its own.
- A scroll position is view state: clamp it against what the source really has
  (`TermSnap::max_back`) and write the clamped value back, or the next key seems dead.
- `read` in a `set -e` script fails on input without a trailing newline (silent exit).
- Shared working tree + one agent in a worktree merged cleanly because file ownership was
  stated up front; `cargo fmt --all` by one agent touches everybody's files — harmless.

**Not done**: zoom (blitz viewport zoom vs. our px-based layout maths needs one source of
truth); inspector scrolling; ghostty engine scrollback (trait default: none).

**Top priorities for iteration 5**
1. Zoom (`Ctrl+=` / `Ctrl+-` / `Ctrl+0`) with layout maths driven by one scale; inspector
   paging / wheel (it overflows with the trace open, see `40-light-why`).
2. Real-session validation of the anchoring rule: capture real agent screens (hint footers,
   hidden cursor, wraps on the ghostty engine, which has no wrap flag) as fixtures; let anchored menus with a known footer accept digits.
3. `needs_me` should also exit on `vt.decision_cleared` (prompt answered in the terminal).
4. Bulk pin / mute / snooze on marks, range mark (`Shift+J/K`), undo toast for archive.
5. Search inside scrollback; copy a terminal selection.
6. Light-theme contrast audit with a checker; per-shot masks so the gate budget can shrink.
7. Subtree unarchive choice; clickable links for every PR card; policy verdicts.

### Iteration 5 (2026-12-01 / 02)

**Done**
- *Triage loop (parent review b):* inbox (`Shift+I`) ordered by wait time; the highlighted row
  is the selected session and carries the real decision card; answering moves on to the next
  waiting session; `Shift+A` gives the same advance outside the inbox (`inbox.rs`).
- *Ended sessions (parent review a):* PR state and next steps — open PR, follow-up in the same
  repo (prefilled wizard), archive (`next_steps.rs`).
- *Footer (parent review c):* fitted in the view-model, labels drop one by one, never
  overflows (test over 480–1600 px, every mode); 9 of 11 labels at 1100 px (`hints.rs`).
- *Priority 1:* zoom on one scale (`zoom::logical`; blitz zooms the document itself, the
  model mirrors the step and all layout maths divide by it); inspector paging by blocks with
  markers, wheel and `[` / `]`.
- *Priority 2:* eight real-screen fixtures (`neil-vt/tests/screens/`): Claude-Code-style
  menus with hint footers, context line, hidden cursor, self-wrapped options, no wrap flags.
  Anchored menus accept digits below an exact allow-list of footer lines; hidden cursor is
  tolerated only for an otherwise anchored menu with the cursor at or below the question.
- *Priority 3:* `needs_me` exits on `vt.decision_cleared` (default config, rule + e2e tests).
- *Priority 4:* bulk pin / mute / snooze on marks, range mark, undo toast for archive.
- *Priority 5:* search in terminal history (`Ctrl+F`, `Ctrl+G`, tinted match row), copy the
  visible page (`Ctrl+Y`, argv-only helper). Pointer selection: not possible in blitz.
- *Priority 6:* contrast checker over both themes (≈70 pairs each, test); dark `fg-faint`
  3.9 → 5.3, light ANSI brights 3.2–4.5 → ≥ 4.6, hollow-ring grey ≥ 3.
- *Priority 7:* subtree unarchive question, a link on every PR card, policy verdict tags
  (`Orchestrator::policy_verdicts`, read-only).
- Tests: workspace 394 (`neil-ui/tests/iter5_{triage,polish}.rs`, `neil-vt/tests/
  real_screens.rs`, 7 new anchoring properties, `neil-orchestrator/tests/iter5.rs`).

**Safety review** (two adversarial subagents: core diff, UI diff; confirmed findings fixed
with regression tests before the push)
- *High (new in this diff):* a label "continued" over any later row when the row above was
  merely full — a digit could be typed into a shell prompt printed after the menu. A
  continuation now needs the engine's wrap flag *and* an exactly full row; engines without
  flags never continue.
- *High (same cause):* the context line was absorbed into the prompt rows, so each tick
  changed the fingerprint and re-armed an answered menu. Chrome lines can never be part of a
  prompt; property over random menus and percentages.
- *Medium:* an answered menu merged with a numbered list printed later (aligned
  continuation rows) — such rows now count only inside one closed box. `vt_search` held the
  terminal lock for O(history²) — rows are copied once, matching happens off the lock.
- *Medium (UI):* the 0.8 s hold was not restarted by a second app-driven move; bulk snooze
  named the selected session but hit the marked one; Super / Cmd chords acted as plain keys
  (Cmd+Y = yes).
- *Low:* hidden cursor homed above the question; `999% context`; a click inside the inbox
  card undid the advance; inbox over a scrolled-back terminal had no way out; highlight
  repair ignored inbox order; a custom `ctrl+g` bind acted inside search; clipboard helper
  from a relative PATH entry, zombie on write failure.
- *Verification pass over the fixes* (third subagent) found two more: with the wrap flag
  set, a shell prompt glued to a full row (file without a final newline) or written over an
  old label tail was still a "label tail" — the row holding the cursor is never one now;
  a filter / order change that moved the selection did not start the hold — it does.
- Checked and sound: no keyboard path answers a session whose question is not on screen;
  every advance path sets the hold; undo restores exactly its own set; batches are one gated
  verb per session; search / text accessors work on frozen copies; policy is display only.

**What the screenshots show** — the inbox turns triage into "read, key, next"; an ended
session offers its three sensible next moves; the footer keeps its labels at 1100 px; zoom
keeps the layout rules; the inspector pages instead of clipping; history search lands on a
tinted row.

**Learnings**
- Relaxing a safety rule needs its own adversarial pass: all three relaxations (footers,
  hidden cursor, wraps) were individually reasonable and each opened a hole through *width
  evidence* or *absorbed chrome*. Evidence that adds a claim must come from the engine, not
  from how the text looks.
- blitz-shell zooms the document itself on Ctrl+= / Ctrl+- / Ctrl+0 and exposes no value:
  mirror the step, divide the window by it, keep CSS constants as the single set of numbers.
- A hold or TTL that is "set when zero" silently shortens on re-trigger; drive it from a
  sequence number in the model so it is testable.
- When marks redirect an action, every label for that action must change with it.
- Review the fixes too: the second pass found holes the first fixes left (and one visual
  gate failure was a harness key-timing flake — rerun before believing it).
- A timing assertion in a test needs a generous bound on a shared 4-core box; proptest
  found a wrap case the fixed tests missed (status line wider than the terminal).
- All-or-nothing responsive rules look broken; degrade one element at a time.
- Parallel agents on one tree worked again with new-module ownership + targeted edits; the
  reviewed core crates were committed first from a clean worktree check.

**Not done**: pointer selection of terminal text (no blitz API); match highlight inside the
row (the whole row is tinted); ghostty engine cursor visibility / history (fails closed);
per-shot masks for the visual gate; clipboard shot shows "no helper" in the container.

**Top priorities for iteration 6** (see the iteration 6 log for what was done)
1. Inbox depth: show the last lines of terminal context under the question, "skip" (`s`)
   and "snooze from inbox", a per-item timer colour after N minutes; open automatically from
   a notification click.
2. Real captures instead of modelled fixtures: record raw PTY bytes from live agent sessions
   (several agents / versions) into the fixture set; ghostty engine parity (cursor
   visibility, wrap flags, scrollback).
3. Persist view preferences (theme, zoom, order, auto-advance) across restarts; zoom bounds
   once blitz exposes its zoom.
4. Help overlay is at its height limit: group / page it, add search in help.
5. Clipboard without helpers (winit / arboard when available offline); copy the matched line
   and the question text.
6. Visual gate: per-shot masks, smaller budget; run it in CI.
7. Wizard inline validation; follow-up prefilled with the parent's PR context as a note.

### Iteration 6 (2026-12-02)

**Done**
- *Parent review:* the inbox opens on row 1 (longest waiting), rows are numbered — header
  and highlight agree.
- *Priority 1, inbox depth:* terminal context under the question, skip (`s`), snooze from the
  inbox (`z`), wait tinted after 5 / 15 min, copy the question (`Ctrl+Y`), `--inbox` start
  flag as the notification-click hook (`inbox.rs`, `gui/triage.rs`).
- *Priority 3:* theme, order and auto-advance persist (`prefs.rs`); zoom deliberately not.
- *Priority 4:* help grouped, paged and searchable (`help.rs`).
- *Priority 5 (part):* copy the matched line (`Ctrl+Shift+Y`) and the question.
- *Priority 6 (part):* per-shot masks and budgets, `BIN` / `KEEP`; CI evaluated and declined
  with numbers (§7).
- *Priority 7:* wizard inline validation; follow-up note with the parent's PR context.
- Harness: `06-help` had been committed without its overlay (shot taken before the first
  paint of the modal) — the step waits now; new shots `06b`, `07e`, `42-inbox-skip`.
- Tests: workspace 394 → 440+ (`neil-ui/tests/iter6_{triage,polish,hardening_a,hardening_b}.rs`).

**Safety review** (two adversarial subagents, inbox diff and prefs / help / wizard diff;
confirmed findings fixed with regression tests before the push)
- *Medium:* opening the inbox on a row that was already selected started no hold — with
  `--inbox` (window appears with the card live) or over a scrolled-back terminal a key in
  flight could answer a question that had not been on screen. Opening always starts the hold.
- *Low:* a second `z` during the hold snoozed the next, unseen session — refused while held;
  the `--inbox` one-shot stayed armed on an empty fleet and could replace a text mode later —
  consumed on the first board, opens from `NORMAL` only; context lines were redacted per
  line, so a multi-line key block was not masked — redacted as one text, then split.
- *Low–Medium:* the prefs temp file followed a symlink planted at its fixed name (the demo
  dir is a predictable `/tmp` path) — fresh file, no-follow, demo dir not reused.
- *Low:* the follow-up note stripped control characters after redaction, re-joining a split
  token; prefs were fsynced on the UI tick; `f` + `Enter` spawned a task that was only the
  note.
- Checked and sound: inbox whitelist and `[[bind]]` isolation, no auto-repeat on the new
  keys, Super chords, guard target, snooze gate (`overlay.allow`, highlighted row only),
  copy path (no text in `Cmd`, nothing logged), help key isolation and paging bounds,
  prefs parsing (total, no panic), wizard check only ever refuses more, shown == sent.

**Holistic review** (one adversarial subagent over all of `neil-ui` and the shell, then a
verification pass over the fixes; all confirmed findings fixed with tests in
`tests/iter6_hardening_{a,b}.rs`)
- *High (older than this iteration):* a typed line kept the guard taken at `i`. A click on
  another row, or a board change that moved the selection, left the prompt open and `Enter`
  sent the line to the session that was no longer on screen; and a line typed for more than
  30 s was refused as expired and lost. `LineInput` now holds only the session id: the
  guard is issued at `Enter`, only for the selected session; a selection change closes the
  prompt in words; a refusal keeps the text.
- *Medium:* `/compact` and opening the line prompt skipped the 0.8 s hold and the
  scrolled-back hold — both are held now, as is `Enter` on a typed line; a palette opened on
  one session ran its "session" rows against whatever was selected at `Enter` — refused when
  the selection changed. The snooze prompt / notices list left their highlight index behind,
  so `Ctrl+K` preselected the second repo — reset on open and cancel.
- *Low:* `y` / `n` on a numbered menu went out and was denied by the orchestrator while the
  inbox advanced anyway — refused in the reducer, fails closed without a screen; "reply…" in
  the inbox now needs a listed row; inbox option labels are redacted; terminal and card are
  not painted for one tick with the previous session's snapshot; the search query no longer
  follows the selection to another session; the hold counts real time (it assumed 40 ms
  ticks and lasted seconds in a slow frame; clamped so at least four ticks pass); the board
  signal is written only when it changed; the stylesheet lost `overflow: auto` and
  `text-overflow` (lint test next to the contrast test).
- Open (backlog): board and detail reads run on the UI thread and grow with the fleet
  (three queries per session per read, full event log for the inbox waits).

**Learnings**
- A guard taken when a mode opens is a promise about a screen the user may no longer see
  when they press `Enter`: issue it at the keypress that sends, and tie text modes to the
  session they were opened for.
- Every "send" needs the same gates as an answer (hold, live terminal, listed row) — a gate
  that enumerates four actions silently misses the fifth.
- A debug build repaints a modal in about a second: harness steps after typing wait for it
  (three shots had been taken one frame early, one of them since iteration 5).
- "The user was already looking at it" is not something the model can know: a mode that
  puts answer keys in front of the user must start the hold on *every* open.
- A one-shot startup flag needs a deadline and a mode guard, or it fires minutes later.
- Redact text as a whole before cutting it into lines; strip control characters first.
- A shot that never changes can be wrong since the day it was committed — the gate only
  proves "same as before". Look at every shot after a change in the harness.
- The visual gate's noise is dominated by clock text and key timing, not by rendering.

**Not done**: real PTY captures (no agent CLI, no network login in the container — the
fixtures stay modelled); ghostty parity; clipboard without helpers; zoom persistence; the
visual gate in CI; a real notification action (the bridge would have to pass `--inbox`).

### Iteration 7 — profiles and claude.ai jump points (2026-12-02)

**Done**
- Profiles in the UI (`profiles.rs`): top-bar chip + picker (`Shift+P`, palette "Switch
  profile: …"), "this profile only" filter (`Ctrl+Shift+P`, chip, palette), quiet row tag,
  `Profile` row in the inspector, `group.by = "profile"` (validation + board), wizard limited
  to what the profile allows and spawning as it. Switching = `GuiHandle::switch_profile` →
  `Orchestrator::set_active_profile`; running sessions keep theirs.
- claude.ai: `ClaudeLink` (built only via `neil_core::claude_ai`), `BrowserLink`, the opener
  re-checks every URL and refuses anything that is not a github pull URL or a claude.ai URL.
  `Shift+O`, inspector chip, palette entries; honest warn toast without a link.
- `SessionView` carries `profile` and `cloud_session_id` (wire: only a valid id is passed on).
- Top bar fitted to the width (`hints::fit_top_bar`) — two more chips made it clip at 760 px;
  the row's second line drops whole parts before cutting (`view::fit_sub`).
- Demo: two profiles, four sessions with a claude.ai id; shots 60–67; every demo shot
  regenerated (new chips, row tags, `Profile` row).
- Tests: `neil-ui/tests/iter7_profiles.rs` (17), `neil-board` grouping by profile.

**Learnings**
- Profile UI that is visible with one profile is noise for most users: gate it on "more than
  one" everywhere from one function (`profiles::multi`).
- A chip added to a bar that never overflowed before is a layout change at narrow widths:
  look at the 760 / 700 px shots after touching the top bar. blitz clips mid-glyph, so
  fitting is done in the view-model, as for the footer.
- A tag appended to a line that is cut by the renderer must be the first thing to go: put
  low-priority parts last and cut whole parts.

**Not done**: per-profile claude.ai account hint (the browser decides; Neil cannot know
which account it is signed in to); profile labels in `group.title` templates (the header
shows the label only for the default `{profile}` title).

## 9. State at the end of iteration 6

A keyboard-first supervisor for 3–20 sessions: glance (pills, lights, two-line rows), triage
(`g`, inbox with context / skip / snooze / answer-and-next), answer through the guarded
path (`y` `n` `Enter` `1`–`9`, 0.8 s hold after every app-driven move), talk (`i`), spawn
(`Ctrl+K` with validation, `f` follow-up), read (scrollback, search, copy), understand (`w`
rule trace, PR stepper, policy tags, notices), keep house (pin / mute / snooze / note,
marks + bulk, archive with undo, drawer). Light / dark, zoom, responsive down to 480 px,
contrast-checked, preferences persisted, help searchable. Every write goes through an
orchestrator verb with its own gate; the GUI holds no PTY handle.

**Browser checks (Narro, off by default).** `b` / `Shift+B` (or the palette) open a URL
prompt for the selected session (`CHECK` mode); nothing runs before Enter, and Neil never
picks the URL. Results are cards under **Browser checks** in the inspector, after pull
requests: verdict tag (failed = red tag, passed = quiet, error / interrupted = warn), counts,
the first three findings, a screenshot thumbnail; one line each in the timeline. Refusals
(off, host not allowed) are toasts in words. Shots `58-narro-result`, `59-narro-prompt`;
design and safety in [NARRO.md](NARRO.md).

**Remaining backlog**
0. Move board / detail reads off the UI thread (`spawn_blocking`, a "last decision" query
   for the inbox waits, a tail query for events); measure with a 2000-session demo.
1. Real PTY captures from live agents as fixtures; ghostty engine parity (cursor
   visibility, wrap flags, scrollback).
2. Notification click → `neil --inbox` (single-instance hand-over to the running window).
3. Zoom persistence and bounds once blitz exposes its zoom; pointer text selection and an
   in-row match highlight once blitz has a selection API.
4. Clipboard without helper binaries.
5. Visual gate in CI: freeze the demo clock and replace sleeps with "wait for paint", then
   pin the font packages.
6. The decision card still draws `y` / `n` when no screen text is available; the reducer
   refuses them in words (fails closed) — hide the buttons too.
7. Inbox: skip / snooze buttons for the pointer, per-item snooze duration, palette entry for
   copy-match. Long task text wraps past the one-line prompt bar on narrow windows.

## Terminal focus (typing straight into a session)

`t` (or a click on a live terminal) gives the selected session's terminal the keyboard: the
mode chip reads TERMINAL and the pane gets an accent ring. Every key then goes to the
session as an xterm sends it (`crate::termkeys`): text in any script, `Enter` (`\r`),
`Shift+Enter` (`ESC \r`: a new line in Claude Code's prompt), `Backspace` (`DEL`), `Tab`,
`Shift+Tab` (`ESC [Z`), `Esc`, arrows / `Home` / `End` (`ESC O x` when the application set
`DECCKM`), `PgUp` / `PgDn` / `Insert` / `Delete`, `F1`–`F12`, every modifier combination
(`ESC [1;5A`), `Ctrl+<key>` control codes, `Alt` as an `ESC` prefix (not on macOS, where
Option types characters). Claude's own dialogs and menus are answered there directly.

Only these keys stay Neil's:

* `Ctrl+Shift+T` leaves terminal focus (`term_leave`, rebindable in `[[bind]]`). A
  `Ctrl+Shift` chord because a terminal sends the same byte for `Ctrl+Shift+<key>` as for
  `Ctrl+<key>`: an application never needs it.
* `Ctrl+Shift+V` (and `Cmd+V`) paste: wrapped in `ESC [200~` … `ESC [201~` only when the
  application enabled bracketed paste (`DECSET 2004`), with every `ESC` dropped from the
  text so a paste can not end itself early; otherwise sent as is with line ends as `\r`.
  At most 512 KiB.
* `Ctrl+Shift+C` copies the visible page (as `Ctrl+Y` does outside terminal focus).
* The zoom chords (`Ctrl+=` / `-` / `0`).

The wheel over the terminal is reported to the application (SGR or legacy mouse report)
when it asked for the mouse (`DECSET 1000`–`1003`); otherwise it scrolls Neil's history as
in normal mode, and the next key typed returns to the live screen. A selection change, or
the session ending, leaves terminal focus. Keys are written in order through one queue by
`Orchestrator::send_keys`: local surface only, gated like `send_line`, no guard (the user
sees each keystroke land) and nothing recorded per key. Sessions run with
`TERM=xterm-256color` and `COLORTERM=truecolor` unless their profile sets them.

