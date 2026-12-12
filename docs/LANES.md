# Lanes: projects and activities

The main screen of `neil` is three lanes side by side: **Projects**, **Activities** and **Details**. You work by keyboard; the mouse works where your terminal reports it. Everything below uses demo names (`acme/widgets`).

| Lane | Shows |
|---|---|
| Projects | Your projects and sub-projects. Loose sessions (started from a profile, in no project) sit at the top. |
| Activities | What belongs to the selected project, then one group per sub-project. Each row has a status column. |
| Details | The selected activity in words, or its live terminal. |

`Tab` and `Shift+Tab` move between lanes. `j` `k` and the arrows move in a lane. `h` `l` and the arrows fold, and at the edge move the focus. `z` zooms the focused lane. `?` or `F1` opens help for the focused lane. `Esc` clears, then closes, then leaves the lane.

## Projects

| Key | Action |
|---|---|
| `n` / `N` | New project / new sub-project |
| `r` | Rename |
| `m` | Move under another parent (the top row is the top level) |
| `x` | Archive (asks first, takes sub-projects along) |
| `d` | Delete (asks first) |

A new Neil starts empty. Nothing that Neil finds on its own is listed in a lane until you add it to a project.

## Activities

An activity is one thing you follow. The kinds, with the key that adds each one after `a`:

| Add | Kind |
|---|---|
| `a` `l` | Local session (Claude Code) |
| `a` `o` | opencode session |
| `a` `c` | Cloud session |
| `a` `t` | Terminal (a shell of its own, kept between runs) |
| `a` `p` | Watch a pull request (guided: repository, then one of its open PRs) |
| `a` `w` | Watch a command (runs every 60 seconds) |
| `a` `i` | Issue (guided: repository, skipped when the project has one, then its open issues, yours first; `owner/name#12` typed in full works too) |
| `a` `r` | Watch a workflow run (CI, nightly, deploy; [Workflow runs](RUNS.md)) |
| `a` `e` | External item: a ticket or incident a plugin lists (search, then pick; [PLUGINS.md](PLUGINS.md#items-as-activities)) |
| `a` `s` | Subscription |
| `a` `n` | Note: free text with an optional checklist (see Notes below) |
| `a` `d` | Service (`â`): a local process Neil runs, see [SERVICES.md](SERVICES.md) |
| `a` `k` | Start a Slack thread (a message to a channel; it is no row) |
| `a` `q` | Quick session from a profile |

Shortcuts: `L` local session, `Q` quick session, `S` subscriptions. `a` alone opens the picker with the same letters on its rows.

On a selected activity: `Enter` shows it, `o` opens it (a PR or cloud session in the browser, a local session in the terminal), `m` moves it to another project, `u` takes it out of its project, `x` archives it, `.` lists its keys. A session lists its branches, and each branch its PRs, as child rows.

### Notes

`a` `n` opens a multi-line field: the first line is the title, `Ctrl+S` saves, `Esc` cancels, `Enter` starts a new line. The text lives in this installation (unless you turn on the sync folder, see below) and holds at most 4 KiB; text that looks like a password or token is refused. A line that starts with `- [ ]` or `- [x]` is a box. The row shows the tally: `2/5`, and `✓` when all boxes are ticked; plain text shows nothing. A note never needs you.

In the editor the mouse works: a click puts the caret there, the wheel scrolls, and a click on the `[ ]` of a checklist line ticks or unticks it (`Ctrl+Z` undoes it). In Details (`Enter`, or `Tab` to the lane): `j` `k` move by line, `Space` ticks or unticks the box of the line, `o` opens the first `https://` address of the line (else the first of the note) in the browser, `e` edits. `o` and `Enter` in the Activities lane never open a link. Find (`/`) matches the text. At 80 columns the row keeps the count (`2/5`) whole and cuts the title instead.

#### Note sync folder (optional)

Set `notes.sync_dir` in your own config (`[notes]`, absolute or `~/…`) and Neil keeps each note as one markdown file in that folder. It is off when the key is not set. Nothing is written anywhere else, and a `./neil.toml` in a repository cannot turn it on. Point it at a folder you own; if you point it into a repository checkout, Neil writes there because you asked it to.

```
---
id: note-1a2b3c-0
title: "Release checklist"
updated: 2026-12-12T10:00:00Z
---
Release checklist
- [ ] tag widgets
- [x] write the notes
```

- The text under the front matter is the note, as it is. Edit it in any editor. Neil looks at the folder every 3 seconds and picks up the change; the lane reloads by itself.
- A new `*.md` file in the folder becomes a note. Neil adds an `id` to it. A file of another machine with an unknown `id` also becomes a note.
- If you change a note in Neil and in its file between two checks, the newer change wins (the file's `updated` or its modification time, against the time Neil saw its change). The other text is not lost: it is saved next to it as `<id>.conflict-<time>.md`. Conflict copies are never read back.
- Neil never deletes a file. A note you archive in Neil keeps its file and is not brought back. A file you delete stays deleted until the note changes in Neil.
- Neil does not follow links, skips files whose name starts with `.`, and skips files over 16 KiB. A file that is empty, longer than 4 KiB, or holds something that looks like a password or token is not imported; the log says why.
- All reading and writing runs in the background, never in the window. Changing `notes.sync_dir` applies after a restart. The sync memory (`note-sync.json`) is in the data folder, not in the notes folder.

The `Slack` kind is kept only so that old rows load. It has no key, no row appears for it and nothing derives it.

An issue row (mark `⊙`) shows `○` open, `●` closed as done, `⊘` closed as not planned, `…` until `gh` answered (Details then say to run `gh auth login`), and `•` when a comment arrived since you last looked at its Details. It never needs you. After the state comes the tally of the sessions filed under it. Details list labels, assignees, linked PRs, the comment count, the first lines of the body and the tokens of its sessions. `s` opens the brief form: `Ctrl+T` picks this machine or the cloud, the usage line shows, and the brief (title, address, at most 4,000 characters of the body, redacted) is yours to edit. Nothing is sent before `Ctrl+S`; the session then files under the issue, so issue → session → branch → PR is one tree. The issue is read with `gh` (read-only) by the shared poll, every 2 minutes at most.

### Status at a glance

The status column says what needs you. Words and glyphs carry the meaning, so `NO_COLOR` loses nothing; colour only repeats it. A row that needs you is bold, starts with `!` and sorts first among its siblings. A sub-project group shows `●N` for the rows under it that need you.

| Kind | Glyphs |
|---|---|
| Pull request | `○` open, `◌` draft, `●` merged, `⊘` closed. CI: `✓` pass, `✗` fail, `◔` running. Review: `✔` approved, `↺` changes requested. Merge: `=` mergeable, `≠` conflicts. |
| Claude session | `?` waiting for you, `‖` stalled, `✗` failed, `▶` working, `◦` idle, `✓` done |
| Command watch | `◔` running, `✓` exit 0, `✗` failed |
| Note | `2/5` boxes ticked, `✓` when all are; nothing for plain text |
| Workflow run | `○` queued, `◔` running, `✓` success, `✗` failed (needs you until seen or a newer run is green), `⊘` cancelled or skipped |
| Service | `◦` stopped, `◔` starting, `▶` up, `✓` exit 0, `✗` failed, `↻` restarted, `⧉` runs in another instance |
| External item `⊞` | `○` open, `◔` running, `✓` ok, `✗` failed, `?` waiting, `●` done, `⊘` closed, `…` unknown or its plugin cannot answer. `s` starts a session from it (brief first). |
| Queued session | `◷` waits for a slot or the plan limit; Details say why (`queued: limit forecast`) |

A merged PR is purple (magenta in 16 colours). The glyph always differs per state.

Every row has two columns: the title, then the status glyphs. Anything else (repository, branch, account, how a branch stands against its upstream in words) is in Details. A branch row shows `↑2↓1` ahead and behind, `✓` pushed, `○` not pushed, `⊘` upstream gone; a PR row under it shows its state glyph.

### Title groups

Three or more sibling activities of one kind whose titles start with the same two or more words fold into one group row: `≡ fix flaky test in … (12)  ✗1 ✓11`. Case and punctuation do not count. The status column counts the members by state. The group is closed until you open it with `l` (or `Enter`); `h` closes it. In an open group each member shows only the rest of its title. A member that needs you stays visible under a closed group, and the group row starts with `!`. Neil remembers which groups you opened, per project, in `ui-lanes.toml` in its data folder (numbers only, no titles). Find (`/`) and `g` open the group of the row they jump to.

### Catch-up

Press `w` to see what changed since the lanes last lost focus: `✓ done 1 · ✗ failed 1 · ? waiting 2 · ● merged 1`, then one line per activity. `j` `k` move, `Enter` jumps to the activity, `Esc` closes. When you come back after 10 minutes or more away, the card opens by itself once, but only when something changed. `ui.catch_up = false` stops the automatic opening; `w` still works. Neil compares states it already has: no extra request, no model call. It also keeps the states in a small file (`ui-catchup.txt`, next to your other view settings). After you restart Neil, the card shows what changed while it was closed, and it opens by itself when that was 10 minutes or more ago. When there is no file, or it cannot be read, Neil starts from the states it sees at start.

## Details

Details shows a session's terminal, a PR's state in words (`Blocked by …` or `Ready to merge` first), or the facts of any other kind. `Enter` or `i` gives the terminal the keyboard; `Ctrl+g` then `Esc` gives it back. On a failed local session, `Enter` resumes it.

## Find

Press `/` in any lane to search every project at once: activities, branches and PRs by title, repository, branch or number (`#41` and `41` both find the PR). Words match in any order. `Enter` jumps to the row, unfolds what hides it and changes project if needed. `Esc` puts everything back as it was. A toggle widens the search to archived rows. Inside the terminal, `/` finds in the scrollback as before.

Press `g` to jump to the next row that needs you, across all projects. It wraps. A project row shows `●N` for the rows under it that need you, and the Projects title shows the total.

## Attach a file or an image

With a local session selected, `@` stages a file and `Ctrl+V` an image from the clipboard. In the terminal, `Ctrl+g` then `@` or `v` does the same. The row shows a chip with the count. The file reaches the session as one bracketed paste before you press `Enter`. Neil copies it only under its own data folder and writes nothing into your repository. See [Attachments](attachments.md).

## Sessions

- **Profiles.** A profile is a file `~/.config/neil/session-profiles/<name>.md`: optional TOML front matter (`model`, `permission_mode`, `allowed_tools`, `add_dirs`, `work_dir`), then instructions that go to Claude with `--append-system-prompt`. Neil never writes a `CLAUDE.md` into a repository. `Q` lists the profiles, `Enter` starts one in a fresh scratch folder. See [Profiles](profiles.md).
- **opencode.** With more than one agent installed, a new local session asks which agent to use. An opencode row has its own glyph and says so in Details. Grants, allow rules and context percent stay Claude-only. See [opencode](opencode.md).
- **Grants.** On a session that waits for an MCP tool prompt, `G` allows exactly that call for a while. See the next section.

## Grants

A grant lets one local Claude session use one MCP tool without a prompt, for a limited time. It is narrow on purpose:

- At least one argument is pinned to an exact value. There is no wildcard tool.
- The default is 60 minutes and the cap is 8 hours. Config can only lower the cap (`grants.max_minutes`, `grants.enabled`).
- A grant is for one session and ends with it. A call that differs in one pinned value gets the normal prompt.
- A rule you set in Claude to deny or ask still wins.
- It is created only in the terminal UI, never from the web surface.
- Every use is an event. Details lists live grants; `d` revokes one. Ctrl+K "grants: revoke all" ends them all.

Cloud and opencode sessions explain in a toast why `G` does not apply. See [Security model](security.md).

## Subscriptions: get told when PRs are ready

1. Select the project and press `S` (or the project menu's "Subscriptions…").
2. Press `n`. Pick the repository (`acme/widgets`), then a label or "(any label)".
3. Optionally set author, drafts and base branch. Keep the condition "ready to merge" and notify "once per PR". Press `Enter`.

Neil checks in the background, read-only. Each PR that becomes ready shows up as a watched-PR activity and sends one OS notification. The first check is a baseline and sends nothing. Statuses: `● n ready`, `○ none ready`, `‖ paused`, `! error`. `p` pauses, `d` deletes. See [Subscriptions](subscriptions.md).

## Quick investigation session

1. Press `Q`. Profiles are listed, the one used last first. The first time, Neil adds an example `investigate` profile.
2. Press `Enter`. The session starts in a scratch folder and appears under "Loose sessions".
3. `e` edits a profile in your editor, `n` makes one. To file the session in a project, select it, press `m`, pick the project.

## Terminal activities

A Terminal activity gets a shell of its own. Its history, last 5000 lines of scrollback and working folder are kept under Neil's data folder, and the next shell starts there. A command watch keeps its output, so the log survives a restart.

## Keys of every lane

| Key | Meaning |
|---|---|
| `Tab` / `Shift+Tab`, `h j k l`, arrows | Focus and move |
| `Enter` | Open, show, or type in the terminal |
| `o` | Open in the browser |
| `/` | Find across projects |
| `g` | Next row that needs you |
| `w` | Catch-up: what changed while you were away |
| `a` + letter | Add an activity |
| `L` `Q` `S` | Local session, quick session, subscriptions |
| `!` | Run a command: saved, typed, or the last one again ([WATCHES.md](WATCHES.md)) |
| `n` `N` `r` `d` `m` `x` `u` `c` | Project and activity edits |
| `.` | Keys of this row |
| `@` / `Ctrl+V` | Attach a file / a clipboard image |
| `s` `r` `b` `t` | On a service row: start/stop, restart, open in browser, start with Neil ([SERVICES.md](SERVICES.md)) |
| `G` | Grant for the waiting session |
| `R` | Review a local session's changes, or a cloud session's PR diff ([REVIEW.md](REVIEW.md)) |
| `H` | Handoff: a local session to the cloud, a cloud session here ([CLOUD_FOLLOW.md](CLOUD_FOLLOW.md#handoff-both-ways-h)) |
| `%` | Usage card (plan limits, forecast, top sessions); `%` or `Esc` closes |
| `I` | Instances: who runs the schedules, which sessions are open where ([profiles](PROFILES.md)) |
| `z` | Zoom the lane |
| `?` / `F1` | Help |
| `Esc` | Clear, else close, else leave the lane |
| `Ctrl+S` | Commit: accept a confirm, send a field |
| `Ctrl+K`, `Ctrl+Q` | Menu, quit |

The full list is in the [keyboard reference](keyboard.md).
