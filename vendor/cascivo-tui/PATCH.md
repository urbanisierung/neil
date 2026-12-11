# Local patch to cascivo-tui 0.2.1

Upstream: https://github.com/cascivo/cascivo (MIT). Copy of the crates.io 0.2.1 sources
(`src/`, `Cargo.toml` without the example entry, `README.md`).

Single change, `src/layout.rs` `Walk::title_style` (and `Theme::resolve` made `pub(crate)`):
a border title keeps the old style (accent, bold) unless the class sets an explicit
`border-<role>`. Then the title takes the border colour and is bold only on a
`border-thick`/`border-double` border. No class used the explicit border colours before, so
every existing frame draws as before. Neil uses it for focus frames
(`neil_tui::ui::frame`): focused = thick accent border + bold accent title, idle = plain muted
border + muted title; under `NO_COLOR` the weight still shows focus.

No public API change. Drop this copy and the `[patch.crates-io]` entry once upstream has it.

Second change: `Placement::At(x, y)` (`src/node.rs`, `src/layout.rs`) for anchored popups.

Upstream tracking: every patch here, and every kit gap worked around in `neil_tui`, is listed
in one running issue, https://github.com/cascivo/cascivo/issues/352 (new one once it closes).
