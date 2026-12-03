# Diary, learnings and memory

The Diary view (key `5`, `ctrl+5`) is a browsable history of every session, archived ones
included. An entry is a session: title, repo, duration, outcome (`merged #482`, `PR open`,
`no PR`), the Ledger's cost estimate, the summary when one exists, and your note.

## Modes and keys

`v` cycles the list: **timeline** (ISO weeks → days, local time) and **topics** (area → topic,
then "No topic" by repo). `l` or `enter` on a day or topic moves into the detail; `j/k` pick a
session, `enter` goes to it in Sessions, `esc` or `h` leaves. `/` searches every session
(title, repo, PR title, note, summary, topic).

| Key | Does |
|---|---|
| `shift+t` | assign a topic: `area / topic`; missing parts are created, a third level is refused |
| `shift+l` | add a learning; `rule: …` / `todo: …` set the kind; secrets are masked before storage |
| `shift+m` | memory overlay of the session's repo |
| `e` | edit the note |
| `y` / `n` | accept / reject a proposed (`?`) topic or summary |

The same `shift+t`, `shift+l` and `shift+m` work in Sessions on the selected session.

A topic is inherited by sub-sessions (`parent_id`) as `inherited`; your own assignment always
wins and is never overwritten by an inherited or proposed one.

## Learnings

One list, two views: the Ledger's **Learnings** list mode (all, newest first) and the Diary
inspector (those of the selected topic). Status `accepted` (✓), `proposed` (?) or `rejected`
(✗). Keys in the Ledger mode: `y` accept, `n` reject, `e` edit, `ctrl+y` copy, `shift+a`
apply, `shift+l` add. **Apply copies the text** for now: paste it into
`profiles.<name>.prompt` in Settings (the Settings draft is not reachable from outside the
Settings view). Learnings are plain text and are only ever used by you; nothing is placed in
a prompt automatically.

## Memory

`shift+m` shows `CLAUDE.md` of the session's directory (`enter` opens it with the OS opener)
and a read-only list of the `*.md` files in Claude's memory folder for that directory:
`<claude config dir>/projects/<directory with every non-alphanumeric as ->/memory/`. The
config dir is the profile's `CLAUDE_CONFIG_DIR`, else `~/.claude`. The layout is Claude Code's;
if the folder is absent the list says "No memory files". File text is shown as plain text
after the redactor. Nothing is written.

## Summaries

The end-of-session summariser is **off by default** and opt-in per profile
(`profiles.<p>.summarise = true`, Settings > Profiles). When a session of such a profile exits,
or when you press `shift+s` / palette "Summarise session now", Neil runs one local
`claude -p` with a cheap model and no tools:

```
claude -p <prompt> --model <diary.summary_model> --output-format json --max-turns 1 \
  --max-budget-usd <diary.summary_budget_usd> --tools "" --no-session-persistence \
  --setting-sources user --permission-mode dontAsk
```

It runs in Neil's data folder (never a repository) with the profile's `CLAUDE_CONFIG_DIR`, so it
uses that profile's login. No new network target and no secret leaves the machine except
through that `claude` run.

**Input** (a short data block, redacted and length-capped): session title, repository, PR
titles, existing topic titles. The first prompt is not stored by Neil, so the title (its first
40 characters, already redacted) stands in for it.

**Output** must be exactly one JSON object `{summary, topic, learnings}`: `summary` at most
200 characters, `topic` as `area / topic` (at most 80), at most 3 `learnings` (200 each), no other
keys. Anything else is discarded and nothing is stored. Valid output is redacted again and stored
as **proposed** only: a `?` summary, a `?` topic (never over a topic you set) and `proposed`
learnings (`origin = summariser`). You accept with `y`, reject with `n`; learnings stay
human-accepted. Nothing from the model is put in a prompt by Neil.

**Cost.** `diary.summary_budget_usd` caps one run. `diary.summary_max_per_day` caps the runs of
one local day; a run counts when it starts, even if it fails. At the cap, no process starts and
one notice is shown per day. Each run's cost is kept in the Ledger as owner `summariser`.
