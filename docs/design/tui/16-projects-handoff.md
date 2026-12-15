# 16 Projects: handoff (lane tui14-projects, part 2, 2026-12-12)

Part 2 of [15](15-projects-handoff.md): project threads. Claude Code Projects still have no
public API or CLI; nothing is read from claude.ai, no token, no compliance API. A thread is a
claude.ai session link the user pastes.

## Checked

`claude --help` (2.1.346): `--cloud [description|session_id|url]` creates a cloud session or
attaches to one by session id or `claude.ai/code` URL; `--teleport [session]` resumes by id or
link. Neil passes the validated **id** (already what `follow_cloud` does), never the pasted text.

## Done

| Item | Where |
|---|---|
| Strict link parser `session_links_in` (https, host `claude.ai`, session id ends the path; `?query` / `#fragment` dropped; no project or routine link, no lookalike host) | `neil-core` `claude_ai.rs` |
| Project choice `pick` (filter name, else exactly one project listing the repo; else none), `only_repo`, tag id helpers | `neil-core` `claude_projects.rs` |
| Link kind `project` (`other_id` = `project:<name>`), `set_project_tag` (one per row), `project_tags`. **No migration**: `links.kind` has no CHECK, kinds are checked in Rust | `neil-storage` `links.rs` |
| `Orchestrator::follow_thread(csid, ThreadHow::{Cloud,Teleport}, ThreadHint)`: finds or makes the cloud row (`state in_cloud`, `prompt_sha thread-link` so discovery never archives it), tags it, emits `session.thread_linked`; teleport = `follow_cloud(Teleport)` | `neil-orchestrator` `project_thread.rs` |
| Menu rows + modal field (`TextUse::Thread`), `Cmd::FollowThread` (class Out in the safety table), label, drive job | `neil-ui` `stage/menu.rs`, `stage/text_field.rs`, `actions.rs`, `view.rs`; `neil-tui` `views/stage/drive.rs` |
| Board: `Overlay::project` (from the tag) wins over the repository match when the project is still declared | `neil-board`; `neil-desktop` `wire.rs` reads tags once per board read |
| "linked to" line ignores a `project` link | `neil-ui` `stage/links.rs` |
| Docs, changelog | `docs/PROJECTS.md`, `CHANGELOG.md` |

## Decisions

- **Cloud = a row, no process.** `claude --cloud <id>` refuses to run without `-p` (see
  `Confirm::Attach`), so "follow as cloud row" starts nothing; messages use `send_cloud`.
- **`Enter` on the row opens the field** (I7); the field's `Enter` commits. Nothing runs on a
  typed word.
- **Tag only when clear.** Ambiguous or no match: untagged, no prompt. The repository comes from
  the session in focus and the Left column filter, never from claude.ai.
- A row with `[[project]]` of one repository gets that repository, so a teleport has a checkout.
- Existing row for the same claude.ai id is reused (and retagged), never duplicated.

## Not done

- No clipboard read: the person pastes into the field (terminal paste or `Ctrl+V`).
- Tags are not editable from the lanes; re-pasting the link with another filter retags.
- The archived-row cache of the board does not key on the tag (an archived row shows a new tag
  after its next change).
- Pasting a link anywhere else (Left column, prompt) is not recognised; only the field.
- Real project URL shape is still unknown (see 15).
