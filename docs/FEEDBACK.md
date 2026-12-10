# Feedback

Send a bug, a feature request or an improvement to the Neil project in a few seconds. Neil
sends nothing itself and uses no token: it opens a **prefilled new-issue page** on GitHub
(`urbanisierung/neil`). You read it there and press Submit, or close the tab.

## How

- **In the app:** palette (`:`) → **Send feedback to Neil…** (also listed in Help).
  Pick the kind, type a title and details, and look at the preview on the right. It shows
  exactly what the issue will contain. `Ctrl+Enter` opens GitHub. `Tab` moves between fields;
  `Esc` cancels.
- **On the command line:** `neil feedback [bug|feature|idea]`. It asks for a title and
  details (or takes `--title`, `--text`, or a piped file: first line is the title).
  `--print` prints the link instead of opening it. `--no-env` leaves out the environment.

### Let the AI write it

You only need a kind and, if you like, a short note. In the dialog press `Ctrl+G` ("draft
with AI"): Neil asks your own `claude -p --model haiku` (the same cheap path as session names)
for a title and details and shows them in the preview. Edit them, or press `Ctrl+G` again to
get a new draft. The model gets **only** your note (scrubbed as below) and the environment
facts listed below; never a session, repository, path, config or log. Its answer is scrubbed
again. A draft counts as one run against the shared daily limit
(`organize.max_per_day`). Without `claude`, or when the limit is used up, Neil fills a plain
template from your own words instead, and says so. Nothing is sent until you open the issue.

![The feedback dialog with an AI draft in the preview](screenshots/233-feedback-ai-draft.png)

When you press `Ctrl+Enter`, Neil opens the prefilled issue page and says so. You still press Submit on GitHub.

![Neil confirms that it opened the issue page](screenshots/234-feedback-opened.png)

### Agents can leave a draft

An agent (or a script) can write feedback for you:

```sh
echo "Short title on the first line
What happened and what would help." | neil feedback draft --kind bug --text -
```

`--kind` is `bug`, `feature` or `improvement`; `--text -` reads stdin (or pass the text
directly); `--agent NAME` labels it. Neil scrubs and size-caps the text (3000 characters),
stores at most **5 drafts per day**, and puts a row "Feedback draft from NAME" in the
needs-me queue. You open it, edit it (or press `Ctrl+D` to discard it), and open the
prefilled issue with `Ctrl+Enter`. The command never opens a browser and never submits. The
text is data: Neil never gives it to a model or runs anything from it.

Paste this into your `CLAUDE.md` so agents know the command:

```md
## Feedback to Neil
If you find a bug in Neil, or have an idea for it, leave a draft for the user (never submit):
`printf '%s\n%s\n' "<one-line title>" "<what happened / what would help>" | neil feedback draft --kind bug|feature|improvement --text - --agent "<your name>"`
Write plain facts only. No secrets, paths, repository names or session content. Max 5 per day.
```

| Kind | Issue form | Label |
|---|---|---|
| Bug | `bug.yml` | `bug` |
| Feature request | `feature.yml` | `enhancement` |
| Improvement (`idea`) | `improvement.yml` | `idea` |

The forms are in `.github/ISSUE_TEMPLATE/`. The link fills their `description` and
`environment` fields. Labels are named in the link; Neil never creates or edits labels.

## What leaves your machine

Only this, and only inside the link you open:

1. **Your own title and text**, after Neil hides: tokens and secret assignments (the same
   redactor Neil uses for logs), credentials inside URLs (`https://user:pw@host`), email
   addresses, and home paths (`/home/you/...`, `/Users/you/...`, `C:\Users\you\...`, and
   your real `$HOME`; the whole path is replaced by `[path hidden]`). The preview says what
   was hidden.
2. **Environment** (a checkbox, on by default): Neil version, build features, OS family and
   architecture, `claude` version, GUI on or off. Example:

   ```
   Neil: 0.2.0
   Build features: web, os-notify, gui
   OS: linux (x86_64)
   claude CLI: 2.1.4
   GUI: on
   ```

Never included: repository names or paths, session ids, titles or prompts, user names, host
names, email addresses, URLs, config values, logs. The environment is a fixed list of fields,
not a scan, so nothing else can slip in; a test builds links from hostile text and checks
this (`crates/neil-runner/tests/feedback.rs`).

Your text is yours: read the preview before you submit, and do not type private details
that a pattern cannot recognise (a customer name, an internal host).

## The Stage layout

Stage is the default layout (`global.layout = "stage"`). Tell us what you miss or what gets in
your way:

- `neil feedback idea` (or `bug`) on the command line: it opens the prefilled issue page as
  above. Start the title with `Stage:`.
- Or open an issue on GitHub (`urbanisierung/neil`) by hand, with the title `Stage: …`.

Say which key you pressed, what you expected and what the window did. A screenshot helps;
look at it first for private text.

What we watch most:

| What | What to tell us |
|------|-----------------|
| `Shift+Down` in a lens | It opens the row in a pane below. Did it go to the wrong row, or did you expect it to move the selection? |
| The lock card | Did it lock while you typed in the reply field, or did it not lock when a key went to the wrong place? |
| The focus hold | After `Alt+Tab` back to Neil, keys wait 0.8 s. Did you lose a key that you wanted? |
| Something only the old layout did | The name of the action. `global.layout = "classic"` no longer brings the old layout back; Neil shows one notice and opens Stage. |

## Limits

The link stays under 7000 bytes. Longer text is cut with a note ("cut by Neil to fit the
link"); paste the rest into the issue on GitHub. Titles are one line, at most 120 characters.
