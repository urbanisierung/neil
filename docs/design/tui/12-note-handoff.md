# 12 Note lane handoff (`tui10-note`, 2026-12-12)

Plan: [`12-activities-r3-plan.md`](12-activities-r3-plan.md) §2.5. Spec: [`12-activities-r2.md`](12-activities-r2.md) S5.
Kit and seam: [`12-kind-handoff.md`](12-kind-handoff.md).

## What exists

| Piece | Where |
|---|---|
| `ActivityKind::Note`, row `note` / `✎` / `a n`, `Direct`, `item: true`, not polled, never needs | `crates/neil-core/src/kind.rs` |
| `checklist::{parse, toggle, tally, first_url, title_of}` (pure) | `crates/neil-ui/src/checklist.rs` |
| `WebLink` and `BrowserLink::Web` (`https` only, a host, no user, no secret) | `crates/neil-ui/src/model.rs` |
| The kind: view, editor modal, line cursor, tick, spec helpers (`spec_of`, `text_of`) | `crates/neil-tui/src/views/lanes/kinds/note.rs` |
| `Snapshot::notes` (text of note rows, read with the snapshot), `Snapshot::note(id)` | `views/home/store.rs` |
| Find index reads the text (field `text`) | `views/lanes/find.rs` (`Index::build_with`) |
| Hints `NOTE_DETAILS`, `NOTE_EDIT`; `PICK_TOP` lists `n` | `crates/neil-ui/src/stage/keys.rs` |
| Demo row `Release checklist` (checklist with a link) | `apps/neil-desktop/src/demo.rs` |
| Tests | `neil-ui` `checklist` + `web_link_tests`, `neil-tui/tests/lanes_note.rs`, `typing.rs` row, `neil-core/tests/kinds.rs` |
| Docs | `docs/LANES.md` (kind table, Notes, status table, `a k`, `O`), `docs/PROJECTS.md`, `docs/CAPABILITIES.md` (`lanes.notes`), `CHANGELOG.md` |

## Decisions

- **Storage.** The text is `activity_spec` `{"text": "…"}`, local only. `spec_of` refuses a spec over
  4 KiB (escapes count) and any text `check_item_spec` calls secret-like (`password=…`, tokens,
  `https://user:pw@`): a note is not a vault. The editor shows `n of 4096 bytes` and the reason in words.
- **Save and edit** both are `Step::AddItem` (same key replaces title and text), so the executor, the
  allow-list and validation are the kind lane's, unchanged. The title is the first line with text, 80 characters.
- **Tick** is the same step with the toggled text. A tick the snapshot does not hold yet wins in
  `text_now` (until the next snapshot), so two quick `Space` presses both land.
- **Link.** `o` in Details opens the first `https://` address of the cursor line, else of the note, through
  `BrowserLink::Web` (new, shared) and the existing opener; `http`, `javascript:`, `file:`, user info and
  spaces are refused in `WebLink::new` and checked again by `checked_url`. In the Activities lane `o` and
  `Enter` only show the note (a note's target depends on the cursor, so a stray `Enter` never opens a page).
- **Details** use the kind's `pane` (title, tally, the text with a `›` cursor in a window of lines around it,
  the key hints). Plain text has no tally; all boxes ticked show `✓`; a note never sets `needs`.
- **`slack` (F6).** Verified: `Origin::Hidden`, no letter, no `adds()`, no derive path creates it; tests
  added in `neil-core/tests/kinds.rs`. `a k` is the picker's own entry "Start a Slack thread"
  (`Start::Slack`, a message to a channel, no row). `LANES.md` now says so (F7).
- **`O` (F7).** Removed from the docs. No key arm exists; wiring `GhPrChecksLinks` needs an async read and a
  list of links to choose from, which is its own feature (a PR's Details already name the failing check).

## Shared touch points changed

| File | Change |
|---|---|
| `neil-core/src/kind.rs` | One variant, one row, at the end. |
| `neil-core/src/capabilities.rs`, `docs/CAPABILITIES.md` | One entry `lanes.notes`; table regenerated. |
| `neil-core/src/plan.rs`, `project.rs` (tests only) | Tests that assumed "no item kind" or "every kind is derived". |
| `neil-ui/src/model.rs` | `BrowserLink::Web(WebLink)`: any lane that opens a URL from item data can use it (a `match` on `BrowserLink` gains an arm; `tests/cmds.rs` has one). |
| `neil-ui/src/stage/keys.rs` | `PICK_TOP` letters, `NOTE_DETAILS`, `NOTE_EDIT`. |
| `neil-tui/src/views/lanes/kinds/mod.rs` | `pub mod note;` and one arm in `view_of`. |
| `neil-tui/src/views/lanes/mod.rs` | `Msg::Note`, `State::note`, and one line each in `update`, `typing`, `key`, `paste`; `view.rs` `overlay`: one line. These are the hooks of a modal editor; `handoff` has the same five. |
| `neil-tui/src/views/lanes/find.rs`, `home/store.rs` | `Index::build_with(…, notes)` (`build` stays), `Snapshot::notes`, filled in `snapshot()`. |
| `neil-tui/Cargo.toml` | `serde_json` moved from dev-dependencies to dependencies (already in the binary). |
| `neil-tui/tests/typing.rs`, `cmds.rs` | One row at the end; one `match` arm. |
| `apps/neil-desktop/src/demo.rs` | One appended note row and its text. |

## Cut or deferred

- `Space` in the Activities lane is not a tick (it folds there); ticking is a Details key.
- A narrow lane (80 columns) shows `1/` of `1/3`: the status column gives up its last glyphs before the
  label's 12 cells. The tally is whole at 120 columns and up, and in Details at every size.
- No mouse in the editor and no click-to-tick; no rich text; no sync (by design).
- A failed save after the editor closed (a store error, not a validation error) shows in the status line and
  the text is not kept; validation (size, secret) runs before the editor closes, so it keeps the text.

## cascivo-tui kit gaps

- The status column takes `&'static str` glyph cells, so a number is drawn digit by digit from a table; a
  cell that owns a short string would remove that.
- A list/tree row has no per-row detail width: a narrow lane cuts the right end of a tally.
- No scroll-to-cursor for a pane of text lines; the note builds its own window of lines around the cursor.
- A multi-line field with a byte budget (not a character cap) and a live counter would replace the
  hand-made counter line.
