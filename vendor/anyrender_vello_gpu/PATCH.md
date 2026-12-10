# Local patch to anyrender_vello_gpu 0.12.1

Upstream: https://github.com/dioxuslabs/anyrender (`crates/anyrender_vello_gpu`, MIT OR Apache-2.0).
Pulled in by `dioxus-native` (feature `vello-gpu`): the window renderer that paints the
document with vello. `Cargo.toml` is the published one, unchanged.

First change, `src/common/options.rs`: **glyph caching is on by default**
(`VelloGpuRendererOptions::default().glyph_caching = true`; upstream `false`).

Why: `dioxus-native` builds the renderer from `RendererConfig` (base colour, alpha mode)
and has no way to pass `glyph_caching`. With it off, every frame fills the outline path of
every glyph on the window again: a busy terminal on the stage (a 235x49 grid of coloured
text, a redraw per output chunk) spent most of the UI thread in vello's path filling
(measured with the stage probe, `NEIL_PERF=probe`, and stack samples). With it on, a glyph
is rasterized once into vello's atlas and drawn from there.

Upstream calls atlas-backed glyph caching experimental. It only applies where
`supports_glyph_caching` allows (no skew or rotation; anti-aliasing on); every other glyph
is filled as before.

To update: copy the new published crate over `src/` and `Cargo.toml`, and set the default
again.

Second change, `src/wgpu/window_renderer.rs`: **mailbox present mode where the surface has
it** (upstream: always `PresentMode::AutoVsync`, i.e. FIFO). With FIFO and a frame latency
of 1, acquiring the next surface texture blocks the UI thread until the display's vblank
whenever a frame is already queued: output and keys wait behind it (the stage terminal's
feed-to-screen latency, stage-spec perf round). Mailbox never blocks a present and shows
the newest frame at the vblank (no tearing). Surfaces without it keep FIFO.

Third change, `src/wgpu/window_renderer.rs`: **mailbox gets three images, and a dropped frame
is reported**. With mailbox and a frame latency of 1 (two swapchain images) the acquire of the
next image could time out during fast redraw bursts (pointer moves), and that frame was
dropped silently: flicker and missing hover styles. Mailbox now uses a latency of at least 2.
A frame that is still dropped sets a flag read by `take_dropped_frame()` (at most 8 retries in
a row); blitz-shell's `REDRAW_AGAIN` hook (set by Neil) redraws on it.
