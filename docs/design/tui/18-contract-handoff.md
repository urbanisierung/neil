# 18 · tui17-contract handoff

Branch `stage/tui17-contract`. Plan: `docs/research/round-3-plan.md` §2.1. Shared types, config
stubs, 4 migrations, 4 notify kinds. No behaviour change: nothing reads the new tables or keys yet.

## Exact names for the 7 downstream lanes

Types, `neil_core::review_loop` (`crates/neil-core/src/review_loop.rs`):

| Name | Notes |
|---|---|
| `LoopState` | 11 states, `as_str()` / `parse()` snake_case, `ALL`, `is_final()` (`done`, `capped`). Stored in `review_loop.state`. |
| `Step` | `CopilotRequest`, `Brief`, `SlackRoot`, `SlackReply`, `PrComment`; `as_str()` = `copilot_request`, `brief`, `slack_root`, `slack_reply`, `pr_comment` (`loop_step.step`). |
| `ThreadRef { channel, ts }` | `ThreadRef::new`. |
| `FindingSource` | `Copilot`, `Slack`. |
| `Finding { source, author, path, line: u32, text }` | `path` empty and `line` 0 when unknown. |
| `PortError` | `Capped(String)` (loop goes to `capped`), `Failed(String)`. |
| `Looked { findings, cursor }` | answer of `look`. |
| `trait ThreadPort: Send + Sync` | `post_root(channel, text) -> Result<ThreadRef>`, `reply(&ThreadRef, text)`, `look(&ThreadRef, cursor) -> Result<Looked>`. |
| `trait SessionPort: Send + Sync` | `send_brief(session_id, brief) -> Result<()>`, `is_idle(session_id) -> Option<bool>` (`None` = cannot tell). |
| `MockThread`, `MockSession`, `MockCall` | record calls; `push_look`, `fail_next`, `set_idle`, `set_fail`; never block. |

All port calls may be slow in real implementations: call from a job, never the UI thread.

Config (`neil_core::config`, all user config only):

| Section | Struct (file) | Keys, defaults |
|---|---|---|
| `[review_loop]` | `ReviewLoopCfg` (`config/review_loop.rs`) | `enabled=false`, `bot_logins=[]`, `max_rounds=3` (1 to 10), `auto_copilot=false`, `auto_reply=false`, `channel` (`Option`, none) |
| `[mentions]` | `MentionsCfg` (`config/mentions.rs`) | `enabled=false`, `user_id=""`, `handle=""`, `every_secs=300` (min 60), `max_runs_per_day=48` (1 to 288); enabled needs `user_id` or `handle` |
| `[focus]` | `FocusCfg` (`config/focus.rs`) | `default_minutes=45` (1 to 1440) |
| `[[repos]]` | `Repo` | new `cloud_env: Option<String>`, `cloud_with: Vec<String>`, `needs_secrets: bool`; `needs_secrets` with `cloud_env` is an error |

`Config` fields: `review_loop`, `mentions`, `focus`. `NOTIFY_KINDS` is 16 long; `neil_bridge::notify::Kind`
has `ReviewLoop`, `Mention`, `Reminder`, `Digest` (`ALL` is 16; a test keeps both lists equal).

Tables (migrations 0033 to 0036, `user_version` 36, each with `.down.sql`): `review_loop`,
`loop_step`, `thread_watch`, `mention`, `row_overlay`, exactly as plan §2.1. Defaults the plan left
open: `review_loop.head_sha ''`, `round 0`, `mention.state 'new'` (`new | seen | done`),
`mention.verified 0`, `thread_watch.next_look 0`, `looks_today 0`, `day 0` (`day` = day number of
`looks_today`), `thread_watch.state` has no default (the lane writes it). `loop_step` primary key
makes a second INSERT of one step fail: that is the H24 compare-and-set.

## Deviations from the plan (verified in code)

1. **`needs_secrets` was refused by the loader.** `load_str` rejects any key containing
   `token`, `secret`, `password`, `api_key` (`config/load.rs` `scan_secrets`). Fix: the exact key
   `needs_secrets` with a bool value passes; every other key and any non-bool value is still
   refused (tests in `tests/review_loop_cfg.rs`). The FieldDoc summary avoids the word "secret"
   (an existing test bans it).
2. **"Reject in a repo `neil.toml`" is not in `validate.rs`.** A project `./neil.toml` is an
   allowlist (`CWD_ALLOWED` in `config/load.rs`): everything not listed, including `repos`, the
   new sections and keys, is ignored and named by `neil doctor` (`Loaded::ignored`). Nothing to add
   there. Later full layers (`--config`, `$NEIL_CONFIG`) go through `merge_narrowing`
   (`config/narrow.rs`): `review_loop`, `mentions` come from the first layer; the three `[[repos]]`
   keys come from the first layer that names the repository (`clamp_repo` resets them for others).
   `focus` is display and timing only and merges like other plain sections.
   `validate.rs` only has the sanity checks above.
3. **`row_overlay.activity_id` references `activity(id)`**: the table and key exist as the plan says
   (`id INTEGER PRIMARY KEY`, migration 0025); no change. Foreign keys are on per connection:
   a cascade test sets `PRAGMA foreign_keys` itself.
4. Two registries the plan did not list needed a line: `neil_core::capabilities::ALL` (`data.global`
   `sections` now also `focus`, `review_loop`, `mentions`; a test requires every config section to
   belong to a capability) and the Settings sections `DEFS` in `neil-tui/src/views/lens/settings.rs`
   (3 sections: Review loop, Mentions, Focus). The three `[[repos]]` FieldDocs sit after
   `repos.review_flow.*` so the Settings row order of a repository entry is unchanged.
5. `docs/CONFIG.md` is generated from `config/docs.rs` `FIELDS` (regenerate: `cargo test -p neil-core
   --test config_docs print_table -- --ignored --nocapture`, paste between the markers).
   `docs/neil.schema.json`: `NEIL_BLESS=1 cargo test -p neil-schema`, then run it again.
   New hand-list keys in `tests/config_docs.rs`: `repos.cloud_*`, `repos.needs_secrets`, `review_loop.channel`.

## Verified facts

- `SlackPoster::post_message(channel, text, Some(thread_ts))` replies in a thread (plan correction).
- Tests that count migrations (`storage.rs`, `hub_data.rs`, `projects.rs`) now expect 36.
- Settings form and `neil config` pick the 16 kinds from `NOTIFY_KINDS`; no other list needed edits.
- No code reads the new config or tables; with defaults nothing runs.
