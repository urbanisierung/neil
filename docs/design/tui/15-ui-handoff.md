# 15 · UI open items (lane tui13-ui)

## Done
- Settings Sections rail: two columns at >= 100 cols (`w-46`), all 50 rows fit at 120x40; 80x24 stays one column with `↑n/↓n`. `ui/form.rs` `Items.cols`; `j/k` move in reading order. Test `the_rail_shows_every_section_when_wide_and_cues_the_rest_when_small`.
- 16-colour violet: `theme::app_colors(theme, depth)`; at Ansi16 MERGED uses a magenta-hued twin (#e071f7 dark, #c050df light). Other depths unchanged. Test `merged_is_purple_by_depth`. Cause: cascivo `to_16` picks nearest hue; #a371f7 (hue ~265) is on the blue side of 270, Magenta is at 300.
- Title-group folds kept across runs: `ui-left.toml` (`folded_titles`, key hashes only) in the per-user prefs dir, read/written on jobs (`Msg::LeftLoaded` / `LeftSave` in `lanes/catchup.rs`). Test `folded_title_group_is_kept_across_restarts`.

## Decisions
- No migration (existing prefs-file mechanism reused); 0033 stays free.
- Fields pane is narrower at 120x40 (`max_concurrent_session` clipped to 22 chars).

## Not done
- Job wiring of the fold load/save is not covered by a test (the Left tests have no job runner).

## Upstream (cascivo, generic)
- `to_16` should map violet hues (about 250-290 with high saturation) to Magenta, or allow a per-depth custom colour override. Then the Ansi16 branch in `app_colors` can go (cascivo/cascivo#357 item A).
