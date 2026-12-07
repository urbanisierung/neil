# blitz-shot

Dev-only: renders an HTML+CSS file through Blitz (the renderer behind dioxus-native) headlessly to a PNG, so design mockups can be checked in the real renderer instead of Chrome. Not a dependency of the app.

    cargo run --release --manifest-path tools/blitz-shot/Cargo.toml -- <in.html> <out.png> [--width 1440 --height 900 --scale 1 --dark|--light]

Prints `nodes=<n> layout_ms=<x> paint_ms=<y>`: DOM node count, style+layout time (`resolve`), and vello-cpu paint time (PNG encode excluded).
Relative `<link rel=stylesheet href>` files are read from next to the HTML and inlined. Remote URLs, images and web fonts are not fetched (no net provider).
Fonts are whatever parley finds on the system. Rendering is CPU (vello-cpu), so pixels can differ slightly from the GPU app. Timings are one cold run of a single frame, not an app-frame benchmark.
The viewport is fixed at `--width` x `--height` (no full-page capture).
