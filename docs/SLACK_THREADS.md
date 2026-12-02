# Slack threads

Follow Slack threads where Claude (the Claude Slack app) is mentioned or replying. Neil
polls the threads, counts new replies as unread, and lets you post a follow-up (with or
without an `@Claude` mention) or open the thread in Slack.

Neil polls the Slack Web API. It needs no public webhook and opens no port.

## Set up

1. Create a Slack app in your workspace (an internal app, not a Marketplace one).
   Add these **user token** scopes: `channels:history`, `groups:history`, `chat:write`.
   Install the app and copy the user OAuth token (`xoxp-…`).
   Use a user token so that follow-ups come from you and Claude answers them.
2. Store the token. It never goes in config:

   ```sh
   neil secret set slack-user          # paste the token, press Enter (needs the keychain build)
   # or: export NEIL_SLACK_USER_TOKEN=xoxp-…   with credential = "env:NEIL_SLACK_USER_TOKEN"
   ```

3. Find the Claude app's user id: open Claude's profile in Slack, then **⋮ → Copy member ID**.
4. Add to your user config (`~/.config/neil/neil.toml`):

   ```toml
   [bridges.slack_threads]
   enabled = true
   claude_user_id = "U0123CLAUDE"
   channels = ["C0123DEV"]       # optional: auto-discover threads with Claude here
   credential = "keychain:slack-user"
   poll_secs = 60                 # min 15
   lookback_hours = 72            # how far back discovery looks
   workspace_host = "acme.slack.com"
   ```

## Use

| Do | CLI | App |
|---|---|---|
| Follow a thread | `neil slack follow <link>` (Slack: **Copy link** on any message) | palette → *Slack: follow thread link* |
| See threads | `neil slack list [--json]` | palette → *Slack threads* |
| Reply | `neil slack reply <id> "text" [--mention]` (`-` reads stdin) | in the Slack threads list (`r`) |
| Open in Slack | `neil slack open <id>` | in the Slack threads list (`Enter` or `o`) |
| Mark read / stop | `neil slack read <id>`, `neil slack unfollow <id>` | in the Slack threads list (`m`, `x`) |
| Poll now | `neil slack poll` | the app polls in the background |

Auto-discovery follows threads in `channels` where Claude wrote, was mentioned, or replied.
If you unfollow a thread, discovery does not add it again. If you paste its link, Neil follows it again.

## Profiles

Each subscription belongs to the active profile (`--profile`, `NEIL_PROFILE` or
`global.default_profile`; see [Profiles](PROFILES.md)). For a profile `work`, Neil reads the
keychain entry `work/slack-user` (`neil --profile work secret set slack-user`), or the env
var `<VAR>_WORK`. Thus each profile can use its own Slack login. `neil slack list --all`
shows every profile.

## Safety

- The token is read from the OS keychain or an env var only. It is never logged, stored or
  shown in errors. Neil redacts the token and other secrets from previews and from the text you post.
- No token, a revoked token or a missing scope stops polling (fail closed). Neil then
  tries again after 15 minutes.
- Rate limits: Neil obeys `Retry-After` for all calls. Other errors back off per thread
  (15 s, doubling, up to 15 min). Neil polls at most 20 threads per tick.
- Neil opens only links of the form `https://<workspace>.slack.com/archives/…`, without a shell.
- Message text is untrusted data. Neil stores only a redacted one-line preview in its sqlite database.
  Control characters (terminal escape sequences, bell, C1 codes) and Unicode bidi / zero-width
  characters become spaces, both when a preview is stored and when `neil slack list` prints it.
  Links with such characters are refused.
- The token goes only to `https://slack.com/api`. The `NEIL_SLACK_API_BASE` override is for
  tests: debug builds accept only a loopback URL (`127.0.0.1`, `[::1]`, `localhost`), and
  release builds refuse to call Slack while it is set.
