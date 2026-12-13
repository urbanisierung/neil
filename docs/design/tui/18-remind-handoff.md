# 18 · tui17-remind handoff

Branch `stage/tui17-remind`. Plan: `docs/research/round-3-plan.md` §2.6, on the contract
(`18-contract-handoff.md`). Demo data only (`acme/widgets`).

## Built

| Piece | Where |
|---|---|
| Row snooze / remind-at store: `row_snooze`, `row_remind`, `rows_snoozed`, `rows_wake`, `reminders_due`, `reminder_take` (compare and set), `digest_facts` | `crates/neil-storage/src/row_overlay.rs` (`mod` + `pub use` line in `lib.rs`) |
| Focus (pure state + process instance) | `crates/neil-core/src/focus.rs` |
| Digest text, once-per-day rule (pure) | `crates/neil-core/src/digest.rs` |
| `neil digest [--since 24h]` | `apps/neil-desktop/src/digest.rs`, `Cmd::Digest` in `cli.rs`, one arm in `main.rs` |
| Leader tick: due reminders, focus end, daily digest | `apps/neil-desktop/src/remind.rs`, one `spawn` line in `main.rs` |
| Remind prompt parser: `1h`, `1h30m text`, `tomorrow`, `tomorrow 9[:30][am\|pm] text` | `crates/neil-tui/src/views/lanes/remind.rs` |
| Palette entry `Focus: hold all but questions` / `Focus: end` | `Action::ToggleFocus` (keymap, registry, palette, actions) |

## Decisions

- **Focus hold sits in the notifier** (`neil-bridge/src/notify.rs`, new `Skip::Held`, 3 lines): the
  only path every notification takes. Passes: `question_waiting`, `test`. The summary is sent as kind
  `digest` (the one new kind that fits; `focus` ended, so it is not held). Max 200 held items kept,
  the rest counted. Focus is memory only per instance.
- **Reminder fires once**: `reminder_take(activity, at)` is an `UPDATE ... WHERE remind_at = at`
  (one winner), and the instance registry slot `remind:<activity>:<at>` is claimed first (H24).
  A follower that sees the slot done clears its own copy.
- **Digest on "first activity of a day"** = first leader tick of a local day with a non-quiet
  digest, slot `digest:<day>`. A quiet day shows nothing. There is no activity signal in headless, so
  "first tick with something to say" stands in.
- **Digest facts**: needs-me = `activity_state.needs` minus snoozed rows; mentions = `state='new'`,
  `verified=1`, seen since; failed = sessions with `status='failed'`, unarchived, updated since;
  loops = `review_loop` rows by state. Output is stable: same store + same `now` = same bytes.
- The reminder text is clipped to 200 chars, control chars removed, before it is stored.

## Not done (unverified or unwired)

1. **The remind prompt and row snooze are not reachable from the UI.** The parser and the store
   exist and are tested. Hooking them needs `AppHandle` to gain a db fn (activity key to id, then
   `row_snooze` / `row_remind` on a job) and a prompt mode in `neil-ui` (shared files, not in the
   lane's list). The stage's own item snooze (`stage::item_overlay`, file `ui-stage.toml`) keeps
   working and still hides PR rows; it does not write `row_overlay`. Follow-up issue text below.
2. `rows_snoozed` is not yet read by any lens, so a `row_overlay` snooze hides nothing in the UI.
3. The Digest and Reminder toasts were not seen on a real desktop (no `os-notify` here).
4. Two real instances were not run; the once-only claim is covered by the CAS test and the existing
   registry tests.

## Checked

- `cargo fmt`, `cargo clippy --workspace --all-targets -D warnings`: clean.
- New tests: storage `row_overlay` (hide and return on time, reminder taken once, changed reminder
  not taken by the old time, unknown row refused), core `focus` (hold, one summary, clamp, cap),
  core `digest` (stable text, once per day), desktop `digest` (fixed clock), tui `remind` (parser).
- Full `cargo test --workspace`: all pass except 4 that needed registrations for the new `focus` action and `digest` command (golden, registry list, stage parity, capability); fixed and those 4 re-run green. The other crates were not re-run after that fix.

## Issue text (cannot file from here)

Title: Wire row snooze and remind-at to the UI.
Body: `neil_storage::Db::{row_snooze,row_remind,rows_snoozed}` exist (lane tui17-remind). Add an
`AppHandle` fn that maps an `ItemKey` to an activity id and writes them on a job; read
`rows_snoozed` in the queue lens; add a prompt mode that uses `lanes::remind::parse`; and make the
item snooze handler call it for non-session rows.
