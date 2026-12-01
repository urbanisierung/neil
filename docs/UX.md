# Neil — UX design

Companion to `SPEC.md` §9 and `PLAN.md`. Scope: the desktop GUI (`neil-ui`, feature `gui`).
Safety invariants (`PLAN.md` §7) outrank everything here: answers only through a fresh
guard, no write paths beyond compiled shapes, secrets never shown or logged.

## 1. Who uses it and for what

One developer supervising 3–20 cloud sessions while doing other work. They glance, act, leave.

| # | Workflow | Entry | Today |
|---|---|---|---|
| W1 | **Triage**: which sessions need me? | top-bar pills, red rows, `g` | done (it. 1) |
| W2 | **Answer a prompt** (yes / no / confirm) | `y` `n` `Enter` on a needs-you session | done; needs confirmation feedback |
| W3 | **Send a line** to a session | `i`, type, `Enter` | done (prompt bar) |
| W4 | **Spawn** a session (wizard: repo → task) | `Ctrl+K` | done; choices not arrow-selectable yet |
| W5 | **Read the terminal** of a session | select row | snapshot only; no scrollback |
| W6 | **Inspect PRs / review flow** | right pane | number, stage, light, URL only |
| W7 | **Filter**: unread only, archived | `u`, `Ctrl+Shift+A` | done; no text search |
| W8 | **Learn the keys** | `?`, footer hints, empty states | done (it. 1) |
| W9 | **Housekeeping**: compact, archive, terminate, pin/mute/snooze/note | `Ctrl+Shift+C`; rest missing | compact only |
| W10 | **Why is it in this state?** (`neil explain`) | CLI only | missing in GUI |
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

Default window 1400×900 (min 480×320). Responsive: `< 1100px` the inspector hides;
`< 760px` the rail narrows to 200px and hint labels / header meta drop. Help is a centered modal.

## 5. Interaction model

- **Modes**: `NORMAL` (keys are actions) · `INPUT` / `WIZARD` (keys are text; only `Enter`/`Esc`
  act) · `HELP` overlay. The footer badge always names the mode.
- **Keys** are read at window level (`use_window_event`), not from DOM focus — see log, it. 1.
- **Selection**: `j`/`k`/arrows, click, `g` (cycles needs-you queue). Selection auto-repairs when
  a session disappears (filter, archive).
- **Answers** go reducer → `Cmd::Answer{guard}` → orchestrator; the guard is issued at keypress
  and re-validated by the orchestrator. The GUI never writes to a PTY itself.
- **Feedback**: toast in the footer (right). Command failures are redacted before display.
- **Bindings**: `[[bind]]` actions now also accept `toggle_help`.

## 6. Backlog (≈45 min per iteration)

1. **Foundations** — *done, see log.* Input reliability, selection, tokens, top bar / footer,
   empty states, help, prompt bar, demo + screenshot harness.
2. **Answer loop & feedback** — toast with kinds (ok / warn / error) and timeout; "answered ✓"
   confirmation; needs-you prompt summary card above the terminal (extracted decision text,
   `y`/`n` buttons); `g` on empty queue feedback; clickable top-bar pills and filter chips;
   terminal auto-scroll to bottom + resize PTY to pane; fleet row secondary line (state · age).
3. **Wizard & command palette** — arrow/number selection of choices, default = first match,
   back step, validation inline; `Ctrl+P` palette over all actions + sessions (fuzzy);
   `/` text filter of the fleet.
4. **Inspector depth** — PR stage stepper (draft→merged), checks / problems badges, auto-merge
   and policy indicators, watchdog timeline, attention reasons, in-GUI `explain` trace
   (needs wider `PrView`; read-only).
5. **Session lifecycle** — archive / terminate with confirm, pin / mute / snooze / note overlay
   editing, collapsible groups and subtrees, archived drawer, context-% pill with warn threshold.
6. **Polish & scale** — event-driven refresh (bus instead of polling), virtualised fleet for
   100+ rows, scrollback, light theme, zoom, accessibility names, perf budget, visual
   regression diff in `ui-shots.sh`.

## 7. Screenshots

`scripts/ui-shots.sh` builds the GUI, runs it under Xvfb, drives it with xdotool and writes
`docs/screenshots/*.png`. Fleet shots use `neil demo` (feature `gui`): a throwaway temp-dir DB
seeded with sample sessions and canned terminal frames; no orchestrator loop, no sources, no PTY,
so every guard is `None` and nothing can be written.

| Shot | Shows |
|---|---|
| `01-empty` | real app, empty DB: onboarding in all three panes |
| `02-fleet` | demo fleet, first needs-you session auto-selected, prompt visible |
| `03-working` | `j j` keyboard navigation; session without terminal → "Connecting" |
| `04-click-select` | pointer selection |
| `05-next-needs-me` | `g` after a click (keys survive clicks) |
| `06-help` | `?` overlay generated from the keymap |
| `07-wizard` | `Ctrl+K`, typed `api`: step counter, filtered choices |
| `08-not-live-toast` | `i` on a non-live session → toast |
| `09-unread-filter` | `u`: chip active, board filtered |
| `10-narrow` | 1000×700: inspector hidden |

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
