# Artifacts: the claude.ai artifacts your sessions made

Status: implemented 2026-12-05 (drawer key `Shift+W`; shots 270-272). Scope: desktop GUI. All names in shots are demo data.
Deviations: the drawer has no unread count or top-bar chip; quick look shows in the drawer body
(`j`/`k` scroll) and refuses a symlink; the window reloads rows with each Feed reload and on a profile switch.

## Source (what works, what does not)

Checked in the shipped CLI 2.1.337 (static strings, nothing called with a login):

| Interface | Lists artifacts? | Usable by Neil |
|---|---|---|
| `list_cloud_sessions` / `get_cloud_session` (Route A, `cloud-api.md`) | no: the row mapper copies a fixed field list; `external_metadata.artifacts` is not in it | — |
| `get_cloud_session_transcript` (Route A, already used) | yes, per session: the transcript holds the `Artifact` tool calls and their results | **yes** (the user's own CLI login; Neil reads no token) |
| Local transcripts `~/.claude/projects/*/<id>.jsonl` (the ledger reads them) | yes, per session, same content | **yes** (files only, no process) |
| stream-json `system/session_metadata.artifacts` (`url,title,favicon,kind,updated_at`) | yes, per session, only to the SDK host of that process | read when present in a transcript |
| `/artifacts` slash command | yes, all of the account | no: interactive TUI only (`local-jsx`), no print mode |
| Artifact tool `list` / `/api/artifacts`, `/v1/code/mcp/ccr-artifacts` | yes, all of the account | no: needs the OAuth token or a model turn |

So: **no supported interface lists the whole account.** Neil shows the artifacts that its own
sessions (local and cloud) **published** or **linked**, and says once, in the list, that
artifacts made elsewhere (claude.ai chat, other machines, shared with you) are not listed.

Extraction (pure, `neil-core::artifacts`): a link is `https://claude.ai/artifact/<id>`,
`https://claude.ai/code/artifact/<id>` or the `preview.claude.ai` form, id `[A-Za-z0-9_-]{8,64}`;
the URL is rebuilt from host + id, never copied. **Published**: a `session_metadata` list entry,
or a link in the result of an `Artifact` tool call whose action is a publish (title from the
call's `title`, else the file stem). **Linked**: any other link
in session text (may be someone else's; "owner" is shown as *yours* only for published).

## Refresh

Hub task `hub/artifacts.rs`, like the ledger: a pass at start, every 120 s over running local
sessions (byte offset per file, so only new lines are read), and on session end. Cloud: per tick
at most 3 cloud sessions whose `last_event_at` moved since their last scan, one transcript page
(200 entries) each, on a blocking thread. `neil demo` runs no task. Nothing runs on the UI
thread; the window only calls `load` off-thread (never_block holds).

## Cache (why persist)

Persist metadata only, in the local SQLite (`0019_artifacts.sql`): the cloud read costs one CLI
process per session, so re-reading at each start is too dear, and a session's transcript can be
gone (cleaned up, archived) while its links stay useful. Table `artifacts` keyed
`(profile, id)`: url, title (redacted, ≤ 200 chars), rel, session id, source, local file,
first/updated/seen times. `artifact_scan(key, mark)` holds watermarks. Cap 1000 rows per
profile (oldest dropped). **No content is cached**: a cloud artifact needs the login to read;
a local one is read on demand. Rows carry the profile; the list shows the active profile.
Staleness: each row shows its age and the list says "as of" the last scan. Local only: two
people on one repo never see each other's rows.

## Rendering

Neil never runs artifact HTML/JS. **Quick look** only for a published local artifact whose
source file is `.md`/`.markdown`/`.txt`, absolute, a regular file, ≤ 256 KB: shown as
redacted plain text (control characters dropped). Everything else: **Open** in the profile's
browser (`browser_for`, `validate_url`: https only).

## UI (fits round 3)

* **Inspector block "Artifacts"** for the selected session (brief and terminal kinds), after
  Pull request: up to 3 rows `title · published|linked · age`, click opens.
* **Artifacts drawer** (right edge like Updates, global key): newest first, rows of the active
  profile, filter all / published / linked, `Enter` open, `Space` quick look,
  `g` go to the session, footer line with the "not listed" note and "as of".
* **Updates drawer: not used.** Artifacts are output of a session you already follow, and the
  inspector block shows them where you look; a second unread count would be noise.
