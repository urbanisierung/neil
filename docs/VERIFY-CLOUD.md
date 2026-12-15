# Verify cloud discovery on your machine

Or run it in the app: palette → Try cloud discovery.

Two facts could not be checked from inside a cloud session. Each check takes a few minutes.
Report the result as a row in `docs/design/claude-wrapper-audit.md` section 4.

## Quick check

```sh
neil doctor cloud                      # every sync step, live, read-only, with the fix per failure
neil doctor cloud --repo owner/name    # also probe this repository
neil doctor cloud --verbose            # name every session id (default: one summary line per repository; --json always does)
```

## What was checked from a cloud session (2026-12-04, repository `urbanisierung/neil`)

| Fact | Result |
|---|---|
| `repos/<r>/activity?actor=<login>` lists pushes without the feed's delay (a child session pushed `claude/neil-selftest-a1`; it was listed as `branch_creation` at the next look, minutes later) | checked |
| Activity and `matching-refs` answer `304` to `If-None-Match` | checked |
| The event feed lags: `repos/<r>/events` showed nothing newer than 13 hours while pushes went on | checked |
| A cloud session's commits are authored by `claude`, not by you: the commit author cannot tell whose branch it is; the push actor can | checked |
| A child cloud session's commit carries its own `Claude-Session` trailer; nothing on GitHub names its parent | checked |
| `matching-refs/heads/claude/` with a trailing slash is refused by a cloud session's GitHub proxy; without it works (Neil uses the form without) | checked |
| Neil built from this branch, real `gh`, `cloud_scope = ["urbanisierung/neil"]`, built-in rules: 15 sessions found, the child session as its own row, older sessions on a branch grey (`cloud_stale`), 2 "review"; `neil doctor cloud --repo urbanisierung/neil` all `ok` / `skip` except the two endpoints below | checked |
| `h` / `l` fold and unfold a session and its group in that live window | checked |
| A branch cut from `main` no longer inherits the sessions of merged commits (read with `compare/<default>...<branch>`) | checked |
| A session started FROM Neil (`neil spawn --cloud`) merging with its discovered branch | not checked live (no claude login here); unit test only |
| `users/<login>/events` and `orgs/<org>/repos` for an organization with SAML SSO | not checked (not reachable from a cloud session): run `neil doctor cloud` |
| Does `users/<login>/events` list pushes to SSO-protected organization repositories | not checked. Neil no longer depends on it: put the organization in `cloud_scope` |

## (a) Events feed: does it show your private-repo pushes?

Discovery finds repositories Neil does not know from your own event feed. Run on your machine,
with the `gh` login Neil uses:

```sh
LOGIN=$(gh api user --jq .login); echo "$LOGIN"
gh api "users/$LOGIN/events?per_page=100" \
  --jq '.[] | select(.type=="PushEvent" or .type=="CreateEvent")
        | select((.payload.ref // "") | test("claude/"))
        | [.created_at, .repo.name, .payload.ref] | @tsv'
```

Expected: one line per push of a cloud session, **including private repositories**, for example

```text
2026-12-03T14:46:38Z  urbanisierung/neil  refs/heads/claude/adoring-franklin-auyz4s
```

* No private repositories listed: the token lacks the `repo` scope (`gh auth status`), or the
  feed hides them. Then list the repositories under `repos` in the `cloud_discovery` source.
* Delay: start a cloud session from the phone, note the time of its first push (`gh api
  repos/<owner>/<repo>/branches/<branch> --jq .commit.commit.committer.date`) and run the command
  again every minute. Report how long the push took to appear. More than 5 minutes: say so,
  configured repositories are not affected (they are read by ref, not by events).

ETag check (free polling): the second call must answer `304`.

```sh
E=$(gh api -i "users/$LOGIN/events?per_page=1" | grep -i '^etag:' | cut -d' ' -f2 | tr -d '\r')
gh api -i "users/$LOGIN/events?per_page=1" -H "If-None-Match: $E" | head -1
```

## (b) Hook: does a cloud session load a user-level hook from the setup script?

The optional status layer (busy / idle / done, children, subagents) needs this. The probe below
is not the real hook. It only proves the load path, with one tiny orphan commit on the branch
`claude/neil-status/probe`. No secret, no model tokens, no CI (the commit holds one file).

1. claude.ai → Code → your environment (for example "neil") → Setup script. Paste:

```sh
mkdir -p "$HOME/.claude/hooks"
cat > "$HOME/.claude/hooks/neil-probe.sh" <<'EOF'
#!/bin/sh
# Neil load-path probe. Silent, always exit 0.
{
  cd "${CLAUDE_PROJECT_DIR:-.}" || exit 0
  id=${CLAUDE_CODE_REMOTE_SDK_URL##*/}
  f=$(mktemp); printf 'event=%s\nhome=%s\nid=%s\n' "$1" "$HOME" "$id" > "$f"
  b=$(git hash-object -w "$f"); rm -f "$f"
  t=$(printf '100644 blob %s\tstatus.txt\n' "$b" | git mktree)
  c=$(GIT_AUTHOR_NAME=neil GIT_AUTHOR_EMAIL=neil@localhost GIT_COMMITTER_NAME=neil \
      GIT_COMMITTER_EMAIL=neil@localhost GIT_AUTHOR_DATE='2000-01-01T00:00:00Z' \
      GIT_COMMITTER_DATE='2000-01-01T00:00:00Z' git commit-tree "$t" -m neil-probe)
  timeout 20 git push -q --force origin "$c:refs/heads/claude/neil-status/probe"
  git update-ref -d refs/remotes/origin/claude/neil-status/probe
} >/dev/null 2>&1
exit 0
EOF
chmod +x "$HOME/.claude/hooks/neil-probe.sh"
[ -f "$HOME/.claude/settings.json" ] || cat > "$HOME/.claude/settings.json" <<'EOF'
{"hooks":{
 "UserPromptSubmit":[{"hooks":[{"type":"command","command":"$HOME/.claude/hooks/neil-probe.sh prompt"}]}],
 "Stop":[{"hooks":[{"type":"command","command":"$HOME/.claude/hooks/neil-probe.sh stop"}]}]
}}
EOF
exit 0
```

2. Start a **new** session in that environment from the phone, in any repository with the Claude
   GitHub App. Task: `say hi and stop`. Wait until it has answered.
3. On your machine, in a checkout of that repository:

```sh
git ls-remote origin 'refs/heads/claude/neil-status/*'
git fetch -q origin claude/neil-status/probe && git show FETCH_HEAD:status.txt
```

| You see | Meaning |
|---|---|
| A ref, and `event=stop` | Hooks load, `Stop` fires, the push survives. The status layer can work. |
| A ref, and `event=prompt` only | `Stop` did not fire or its push was cut off. Report it. |
| `id=cse_…` | The session id is available to the hook. Empty `id=`: report it. |
| No ref | The setup script did not run, or claude ignores `~/.claude/settings.json`, or the push was refused (branch rules on `claude/*`). Ask the session: `ls -la ~/.claude/settings.json ~/.claude/hooks` and report the answer. |

Also check: the repository's Actions tab shows **no** run for `claude/neil-status/probe`, and you
got no notification.

4. Clean up (the cloud proxy can not delete branches, so do it here):

```sh
git push origin --delete claude/neil-status/probe
```

Then remove the probe from the environment's setup script.

## (c) Return routes R1 and R2: `scripts/probe-cloud-return.sh`

Checks on your own machine (not in a cloud session; the script refuses there) whether the
return routes of the cloud loop work for your login: R1 Remote Control (`claude remote-control`
serves a folder) and R2 attach (`claude --cloud <id>` plus one guarded line, 4 KiB).

```sh
scripts/probe-cloud-return.sh                       # R1 checks, R2 flag check
scripts/probe-cloud-return.sh --session <id>        # also try an attach to one of your sessions
scripts/probe-cloud-return.sh --session <id> --send-test   # also send ONE fixed harmless line
```

Options: `--out FILE` (default `./probe-cloud-return-results.txt`, mode 0600), `--timeout N`
seconds per start or attach (default 12), `--profile-dir DIR` (another account).

* No model usage and nothing is sent to a session by default. `--send-test` needs `--session`,
  prints the fixed line it sends, and the session may answer it (a little quota).
* R1 starts `claude remote-control` once, in an empty temporary directory, and kills it after
  the timeout. It may register briefly with your account; check your Remote Control list if
  you care. The R2 attach needs the `script` tool for a PTY (else it reports UNKNOWN).
* It prints and writes only `PASS`, `FAIL`, `SKIP` or `UNKNOWN` with a one-line reason. CLI
  output is redacted and only searched for status words, never shown. No token, id, title,
  prompt or path is printed, and no credential file is read.
* `UNKNOWN` means the CLI neither refused nor clearly accepted. Look at it by hand once.

Send back: paste the contents of the results file (`cat probe-cloud-return-results.txt`) into
the Neil session. It holds no secret. Then delete it.

## (d) Handoff to the cloud (`H` on a local session)

Tested with the fake backend only. On a machine with a logged-in claude:

1. Start a local session on a branch of a repository in your cloud scope, let it commit and
   push (or press `p` on the card to ask it), then press `H`: every check shows `✓`.
2. Press `Ctrl+S` with the brief as it is. Open the new cloud session on claude.ai (`o`).
3. Check: does the session check out the branch the brief names, and does it see the pushed
   commits? Note `PASS` or `FAIL` and the claude version (`claude --version`).
4. Back in Neil: the local row shows `→`, the cloud row `←`, and `o` jumps between them.

Send back only `PASS`/`FAIL`, the version, and (on `FAIL`) which branch the session was on.
