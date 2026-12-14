# 21 · Activity icons (lane tui21-icons)

Every activity kind now shows an emoji icon in the lanes tree, the add picker and Find.

## Map (`neil-core/src/kind.rs`, `KindSpec::icon`; the only place)

| Kind | Icon | Plain mark | Why |
|---|---|---|---|
| local (Claude) | ✳ | ● | The Claude spark. U+2733: one codepoint, no VS16, one cell everywhere. Other agents keep their own mark. |
| cloud | 🌐 | ◆ | A cloud glyph (☁) has text/emoji width ambiguity; the globe is always wide. |
| terminal | 💻 | $ | 🖥 is not emoji-presentation by default; 💻 is. |
| pr | 🔀 | # | |
| watch_pr | 👀 | ◎ | |
| watch_cmd | 🔁 | ⟳ | |
| note | 📝 | ✎ | |
| issue | 📌 | ⊙ | |
| run (CI) | 🚦 | ≫ | |
| slack | 💬 | @ | |
| ext (plugin) | 🧩 | ⊞ | |
| service | 🔧 | ⇄ | ⚙ is width-ambiguous. |

No separate kinds exist for GitHub review, Slack mention or reminder; they ride on pr/slack rows, so they show those icons. A new kind adds one table row (tests: one codepoint, 1–2 cells, unique).

## Width

Icons are single codepoints (no VS16, no ZWJ). `ui/icons.rs::lead` pads every lead to two cells in emoji mode, so `🔀`, `✳ ` and the one-cell `⎇` and `#` leads of branch and PR rows (and other agents' marks) start their labels in one column. Painting goes through ratatui's buffer (`unicode-width`), which blanks the right half of a wide glyph and cuts it cleanly at an edge. Tests assert the widths.

## Fallback

Plain one-cell marks when `NO_COLOR` is set, `TERM` is `linux` or `dumb`, or `NEIL_ICONS=plain`; `NEIL_ICONS=emoji` overrides. Read once at start (`icons::init_from_env`). The snapshot harness runs in emoji mode, including `focus_nocolor`, which only tests the theme.

## Not done

- Home, session rail and palette use their own marks (state dots, not kinds); left unchanged.
- No config key; env only.

## Upstream issue text

> cascivo-tui `TreeRowRef::lead` draws `"{lead} "`, so a one-cell lead and a wide emoji lead put the label in different columns. Ask: a `lead_width(cells)` (or width-normalising lead) so mixed leads align without padding strings. Neil pads leads itself meanwhile.
