# 18 · tui17-thread handoff

Branch `stage/tui17-thread`. Plan: `docs/research/round-3-plan.md` §2.3. Slack side of the review
loop: templates, read-only look, backoff, caps, keyed posts. Nothing calls it yet: `tui17-eval` wires it
(the new module has `#![allow(dead_code)]` until then; remove the line when wired).

## What was built

| File | Content |
|---|---|
| `neil-bridge/src/thread.rs` | `root_text`, `reply_text`, `fallback_comment_text` (H27 templates); `ClaudeLook` (one read-only run: tool `slack_read_thread` only); `select` / `parse_numbered` / `parse_look`; `should_fallback`, `is_ambiguous`, `guard_text` |
| `neil-subscribe/src/thread_watch.rs` | pure `Watch` + `decide(now, cap)`: backoff 5, 15, 60 min (then 60), stop after 24 h, per-day cap (default 24), `look_now` |
| `neil-storage/src/thread_watch.rs` | `ThreadWatchRow`; `thread_watch_add / save / get / by_key / due`; `thread_claim_step` / `thread_release_step` (the H24 compare-and-set on `loop_step`); `step_key` |
| `apps/neil-desktop/src/slack_thread.rs` | `SlackThreadPort` (`ThreadPort`); `post_root_once`, `reply_once`, `look_once`; `Key {repo, pr, sha}` |
| `slack_post.rs` | `parts(w)`: shared connector + runner set-up (the old `poster` uses it; no behaviour change) |

Poll state lives in `thread_watch.cursor` JSON `{"c":read cursor,"n":attempt,"t0":start,"k":"repo#pr#sha"}`;
no migration. States written: `watching`, `capped`, `expired`.

## Decisions

1. **`post_root` posts the root only** (`post_message(.., None)`), not `post_root_with_thread`: that call
   also posts a second text, and the plan's template has none at root time. The reply is a separate step.
2. **Keyed steps** (H24): `post_root_once` / `reply_once` claim `loop_step` before the write. A write that
   failed for a known reason gives the step back, so a retry posts only the missing part. An error that says
   "unknown whether" (run died, root may be in Slack) keeps the step: no second root; the loop shows the error.
3. **Findings are chosen by Neil, not the model** (H26): the run only lists messages; `select` drops the root,
   anything at or before the cursor, and the owner's own messages (Slack user id or display name from
   `[mentions] user_id` / `handle`, passed by the caller). Only `1.` / `2)` / `3:` lines are findings. Text
   is redacted and cut to 500 chars, 20 findings per look. The cursor moves even with no finding.
4. **Failed looks count** against the day cap (a broken connector cannot loop). "Look now" skips the wait
   only; the cap and the 24 h stop stay (H28). `capped` is final until a person acts.
5. Fallback: `should_fallback(&PortError)` (channel not found, not a member, private, Connect, no connector)
   tells the loop to post `fallback_comment_text(url)` through `GhPrComment`. The same template as the root.
6. Daily cap: `slack_thread::daily_cap()` returns the plan default 24; no config key exists in the contract.

## Unverified (needs a real connector; none in this environment)

- **Reply by `thread_ts`**: the existing `ClaudeSlack` prompt does it and the contract handoff recorded
  `post_message(.., Some(ts))` as working in code, but no live Slack run was made here.
- **Read one thread after a cursor**: the prompt asks the connector's `slack_read_thread` for replies after
  a ts; the tool name is in `SLACK_READ_TOOLS`. Whether the connector can filter "after ts" itself is not
  known: `select` filters again, so a connector that returns the whole thread still works (costs tokens).
  Please run one `look` against a test thread in `#reviews` and check `user` ids come back (owner filter
  falls back to display name).
- Real message shapes (Claude app replies with numbered lists, markdown bullets, `path:line` forms).
- Slack Connect / private channel error wording; `should_fallback` matches a few words only.
- `block_on` on a runtime handle: the port must be called from a job thread outside the runtime.

## Checked

- `cargo fmt`, `cargo clippy --workspace --all-targets -D warnings`: clean.
- Tests: 6 `thread_watch` (pure clock), 11 `neil-bridge thread`, 3 storage, 6 desktop `slack_thread`
  (one root and one reply per `(pr, sha)`; failed reply retries without a second root; ambiguous root not
  retried; cap stops looks and state reads `capped`; 24 h expiry; backoff and cursor).
- Full workspace run: see CHANGELOG / branch status.

## Issue text (cannot file from here)

> **Review loop: run one live Slack look.** `neil-bridge::thread::ClaudeLook` is covered by fakes only.
> Run it once on a test thread in `#reviews` (owner reply + one numbered reply) and confirm `ts`, `user`,
> `author`, `text` come back and that replies after the cursor are the only new findings.
