> **Superseded (phase 5, GUI removed):** see docs/design/tui/.

# GUI idle memory (perf backlog, session S58)

**Question:** the desktop GUI idles at ~116 MB RSS with 0 sessions on real hardware (Fedora 44,
22 CPUs), the headless host at 18 MB (docs/design/alloc-study.md). Where does the rest go?

**Answer:** almost none of it is Neil's heap. At idle Neil's own Rust allocations are about 7 MB.
The rest is the GPU stack (driver libraries, driver heap, swapchain memory) and the bigger
binary. The one large cheap win is that wgpu started a GL driver it never uses. Fixed:
**−21 MB RSS and −9 threads** in the container. Expect more on real hardware (see below).

## Method

`scripts/gui-mem.sh` starts the GUI host (`neil --foreground`, empty data dir, 0 sessions),
waits `IDLE_SECS`, and runs `scripts/gui-mem.py <pid>`. That script splits
`/proc/<pid>/smaps` Rss by origin:

| class | what | ours? |
|---|---|---|
| heap+anon | malloc heap, arenas, thread stacks, anonymous maps | partly (the driver allocates here too) |
| binary | the `neil` executable's pages | yes |
| gpu-libs | Mesa, LLVM, Vulkan/EGL/GL loaders and ICDs, libdrm | no (shared, but resident in us) |
| gpu-maps | `/dev/dri` and memfd maps (GPU memory mapped into the process) | no |
| fonts | mapped font files | shared page cache |
| other-libs | every other `.so` | no |

`heaptrack` split the heap by call stack. Container: 4 vCPU, no GPU, Xvfb + Mesa lavapipe
(software Vulkan) 25.2, a release build without LTO (383 MB with line tables, so `binary` is too
big here). Software rendering puts the "GPU memory" in the heap and memfd, so the absolute
numbers are higher than on a real GPU. The deltas are what count.

## Findings (container, median of 4, idle 10 s)

Before: **VmRSS 227.8 MB**, 41 threads. heap+anon 58.8, binary 45.6, gpu-libs 90.4, gpu-maps
22.3, fonts 2.0, other-libs 8.3.

heaptrack, live heap at idle 98 MB:

| who | MB | notes |
|---|---|---|
| wgpu GL backend init (EGL, `wgpu_core::Global::new` → `egl::init`) | 29.8 | **unused**: the window renders with Vulkan |
| Vulkan device (`vkCreateDevice`, lavapipe) | 28.5 | driver; on a real GPU this is mostly GPU memory |
| surface / swapchain (`can_create_surfaces` → driver) | 27.5 | driver; 2 frames in flight (anyrender default) |
| Neil + dioxus + stylo + fonts + tokio (all Rust code) | ~7 | winit 3.4, tokio 1.4, glyph cache 0.6, regex 0.5, vdom 0.5, style 0.3, fonts 0.3 |

Other numbers:

* `malloc_trim(0)` on the idle process (gdb) frees 0.7 MB. Not worth a call.
* Threads: 2 + 8 `neil-rt` (ours, capped), dioxus' own tokio runtime with one worker per CPU
  (22 on the owner's machine), 2 stylo threads, 8 llvmpipe threads for the GL driver. An idle
  thread costs roughly a few dozen kB (stack pages, TLS), so the 22 dioxus workers are about
  1 MB. dioxus-native builds that runtime itself; only `TOKIO_WORKER_THREADS` changes it and
  that would leak into child processes, so it stays.
* Fonts: 2 MB of mapped font files and 0.3 MB of font heap. System fonts are already loaded
  lazily (fontique). No win.
* The stylesheet (68 kB) and the embedded assets are noise.
* The binary: the GUI build is 40 MB vs 19 MB headless, and `sessions list` (no window) peaks
  at 32 MB vs 16 MB headless on the owner's machine. So about 14 MB of the 116 MB is code and
  data of the bigger binary that is touched at start. Not fixable cheaply.

## Fix: start only the Vulkan backend

`wgpu_context` (inside dioxus-native) creates its wgpu instance with every backend
(`Backends::from_env().unwrap_or_default()`), so on Linux it initialises Vulkan **and**
GL/EGL, then picks the Vulkan adapter. The GL side stays loaded for the whole run: the Mesa
gallium driver (radeonsi or iris; radeonsi links libLLVM, ~100 MB file), its heap and its
threads. The backends can only be chosen through `WGPU_BACKEND`.

`neil_ui::gui::gpu::preferred_backend` returns `vulkan` when `WGPU_BACKEND` is unset, the OS is
Linux/BSD, and Vulkan has a **hardware** adapter (discrete, integrated or virtual GPU).
Software-only Vulkan (lavapipe) keeps the default, so a GPU with only GL still gets GL. The
process that opens the window (foreground or the detached child) then re-execs itself with
`WGPU_BACKEND=vulkan` (the crates `forbid(unsafe_code)`, so no `set_var`; same pattern as the
login-PATH re-exec). Child sessions never see the variable (their env is cleared and
allowlisted).

The probe costs one Vulkan instance: 49 ms here (lavapipe), likely 20–50 ms on a desktop (the
loader opens every ICD). Probing on every start would cost that much startup time, so the
answer is cached in `~/.cache/neil/gpu-backend` with a fingerprint of the Vulkan ICD manifests
(name, size, mtime) and the DRM render nodes (vendor:device). Only the first start after a
driver or GPU change probes. To opt out or force a backend, set `WGPU_BACKEND` yourself (for
example `WGPU_BACKEND=vulkan,gl` restores the old behaviour).

Effect, same container, forced with `WGPU_BACKEND=vulkan` (lavapipe is a CPU adapter, so the
probe itself says "default" here):

| | VmRSS MB | heap+anon MB | gpu-libs MB | threads | ms to swapchain |
|---|---|---|---|---|---|
| before (all backends) | 227.8 | 58.8 | 90.4 | 41 | 120 |
| Vulkan only | 207.0 | 48.6 | 80.2 | 32 | 106 |
| delta | **−20.8** | −10.2 | −10.2 | −9 | −14 |

Start time on a hardware-Vulkan machine: first start +probe (once), later starts +1 exec
(~5 ms) −GL init (−14 ms here, more with radeonsi+LLVM). On a machine without hardware Vulkan:
first start +probe (once), then +0.1 ms (fingerprint read). The detached launch spends the exec
in the background child, not in the terminal.

## Not changed (and why)

* **Frames in flight / present mode / Vello buffers:** set inside anyrender_vello_gpu
  (`desired_maximum_frame_latency`, `PresentMode::AutoVsync`); dioxus-native exposes no option.
  Would need a fork. On a real GPU these live in VRAM, not RSS.
* **Accessibility (accesskit/AT-SPI), `net` (file:// images use it), system fonts:** they
  carry function.
* **Allocator / arenas / trim:** alloc-study.md and the trim test above: no win.

## Measure on real hardware

```
GUI=1 scripts/gui-mem.sh                          # build, then the split, 3 runs
WGPU_BACKEND=vulkan,gl scripts/gui-mem.sh --no-build   # old behaviour, for the delta
rm ~/.cache/neil/gpu-backend                     # forces one probe on the next start
```

Run it in a desktop session (it uses `$DISPLAY`/`$WAYLAND_DISPLAY`; without one it falls back
to Xvfb). Expected on Fedora 44: `gpu-libs` drops by the radeonsi/iris gallium driver and,
on AMD, libLLVM; the heap by the GL driver state. Record the result here.
