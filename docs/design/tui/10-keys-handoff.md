# 10 tui8-keys handoff (E1, V2, V3, V4, V8)

Lane `stage/tui8-keys`, plan [`10-eval-r3-plan.md`](10-eval-r3-plan.md) §2.2.

## Shipped

| Item | What | Where |
|---|---|---|
| E1 | `Ctrl+S` is the commit key: first row of `CONFIRM` and `FIELD_REPLY`, so `accept_key()` / `send_key()` and every chip name it. `Ctrl+J`, `Ctrl+Enter`, `Alt+Enter` stay bound, not shown. | `neil-ui/src/stage/keys.rs` (`commit` module) |
| E1 | Sending fields outside the stage table: text area (watched reply), feedback, Slack thread, classic new-session form. | `ui/textarea.rs`, `feedback.rs`, `slack_thread.rs`, `textfield.rs` |
| E1 | Hints: confirm bar, PR lens and pane confirm lines, dialogs row, feedback button, strip notice in terminal focus, slash-command toast. | `layers/confirm.rs`, `lens/prs.rs`, `stage/pr.rs`, `dialogs/*`, `strip.rs`, `slash_pick.rs` |
| E1 | `keys.commit` (config, docs row, Settings → Keys through the docs table). A configured chord is read as `Ctrl+S` in a confirm or field (`Scope::binding`); `key_words` writes it in every hint. Only legacy-reachable chords (`commit::allowed`); another keeps `Ctrl+S` and the start toast says why. | `neil-core/src/config/{schema,docs}.rs`, `app.rs` start |
| E1 | `Action::LocalResult` → `alt+u`. | `registry.rs`, `view.rs` |
| V2 | `?` over the lanes: the focused lane's (or modal's) table from `keys::lanes`, then LANES (global keys, F1, the Esc rule), then the Stage sections. | `layers/help.rs::lanes_sections`, `stage/layers.rs::help_with` |
| V3 | `F1` in picker, local, subs, profiles opens help on its keys tab; their footers carry `F1 help` (last, dropped first by `fit`). | `lanes/mod.rs` `key()` (one arm), `keys::lanes` tables |
| V4 | Lanes confirms in words, `warning` bold: "Delete project X and 2 sub-projects? y deletes, any other key cancels". `y` or the commit key answers; any other key (Enter too) cancels; the project confirms set status "cancelled". | `lanes/{mod,view,subs,profiles}.rs` |
| V8 | Esc rule in help (LANES section). Esc in Activities moves to Projects. `q` is no longer back in the picker top level and the subscriptions list. | `keys::lanes::ESC_RULE`, `lanes/mod.rs` `edge()`, `picker.rs`, `subs.rs` |

## Tests

- `neil-ui/tests/stage_safety.rs`: `Ctrl+S` commits every confirm case once (repeat inert);
  after a closed confirm `Ctrl+S` is inert; in terminal focus `Ctrl+S` reaches the PTY
  (route table and both tabs). Fuzz streams exclude `Ctrl+S` like the other commit keys.
- `neil-tui/tests/commit_key.rs`: `keys.commit = "alt+s"` (own process: the key is global)
  moves behaviour and hints; disallowed values fall back.
- `neil-tui/tests/layers_help.rs`: help in each lane lists that lane's keys; F1 in a lanes
  modal; snapshots `layers/help_lanes_*`.
- `neil-tui/tests/lanes.rs`: confirms in words, habitual keys cancel, `Ctrl+S` answers; Esc
  moves a lane left.
- Goldens regenerated: `keys.txt`, `stage_keys.txt`, `registry.txt`, `howto.txt`.

## Not done / notes

- `site/` still says "Ctrl+Enter" in three pages; left to `tui8-site` (owns the site).
- Doc comments in files this lane does not own (`stage/mod.rs`, `other_pane.rs`, `anu.rs`,
  `answer.rs`, `layers.rs`, `pr_pane.rs`, `keymap.rs`) still name `Ctrl+Enter` where they
  describe the alias path; no user-facing text.
- `Ctrl+Enter` in terminal focus is still held back with the strip notice (now naming
  `Ctrl+S`); `Ctrl+S` there is the program's.
- The lanes `status` is still a plain `String` (the look lane splits it into kind + text;
  "cancelled" is set in `Msg::Cancel`).

## Kit gaps

None new. A help overlay that takes app-provided sections before its own (done here with
`help_with`) would be a small generic API: "let the host prepend sections to the keymap
help".
