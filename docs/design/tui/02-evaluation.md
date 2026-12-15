# Neil as a TUI, round 2 of 3: evaluation (2026-12-10)

Base: [`01-study.md`](01-study.md). This round decides. Each decision names the options, the
choice and the reason. Numbers are from the study (sec. 2) unless tagged **[E]** (estimate).

## E1. cascivo-tui: use it, but Neil owns the loop

| Option | Result |
|---|---|
| A. `cascivo_tui::run` as shipped | Not possible: no mouse, no external wake-up, no paste, `ctrl+c` always quits, two views per key (G1-G3, G5, G6). |
| B. cascivo's `Runtime` in a Neil loop | Mouse and wake-ups could be added outside, but `Runtime` hides the focus rects, still builds the view twice per key and still swallows `ctrl+c`. |
| **C. Neil loop on cascivo's public parts** (`Node`, `layout::render`, `keys::dispatch`, `Focus`, `Theme`, widgets) | Works today with 0.2.1, no patch. Measured 0.26 ms key-to-buffer, 0.40 ms key-to-bytes at 200x60 with 10k rows. |
| D. Plain ratatui, no cascivo | Fastest (0.14 ms), but no tree, no class strings, no theme roles shared with `site/`. Against the owner decision. |

**Choice: C.** cascivo supplies the view tree, layout, class vocabulary, theme and the small
widgets. Neil supplies the loop, input routing and every large or interactive component.

What cascivo is used for, and where Neil builds on ratatui instead:

| Need | Source |
|---|---|
| Tree, layout, classes, `narrow:` variants | cascivo `Node`, `col`, `row`, `layout::render` |
| Theme roles, colour depth | cascivo `Theme` (+ Neil tone -> role map) |
| Tabs, button, one-line input, progress, sparkline, status bar, key hints, toast, modal frame | cascivo widgets |
| Short lists (menus, pickers under ~500 rows) | cascivo `list`/`table` |
| Event loop, wake channel, draw coalescing, suspend/resume | **Neil** `rt::Loop` |
| Mouse: capture, hit map, click, wheel, drag, hover | **Neil** `rt::hits` + `LayoutOut.focus` rects |
| Paste, kitty keyboard protocol, focus events | **Neil** `rt::input` |
| Key scopes, sequences, rebinding | **Neil**: existing `registry.rs`/`keymap.rs`/`stage/keys.rs` |
| Hardware cursor | **Neil**: leaf records a cursor request; loop calls `Frame::set_cursor_position` |
| Windowed list and table with styled cells | **Neil** `VList`, `VTable` |
| Tree (projects -> activities), split panes, scroll view, anchored popup, palette, select, text area, spinner, styled text runs, OSC 8 links, OSC 52 copy | **Neil** leaves on ratatui |
| Terminal pane | **Neil** `TermPane` (E2) |
| Headless test driver | **Neil** `TestLoop`, modelled on cascivo's `TestApp` |

Rules for the dependency:

- Pin `cascivo-tui = "=0.2.1"`. An update is its own PR with the snapshot suite as the gate.
- All cascivo imports go through one module (`neil_tui::ui`). Every Neil component is a
  `Widget` over `(Rect, &mut Buffer)`, so it does not depend on cascivo's tree. If cascivo
  stalls, option D is a contained change: replace `ui` (layout + ~12 small widgets,
  [E] 1.5k lines).
- Missing features are built in Neil. No upstream issue carries project details.

Per-draw view rebuild: accepted. A view is ~4 us when leaves share data (`Arc`, `Rc`). The
rule that makes it true: **a view never copies a collection.** Lint: no `Vec<String>` built
from board data inside `view`; enforced by a perf test (E7).

## E2. Terminal panes: `neil-vt` grid in a leaf. Not tmux

| Option | For | Against |
|---|---|---|
| **A. In-process: `Orchestrator::vt_grid_at` -> `TermPane` leaf** | Reuses the pump, probes, decision detection, scrollback, search, `termkeys.rs`. 0.3 ms paint, 0.64 ms flood frame. Works on Windows. One code path for cloud CLI, local claude, opencode, shells. | Terminal inside a terminal: inner apps see Neil's capabilities, not the host's (images, kitty graphics do not pass). |
| B. tmux server, Neil shows `capture-pane` | Survives everything. | No Windows. A second emulator and a second key path. Probes would read tmux, not `neil-vt`. The reshape chose it because the GUI terminal was slow; that is no longer true. |
| C. Hand the screen over (suspend Neil, attach) | Exact host terminal behaviour. | Neil's Line, notices and keys vanish while attached. |

**Choice: A.** History and restart: the existing `pty-holder` keeps local sessions across a
Neil restart; the plan adds a disk log so history survives a reboot (owner requirement,
phase 6). C is offered as an action ("open full screen", `Ctrl+g z`): cheap, and it covers
image protocols. tmux is not needed.

Details:

- `TermPane` paints `Arc<Grid>` rows; row hashes skip unchanged rows before the buffer write
  ([E] halves F2 for typing workloads). ratatui's diff does the rest.
- Size: the pane's cell rect is the PTY size. Resize is debounced (50 ms) and sent through the
  orchestrator.
- Input in terminal focus: crossterm `KeyEvent` -> `LogicalKey` -> `termkeys.rs` -> bytes.
  Mouse is forwarded when the inner app asked for it (`InputModes.mouse`), SGR encoding.
  Paste is forwarded bracketed only when the app enabled it; ESC stripped; cap 512 KiB (as today).
- Cursor: the host cursor is placed at the VT cursor when the pane has terminal focus.
- Synchronized output (DEC 2026) around each Neil frame when the host supports it: no tearing.
- Draw pacing: a PTY wake marks the pane dirty; the loop draws at most once per 8 ms. A flood
  costs one 0.64 ms frame per 8 ms.

## E3. Code layout: new crate `neil-tui`; `neil-ui` stays as the toolkit-free core

- `crates/neil-tui` (new): loop, input, components, views. Depends on `neil-ui` (models),
  `neil-vt`, `neil-orchestrator`, `cascivo-tui`, `ratatui`. No tokio in the loop thread.
- `crates/neil-ui`: keeps `stage/`, `views/`, `actions.rs`, `registry.rs`, `keymap.rs`,
  `lineedit/`, `termkeys.rs` and the 1,149 tests. `src/gui/` is deleted at cutover. A rename
  to `neil-app` is cosmetic and waits until after cutover (it touches every file).
- `GuiHandle` moves out of `gui/` into `neil-ui/src/handle.rs` as `AppHandle` (same fields).
  Both front ends use it until cutover. This is the one shared-file change and goes first.
- Cell fit: `stage/fit.rs` gets a second entry point that takes columns instead of px.
  Classes: compact <100 cols, narrow 100-139, mid 140-199, wide >=200. Minimum 80x24.
- Tone names map to cascivo roles in one table (`neil_tui::ui::tone`). Marks stay shapes plus
  words, so 16-colour and `NO_COLOR` terminals lose nothing.
- Charts: `chart.rs` gets a cell output (braille/blocks) next to the SVG one; SVG stays only
  while `web.rs` uses it.
- `apps/neil-desktop`: `neil` with a tty starts the TUI in the foreground. No detach. Without
  a tty it runs headless as today. Feature `tui` (default on) replaces `gui`.

Reused vs rewritten, in lines:

| Bucket | Lines | Fate |
|---|---|---|
| Backend crates (19) | ~104k | reused unchanged |
| `neil-ui` feature-free src | 90.5k | reused; small additions (cell fit, tone map, cell charts, `AppHandle`) |
| `neil-ui` tests | 56k | reused |
| `neil-desktop` CLI/headless/web | ~32k | reused; launch glue rewired |
| `neil-desktop` gui-gated logic (naming, organize, summarise, slack_post, search_corpus, feedback_ai, cloud_guide, hub) | ~12k | reused; ungated, `gui::` types replaced by `AppHandle` types |
| `neil-ui/src/gui` | 17.7k | **rewritten** as `neil-tui` views ([E] 12-15k) |
| `neil-termgrid`, vendored Blitz crates, `tools/blitz-shot`, GUI scripts | - | removed |

## E4. Keys

Principles: every action has one binding that works in a legacy terminal. With the kitty
keyboard protocol (asked for at start, used when the terminal confirms) the current chords
work as they are. No binding uses `Ctrl+M/I/H/[`. `neil keyprobe` becomes a terminal probe
that prints what arrives and which bindings are unreachable.

Changes to the default map (all rebindable, registry stays the single source):

| Action | Today | TUI default | With kitty protocol also |
|---|---|---|---|
| Menu / palette | `,`, `Ctrl+P`, `Ctrl+Shift+Space` | `,`, `Ctrl+K` | `Ctrl+Shift+Space` |
| New session / new project | `Ctrl+K` | `Ctrl+N` | |
| Lenses: queue, sessions, PRs, workflows, feed, ledger, diary, settings | `Alt+G/S/R/O/F/L/D`, `Ctrl+,` | `1`..`8` outside text fields; `Alt+letter` kept | `Ctrl+,` |
| Home (projects) | - | `0`, `Alt+H` | |
| Send line | `Ctrl+Enter` | `Alt+Enter` | `Ctrl+Enter` |
| Enter terminal focus | `Alt+Enter`, `Alt+T`, click | `Enter` on a terminal pane, `Alt+T`, click | |
| Leave terminal focus | `Ctrl+Shift+T` | `Ctrl+g` then `g` sends a literal `Ctrl+g` | `Ctrl+Shift+T` |
| In terminal focus: menu, look, not now, copy, paste, full screen | `Ctrl+Shift+Space/L/N/C/V` | `Ctrl+g` then `Space`/`l`/`n`/`c`/`v`/`z` | the `Ctrl+Shift` chords |
| Paste saved prompt | - | `Ctrl+P` | |
| New terminal, new local Claude | - | `Ctrl+T`, `Ctrl+L` | |
| Split right, close pane, facts column | `Alt+V/C/B` | same | |
| Undo | `Ctrl+Z` | same (raw mode delivers it) | |
| Quit | window close | `Ctrl+Q`; `q` outside text and terminal focus, with confirm when sessions run | |
| Zoom | `Ctrl+=/-` | removed (the terminal zooms) | |

`Ctrl+g` is the only prefix key and exists only in terminal focus, where single keys belong to
the inner app. Everywhere else the rule "no modes, no chords" holds. `Ctrl+C` in terminal
focus goes to the inner app. Outside it does nothing destructive (hint: "Ctrl+Q quits").

Mouse: left click = focus + select; click on a selected row or a button = act; double click =
open; wheel = scroll under the pointer (selection stays); drag on a pane border = resize; drag
in a terminal pane = select text (or forwarded when the app asked for mouse; `Shift` forces
selection); right click = the object's action list (same as `.`); click on a Line segment or
chip = its action. Hover: only a row highlight, and only when the terminal reports motion
cheaply (any-motion mode is requested just while the pointer is over a list). Every clickable
thing is also reachable by key (existing rule).

## E5. Screen map

At 200x60 (wide):

```
 Line: 3 wait · oldest 4m │ fleet 5 moving 2 review │ acct demo │ 5h 62% · 7d 31% │ chips
┌ Left (30) ────┐┌ Stage (grow) ─────────────────────────────────┐┌ Facts (44) ─────┐
│ Projects      ││ Triage | Focus panes (1-3, split) | Lens      ││ state, repo,    │
│  ▸ demo-a  ●2 ││                                               ││ branch, PR,     │
│  ▾ demo-b     ││  session pane = strip + TermPane              ││ checks, usage,  │
│    ◆ cloud    ││  PR pane, watched pane, workflow pane ...     ││ why here        │
│    ▣ term     ││                                               ││                 │
│  Unsorted  3  ││                                               ││                 │
└───────────────┘└───────────────────────────────────────────────┘└─────────────────┘
 Action row: keys that work now (from the registry)                        notices
```

- compact (<100): one column. Left and Facts are overlays (`Alt+B`, `0`). One pane.
- narrow (100-139): Left 26 + Stage. Facts overlay. Up to 2 panes.
- mid (140-199): Left + Stage + Facts 36. Up to 2 panes.
- wide (>=200): as drawn. Up to 3 panes.
- Layers (menu, palette, help, wizard, confirm bar, dialogs) are overlays; `Esc` closes one layer.

How each current view maps:

| Today | TUI | Component |
|---|---|---|
| Line (32 px bar) | row 0, segments drop by priority as today | `stage/line.rs` -> `views/line.rs` |
| Triage | Stage default; head says why; answer card | `VList` + card |
| Session pane | strip row + `TermPane` + shell tabs | `TermPane`, cascivo `tabs` |
| Watched cloud pane, away card, hand-off | log list + reply field + actions | `VList`, `TextArea` |
| PR pane, PRs lens | grouped table; checks, reviews, diff stat | `VTable` |
| Workflow run / config change / Neil item panes | text + step list | `VList` |
| Lenses: queue, sessions, PRs, workflows, feed, ledger, diary | full Stage; grouped, marks, bulk | `VTable`/`VList` |
| Settings lens | schema-driven form, search, save-on-edit + undo | form leaves |
| Artifacts, notices, allow rules lenses | lists | `VList` |
| Menu / palette / find | centred overlay, type to narrow | `Palette` |
| Help `?`, F1 how-do-I | overlay, generated from the registry | `ScrollView` |
| New-session wizard, profile list, group picker | overlay steps | cascivo `modal` + `Select` |
| Setup, onboarding, safe mode | full screen plan (5 lines), banner | `views/setup.rs` |
| Integrations hub | list + detail | `VList` |
| Updates drawer | right overlay | `VList` |
| Memory overlay | `ScrollView`; edit = suspend to `$EDITOR` | |
| Slack thread, organize, attach, feedback, capabilities, cloud guide | dialogs | modal + leaves |
| Charts | braille/block charts | `Chart` leaf |
| Facts column | right column / overlay | card |
| Terminal find, history search | pane footer field; matches highlighted | `TermPane` |
| Perf overlay | `F12`: frame ms, bytes/frame, wake count | |
| Zoom | removed | |
| OS notifications, web surface, CLI | unchanged | |
| New: Home (projects, Unsorted), project view, add activity, plan checklist, accounts, prompts | Left column + Stage | `Tree`, `VList` |

## E6. Process model: one process now

`neil` in a terminal = TUI plus all services, as the GUI process is today. Quit: local
sessions stay alive under their holders (existing); cloud sessions are remote anyway; watchers,
subscriptions and workflow schedules stop with the process. The quit confirm says so. A second
`neil` attaches nothing: the existing single-instance lock answers "already running".
`neil --headless` keeps running services without a UI.

A daemon plus thin client would let schedules run with no UI and allow several TUIs. It is a
larger change to `wire.rs` and every `AppHandle` hook. Deferred; listed as an owner decision
in the plan (D3).

## E7. Budgets and gates

Same rule as before: budget = measured baseline x 1.5, set once in phase 0 on the CI runner,
never raised. Starting values from the spike:

| Gate | Spike | Budget |
|---|---|---|
| Key -> frame bytes, 200x60, 10k rows (p99) | 0.45 ms | 1.5 ms |
| Same with 100k rows | 0.30 ms (buffer) | 1.5 ms (proves O(viewport)) |
| Terminal flood frame 168x56 (p99) | 0.98 ms | 2 ms |
| View build, any screen in the demo fleet of 2000 (p99) | 6 us | 200 us |
| Bytes per frame, one-row move | 5.0 KB | 8 KB |
| First frame, `neil demo` in a PTY | - | 150 ms; 400 ms with 2000 sessions [E], fixed in phase 0 |
| Idle: wake-ups of the UI thread | 0 | 0 per second with no input and no output |
| Idle CPU / ctx switches | - | 0.75 % / 14 per s (kept from the GUI probe) |
| RSS, `neil demo` 2000 sessions | 32 MB (spike) | 120 MB [E] (GUI gate: 321 MB) |
| Binary size, release, all features | 18.9 MB headless today + ~0.8 MB | 20,971,520 B (GUI gate: 48,758,784 B) |

Screenshots are replaced by buffer snapshots: plain text of the cell grid plus a compact style
layer (role names, not RGB), at 80x24, 120x40 and 200x60, from `neil demo` data. Stored under
`crates/neil-tui/tests/snapshots/<area>/`. `UPDATE_SNAPSHOTS=1` rewrites them. They are small
text files, diff in review, run in the normal test job, need no Xvfb.

## E8. Product direction: parity first, projects in parallel

- The TUI reaches parity with the Stage UX first, so the GUI can go.
- The reshape's core work (tables `project`/`activity`/`activity_event`, discovery limited to
  `[[repos]]`, accounts, `neil plan`, cloud send, prompts) has no UI dependency. It runs as a
  parallel lane from day one, CLI first.
- The Left column is built in phase 1 with the existing groups (repos, own groups). It becomes
  the project tree when the core lane lands. No view is built twice.
- From the reshape, dropped for the TUI: tmux, the external-terminal attach, the read-only
  preview. The in-app terminal replaces all three. Kept: disk history, paste box, saved prompts.

## E9. Rules check

| Rule | In the TUI |
|---|---|
| Neil never reads tokens | Unchanged. Account add opens a `TermPane` running `claude auth login`; Neil checks `claude auth status` only. |
| No clear-text secrets | Panic hook restores the terminal, then prints through the redactor. Logs never go to stdout/stderr while the TUI runs. Alt screen leaves no residue in the host scrollback. OSC 52 copy only on an explicit copy action. |
| Nothing blocks the UI loop | The loop thread does: receive, reduce, view, draw. All I/O via `AppHandle` jobs; results come back as messages. Debug builds assert no storage/network call on the loop thread. Output is one buffered write per frame. |
| Multi-contributor safe | Per-area modules and message enums; shared registries are pre-declared in phase 0 (plan sec. 5). |
| Public repo | Snapshots and tests use `neil demo` fixtures only. |
| Answer safety, confirm bar, paste never sends | Model rules in `neil-ui`; unchanged. Mouse: a click never answers; it selects, the confirm bar acts. |

## E10. Risks

| # | Risk | Mitigation |
|---|---|---|
| R1 | cascivo-tui is weeks old; API may move or stall | Exact pin; single import module; option D fallback (E1) |
| R2 | Legacy terminals lose chords | Legacy-safe default for every action; kitty protocol when present; `neil keyprobe`; test that no default uses an unreachable chord |
| R3 | Terminal in terminal: wide glyphs, emoji width, ambiguous-width disagreements between host and `neil-vt` | Width table shared (`unicode-width` as ratatui uses it); snapshot cases with wide and combining glyphs; full-screen hand-over (E2 C) as escape |
| R4 | Slow links (SSH): 25 KB flood frames | 8 ms draw cap; frames are skipped, not queued; `--fps` option |
| R5 | Windows console: mouse and kitty protocol vary; `portable-pty` ConPTY | Windows Terminal is the target; CI smoke on windows; legacy `conhost` documented as limited |
| R6 | Parity is large (30+ views) | Models and tests are reused; views are thin; snapshot per view; lanes in parallel |
| R7 | Schedules stop when the TUI quits (the GUI ran in the background) | Quit confirm says it; `neil --headless`; daemon is owner decision D3 |
| R8 | Deep links, `.desktop`/app bundle, installers assume a window | `neil open` stays; launcher entries run `neil` in the user's terminal or are dropped (D4) |
| R9 | Two front ends alive during the move | GUI frozen at phase 0 (fixes only); cutover removes it in one phase |
