> **Superseded (phase 5, GUI removed):** see docs/design/tui/.

# cascivo `lower_css` / `cascivo-blitz` instead of hand-written tokens: not adopted

Date: 2026-12-06. Owner condition: adopt only if quality does not go down. Source read:
github.com/cascivo/cascivo `main` (`crates/cascivo-html/src/blitz/`, `crates/cascivo-blitz/`).

## Result

Not adopted. Neither option improves the shipped UI, and `cascivo-blitz` makes it worse
(size, a second CSS engine, a UI rewrite).

## `cascivo_html::lower_css` (Target::Blitz) at build time

- What it does: `lower_containers(css).replace(":focus-visible", ":focus")`. It rewrites
  `@container` to `@media` and `:focus-visible` to `:focus`. Nothing else.
- `crates/neil-ui/assets/neil.css` has 0 `@container` and 0 `:focus-visible` rules
  (`grep -c` = 0). The output is the input, byte for byte: same computed CSS, same pixels.
  A before/after screenshot run cannot show a difference, so none was made.
- Cost with no gain: one more dependency (cascivo-html) and a build step for an identity
  transform. Runtime cost would be zero only as a build-time step; at start-up it would be
  a string pass on the UI thread for nothing.
- It does not replace the tokens. `lower_css` lowers a stylesheet; it ships no token values.

## `cascivo-blitz` crate

- Pins `blitz-dom` / `blitz-html` / `blitz-paint` `=0.3.0-beta.4` and Stylo 0.22. Neil runs
  Blitz `0.3.0-beta.6` and Stylo 0.24 through `dioxus-native 0.8.0-alpha.4`. The pins do not
  unify: either a Blitz downgrade, or two Blitz + Stylo copies in the binary (Stylo alone is
  2.1 MB, the renderer 7.4 MB: `size-breakdown-2026-12.md`).
- It renders cascivo `.cv` documents in its own winit shell. Neil's UI is a Dioxus vdom
  (`neil-ui/src/gui`); using it means rewriting the GUI, not swapping a stylesheet.
- `publish = false`: only a git dependency, outside the release lock discipline.

## Tokens

cascivo's design tokens are `--color-*`; neil's are `--cv-*` with their own dark and light
values, guarded by the WCAG checker (`neil-ui/src/contrast.rs`) and the screenshot baselines.
Switching to cascivo's values is a visual redesign, not a lowering step; out of scope for
"no quality decrease".

## Revisit when

- neil.css starts using `@container` or `:focus-visible` (then lower at build time, in
  `build.rs`, never per frame), or
- `cascivo-blitz` tracks the Blitz version that `dioxus-native` uses.
