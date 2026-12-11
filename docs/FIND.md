# Find across projects

`/` in the Projects or Activities lane opens the find bar under the lanes. It finds a
project, an activity, a branch or a pull request in every project and jumps to it.
`Ctrl+K` → "lanes: find across projects" opens it too. In Details with the terminal focus,
`/` stays the find in the scrollback.

## What it finds

| Row | Fields |
|---|---|
| Project | name, note, repositories |
| Activity | title, id (session id, `owner/name#41` for a PR), repository, account, kind word (`local session`, `watched PR`, …) |
| Branch of a session | branch name, repository (branches already read for the shown projects) |
| PR of a session | `#41`, title, branch, repository |

Every word you type must occur in the row (case is ignored, order is free): `parser speed`
and `speed parser` find the same rows. `#41` and `41` find PR 41. A repository name
(`acme/widgets`) finds its project and its activities.

Not in scope: terminal scrollback, transcripts, saved prompts, subscriptions, the first
prompt of a session (it is not in the snapshot; a read per key is not allowed on the
loop), archived activities.

## The result list

While the bar is open the Activities lane is the result list: one row per hit, with the
activity mark and the usual status column. A wide screen shows `project › activity`; a
narrow one shows the name first and the project after it. The field that matched is
named when it is not the name (`repo`, `id`, `PR #41`, `note`). Order: best match first,
then what needs you, then the newest. At most 50 rows show; "n more" counts the rest.

## Keys in the bar

| Key | Does |
|---|---|
| any character | types (also `/`, `?`, `g`, `.`) |
| `Backspace` | deletes the last character |
| `↑` `↓` `PgUp` `PgDn` | move in the results |
| `Enter` (or a click) | jumps: selects the project (its parents unfold), selects the row (its parent activity unfolds), the Activities lane gets the focus |
| `Tab` | all projects / this project (the selected project and its sub-projects) |
| `Alt+A` | archived projects in or out (an archived project cannot be opened in the lanes) |
| `Esc` | clears the text; on an empty bar closes it and puts the selection, the folds and the focus back as they were |

`Ctrl+K`, `Ctrl+Q` and the F-keys keep working while the bar is open.

## Needs you: roll-up and `g`

Every project row shows `●N`: the activities under it (its sub-projects too) that need
you. The Projects title shows the total. `g` in any lane (outside a command log in
Details) jumps to the next row that needs you, across all projects, in screen order, and
wraps after the last. `Home` still goes to the top of a lane.

## Performance and safety

The index is one lowercase string per project and activity. It is built with the
snapshot, on the job that reads it, and kept in memory (about 100 bytes per row). A key in
the bar only scans it: 5,000 rows take well under 200 µs (bench `tui/find_scan_5000`).
Find reads no file, no database and no network, and writes nothing.
