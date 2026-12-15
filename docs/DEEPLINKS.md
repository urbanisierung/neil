# Deep links and search everything

## Search everything (menu)

Open the menu (`Ctrl+P` or `,`) and type two or more characters. Besides commands and sessions it
lists pull requests (Neil's and the external ones), Feed events, Diary summaries, topics and
learnings, one row each, tagged with where it lives (`pr · acme/api#12`, `feed`, `diary`,
`learning`). The query matches the title first, then the body (a Feed event's text, a summary).
Newer rows win between equal matches.

`Enter` on such a row shows that view with its list filtered to the row. It never runs
anything.

The search runs on its own thread against the database's read connection, one query at a time;
typing again stops the running query and starts the new one, so the menu keeps answering
keys. The documents are read again at most every 5 seconds. Each kind keeps at most 20 000
documents, a query shows the best 40. Numbers: `docs/BENCHMARKS.md`.

## Deep links

| Link | Shows |
|---|---|
| `neil://session/<id>` | the session (the id, or a unique start of it) |
| `neil://pr/<owner>/<repo>/<n>` | the PRs lens, filtered to that pull request |
| `neil://view/<name>` | the lens: `sessions`, `prs`, `feed`, `ledger`, `diary` or `settings` |
| `neil://project/<id>` | the page of that project (`<id>` is a positive integer) |

Any of them may end in `?instance=NAME`. `neil open` also takes a GitHub pull request URL
(`https://github.com/<owner>/<repo>/pull/<n>`) and a bare session id.

```
neil open neil://session/0193a1b2-c3d4-7e5f-8a9b-0c1d2e3f4a5b
neil open https://github.com/acme/api/pull/12
neil --instance work open neil://view/feed
```

**Safe by construction.** A link says what to show, nothing else. It cannot name an action:
no start, stop, answer, archive, delete or send. Anything that is not one of the four forms
above is refused with a reason (the parser is `neil_core::deeplink`, with tests for the
refusals). Ids and names accept only letters, digits and `-_.`.

**Project links** are navigation only. The terminal UI opens that project's page; the GUI or
classic view refuses the link with a toast.

**The right instance.** The link's `?instance=` picks the instance; `--instance` and
`NEIL_INSTANCE` pick it otherwise. A clash (the flag says `home`, the link says `work`) is an
error. The link is left in `<data dir>/open-requests` of that instance; the running terminal
UI reads that folder about once a second and shows the link when no prompt is open. A file
older than 5 minutes is dropped. An instance never takes a link for another instance.

**Starting Neil.** `neil open` asks the data-dir lock (the one the running UI holds). Locked:
it leaves the link and says the running Neil will show it within a second (exit 0). Free, and
stdin and stdout are a terminal: it leaves the link and starts the terminal UI in this
terminal, as `neil` does; the UI shows the link as soon as its first board read is in. Free,
and not a terminal (a script, a pipe, a URL handler): nothing is started, it says that the
link waits for 5 minutes, and exits 1. `--no-start` never starts Neil, also in a terminal (exit
1 when none runs). A second instance is never started on a data dir that is in use.

**Result as JSON.** `neil open LINK --json` prints `{"delivered":true,"running":true}`, or
`{"delivered":false,"running":false}` with exit 1 when no Neil runs (the link is left waiting,
as before).

**Deep links go through the CLI only.** Neil installs no launcher, `.desktop` entry, app
bundle or `neil://` URL-scheme handler: a terminal program has no window to hand a link to.
To open links from a browser or another tool, call `neil open <link>` from that tool, or
register the scheme yourself with a handler that runs `neil open %u`. That is a change to
your system, so Neil does not do it.
