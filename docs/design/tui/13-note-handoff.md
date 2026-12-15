# 13 Note lane handoff (`tui11-note`, 2026-12-12)

Follows [`12-note-handoff.md`](12-note-handoff.md). Rules: [`12-activities-r3-plan.md`](12-activities-r3-plan.md).

## What changed

| Piece | Where |
|---|---|
| Note sync engine: render and parse the markdown file, three-way compare, conflict copy, atomic write. File I/O only. | `crates/neil-core/src/note_sync.rs` |
| Config `[notes] sync_dir` (off when unset; absolute or `~/…`), the user layer only | `config/schema.rs` (`NotesCfg`), `narrow.rs`, `validate.rs`, `docs.rs` (explain entry), `hot.rs` (restart), `capabilities.rs` (`lanes.notes` now lists section `notes`) |
| The poll: every 3 s on a blocking thread; applies imports to the database; sends bus event `notes.synced` | `apps/neil-desktop/src/note_sync.rs`, started in `main.rs` |
| The window reloads on `notes.synced` (same path as `service.state`) | `neil-tui/src/views/home/mod.rs` |
| Settings view: section "Notes" | `neil-tui/src/views/lens/settings.rs` |
| Mouse in the editor: click, wheel, click on a box | `kinds/note.rs` (`mouse`, `click`, `box_hit`), `ui/textarea.rs` (`cell`, `scroll_by`), `lanes/mod.rs::mouse` (one early return), `neil-ui/src/checklist.rs` (`box_span`, `box_mark`) |
| 80-column row bug: a count like ` 2/5` is never cut, the title is | `neil-tui/src/ui/tree.rs` (`is_tally`) |
| Docs | `docs/LANES.md` (Notes, "Note sync folder"), `docs/CONFIG.md`, `docs/CAPABILITIES.md`, `docs/neil.schema.json`, `CHANGELOG.md` |

## Tests

- `neil-core` `note_sync::tests`: round trip, database edit to file, external edit picked up, both changed (file wins, app wins) with a conflict copy, new file becomes a note once, file of another machine, archived note not revived, removed file stays removed, secrets / empty / big / hidden / non-markdown files, symlink not followed, state file.
- `neil-core/tests/notes_cfg.rs`: off by default, absolute path, a later layer cannot set it.
- `neil-desktop` `note_sync::tests`: database to file to database round trip through a real `Db`.
- `neil-tui/tests/lanes_note.rs`: click places the caret, click on a box ticks and unticks (and Ctrl+Z undoes it), the wheel scrolls and clicks follow the scroll, the count at 80 columns. Snapshot `lanes_note/count_80x24.snap`; `activities_80x24.snap` now shows `1/3`.
- Other snapshots that changed only because of the new Settings section: `settings/*`.

## Decisions

- **File format.** Front matter `id` (the note key), `title` (JSON string, informational), `updated` (RFC 3339 UTC); the body is the note text as it is, so the checklist is `- [ ]`. The body is the truth: the title is read from the text, a changed front matter `title` is ignored.
- **Three-way compare.** The memory of the last synced text (a hash) is `<data_dir>/note-sync.json`, never in the synced folder, so two machines do not share one memory. If it is lost, every difference counts as a conflict and both texts are kept.
- **Last writer.** File time is `max(front matter updated, mtime)`. The database has no edit time for a text-only change (`updated_at` moves only with the title), so the time Neil saw the change is used. A tie inside one poll (3 s) goes to the app. The older text becomes `<id>.conflict-<time>.md` (written first, then the other side is overwritten).
- **No deletes.** Neil never removes a file. An archived note keeps its file and is not revived. A deleted file is not written again until the note changes in Neil.
- **Safe reads.** Regular `*.md` only (no symlinks, no dot files, at most 16 KiB). Imports pass the same size and secret check as the editor (`check_item_spec`) and `activity_spec_put` again. New notes from files are Unsorted.
- **No migration.** The sync memory is a JSON file; the database schema is unchanged.
- **Config.** User layer only (a repository `neil.toml` cannot start a sync), applies on restart. Neil does not forbid a path inside a checkout: the user chose it.
- **Click on a box.** A click on the `[`, the mark or the `]` of a line that starts on that visual row. A wrapped continuation row never ticks. The tick is one editor edit (undo works). A click on the Details pane is not mouse-aware yet.
- **Tally rule.** `is_tally` is a shape test (at most 6 cells, digits, `/`, spaces). Other kinds' status columns still give up their last glyphs at 80 columns, as before.

## Follow-ups

- Two Neil instances with the same `sync_dir` both poll. They agree through the files, but a leader check (as `kinds/poll.rs`) would halve the work.
- A watcher on file events (`notify`) would cut the 3 s delay; the poll was chosen to avoid a dependency and platform differences.
- Notes made in a project are filed Unsorted when they come from a file; the front matter could carry a project name.
- Click and wheel in the Details pane of a note (line cursor, box tick).
- Show a note sync problem (a refused file, a failed pass) in the status line; today it is only in the log.
