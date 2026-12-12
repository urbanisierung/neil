# 14 · cascivo-tui 0.3.0 upgrade (lane tui12-cascivo)

Branch `stage/tui12-cascivo`. cascivo-tui goes from `=0.2.1` (vendored, patched) to `=0.3.0`
(crates.io, no patch). Upstream closed our running issue
[cascivo/cascivo#352](https://github.com/cascivo/cascivo/issues/352) with PR #353; the 0.3.0
CHANGELOG lists a fix or a new API for every item we reported.

## What changed here

- `crates/neil-tui/Cargo.toml`: `cascivo-tui = "=0.3.0"`. Root `Cargo.toml`: the
  `[patch.crates-io]` line for cascivo-tui is gone. `vendor/cascivo-tui/` is deleted.
- `rt/loop_.rs`: the new `Dispatch::Prefix` variant goes to the same branch as `Unhandled`.
  Neil binds no key sequences, so it never comes.
- `ui/theme.rs`: `Tone` and `merged()` are gone. The merged-PR purple is
  `theme::MERGED = Role::Custom(0)`, set by `theme::app_colors` (in `pick` and in the snapshot
  theme). Status cells are `(&str, Role)` now.
- `views/lanes/handoff.rs`: the handoff card may be 100 columns wide (was clamped to 64).
- `term/select.rs`: `osc52` cuts the text on a char boundary and then calls the kit's
  `clipboard_copy` (our base64 code is gone). The limit is the kit's `OSC52_MAX` (74,994
  bytes; was 100,000). The sequence ends with ST, not BEL.
- `ui/spinner.rs`, `ui/rich.rs` (empty slots) are deleted. `neil_tui::ui` re-exports the
  kit's `spinner`, `spinner_frame`, `Spinner`, `rich`, `Run`, `hyperlink`, `clipboard_copy`,
  `OSC52_MAX`.

## Gap table

"Fixed upstream" means 0.3.0 has the fix or API. "Workaround removed" says what we did with
our own code.

| # | Gap we reported | Fixed upstream? | Workaround removed? |
|---|---|---|---|
| 1 | Border title ignores an explicit border colour (vendor patch) | yes | yes: vendor copy and `[patch]` deleted |
| 2 | No anchored overlay `Placement::At` (vendor patch) | yes | yes: vendor copy deleted; `Placement::At` is the kit's |
| 3 | Wrapped text loses leading spaces | yes | yes (there was no code, the indent was lost). Snapshots now show the indents the views asked for |
| 4 | Modal width classes stop at `w-64` | yes (`w-N` to 512) | yes: handoff card clamp 64 → 100 |
| 5 | Closed role set; no app colour for "merged" | yes (`Role::Custom`, `Theme::with_custom`) | yes: `Tone` removed. New gap A below (16 colours) |
| 6 | OSC 52 copy / OSC 8 links missing | yes | partly: `osc52` uses `clipboard_copy`; we keep the cut-to-limit (gap F) |
| 7 | Spinner, styled runs missing | yes | yes: empty slots deleted, kit re-exported |
| 8 | Key hints that fit the width | yes (`fit_hints`, `hint_bar`) | no: our `hints::fit` is in `neil-ui`, which has no renderer dependency on purpose; it also keeps any `Esc…` hint, not only pinned ones |
| 9 | Status line with prioritised right segments | yes (`statusline`) | no: new gap B (fixed raised background, left text only truncates) |
| 10 | Multi-line text field | yes (`textarea`) | no: ours runs on `neil_ui::lineedit` (undo/redo, word moves); new gap C |
| 11 | Byte budget and live counter | yes (`max_bytes`, `byte_counter`) | no: our budget is the stored size (escaped JSON), not raw bytes; new gap D |
| 12 | Windowed list/table, tree, split, scroll view, select, list-detail, diff block | yes | no: Neil's versions paint rows with a closure (mixed glyph columns, two-line rows) and route mouse/keys through Neil's own loop; new gap E. Adoption needs the loop change below |
| 13 | Status/badge cell one column; tree row status as `&'static str`; tail that never truncates; secondary text | yes (`list_rows`, `Row`, `TreeNode::secondary/suffix`) | no: belongs to item 12 (our tree/list painters) |
| 14 | Scroll-to-cursor for a text pane | yes (`scroll_view_following`) | no: belongs to item 12 |
| 15 | Filter input that owns typed keys; text owner in dispatch | yes (`filter`, `keys::route`) | no: Neil's loop (`rt/loop_.rs`, plan E1 option C) does its own routing (`text_key`) |
| 16 | Key sequences with a which-key popup | yes | no: same reason as 15 |
| 17 | Host sections before the kit's keymap help | yes (`App::help`, `help_sections`) | no: same reason as 15 (our help is `help_with`) |
| 18 | Mouse hit map, paste, focus events, hardware cursor, event loop with waker | yes | no: same reason as 15 (`rt/hits.rs`, `rt/loop_.rs`) |
| 19 | Context menu per row kind | yes (`context_menu`, `List::on_context`) | no: our `ui/popup.rs` is on our own hit layers (item 18) |
| 20 | Theme: keep the terminal background, runtime switch | yes (`with_transparent_bg`) | not needed: Neil picks `terminal`/`light` at start |

### Decision: Neil keeps its own loop for now

Rows 12-19 are all "fixed upstream, not adopted". The kit's runtime now has what made us
write our own (waker, coalesced draws, mouse hit map, text owner, paste). Moving Neil onto
the kit's `Runtime` would let us delete `rt/hits.rs`, most of `ui/` and `text_key`, but it
touches every view and every interaction test. That is its own lane, not a version bump.
Recommended next lane: "adopt the cascivo runtime", one lane per group (loop + mouse first,
then lists/tree, then text fields).

## Snapshot review

All diffs were read; all are intended.

- Indents now kept (gap 3): Instances card (`lanes_instances/card_*`), note details and the
  activities preview (`lanes_note/*`), the empty Sessions lens (`lens/sessions_empty_80x24`),
  the usage card (`lanes_usage/card_*`). At 80x24 the indented "one more session" line now
  wraps; the test checks for the phrase without the time.
- Handoff card wider (gap 4): `lanes_handoff/*` (80x24 too: 74 columns instead of 64).
- 16-colour role layer (gap 5): `lanes_status/status_16_80x24` shows `?` (light blue is no kit
  role at 16 colours) where it showed `d` (magenta).

## Checks

`cargo fmt`, `clippy -D warnings`, `cargo test -p neil-tui` (snapshots), `-p neil-ui`
(golden), `--workspace` and the site tests: all green. No schema change.

Headless probe, `scripts/tui-probe.sh target/release/neil --cols 80 --rows 24`: ok. First
frame 52 ms, key p99 0.69 ms, PTY p99 1.12 ms, 1,744 B/frame, idle CPU 0.33 %, 13.3 ctx/s,
RSS 32 MB. (On a debug build the probe misses its budgets as it always does; by hand the
debug binary draws, moves on `j` and restores the terminal on `Ctrl+Q`.)

No migration in this lane.

## Upstream issue (not filed)

`gh api repos/cascivo/cascivo/issues` is refused for this session (the repository is not
enabled, and attaching it was denied). The text below is ready to post as a new issue in
cascivo/cascivo. It has no project details.

---

**Title:** cascivo-tui 0.3.0: follow-up findings after #352

**Body:**

Thanks for 0.3.0. Every item of #352 is covered. These are the gaps we met while upgrading.

**A. `Role::Custom` cannot set its fallback per depth or per theme**

A violet app colour becomes light blue at 16 colours, because `to_16` picks by hue:

```rust
let t = Theme::default().with_custom(0, (0xa3, 0x71, 0xf7))
    .quantize(ColorDepth::Ansi16);
assert_eq!(t.color(Role::Custom(0)), Color::LightBlue); // expected: Magenta
```

Also, the slot has one RGB for every palette, so a colour tuned for a dark theme stays after a
switch to a light theme. Ask: an optional per-depth override (for example
`with_custom_at(n, rgb, ansi256, ansi16)`), and a per-palette value, or a hook that runs on
`Cmd::SetTheme`.

**B. `statusline` always paints `bg-surface2 px-1`, and the left text only truncates**

There is no way to use it as a plain footer on the screen background, and the left side
cannot hold key hints that drop whole (`fit_hints`) in the space the segments leave. Ask: a
class override (or a plain variant), and `statusline_hints(hints, segs)` that fits the left
hints into the width left over.

**C. `textarea` has no undo/redo and no word moves**

`Ctrl+Z` / `Ctrl+Y`, `Alt+←/→` (word moves) and `Ctrl+W` (delete word) are expected in a
multi-line editor. Ask: an undo stack and word-wise moves/deletes.

**D. `max_bytes` / `byte_counter` count raw UTF-8 bytes only**

When the stored form is different (for example JSON with escapes, where `"` costs 2 bytes),
the app needs its own measure. Ask: `max_by(|s: &str| -> usize)` on `textarea`/`input`, and
`byte_counter_with(used, max)`.

**E. `vlist` / `vtable` / `tree` rows are only `Vec<Cell>`, one line high**

A row that paints its own glyph columns, or a row two lines high, cannot be expressed.
The selection marker `› ` is fixed too. Ask: a row painter
`|i, area, buf, cx, selected|`, an optional row height, and a way to turn off or change the
marker.

**F. `clipboard_copy` returns `None` over `OSC52_MAX`**

A long selection is then not copied at all. Ask: `clipboard_copy_truncated(text)` that cuts
on a char boundary and says that it cut.

**G. New `Dispatch` / `Cmd` variants break exhaustive matches**

`Dispatch::Prefix` and `Cmd::ToggleHelp` were breaking changes. Ask: `#[non_exhaustive]` on
these enums so that later variants are not breaking.

**H. Small doc issue**

`crates/cascivo-tui/CHANGELOG.md` still ends with an `## Unreleased` section that says "Not
yet: hex colors, margins, absolute overlays, async `Cmd`". 0.2.0 and 0.3.0 added some of
these.

---
_Generated by [Claude Code](https://claude.ai/code)_
