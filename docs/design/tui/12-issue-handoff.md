# 12 Issue lane handoff (`tui10-issue`, 2026-12-12)

Plan: [`12-activities-r3-plan.md`](12-activities-r3-plan.md) §2.2. Spec:
[`12-activities-r2.md`](12-activities-r2.md) S1, S3. Steps followed:
[`12-kind-handoff.md`](12-kind-handoff.md).

## What exists

| Piece | Where |
|---|---|
| Kind row `issue` (`a i`, `⊙`, polled, parent of sessions, item) | `neil-core/src/kind.rs` |
| Read-only shapes `gh_issue_list` (optional `--assignee @me`), `gh_issue_view` | `neil-runner/src/shape.rs`, tests `neil-runner/tests/readonly_gh.rs` |
| Parse to `ItemState`, list (yours first), brief, `poll_assigned` | `neil-github/src/issue.rs` |
| `poll_review` and the condition dispatch | `neil-github/src/pr_subs.rs` |
| Conditions `review`, `assigned` | `neil-storage` `CONDITIONS`; desktop `pr_subs.rs` (`kind_of`, `heading`) |
| The kind view (badge, `•`, tally, Details, `s`, `o`) | `neil-tui/src/views/lanes/kinds/issue.rs` |
| The brief form (shared: run and ext call it) | `kinds/brief.rs`: `Msg::Open(Req { parent, project, title, key, load })`; `load: fn(&dyn Store, &str) -> Result<String, String>` runs on a job |
| `Op::StartUnder`, `Store::start_under` | `lanes/mod.rs`; desktop `home_store.rs` nests the new session's row |
| `Store::open_issues`, `issue_state`, `issue_brief` | `home/store.rs` (defaults), desktop `home_store.rs` |
| Add flow `Purpose::Issue` | `lanes/local.rs` (the PR-watch flow, one repository skipped) |
| Review wanted | `Snapshot::review` (from the `review` subscriptions' matches); `watch_pr.rs` badge, `status::wants_review` |
| Unread mark | `poll::Cache::seen` (a cell: set when drawn); `status::UNREAD` |
| `BrowserLink::Issue(IssueLink)` | `neil-ui/src/model.rs` |
| Hints `ISSUE_REPO`, `ISSUE_LIST`, `ISSUE`, `BRIEF`; `PICK_TOP` letters | `neil-ui/src/stage/keys.rs` |
| Demo | `demo.rs` `seed_issues` (project "Widgets", `acme/widgets#12/#9/#7`) |
| Tests | `tests/lanes_issue.rs` (snapshots 80x24, 120x40, 200x60), `typing.rs` two rows, unit tests in `issue.rs`, `brief.rs`, desktop `pr_subs.rs` |

## For `LANES.md` (note lane)

- Kind row: `a` `i` · Issue · mark `⊙`.
- Status row: `○` open, `●` done, `⊘` not planned, `…` not read, `•` new comment, then the
  session tally. Never `!`.
- Keys: `s` session from the issue (brief form: `Ctrl+T` this machine/cloud, `Ctrl+S` start),
  `o` open on GitHub.

This lane added those lines to `docs/LANES.md` directly (note had not merged).

## Shared touch points changed

`kind.rs` (one variant, one row), `kinds/mod.rs` (two `mod` lines, one arm, the letters
test), `lanes/mod.rs` (`Op::StartUnder`, `Msg::Brief`, `State::brief`, key, paste, F1),
`view.rs` (overlay, hint suppression), `local.rs` (`Purpose::Issue`), `poll.rs` (`seen`),
`watch_pr.rs` (review badge), `status.rs` (`item_unknown`, `UNREAD`, `wants_review`),
`home/store.rs` (`Snapshot::review`, four `Store` methods), `subs.rs` (condition words),
`picker.rs` (letters test), `keys.rs`, `capabilities.rs` + `docs/CAPABILITIES.md`
(`lanes.issues`), `demo.rs`, `typing.rs`, `home_projects.rs` and neil-core tests (item kinds
are not derived; `add_item` shows in the planner prompt now).

## Decisions

- The brief's toggle is `Ctrl+T`: `Tab` moves the focus between widgets before the lanes
  see it.
- The brief is capped at 4,400 characters (title, address, 4,000 of body); a longer one is
  refused with the count, not cut.
- Body lines in Details come from the stored facts (16 at most, so about 11 body lines, not
  20): Details draw no network read.
- The unread baseline is the first comment count this run sees: comments that arrived while
  Neil was closed do not mark the row.
- A review-requested PR's "needs you" comes from the subscription's stored matches, so every
  instance shows it and it clears with the next poll after the review.
- `start_under` reads the new session id from `start_session`'s line ("session <id>
  started") and nests its row; a failure to nest leaves the session started, unfiled.

## Cut or deferred

- The add flow's list is not refreshed while open; Details show no comment text.
- The `gh.pr_ready` event kind is reused for "assigned" and "review" announcements.
- No snapshot of the `•` mark in the demo (it is in-memory per run); `lanes_issue.rs`
  covers it.
