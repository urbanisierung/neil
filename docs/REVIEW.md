# Review a session's changes

Press `R` on a local session to read what it changed, file by file, and to send it notes.
Nothing you do in the review writes to the repository.

## Open a review

1. Select a local session in the Activities lane (or keep it in Details).
2. Press `R`. Details shows the review:
   - The head: the session, the number of changed files, `+added −deleted`, and the base.
   - The list of changed files: `+n −m path`. `bin` is a binary file (named only). `new`
     is a file that is not tracked yet (named only). `Δ` marks a file you did not see
     since it last changed.
   - The diff of the selected file, drawn as in the pull-request pane.
3. Press `Esc` to go back.

The base is the merge base of `HEAD` with the first of `origin/HEAD`, `origin/main`,
`origin/master`, `main` and `master` that shares history with the folder. Neil does not
fetch: the base is what the folder already knows. The diff is the working tree against
the base, so uncommitted edits count.

## Keys

| Key | Meaning |
|---|---|
| `j` / `k`, arrows | Next / previous file |
| `J` / `K`, `PgDn` / `PgUp` | Next / previous hunk |
| `Space` | Mark the hunk (`✓`), or unmark it |
| `c` | Write a note on the hunk; `Enter` keeps it, `Esc` drops it |
| `Ctrl+S` | Send all notes to the session as one prompt |
| `y` | Copy the diff of the file (up to 256 KiB) |
| `r` | Read the changes again |
| `o` | Copy the session's folder path |
| `Esc`, `h` | Back |

## Notes

A note points at the first changed line of its hunk in the new file. `Ctrl+S` sends one
line to the session:

```
Review notes: src/invoice.rs:31 why tax?; src/invoice.rs:3 rename total
```

Only the path, line and text of each note go in, nothing else from the diff. The text
passes the redactor first. The prompt is at most 4,000 bytes; notes past that stay for the
next send. Notes stay in memory until a send succeeds; they are not written anywhere. If
the session is not running here, the notes stay and Neil says so.

## The `Δn` glyph

The Activities row of a local session shows `Δ` and a count (`Δ3`, `Δ+` past nine) when
files changed that you did not see in a review. A file counts as seen once its diff was
shown, until its `+n −m` changes. The counts are read with the branch refs, on a reload,
at most every two minutes. "Seen" is kept in memory only.

## Limits

- At most 400 files are listed; the head says how many there are in all.
- A file's diff over 2 MiB is named, not shown (`o` copies the folder path).
- Binary files and untracked files are named only.

## Cloud sessions

`R` on a cloud session opens the diff of its pull request in the pull-request pane, when
Neil knows one (from the session's branch refs). Without one, a toast says so; `o` opens
the session on claude.ai.

## Safety

Every read is one of four read-only `git` shapes: `merge-base`, `diff --numstat`, `diff`
of one file, `status`. They run with `--no-optional-locks`, `GIT_OPTIONAL_LOCKS=0`,
`-c diff.autoRefreshIndex=false`, `--no-ext-diff`, `--no-textconv`, no hooks and no
fsmonitor, on a job thread, never on the screen's thread. A test runs each shape in a
fixture repository and checks that no file under it changed, `.git` included (rule H14).
Review never pushes and never opens a pull request.
