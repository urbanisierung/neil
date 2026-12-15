# 18 · tui17-loop handoff

Branch `stage/tui17-loop`. Plan: `docs/research/round-3-plan.md` §2.2, rules H23 to H29 (§1),
touch points (§3). Builds on `neil_core::review_loop` (docs/design/tui/18-contract-handoff.md).
Copilot side only; the Slack states pass through unchanged for `tui17-thread`.

## What exists now

| Piece | File | Names |
|---|---|---|
| Read shape | `crates/neil-runner/src/shape.rs` | `Shape::GhPrReviewRounds { repo, number }` (`gh_pr_review_rounds`): one `gh api graphql` with fixed fields: viewer login, PR state, author, head, pending requests (`__typename` + login), last 50 reviews (id, author `__typename` + login, state, commit, inline comment count). |
| Write shape | same | `Shape::GhCopilotReviewRequest { repo, number }` (`gh_copilot_review_request`): `gh api -X POST repos/{o}/{r}/pulls/{n}/copilot-code-review`, exact argv pinned in `deny_scan`. |
| ETag path | same | `ApiPath::Pull(repo, n)` for the conditional `GhApiGet`. |
| Bot match | same | `bot_login_matches(login, bots)`: case-insensitive, a trailing `[bot]` stripped on both sides (GraphQL and REST spell the login differently). Empty list or login never matches. |
| CAS write | `crates/neil-runner/src/write.rs` | `Verify::CopilotRequested { bots, head }` (journal key `{pr}:copilot:{head}`), must pair with `Precondition::HeadSha(head)`. |
| Policy | `crates/neil-github/src/policy.rs` | `GhAction::RequestCopilot` ("request copilot"), keelstack and bosun. `FLOW` unchanged. |
| Parse | `crates/neil-github/src/copilot.rs` | `parse_rounds`, `ReviewRounds`, `BotReview`, `verdict` → `RoundVerdict { NotRequested, Pending, Clean, Findings }`, `rounds_seen`, `mine` (H25), `classify_request` (409 → requested, 422 / 429 → `Capped`), `request_op` (policy + head pin + verify). |
| Flow | `crates/neil-github/src/loop_flow.rs` | pure `next(state, &Facts) -> (state, Vec<Step>)`, `refusal`, `Key { Brief, RequestCopilot, Resume, Stop }`, `SessionFact`, `slack_brief` (quoted, redacted, clipped to the given bytes). |
| Storage | `crates/neil-storage/src/review_loop.rs` | `LoopRow`; `Db::loop_start`, `loops`, `loop_get`, `loop_save` (CAS on old state), `loop_stop`, `loop_step_take` (H24 key, INSERT OR IGNORE), `loop_step_taken`. Findings ≤ 50, text ≤ 1000 chars. |
| Session port | `crates/neil-orchestrator/src/loop_send.rs` | `LoopSender` (`SessionPort`): cloud → `send_cloud`; local → one line via `send_line` (`Surface::Local`, ≤ 4000 bytes). `idle_of(status, state)` from the `[[state]]` names. Call from a blocking job only. |
| Poller | `apps/neil-desktop/src/review_loop.rs` | `spawn_review_loop` (started in `main.rs`, returns at once when `enabled = false`), `start(w, repo, pr, session)`, `press(w, repo, pr, key)`. |

## Decisions

1. **Bot identity (H26):** a reviewer is the bot only when `gh` JSON says `__typename == "Bot"`
   and the login is in `[review_loop] bot_logins`. No login is in code. `parse_rounds` with an
   empty list sees no bot; the write's verify with an empty list accepts any `Bot` (so a manual
   request can still be confirmed). `auto_copilot` needs a non-empty `bot_logins`.
2. **Manual default:** without a key, `next` returns no step, except `auto_copilot` after a push
   with no pending request. The brief is always manual (it goes into a session).
3. **Ruleset re-review (task 4):** after a push, a pending bot request means GitHub already asked
   again: `verdict` is `Pending` and no POST is made.
4. **H24:** every step is `loop_step_take(repo, pr, head, step)` first; a taken key is reported as
   "already taken" and skipped. The write itself also runs through the runner's CAS journal
   (head pin, verify). The row is saved with CAS on its old state.
5. **Leader only:** the poller, `start` and `press` check `instance::is_leader(None)`.
6. **Polling:** 15 s tick, a PR at most every 60 s, `GET pulls/{n}` with `If-None-Match`; a 304
   skips the GraphQL read; a full read at least every 600 s (a review may not change the PR's
   ETag). ETags live in memory only.
7. **Rounds:** `round = max(stored, bot reviews seen)`, +1 per confirmed request; a request at
   `round >= max_rounds` goes to `capped` with no write (round 4 refused at 3).
8. **First tick:** stored head is empty, so the first tick counts as a push; with `auto_copilot`
   that may request a review at once (only if none is pending).
9. **Findings:** Copilot findings are stored as one summary `Finding` (count + review id); the
   brief itself comes from `pr_task::gather(AddressReview)` (threads). Slack findings, when the
   thread lane stores them, use `slack_brief`.
10. **Events:** `loop.step` (step, outcome), `loop.state` (from, to), redacted; OS notification
    kind `review_loop` on entering `copilot_findings`, `copilot_clean`, `done`, `capped`, `unknown`.
11. **Touch points:** `main.rs` got two lines (`mod review_loop;`, the spawn) beside `pr_subs`;
    `neil-storage/src/lib.rs` one `mod` line and a `pub use`; `neil-github/src/lib.rs` two `pub mod`
    lines; `neil-orchestrator/src/lib.rs` one `pub mod` line.

## Unverified (could not check here)

- **Plan task 1 not done on a real PR.** The only repository this session reaches has no PR with
  any review, and this environment refuses GraphQL. Still open: the Copilot reviewer's login and
  `__typename` in `reviews` and in `reviewRequests.requestedReviewer` (assumed `Bot`); that a
  zero-comment review appears with `comments.totalCount = 0` (code treats it as `Clean`).
- **The endpoint `POST …/pulls/{n}/copilot-code-review`** is taken from the plan as written; its
  existence and its 409 / 422 / 429 answers are not confirmed. If it does not exist the write
  fails with the `gh` error on the row (no state change). Fallback to check: `POST
  …/pulls/{n}/requested_reviewers` with the configured bot login.
- `claude -p --cloud` into a sleeping cloud session (task 1): not run. `send_cloud` is the
  existing path; its errors land on the row as `last_error`.
- A review submission changing the PR's ETag: assumed not guaranteed, hence the 600 s full read.
- H23 (Auto-fix warning on the row) is not implemented here: no session field reports Auto-fix.
  The queue lane should show `unknown` for it.

## Left for other lanes

- `tui17-queue`: call `review_loop::start` / `press` from a job on the loop row keys (both are
  `#[allow(dead_code)]` until then).
- `tui17-thread`: Slack states and steps (`SlackRoot`, `SlackReply`, `PrComment`); `next` leaves
  them unchanged and the poller answers "not handled here" for those steps.

## Issue text (cannot file issues from here)

> **Verify the Copilot review loop on a real PR.** On a PR in a test repository with Copilot
> review on: run the `gh_pr_review_rounds` query and note the bot's `__typename` and login in
> `reviews` and in `reviewRequests`; leave one review with zero comments; call `POST
> repos/{o}/{r}/pulls/{n}/copilot-code-review` twice and note the status codes. Update
> docs/design/tui/18-loop-handoff.md and `copilot::classify_request` if they differ.

## What I checked

- `cargo fmt --all`, `cargo clippy -q --workspace --all-targets -- -D warnings`: clean.
- Acceptance in `apps/neil-desktop/src/review_loop/tests.rs` (MockExec, in-memory Db,
  MockSession): manual round trip `copilot_wait → copilot_findings → fixing → copilot_wait →
  done` with zero writes until a key; a taken step is not written again (second instance); round
  4 refused at `max_rounds = 3`; a foreign PR refused at start and `unknown` when running; a 304
  skips the review read.
- `loop_flow` transition table (every state), `copilot` parse cases, storage CAS tests, runner shape,
  CAS and `tests/copilot.rs` cases.
- `cargo test --workspace --no-fail-fast`: 4,854 passed, 0 failed. `UPDATE_SNAPSHOTS=1 cargo test -p neil-tui`: 769 passed, no snapshot changed.
