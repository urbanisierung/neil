# Neil — UX design

Companion to `SPEC.md` §9 and `PLAN.md`. Scope: the desktop GUI (`neil-ui`, feature `gui`).
Safety invariants (`PLAN.md` §7) outrank everything here: answers only through a fresh
guard, no write paths beyond compiled shapes, secrets never shown or logged.

## 1. Who uses it and for what

One developer supervising 3–20 cloud sessions while doing other work. They glance, act, leave.

| # | Workflow | Entry | Today |
|---|---|---|---|
| W1 | **Triage**: which sessions need me? | top-bar pills, red rows, `g` | done (it. 1) |
| W2 | **Answer a prompt** (yes / no / confirm) | `y` `n` `Enter`, or the buttons on the decision card | done (it. 2): card + "sent ✓ / not sent — why" toast |
| W3 | **Send a line** to a session | `i`, type, `Enter` | done (prompt bar) |
| W4 | **Spawn** a session (wizard: repo → task) | `Ctrl+K` | done (it. 2): first match preselected, `↑`/`↓`/`Tab`, click; no back step yet |
| W5 | **Read the terminal** of a session | select row | snapshot sized to the pane, tail pinned; no scrollback |
| W6 | **Inspect PRs / review flow** | right pane | stage stepper on the configured flow, problem tags, age (it. 2) |
| W7 | **Filter**: unread only, archived, text | `u`, `Ctrl+Shift+A`, `/`, chips | done (it. 2) |
| W8 | **Learn the keys** | `?`, footer hints, empty states | done (it. 1) |
| W9 | **Housekeeping**: compact, archive, terminate, pin/mute/snooze/note | `Ctrl+Shift+C`; rest missing | compact only |
| W10 | **Why is it in this state?** (`neil explain`) | inspector timeline | event timeline (it. 2); rule trace still CLI only |
| W11 | **Notifications** (OS / Slack) → jump to session | bridge | no in-app trace |
| W12 | **Command palette**: every action by name | — | missing |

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
| Text | `fg` `#e7e8ec`, `fg-dim` `#a3a6b3`, `fg-faint` `#6c6f7d` | three levels, no more |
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
│               ├ prompt bar (line input / wizard step + choices) ────────────┤                       │
├ footer 28 ── [MODE] key hints for the current context ··················· toast ───────────────────┤
```

Default window 1400×900 (min 480×320). Responsive (`view::fit`, rendered conditionally — not
media queries, see log it. 2): `≤ 1100px` no inspector; `≤ 760px` the rail narrows to 200px and
hint labels / header meta drop. Help is a centered modal. Fleet rows are two lines (42px):
title, then `state · age · #PR stage`; children hang off a guide line. The inspector stacks
Session → Pull requests → Timeline.

## 5. Interaction model

- **Modes**: `NORMAL` (keys are actions) · `INPUT` / `WIZARD` (keys are text; only `Enter`/`Esc`
  act) · `HELP` overlay. The footer badge always names the mode.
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
- **Filter**: `/` types a filter over title / repo / state; `Enter` keeps it, `Esc` clears it;
  an active filter is a chip. `g` drops the filter if it hides something that needs you.
- **Wizard**: the first matching choice is highlighted; `↑`/`↓`/`Tab` move, `Enter` takes it.
- **Terminal size**: the PTY grid follows the pane (`view::term_grid` → `Orchestrator::resize`).
- **Bindings**: `[[bind]]` actions also accept `toggle_help`, `filter`, `clear_filter`.

## 6. Backlog (≈45 min per iteration)

1. **Foundations** — *done, see log.* Input reliability, selection, tokens, top bar / footer,
   empty states, help, prompt bar, demo + screenshot harness.
2. **Answer loop & feedback** — *done, see log it. 2.* Typed toasts, decision card, clickable
   pills / chips, PTY resize + tail pin, two-line fleet rows, live demo.
3. **Wizard & command palette** — *partly done:* choice selection, `/` filter. Open: back step,
   inline validation, `Ctrl+P` palette over all actions + sessions (fuzzy).
4. **Inspector depth** — *partly done:* stage stepper, problem tags, timeline. Open: checks /
   auto-merge / policy indicators (needs a wider PR snapshot view), in-GUI `explain` rule trace,
   the asked question in `vt.decision` events (today only the probe line), context-% pill
   (`Wire::facts` does not carry `context_pct` yet).
5. **Session lifecycle** — archive / terminate with confirm, pin / mute / snooze / note overlay
   editing (storage exists, no orchestrator verb yet; the inspector only displays flags),
   collapsible groups and subtrees, archived drawer.
6. **Polish & scale** — event-driven refresh (bus instead of polling), virtualised fleet for
   100+ rows, scrollback, light theme, zoom, accessibility names, perf budget, visual
   regression diff in `ui-shots.sh`.

## 7. Screenshots

`scripts/ui-shots.sh` builds the GUI, runs it under Xvfb, drives it with xdotool and writes
`docs/screenshots/*.png`. Fleet shots use `neil demo` (feature `gui`): a throwaway temp-dir DB
and in-memory sessions on `FakeBackend`, hosted by the real orchestrator. Prompts are detected
by the real probe, `y` / `i` travel the real guard path, and a scripted agent prints a reply,
so the shots show the actual answer loop. No process is spawned and nothing leaves the temp dir.
Two seeded rows have no terminal on purpose (a stalled session hosted elsewhere, a finished one).

| Shot | Shows |
|---|---|
| `01-empty` | real app, empty DB: onboarding in all three panes |
| `02-fleet` | needs-you session auto-selected: decision card, terminal, PR stepper, timeline |
| `03-not-attached` | stalled session without a terminal here: stated in words + its history |
| `04-refused-toast` | `i` on it → warn toast "nothing was sent" |
| `05-working-pr-problem` | working session; PR card with a `checks failed` tag |
| `06-help` | `?` overlay generated from the keymap |
| `07-wizard` / `07b-wizard-task` | `Ctrl+K`: preselected choice; step 2 with the answered step shown |
| `07c-filter` | `/web`: fleet narrowed, filter chip, counts stay global |
| `08-unread-filter` | `u`: chip active, board filtered |
| `09-line-input` / `10-line-sent` | `i`, typed line (target named) → ok toast, agent reply, timeline entry |
| `11-decision-hover` | pointer on the primary decision button |
| `12-answered` | `y` → "Sent yes ✓", card gone, session working, timeline shows the exchange |
| `13-ended` | finished session: no terminal, last events |
| `14-narrow` / `15-compact` | 1000×700 (no inspector) and 700×520 (narrow rail, key-only hints) |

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
- Tests: `neil-ui` 39 (was 22): decision extraction, card only-when-live, timeline redaction,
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

