# Workflow runs

A **run** row follows the latest GitHub Actions run of one workflow (or all workflows) on one
branch of a repository: CI, a nightly build, a deploy. It is read-only. Neil shows the state
and never re-runs, cancels or starts a workflow; do that in the browser (`o`).

## Add one

`a` `r` opens one field:

```
owner/name  workflow@branch
acme/widgets CI@main
acme/widgets nightly.yml@main
acme/widgets @release/1
acme/widgets
```

- The workflow is its name, its file name or its id. Leave it out (or write `all`) for every
  workflow of the repository. Letters, digits, spaces and `. _ : / + -` only.
- The branch is `main` when you leave it out.
- With one repository in the project you may write only `CI@main`.
- The field suggests the runs you watched before. Nothing is added until `Enter`.

A row is one watch of (repository, workflow, branch). Its title is `CI · main` and the
latest run is its status; the last five runs are in Details.

## Status

| Glyph | Latest run |
|---|---|
| `○` | queued or waiting |
| `◔` | running |
| `✓` | success |
| `✗` | failed, timed out or startup failure; needs you |
| `?` | action required (an approval waits) |
| `⊘` | cancelled or skipped |
| `…` | not read yet, no run yet, or `gh` is missing |

A failed latest run **needs you**: the row starts with `!` and `g` goes to it. It stops
needing you when you have seen it (selected the row) or when a newer run is green. A newer
failed run needs you again and sends **one** OS notification (the first read of a row only
sets the baseline and sends nothing). Notifications follow your `[notify]` settings.

## Details

Details show, after the common facts: `Failed  job · step` (read once per failed run from its
log), the last five runs (state, age, commit, event) and the keys.

| Key | Does |
|---|---|
| `Enter` (in Details) | loads the failed log of the latest run: the end of at most 64 KiB, with secrets redacted, scrolling like a command watcher's log (`j/k`, `PgUp/PgDn`, `g/G`); `b` goes back to the runs |
| `o` | opens the run page in the browser |
| `s` | opens a prompt with a brief (what failed, where, the run page and the end of the log when loaded) for a cloud session. You edit it; `Enter` starts, `Esc` cancels. Nothing starts before that |

## Refresh

One read every 120 seconds, every 30 seconds while the latest run is running. Reads happen on
a job through the generic poll; only the leader instance reads, the others show the state it
stored. A failed read (offline, `gh` signed out) keeps the last state. A row that was never
read says what to run (`gh auth login`).

## What Neil runs

`gh run list --json …` and `gh workflow list --json …` (to say why a workflow matches
nothing) and `gh run view --log-failed` (the log). All three are read-only shapes of the
runner (`docs/TOOLS.md`); there is no shape to re-run, cancel or dispatch. Neil uses your own
`gh` login and reads no token. The repository, workflow and branch stored for the row are
not secrets (`activity_spec`); the log is redacted before it is shown and never stored.
