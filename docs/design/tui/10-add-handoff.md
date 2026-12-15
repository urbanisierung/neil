# 10 Handoff: lane tui8-add

Branch `stage/tui8-add`. Decisions E8, E6, E5 of [`10-eval-r2.md`](10-eval-r2.md).

## Shipped

- **E8.** Picker start rows with letters `l o c t p w s k q` (shown on each row, tested one
  by one in `tests/lanes_add.rs`). `a s` opens Subscriptions of the project, `a k` the Slack
  dialog, `a q` the profiles view. The menu shows `a l`. The picker list is `arrows_only`
  now, so `k` is a letter at the top level; `j`/`↓` and `↑` still move, and `l`/`→` no
  longer drills (use `→`). A field of the picker types every letter (`typing.rs` rows
  updated to start with `a w` / `a p`).
- **E6.** `a o`/"New opencode session" starts the local flow with the agent preset. An Agent
  step appears after the repositories only when `Store::agents()` (a job probe:
  `program_installed`) reports more than one agent and none is preset; it preselects
  `default_agent`. opencode skips the Model step (no `--model`). `LocalStart.agent` carries
  the choice to `SpawnRequest.agent`. `Snapshot.opencode` (one query on `sessions.agent`)
  gives the row mark `◇` and the Details lines "Agent opencode", "no prompt detection (may
  be waiting)", "resume not supported".
- **E5.** `@` / `Ctrl+V` in the Activities lane, `Ctrl+g @` / `Ctrl+g v` in terminal focus
  (`Act::Attach`/`AttachClip`; `Ctrl+g v` was a "use your terminal's paste" note, the
  `Ctrl+Shift+V` chord keeps it). The clipboard copy runs on a job (`clip::paste_image`);
  a refusal names the reason (cloud: "o opens it on claude.ai"; not running; no image or no
  helper). Staged count shows in Details. Token per agent: `prompt_text_for`.

## Cut / not verified

- **opencode**: not installed here. Not verified: that opencode loads an image given as
  `@path`; the resume flag (`opencode --help`). Neither is wired; opencode gets `@path` for
  images and files, and a failed opencode session is not resumed. Verify with a real
  opencode before relying on either.
- Path completion in the attach field and the chip count on the activity row were cut
  (Details shows the count). The attach path field keeps its existing `typing.rs` row.
- No new `typing.rs` row: no new text field (the picker's own rows were re-pointed).

## Shared touch points

`storage/resume.rs` (`opencode_sessions`), `home/store.rs` (`Snapshot.opencode`,
`LocalStart.agent`, `Store::agents`), `desktop/home_store.rs`, `lanes/mod.rs` (`Attach`
arms), `lanes/view.rs` (agent facts), `neil-ui` `attach.rs` + `keys::lanes` rows (`@`,
`Ctrl+V`, `Ctrl+g @/v`, `LOCAL_AGENT`, `PICK_TOP`), `term/input.rs`, goldens `howto.txt`.

## Kit gaps

None new.
