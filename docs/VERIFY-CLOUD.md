# Verify cloud discovery on your machine

Or run it in the app: palette → Try cloud discovery.

Two facts could not be checked from inside a cloud session. Each check takes a few minutes.
Report the result as a row in `docs/design/claude-wrapper-audit.md` section 4.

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
