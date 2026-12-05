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

## Limits

The link stays under 7000 bytes. Longer text is cut with a note ("cut by Neil to fit the
link"); paste the rest into the issue on GitHub. Titles are one line, at most 120 characters.
