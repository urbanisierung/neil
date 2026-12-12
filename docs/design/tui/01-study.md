# Neil as a TUI, round 1 of 3: study (2026-12-10)

Owner decision: Neil becomes a terminal UI. All features stay. The current UX concepts stay,
adapted to cells. Speed and keyboard first; the mouse must work. UI library: `cascivo-tui`.
The GUI stack (Blitz/dioxus-native, wgpu, `neil-termgrid`, CSS) goes once the TUI has parity.

This round collects facts. Round 2 ([`02-evaluation.md`](02-evaluation.md)) decides. Round 3
([`03-plan.md`](03-plan.md)) plans.

Origin tags: **[M]** measured this round (`spikes/tui-cascivo`, 4-core Xeon 2.3 GHz, root
release profile); **[R]** read in this repo; **[C]** read in the cascivo repo (`cascivo-tui`
0.2.1, crates.io); **[D]** from the reshape docs on `stage/reshape-study`; **[E]** estimate.

## 1. cascivo-tui 0.2.1: what it is [C]

| Item | Fact |
|---|---|
| Size, age | 5.1k lines src (8.1k with tests). First release 2026-11-14. Two releases. MIT. MSRV 1.88. |
| Dependencies | `ratatui 0.30` (feature `crossterm_0_29`) only. No tokio. `#![forbid(unsafe_code)]`. |
| Model | Elm-style: `App { init, update(Msg) -> Cmd, view(&self) -> Node<Msg>, keys() -> Keymap }`. |
| View tree | `Node` = `Col` / `Row` / `Leaf(Box<dyn Widget<M>>)`. Own flex-like layout. Tailwind-like class strings (`"grow border p-1"`), parsed once per distinct string (per-thread cache). A bad class is an error panel, never ignored. |
| Theme | 15 colour roles, several themes, colour depth from `NO_COLOR`/`COLORTERM` (truecolor, 256, 16, none). Same role names as `cascivo-html`/`cascivo-web` (which `site/` uses). No shared component code. |
| Widgets | text, heading, card, button, input (one line), list, table, tabs, progress, sparkline, statusbar, keyhints, modal, toast. |
| Commands | `None, Quit, Msg, Batch, Tick, SetTheme, NextTheme, PrevTheme, Focus, FocusNext, FocusPrev, Task(FnOnce() -> M + Send)`. A `Task` runs on a new OS thread per task. |
| Loop | `run()` owns the terminal (`ratatui::try_init`) and blocks in `crossterm::event::poll`. Draws only on events, ticks and task results. No frame cap. |
| Tests | `TestApp`: headless driver (`press("ctrl+k")`, `type_text`, `advance(ms)`, `resize`, `render() -> String`, `cell(x, y)`, `assert_snapshot(name)` with `UPDATE_SNAPSHOTS=1`). 131 tests in the crate. |
| Roadmap | Changelog 0.2.0 lists as not yet done: select, tree, textarea, command palette, spinner, hex colours, margins, mouse, async `Cmd`. |

### 1.1 Gaps, verified in code [C]

| # | Gap | Evidence |
|---|---|---|
| G1 | **No mouse.** No `EnableMouseCapture` anywhere. `Runtime::step` handles `Resize` and key `Press`; every other event is dropped. No hit test. | `src/runtime.rs:161-178` |
| G2 | **No external events.** Only `Cmd::Task` (one result per thread) and one-shot `Tick`. The task channel is private. PTY output, the event bus, timers of other threads cannot wake the loop. | `src/runtime.rs:448-510` |
| G3 | **`view()` is built per draw and per key.** `Runtime::key` builds the view and the keymap to dispatch; `draw` builds them again. No dirty tracking. | `src/runtime.rs:210`, `:345` |
| G4 | `list`/`table` take owned `Vec<String>` per `view`. They paint only the window, but the app pays the allocation for every row, every frame. Rows are one plain string: no styled spans, no free scrolling. | `src/widgets/list.rs` |
| G5 | No paste event (`Event::Paste` dropped; bracketed paste never enabled). | `src/widgets/input.rs:61` |
| G6 | `ctrl+c` always quits, before any dispatch. A terminal pane cannot receive it. | `src/runtime.rs:201-208` |
| G7 | Keymap: single chords. No sequences, no scopes. Key repeat events are ignored by `Runtime`. No kitty keyboard protocol. | `src/keys.rs` |
| G8 | No hardware cursor position or shape. No suspend/resume of the terminal (for `$EDITOR`). | no `set_cursor` in `src/` |
| G9 | Overlay placement: centre and bottom-right only. No anchored popup. | `src/node.rs` `Placement` |
| G10 | Missing components Neil needs: tree, text area, select, palette, split panes, scroll view, spinner, styled text runs, links. | changelog |

### 1.2 What makes it usable anyway [C]

- Every piece is public and separable: `layout::render(&Node, Rect, &mut Buffer, &Theme,
  focused) -> LayoutOut { focus: Vec<(id, Rect)> }`, `keys::dispatch`, `Focus`, `Theme`, the
  widgets. `Runtime` and `run` are thin layers on top.
- `Widget::render(&self, area: Rect, buf: &mut Buffer, cx: &RenderCx)` hands a leaf the raw
  ratatui buffer. Any ratatui widget or hand-written cell loop fits in a leaf.
- `LayoutOut.focus` returns the outer rect of every node that has an id. That is a hit map for
  free for all built-in widgets.
- `Node<M>` is an owned `'static` value. A loop can keep the last view and reuse it for the
  next event.

So Neil can own the loop and the terminal and use cascivo for tree, layout, classes, theme
and the small widgets. The spike does this.

## 2. Spike: `spikes/tui-cascivo` [M]

Screen 200x60: tab row, 30-col sidebar list, main list (10,000 rows), 50-col detail card,
status bar. 400 samples after 20 warm-up runs. Bytes are what ratatui's diff plus the crossterm
encoder write for one frame.

| # | Case | mean | p99 | Note |
|---|---|---|---|---|
| A1 | cascivo `list`, 10k rows: `view()` only | 1121 us | 1303 us | 10k `String`s per build |
| A2 | cascivo `Runtime::draw` | 1445 us | 1592 us | |
| A3 | cascivo `Runtime`: key `j` -> step + draw | 3050 us | 5224 us | two views per key (G3) |
| A3' | A3 at 100k rows | 28.7 ms | 48.0 ms | RSS 173 MB |
| B1 | `VList` leaf: `view()` only | 4 us | 6 us | ~20 nodes |
| B3 | cascivo `Runtime` + `VList`: key `j` | 413 us | 517 us | |
| C1 | Neil `Loop` + `VList`: key `j` -> buffer | 260 us | 300 us | one view per change |
| C1' | C1 at 100k rows | 254 us | 300 us | O(viewport) |
| D1 | raw ratatui, same screen, no tree | 141 us | 163 us | floor |
| E1 | C1 + `Terminal::draw` (diff + encode) | 399 us | 447 us | 5.0 KB/frame |
| E2 | E1 with page down (whole list changes) | 389 us | 433 us | 4.3 KB/frame |
| F1 | VT feed, 1-3 coloured lines | 32 us | 81 us | `neil-vt` over `vendor/vt100` |
| F2 | VT pane 168x56: paint to buffer | 295 us | 331 us | |
| F3 | VT pane flood: feed + view + diff + encode | 639 us | 977 us | 24.7 KB/frame, full scroll |
| G1 | mouse click on a row -> buffer | 274 us | 462 us | 57 hit regions |

Other: release binary of the spike 823,776 B. Peak RSS 32 MB (10k rows, VT included).
`cargo test`: 5 tests pass (click selects and focuses; click focuses a cascivo built-in by its
layout rect; wheel scrolls without moving the selection; one view per change; paste and an
external message arrive). `--interactive` ran in a real PTY at 200x60 with mouse capture and
bracketed paste on and left the terminal clean (exit 0).

Reading:

1. **The per-draw view is not the cost. The data put into it is.** With shared data and a
   windowed leaf, a view build is 4 us. cascivo's layout and paint add about 120 us over raw
   ratatui at this size.
2. A whole key-to-bytes frame is **0.4 ms**. A 60 Hz frame has 16.7 ms. The terminal emulator
   that shows Neil is the slow part now, not Neil.
3. The VT pane needs no damage tracking: ratatui's buffer diff sends only changed cells. A
   full-scroll flood frame is 0.64 ms and 25 KB.
4. cascivo's own `list`/`table` are fine for short lists (menus, sidebars under ~500 rows).
   Every list fed from the board needs the windowed leaf.
5. Mouse, paste and external wake-ups work in a Neil-owned loop with ~250 lines on top of
   cascivo's public API.

Not measured: a real terminal's parse and paint time, SSH, Windows console, IME.

## 3. The repo today [R]

### 3.1 Crates

| Crate | Lines | GUI deps | For the TUI |
|---|---|---|---|
| `neil-core` | 28.0k | none | reuse |
| `neil-orchestrator` | 15.3k | none | reuse. Owns one `VtEngine` per session; `vt_grid_at(id, back) -> Arc<Grid>`, `generation()` |
| `neil-backend` | 7.3k | none | reuse (`portable-pty`, cloud CLI, local claude, opencode, holder) |
| `neil-storage` | 6.8k | none | reuse |
| `neil-workflow` | 6.6k | none | reuse |
| `neil-vt` | 6.4k | none | reuse. `html.rs` stays only if `web.rs` uses it; `VelloPainter` goes |
| `neil-plugin` | 6.3k | none | reuse (wasmtime) |
| `neil-runner` | 6.0k | none | reuse |
| `neil-github`, `-bridge`, `-board`, `-rules`, `-subscribe`, `-anu`, `-narro`, `-tools`, `-update`, `-schema`, `-tls` | 19.9k | none | reuse |
| `neil-termgrid` | 0.8k | anyrender, fontique, skrifa, fontconfig | **remove** |
| `neil-ui` | 165.6k | only `src/gui/` (17.7k, feature `gui`) | keep 90.5k feature-free src + 56k tests (1,149 tests); **remove `gui/`** |
| `apps/neil-desktop` | 44.1k | feature `gui` (winit, 33 cfg sites in `main.rs`) | keep CLI/headless/web; rewire launch |

No crate other than `neil-termgrid`, `neil-ui/gui` and `neil-desktop/gui` pulls a GUI
dependency (checked against `Cargo.lock`). There is no ratatui or crossterm in the lock file.

### 3.2 `neil-ui` without `gui/`

- `stage/` 41.3k: the Stage reducer and view-models (Line, Triage, Focus panes, lenses, menu,
  layers).
- Top level 34.4k: `actions.rs` (pure `reduce(&mut UiState, Action, &ReduceCtx) -> Vec<Cmd>`),
  `registry.rs` (action specs, 142 default chords, golden test), `keymap.rs`, `model.rs`,
  `view.rs`, `setup.rs`, `wizard.rs`, `palette.rs`, `shells.rs`, `updates.rs`,
  `termkeys.rs` (keys, paste, wheel -> xterm bytes).
- `views/` 12.7k: settings, ledger, workflows, PRs, diary, feed as rows and detail.
- `lineedit/` 0.9k: the one text editor.

Things in there that are pixel or web shaped: `stage/fit.rs` width classes in CSS px
(compact <900, narrow, mid, wide >=1600), CSS tone names, HTML strings (`render.rs` for
`web.rs`), SVG paths in `chart.rs`.

### 3.3 The seam

- `reduce` is pure. `gui/app.rs::exec(Cmd)` runs commands against `Arc<Orchestrator>`.
- `GuiHandle` (`gui/mod.rs:336`, inside the gated module): `Arc<dyn Fn>` hooks plus
  `Arc<Orchestrator>`, `EventBus` (tokio broadcast), a tokio `Handle`. Built in
  `neil-desktop` `wire.rs`/`main.rs`. All DB and board reads already go through
  `spawn_blocking`.
- Threads: tokio multi-thread runtime; orchestrator on `neil-orch`; PTY output pump on
  `neil-orch-pump`; one writer thread per PTY.
- `neil` without a display already runs headless (all services plus `web.rs`). `neil` with a
  display detaches a GUI child (`detach.rs`).
- Local sessions already run under `neil pty-holder`: they survive a Neil restart; the holder
  keeps the last 1 MB of output (`docs/LOCAL.md`).

### 3.4 Screens today (model file -> GUI file)

Line, Triage/queue, session pane (terminal, strip, facts), watched cloud pane, PR pane,
workflow/config/Neil-item panes, lenses (queue, sessions, PRs, workflows, feed, ledger, diary,
settings, artifacts, notices, allow rules), menu/palette, help and F1, new-session wizard,
setup/onboarding/safe mode, integrations, updates drawer, memory, Slack thread, organize,
charts, attach, feedback, capabilities, cloud guide, perf overlay, zoom. Each has its model in
`stage/` or `views/` or a top-level module and a thin mapping in `gui/`.

### 3.5 Keys today

142 default chords. Many use `Alt+letter`, `Ctrl+Shift+letter`, `Ctrl+Enter`, `Ctrl+,`.
In a terminal without the kitty keyboard protocol: `Ctrl+Shift+x` equals `Ctrl+x`;
`Ctrl+Enter` equals `Enter`; `Ctrl+,` is not sent; `Alt+x` arrives as `ESC x` (macOS Terminal
needs "Option as Meta"); `Ctrl+M/I/H/[` equal Enter/Tab/Backspace/Esc. Key names are already
platform-neutral strings, so a crossterm adapter is small.

### 3.6 CI and scripts tied to the GUI

- `ci.yml`: jobs `release-ui` and `features` install wayland/x11/gtk3/fontconfig. `check`
  installs `libfontconfig1-dev` for `neil-termgrid`.
- `perf.yml` `desktop-probe`: Xvfb, llvmpipe, xdotool; GUI size gate 48,758,784 B;
  `perf-probe.sh` (first frame 1000 ms, idle CPU 0.75 %, RSS 321 MB, 14 ctx switches/s);
  `stage-probe.sh`.
- `release-build.yml`: features `gui,web,keychain,plugins,os-notify` on 5 targets, per-target
  size budgets, Linux apt packages.
- `bench.yml`: generic (budgets, headless size +3 % gate, criterion).
- Scripts: `ui-shots.sh` (1,013 lines, screenshot gate), `sidebar-shots.sh`,
  `before-after*.sh`, `gui-mem.*`, `perf-probe.sh`, `stage-probe.sh`. `tools/blitz-shot`.
  `docs/screenshots`: 168 PNG, 31 MB.
- Headless binary today: 18,856,328 B (`docs/design/size-2026-12.md`).

## 4. Product direction to fold in [D]

From `docs/design/reshape/*` and `proposal.html` (`stage/reshape-study`):

- **Projects** group **activities** of seven kinds: cloud Claude, local Claude, terminal,
  opencode, PR, Slack thread, watcher. Home lists projects by last activity. New tables
  `project`, `activity`, `activity_event`; `project_id NULL` = Unsorted.
- **Discovery** only for configured `[[repos]]`. Discovered sessions land in Unsorted with a
  suggested project.
- **AI-first creation**: `neil plan "<prompt>" --json` returns typed steps from a closed set;
  a checklist is shown; nothing runs before Create.
- **Accounts**: name + Claude config dir (+ optional gh config dir). Login happens in a
  terminal running `claude auth login`. Neil only checks `claude auth status`.
- **Cloud send**: `claude -p --cloud <id>`, message on stdin.
- **Terminals**: history kept across restarts; paste box; saved prompts in
  `~/.config/neil/prompts/`, one-key paste, never auto-Enter. The reshape picked tmux plus the
  user's own terminal (E1) because the GUI terminal was slow. That reason is gone in a TUI
  (sec. 2, F3).
- Nine shortcuts: palette, new project, terminal, local Claude, open, send, paste prompt,
  settings, back.

## 5. Rules that carry over [R]

Neil never reads a token. No secret in clear text (`Secret` type, shared redactor). Closed
command shapes, no shell, cleared environment. No side effect on a repo without an explicit
owner action. Nothing blocks the UI thread; idle work is zero. Data dir 0700, DB and logs
0600. Size gates are never raised. Public repo: demo data only in tests, snapshots, docs.
Answer safety: an answer key acts only after a non-typing key; confirm bar for outward acts;
paste never sends.

## 6. Questions for round 2

1. Use cascivo's `Runtime` or own the loop? (G1-G3, G5, G6)
2. Terminal panes: `neil-vt` grid in a leaf, or tmux?
3. Where does the TUI code live, and what happens to `neil-ui`?
4. Keys: how do 142 chords survive a legacy terminal?
5. Which budgets replace the GUI gates?
6. Projects first or parity first?
7. One process or daemon plus client?
