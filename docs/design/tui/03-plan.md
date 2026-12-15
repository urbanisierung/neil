# Neil as a TUI, round 3 of 3: analysis and plan (2026-12-10)

Base: [`01-study.md`](01-study.md) (facts, spike), [`02-evaluation.md`](02-evaluation.md)
(decisions E1-E10). Their tables are not repeated here.

## 1. Result in ten lines

1. cascivo-tui 0.2.1 fits as tree, layout, classes, theme and small widgets. It has no mouse,
   no external events, no paste, and builds the view twice per key. Neil owns the loop (E1).
2. Measured with that design: key to bytes 0.40 ms at 200x60 with 10k rows; same at 100k rows;
   terminal flood frame 0.64 ms. The view rebuild per draw costs 4 us when leaves share data.
3. Terminal panes: `neil-vt` grid painted in a leaf. No tmux (E2).
4. Reused: 19 backend crates, `neil-ui` minus `gui/` (90.5k lines + 1,149 tests), the CLI,
   the web surface. Rewritten: 17.7k lines of `gui/` as views in a new crate `neil-tui` (E3).
5. Keys: every action gets a legacy-terminal-safe default; kitty protocol restores the rest (E4).
6. CI: Xvfb/llvmpipe probes and screenshots go. Buffer snapshots, a PTY probe and a 20 MiB
   size gate replace them (E7).
7. Projects, accounts, AI-first creation, cloud send, prompts: a parallel core lane, CLI
   first, shown in the TUI after parity (E8).
8. Seven phases. Phase 0 is serial (one session). After it, up to five sessions run in parallel.
9. The GUI is frozen from phase 0 and removed in phase 5 in one change.
10. Open owner decisions: D1-D5 (sec. 8).

## 2. Rules for every task

- **H1 Tests first.** Each task starts with the failing test named in its row. A view task
  starts with its snapshot at 80x24, 120x40 and 200x60.
- **H2 No token, no secret.** Neil never reads a token. Nothing secret in logs, snapshots,
  panics or the screen. Demo data only (`neil demo` fixtures) in tests and docs.
- **H3 Nothing blocks the loop.** The loop thread receives, reduces, builds the view, draws.
  I/O goes through `AppHandle` jobs and returns as a message.
- **H4 A view never copies a collection.** Leaves hold `Arc`/`Rc` to model data.
- **H5 Own your files.** A session edits only the paths of its tasks. Shared registries
  (sec. 5) are changed by one line per area, in the slot phase 0 created.
- **H6 Every phase passes** `cargo fmt --check`, `clippy --workspace --all-targets -D warnings`,
  the test suite, the snapshot suite, the TUI probe and the size gate.
- **H7 Keyboard and mouse.** Every action has a key that works without the kitty protocol.
  Every clickable thing has a key. A click never answers a session.
- **H8 cascivo only through `neil_tui::ui`.** Missing features are built in Neil on ratatui.
  No upstream issue contains project details.

Models: **S** = sonnet (mechanical: mapping a model to a view, moving code, CI files).
**O** = opus (loop, input, renderer, terminal pane, data model, anything with concurrency).
Tasks marked **O+r** get a second opus review before merge.

## 3. New and changed crates

| Crate | Change |
|---|---|
| `crates/neil-tui` (new) | `rt/` (loop, input, hits, cursor, test driver), `ui/` (cascivo re-exports, tone map, components), `term/` (TermPane), `views/` (one module per area), `tests/snapshots/` |
| `crates/neil-ui` | `handle.rs` (`AppHandle`, moved from `gui/mod.rs`), cell fit in `stage/fit.rs`, cell charts in `chart.rs`, key defaults in `registry.rs`. `src/gui/` and `assets/` deleted in phase 5 |
| `apps/neil-desktop` | feature `tui` (default), `tui_launch.rs`, terminal `keyprobe`; `gui` feature, `detach.rs`, winit deleted in phase 5 |
| `crates/neil-core`, `neil-storage` | projects, activities, accounts, prompts (phase 6) |
| `crates/neil-termgrid`, `vendor/{anyrender_vello_gpu,blitz-net,blitz-shell}`, `tools/blitz-shot` | deleted in phase 5 |

`neil-tui/src` layout (fixed in phase 0 so lanes do not collide):

```
lib.rs            mod list only (phase 0 declares every module below, as stubs)
msg.rs            enum Msg { Rt(..), Line(..), Stage(..), Term(..), Lens(..), Layer(..), Dialog(..), Home(..) }
rt/               loop_.rs input.rs hits.rs cursor.rs wake.rs suspend.rs test.rs
ui/               mod.rs (cascivo prelude) tone.rs vlist.rs vtable.rs tree.rs split.rs scroll.rs
                  popup.rs palette.rs select.rs textarea.rs spinner.rs rich.rs chart.rs form.rs
term/             pane.rs input.rs select.rs find.rs
views/line.rs     views/left.rs  views/facts.rs  views/action_row.rs
views/stage/      triage.rs session.rs watched.rs pr.rs other.rs
views/lens/       queue.rs sessions.rs prs.rs workflows.rs feed.rs ledger.rs diary.rs
                  settings.rs artifacts.rs notices.rs allow.rs
views/layers/     menu.rs help.rs wizard.rs confirm.rs setup.rs
views/dialogs/    slack.rs organize.rs attach.rs feedback.rs capabilities.rs cloud_guide.rs
                  integrations.rs updates.rs memory.rs
views/home/       projects.rs project.rs plan.rs accounts.rs prompts.rs
```

## 4. Phases

### Phase 0: foundation (serial, one session, branch `stage/tui-p0`)

Goal: a `neil` binary that opens an empty TUI shell on real data plumbing, with the loop,
input, test driver, gates and module slots that every later lane builds on.

| ID | Task | Files | Tests first | Model |
|---|---|---|---|---|
| 0.1 | Move `GuiHandle` to `neil-ui/src/handle.rs` as `AppHandle`; `gui/` re-exports it. No behaviour change | `neil-ui/src/handle.rs`, `gui/mod.rs`, `neil-desktop/src/{wire,main}.rs` | existing suite green with and without `gui` | S |
| 0.2 | Crate `neil-tui`: manifest (`cascivo-tui =0.2.1`, `ratatui 0.30`), `lib.rs` with all module stubs, `msg.rs`, `ui/mod.rs` | `crates/neil-tui/**`, root `Cargo.toml`, `deny.toml` | crate builds; `cargo deny` clean | S |
| 0.3 | `rt::Loop`: wake channel (`std::sync::mpsc`), reader thread for crossterm events, one cached view per state change, draw coalescing (8 ms cap), quit path, panic hook that restores the terminal and prints through the redactor | `rt/loop_.rs`, `rt/wake.rs` | `TestLoop`: one view per message; N messages in a burst = one draw; zero wake-ups in 2 s idle; panic text is redacted | O+r |
| 0.4 | `rt::input`: key adapter crossterm -> `LogicalKey`/`KeyMods` (existing `keymap.rs`), kitty protocol detect + enable, bracketed paste (cap 512 KiB, ESC stripped), focus in/out, resize | `rt/input.rs` | table test: 142 registry chords x {legacy, kitty} -> expected action or "unreachable"; paste cap | O |
| 0.5 | `rt::hits`: hit map (widget regions + `LayoutOut.focus` rects), click, double click, wheel, drag capture, right click, optional motion | `rt/hits.rs` | port of the spike tests + drag capture + topmost-layer-wins | O |
| 0.6 | `rt::cursor`, `rt::suspend` (leave/enter alt screen for `$EDITOR` and full-screen hand-over), synchronized output | `rt/cursor.rs`, `rt/suspend.rs` | cursor request reaches the frame; suspend restores modes (PTY test) | O |
| 0.7 | `rt::test::TestLoop`: `press`, `type_text`, `paste`, `click`, `wheel`, `drag`, `resize`, `advance`, `snapshot(name)` (text grid + role layer, `UPDATE_SNAPSHOTS=1`) | `rt/test.rs`, `tests/snapshots/` | self-test: snapshot round trip, role layer stable across colour depths | O |
| 0.8 | `ui::tone` (tone -> role), `ui::vlist`, `ui::vtable` (styled cells, groups, marks, windowed), `ui::scroll`, `ui::split`, `ui::popup` | `ui/*.rs` | snapshots; perf test: 100k rows within 1.5x of 10k | O |
| 0.9 | Cell fit: `fit_cols(cols) -> Fit` next to the px entry | `neil-ui/src/stage/fit.rs` | class table at 79/80/99/100/139/140/199/200 cols | S |
| 0.10 | Launch: feature `tui` (default); `neil` with a tty runs the TUI in the foreground on `AppHandle`; no tty = headless as today; `--gui` keeps the old window while the feature exists | `neil-desktop/src/{main,tui_launch}.rs`, `Cargo.toml` | `assert_cmd` in a PTY: starts, shows the shell, `Ctrl+Q` exits 0, terminal modes restored | O |
| 0.11 | Shell view: Line placeholder, Left, Stage, Facts, action row at the four width classes; layer stack with `Esc` | `views/{line,left,facts,action_row}.rs` (frames only) | snapshots at 80x24, 120x40, 160x50, 200x60 | S |
| 0.12 | CI: `tui-probe` job (PTY driver: first frame, idle CPU, ctx switches, RSS, key-to-bytes, bytes/frame); criterion bench `neil-tui/benches/frame.rs` in `bench.yml` budgets; size gate 20,971,520 B for `--features tui,...`; snapshot suite in `check`. Old GUI jobs stay until phase 5 | `.github/workflows/{ci,perf,bench}.yml`, `scripts/tui-probe.sh`, `crates/neil-tui/benches/` | probe fails on an injected 5 ms sleep in `view`; size gate fails on a padded binary | S |
| 0.13 | Budgets measured on the CI runner, written to `docs/PERFORMANCE.md` (x 1.5, never raised) | `docs/PERFORMANCE.md`, `docs/BENCHMARKS.md` | - | S |

**Gate G0:** H6; `neil demo` opens in a PTY at 200x60 and 80x24; key-to-bytes p99 <= 1.5 ms;
idle wake-ups = 0; the loop thread makes no storage or network call (debug assertion on in
tests); every module slot of sec. 3 exists; the GUI still builds and passes its jobs.

### Phase 1: Stage core (branch `stage/tui-p1`)

Goal: triage and answering work end to end without a terminal pane.

| ID | Task | Files | Tests first | Model |
|---|---|---|---|---|
| 1.1 | Line: segments, chips, drop order by width, segments clickable | `views/line.rs` | snapshots at 4 widths; click on a segment dispatches its action | S |
| 1.2 | Triage: queue, head ("here because"), answer card, answer-safety rules, confirm bar | `views/stage/triage.rs`, `views/layers/confirm.rs` | answer key ignored right after typing; click never answers; snapshots | O |
| 1.3 | Left column: groups (repos, own groups), counts, marks, fold, pin | `views/left.rs`, `ui/tree.rs` | snapshots; keys and mouse fold/unfold | S |
| 1.4 | Focus panes: 1-3 panes by width class, split right, close, Tab order, border drag resize | `views/stage/mod.rs`, `ui/split.rs` | pane count per width class; drag resize clamps | O |
| 1.5 | Facts column / overlay | `views/facts.rs` | snapshots | S |
| 1.6 | Action row and key hints from the live registry; `.` object actions; right click = same list | `views/action_row.rs` | every shown key dispatches; no hint for an unreachable chord | S |
| 1.7 | Key defaults per E4 in the registry; golden file updated; terminal `neil keyprobe` | `neil-ui/src/registry.rs`, `tests/golden/registry.txt`, `neil-desktop/src/keyprobe.rs` | no default binding is unreachable in legacy mode | S |

**Gate G1:** H6; workflows W1-W3, W9-W11 of `docs/UX.md` pass as `TestLoop` scripts on demo
data; view build p99 <= 200 us at 2000 sessions.

### Phase 2: terminal pane (branch `stage/tui-p2`, parallel with 1, 3, 4)

Goal: a session terminal that is faster than the GUI one and correct.

| ID | Task | Files | Tests first | Model |
|---|---|---|---|---|
| 2.1 | `TermPane`: paint `Arc<Grid>`, row-hash skip, wide and combining glyphs, cursor, scrollback view | `term/pane.rs` | snapshots from recorded demo byte streams; proptest: pane cells == `VtEngine` cells | O+r |
| 2.2 | Terminal focus: keys via `termkeys.rs`, `Ctrl+g` prefix, `Ctrl+C` forwarded, paste rules, mouse forwarding when the app asked | `term/input.rs` | byte-exact table (keys x modes); prefix sequences; paste with and without bracketed mode | O |
| 2.3 | Resize: pane rect -> PTY size, 50 ms debounce | `term/pane.rs`, `views/stage/session.rs` | resize burst = one PTY resize | O |
| 2.4 | Text selection (drag, word, line), copy via OSC 52 on explicit action, find in scrollback, history search | `term/select.rs`, `term/find.rs` | selection over wide glyphs and wrapped rows; find highlights | O |
| 2.5 | Session pane: strip, shell tabs, look / not now, full-screen hand-over (`Ctrl+g z`) | `views/stage/session.rs` | snapshots; hand-over restores the screen | S |
| 2.6 | Flood pacing and probe: PTY output to bytes on the host | `rt/loop_.rs` (pacing hook from 0.3), `scripts/tui-probe.sh` | flood frame p99 <= 2 ms; output-to-frame p50 <= 10 ms in the probe | O |

**Gate G2:** H6; `claude`, `opencode`, `vim`, `htop`, `less` usable in a pane on Linux and
macOS (manual checklist, demo repo); flood frame p99 <= 2 ms; typing echo adds <= 1 frame
(8 ms) over the PTY.

### Phase 3: lenses and panes (branch `stage/tui-p3a`, `-p3b`; parallel with 1, 2, 4)

Goal: every list and object pane.

| ID | Task | Files | Tests first | Model |
|---|---|---|---|---|
| 3.1 | Lenses: queue, sessions (groups, marks, bulk, undo) | `views/lens/{queue,sessions}.rs` | snapshots; bulk act = one undo entry | S |
| 3.2 | PR pane and PRs lens (groups, approve with confirm pinned to head commit) | `views/stage/pr.rs`, `views/lens/prs.rs` | snapshots; own PR never approvable | S |
| 3.3 | Watched cloud pane, away card, hand-off; reply field | `views/stage/watched.rs`, `ui/textarea.rs` (wraps `lineedit`) | snapshots; `Alt+Enter` / `Ctrl+Enter` send; paste never sends | O |
| 3.4 | Workflow run / config change / Neil item panes; workflows lens | `views/stage/other.rs`, `views/lens/workflows.rs` | snapshots | S |
| 3.5 | Feed, ledger, diary lenses; cell charts | `views/lens/{feed,ledger,diary}.rs`, `ui/chart.rs`, `neil-ui/src/chart.rs` | snapshots; chart cells from fixed series | S |
| 3.6 | Artifacts, notices, allow-rules lenses | `views/lens/{artifacts,notices,allow}.rs` | snapshots | S |

3a = 3.1-3.3, 3b = 3.4-3.6.

**Gate G3:** H6; every lens of `stage/lens.rs` has a view and a snapshot at three sizes;
W4-W8 pass as `TestLoop` scripts.

### Phase 4: layers, settings, dialogs (branch `stage/tui-p4a`, `-p4b`; parallel with 1, 2, 3)

| ID | Task | Files | Tests first | Model |
|---|---|---|---|---|
| 4.1 | Menu / palette / find across objects | `views/layers/menu.rs`, `ui/palette.rs` | type narrows; Enter acts only on an arrow-chosen row | S |
| 4.2 | Help `?`, F1 how-do-I, capabilities | `views/layers/help.rs`, `views/dialogs/capabilities.rs` | generated from the registry; snapshot | S |
| 4.3 | New-session wizard, profile list, group picker | `views/layers/wizard.rs`, `ui/select.rs` | wizard steps as script | S |
| 4.4 | Setup, onboarding, safe mode banner | `views/layers/setup.rs` | no-config start; invalid config lists every error; summary shows file text before write | S |
| 4.5 | Settings lens: schema-driven form, search, save-on-edit + undo, layer lock notes | `views/lens/settings.rs`, `ui/form.rs` | coverage test: every schema key has a control | O |
| 4.6 | Integrations, updates drawer, memory (view; edit suspends to `$EDITOR`) | `views/dialogs/{integrations,updates,memory}.rs` | snapshots; suspend returns | S |
| 4.7 | Slack thread, organize, attach, feedback, cloud guide | `views/dialogs/{slack,organize,attach,feedback,cloud_guide}.rs`; ungate `neil-desktop/src/{naming,organize,summarise,slack_post,search_corpus,feedback_ai,cloud_guide}.rs` and `hub/` from `gui` | snapshots; desktop tests pass without `gui` | S |
| 4.8 | Notices and toasts in the shell; OS notifications unchanged; perf overlay `F12` | `views/action_row.rs`, `ui/popup.rs` | snapshot; rate cap | S |

4a = 4.1-4.4, 4b = 4.5-4.8.

**Gate G4:** H6; **parity checklist**: every row of the view map (E5) and every action in
`registry.rs` is reachable in the TUI (generated test: each action id dispatches from at least
one view without the `gui` feature).

### Phase 5: cutover and removal (branch `stage/tui-p5`, serial, after G1-G4)

| ID | Task | Files | Tests first | Model |
|---|---|---|---|---|
| 5.1 | Delete the GUI (list in sec. 7) | see sec. 7 | workspace builds; `cargo tree` has no dioxus/blitz/wgpu/vello/winit/fontconfig | S |
| 5.2 | CI: remove `release-ui`, GUI `features` matrix, `desktop-probe`, apt GUI packages; `release-build.yml` features `tui,web,keychain,plugins,os-notify`, per-target size budgets re-based | `.github/workflows/*.yml` | workflows lint; dry-run release build on 5 targets | S |
| 5.3 | Installers and launchers: no app bundle or `.desktop` window entry; `neil open`/deep links per D4 | `scripts/install.*`, `apps/neil-desktop/assets`, `docs/INSTALL.md`, `docs/DEEPLINKS.md` | `release-install-test.yml` green | S |
| 5.4 | Docs: rewrite `docs/UX.md` for cells; update README, `PERFORMANCE.md`, `BENCHMARKS.md`, `SHELLS.md`; mark GUI design docs as superseded; replace `docs/screenshots` with snapshot-derived text figures; `site/` copy | `docs/**`, `README.md`, `site/` | link check; `pages.yml` green | S |
| 5.5 | Release profile: drop GUI package overrides; re-measure size and set the final gate | root `Cargo.toml`, `perf.yml` | size gate | S |

**Gate G5:** H6 with the reduced CI; binary <= 20,971,520 B; no GUI dependency in
`Cargo.lock`; Windows build starts in Windows Terminal (CI smoke).

### Phase 6: projects and the rest of the product direction

Core lane (branch `stage/tui-p6-core`) can start at phase 0; it touches no TUI file. View
lane (branch `stage/tui-p6-views`) starts after G1 and the core lane.

| ID | Task | Files | Tests first | Model |
|---|---|---|---|---|
| 6.1 | Tables `project`, `activity`, `activity_event`; migration; activities derived from sessions, shells, PRs, Slack threads, watchers | `neil-storage`, `neil-core` | migration up/down; derivation from demo fleet | O+r |
| 6.2 | Discovery limited to configured `[[repos]]`; Unsorted with a suggested project | `neil-core`, `neil-desktop/src/cloud_source.rs` | nothing outside configured repos appears | O |
| 6.3 | Accounts: name + Claude config dir (+ gh dir); `claude auth status` check; per-repo default; per-activity account. No token is read | `neil-core/config/profile.rs`, `neil-desktop` | env of spawned commands; status parse; grep test: no credential file is opened | O+r |
| 6.4 | Cloud send: `claude -p --cloud <id>`, message on stdin, closed argv, queued off the loop | `neil-backend`, `neil-orchestrator` | argv shape; message never in argv or logs | O |
| 6.5 | `neil plan "<prompt>" --json`: closed step set, no tools, cost cap; nothing runs before Create | `neil-desktop/src/plan.rs`, `neil-core` | schema test; refusal of unknown steps | O |
| 6.6 | Terminal history on disk (0600, capped, redaction-neutral: raw bytes stay local), tail restored on reopen; plain terminal as an activity | `neil-backend`, `neil-storage` | reopen shows the tail; cap holds; file mode | O |
| 6.7 | Saved prompts (`~/.config/neil/prompts/`), variables, `Ctrl+P` paste into the focused terminal or reply field; never sends | `neil-core`, `term/input.rs`, `ui/palette.rs` | paste ends without newline; bracketed when enabled | S |
| 6.8 | Home: project tree in the Left column, Unsorted, file by key or drag; project view | `views/home/{projects,project}.rs`, `views/left.rs` | snapshots; drag files an activity | S |
| 6.9 | New project from a prompt: plan checklist, confirm, Create; "create empty"; add activity | `views/home/plan.rs` | script: nothing spawned before Create | S |
| 6.10 | Accounts and prompts views; add-account opens a `TermPane` running `claude auth login` | `views/home/{accounts,prompts}.rs` | snapshot; the pane's output is not logged | S |
| 6.11 | Watchers (command: argv, >= 15 s, 64 KB cap, rising edge; PR; Slack thread) as activities | `neil-subscribe`, `views/home/project.rs` | interval floor; rising edge only | O |

**Gate G6:** H6; the seven activity kinds appear under a project on demo data; AI-first
creation runs nothing before Create; `rg` gate: no read of a credential path in the workspace.

## 5. Shared files and how lanes stay apart

| Shared thing | Rule |
|---|---|
| `neil-tui/src/lib.rs`, `msg.rs` | Complete after 0.2. Later lanes do not edit them; each area has its own `Msg` sub-enum in its module |
| View registry (`views/mod.rs`: area -> `fn view`, `fn update`) | One line per area, pre-declared in 0.2 pointing at stubs |
| `neil-ui/src/registry.rs` | Only 1.7 (key defaults) and 6.x (new actions, appended at the end) |
| Snapshots | `tests/snapshots/<area>/`; a lane writes only its area |
| `Cargo.toml`/`Cargo.lock` | New dependencies only in phase 0 and 6.1; other lanes add none |
| Workflows | Only 0.12 and 5.2 |

Merge order: each lane rebases on `stage/tui-p0` after G0 and merges into `stage/tui` (the
integration branch). `main` receives `stage/tui` after G5.

## 6. Order and parallel work

```
S0  stage/tui-p0        ████ (serial; gate G0)
S1  stage/tui-p1            ████ Stage core
S2  stage/tui-p2            █████ terminal pane
S3a stage/tui-p3a           ███ lenses, PR, watched
S3b stage/tui-p3b           ███ other panes, feed/ledger/diary
S4a stage/tui-p4a           ███ menu, help, wizard, setup
S4b stage/tui-p4b           ████ settings, dialogs, ungating
S6c stage/tui-p6-core   ████████ projects core, accounts, plan, cloud send (from day one)
S5  stage/tui-p5                  ██ cutover (after G1-G4; serial)
S6v stage/tui-p6-views            ███ home views (after G1 + S6c)
```

| Session | Branch | Tasks | Model | Needs |
|---|---|---|---|---|
| S0 | `stage/tui-p0` | 0.1-0.13 | opus (0.1, 0.2, 0.9, 0.11-0.13 delegated to sonnet) | - |
| S1 | `stage/tui-p1` | 1.1-1.7 | opus for 1.2, 1.4; sonnet rest | G0 |
| S2 | `stage/tui-p2` | 2.1-2.6 | opus | G0 |
| S3a | `stage/tui-p3a` | 3.1-3.3 | sonnet; opus for 3.3 | G0 |
| S3b | `stage/tui-p3b` | 3.4-3.6 | sonnet | G0 |
| S4a | `stage/tui-p4a` | 4.1-4.4 | sonnet | G0 |
| S4b | `stage/tui-p4b` | 4.5-4.8 | sonnet; opus for 4.5 | G0 |
| S6c | `stage/tui-p6-core` | 6.1-6.7, 6.11 | opus | none (start with S0) |
| S5 | `stage/tui-p5` | 5.1-5.5 | sonnet, opus review of 5.1 | G1-G4 |
| S6v | `stage/tui-p6-views` | 6.8-6.10 | sonnet | G1, S6c |

At most six sessions at once (S1, S2, S3a, S3b, S4a or S4b, S6c). S4a and S4b may run in
sequence in one session if capacity is short.

## 7. Removal list (phase 5)

Code:

- `crates/neil-termgrid/`
- `crates/neil-ui/src/gui/` (37 files, 17.7k lines, 63 tests), `crates/neil-ui/assets/neil.css`,
  feature `gui` and its dependencies (dioxus-native, blitz-*, anyrender, wgpu, vello, taffy,
  stylo, parley, winit)
- `crates/neil-ui`: `zoom.rs`, the px entry of `stage/fit.rs`, CSS class names in view-models
  that no cell view reads, `perf.rs` GUI counters
- `crates/neil-vt`: `VtPainter`/`VelloPainter`; `html.rs` only if `web.rs` no longer needs it
  (checked in 5.1; `model.rs:865` and `search.rs:172` still name it)
- `crates/neil-ui`: `render.rs` HTML and `chart.rs` SVG only if `web.rs` no longer needs them
- `apps/neil-desktop`: feature `gui`, the 33 `cfg(feature = "gui")` sites in `main.rs`,
  `detach.rs`, winit `keyprobe`, `demo.rs` parts that drive the window (the fleet generator stays)
- `vendor/anyrender_vello_gpu/`, `vendor/blitz-net/`, `vendor/blitz-shell/` (`vendor/vt100` stays)
- `tools/blitz-shot/`
- `spikes/blitz-term`, `egui-grid`, `hybrid-grid`, `listscroll`, `vello-rows`, `wgpu-grid`,
  `results-r1-llvmpipe.txt`, `run.sh` (keep `termgrid` as workload and `tui-cascivo` until G2,
  then remove both)
- Root `Cargo.toml`: `exclude` entry for `tools/blitz-shot`; release profile overrides for
  naga, usvg, image decoders, fontconfig, x11-dl, subsecond and other GUI-only packages;
  workspace dependencies only the GUI used; `deny.toml` exceptions for them

Scripts and CI:

- `scripts/ui-shots.sh`, `sidebar-shots.sh`, `before-after.sh`, `before-after-compose.sh`,
  `gui-mem.sh`, `gui-mem.py`, `perf-probe.sh`, `stage-probe.sh`, `perf-baseline.sh` (GUI
  parts), `alloc-study.sh`/`.patch` if GUI-bound (check in 5.1). `web-shots.cjs` stays while
  the web surface stays.
- `ci.yml` jobs `release-ui`, GUI part of `features`, `libfontconfig1-dev` in `check`
- `perf.yml` job `desktop-probe` (Xvfb, llvmpipe, xdotool, imagemagick, 48,758,784 B gate)
- `release-build.yml`: GUI features, Linux GUI apt packages, GUI size budgets

Docs and assets:

- `docs/screenshots/` (168 PNG, 31 MB)
- App icons, `.desktop` file and bundle metadata in `apps/neil-desktop/assets` (per D4)
- Marked superseded, kept as history: `docs/design/native/*`, `term-paint.md`,
  `gui-memory.md`, `cascivo-blitz-eval.md`, `session-terminals-eval.md`, `alloc-study.md`,
  `sidebar*.md`, `right-sidebar.md`, GUI parts of `perf-2026-12.md`, `size-*.md`

Not removed: every backend crate, `neil-ui` models and tests, the CLI, `web.rs`,
OS notifications, plugins, workflows, subscriptions, `site/`, `examples/`.

## 8. Owner decisions

| # | Question | Recommendation |
|---|---|---|
| D1 | Terminal panes in-process (`neil-vt`) instead of the reshape's tmux + external terminal? | Yes (E2). tmux dropped |
| D2 | Key defaults of E4 (`Ctrl+K` palette, `Ctrl+N` new, `1`-`8` lenses, `Ctrl+g` terminal prefix, `Alt+Enter` send)? | Yes; all rebindable |
| D3 | One process (schedules stop when the TUI quits) or daemon + client? | One process now; `neil --headless` for always-on; daemon after G5 if wanted |
| D4 | Deep links and launcher entries: keep a `.desktop`/bundle that opens `neil` in the user's terminal, or CLI only? | CLI only (`neil open <link>`); revisit on request |
| D5 | Rename `neil-ui` -> `neil-app` and `apps/neil-desktop` -> `apps/neil` after cutover? | Yes, as one mechanical PR after G5 |

## 9. Risks

Listed with mitigations in [`02-evaluation.md`](02-evaluation.md) E10 (R1-R9). The three that
can move the plan:

1. **cascivo-tui is young (R1).** The plan uses it narrowly and pins it. If an update breaks
   or it stalls, `neil_tui::ui` is replaced by plain ratatui without touching views' logic.
2. **Key delivery in legacy terminals (R2).** Gate in 0.4 and 1.7: no default binding may be
   unreachable. If the owner's terminal lacks the kitty protocol, the legacy defaults are the
   daily keys; they must be good, not a fallback.
3. **Parity volume (R6).** 30+ views. The models and 1,149 tests carry over; the generated
   parity test (G4) is the measure, not a manual list.

## 10. Open points

- Real-terminal latency (host emulator parse and paint) is not measured. Phase 0 probe
  measures to the PTY only. A typometer-style check on the owner's terminal is manual.
- Windows: ConPTY mouse and paste behaviour need a smoke test in phase 0 (0.10), not phase 5.
- `web.rs` still renders terminal HTML. Whether the web surface keeps a terminal view decides
  whether `neil_vt::html` stays (5.1).
- Image protocols inside panes (kitty graphics, sixel) are out of scope; full-screen hand-over
  covers the need.
- The reshape's proposal page describes a window. It needs a cell version before phase 6
  views start (part of 6.8).
