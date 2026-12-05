# Deep links and search everything

## Search everything (palette)

Open the palette (`Ctrl+P`) and type two or more characters. Besides commands and sessions it
lists pull requests (Neil's and the external ones), Feed events, Diary summaries, topics and
learnings, one row each, tagged with where it lives (`pr · acme/api#12`, `feed`, `diary`,
`learning`). The query matches the title first, then the body (a Feed event's text, a summary).
Newer rows win between equal matches.

`Enter` on such a row shows that view with its list filtered to the row. It never runs
anything.

The search runs on its own thread against the database's read connection, one query at a time;
typing again stops the running query and starts the new one, so the palette keeps answering
keys. The documents are read again at most every 5 seconds. Each kind keeps at most 20 000
documents, a query shows the best 40. Numbers: `docs/BENCHMARKS.md`.

## Deep links

| Link | Shows |
|---|---|
| `neil://session/<id>` | the session (the id, or a unique start of it) |
| `neil://pr/<owner>/<repo>/<n>` | the PRs view, filtered to that pull request |
| `neil://view/<name>` | `sessions`, `prs`, `feed`, `ledger`, `diary` or `settings` |

Any of them may end in `?instance=NAME`. `neil open` also takes a GitHub pull request URL
(`https://github.com/<owner>/<repo>/pull/<n>`) and a bare session id.

```
neil open neil://session/0193a1b2-c3d4-7e5f-8a9b-0c1d2e3f4a5b
neil open https://github.com/acme/api/pull/12
neil --instance work open neil://view/feed
```

**Safe by construction.** A link says what to show, nothing else. It cannot name an action:
no start, stop, answer, archive, delete or send. Anything that is not one of the three forms
above is refused with a reason (the parser is `neil_core::deeplink`, with tests for the
refusals). Ids and names accept only letters, digits and `-_.`.

**The right instance.** The link's `?instance=` picks the instance; `--instance` and
`NEIL_INSTANCE` pick it otherwise. A clash (the flag says `home`, the link says `work`) is an
error. The link is left in `<data dir>/open-requests` of that instance; the running window
reads that folder about once a second and shows the link when no prompt is open. A file older
than 5 minutes is dropped. A window never takes a link for another instance.

**Never a second instance on one data dir.** `neil open` asks the data-dir lock (the one the
app holds). Locked: it only leaves the link. Free: it starts the app the way `neil` does, in
the background, and the new window finds the link at start. `--no-start` never starts one.

**Make `neil://` open Neil.** Register the scheme with the system, pointing at `neil open %u`.
Linux, `~/.local/share/applications/neil-open.desktop`:

```
[Desktop Entry]
Type=Application
Name=Neil link
Exec=neil open %u
NoDisplay=true
MimeType=x-scheme-handler/neil;
```

then `xdg-mime default neil-open.desktop x-scheme-handler/neil`. macOS and Windows: register
`neil` as a URL protocol of the app bundle or the registry with the same command. (Not done by
Neil itself; registering a scheme is a change to your system.)
