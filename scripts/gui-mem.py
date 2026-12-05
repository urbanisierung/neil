#!/usr/bin/env python3
"""Split a running process's RSS by where it comes from (docs/design/gui-memory.md).

Usage: scripts/gui-mem.py <pid>   (or via scripts/gui-mem.sh)

Reads /proc/<pid>/smaps and sums Rss per class:
  heap+anon   malloc heap, arenas, thread stacks, anonymous mmaps (ours + driver heap)
  binary      the neil executable's own pages (code, rodata, embedded assets)
  gpu-libs    GPU driver and loader libraries (Mesa, LLVM, Vulkan, EGL/GL, DRM)
  other-libs  every other shared library
  fonts       mapped font files
  gpu-maps    /dev/dri and memfd/driver buffer mappings (GPU memory mapped into us)
  other       anything else (locale archive, caches, ...)
Only heap+anon and binary are ours; gpu-* and libs are shared with every GPU app.
"""
import os
import re
import sys

GPU_LIB = re.compile(
    r"(mesa|gallium|dri|llvm|vulkan|_icd|libvk|lvp|radeon|amdgpu|iris|nouveau|nvidia|"
    r"libEGL|libGL|libgbm|libdrm|libglapi|libva|libLLVM|libelf|libedit|libzstd|libSPIRV|"
    r"libsensors|libxshmfence|libwayland-egl)",
    re.I,
)
FONT = re.compile(r"\.(ttf|otf|ttc|otc|woff2?|pcf(\.gz)?)$", re.I)


def classify(path, exe):
    if not path or path.startswith("[heap]") or path.startswith("[stack") or path == "[anon]":
        return "heap+anon"
    if path.startswith("[anon:") or path.startswith("[vvar") or path.startswith("[vdso"):
        return "heap+anon"
    if path == exe:
        return "binary"
    if path.startswith("/dev/dri") or path.startswith("/memfd:") or "drm" in path or path.startswith("/dev/"):
        return "gpu-maps"
    if FONT.search(path):
        return "fonts"
    if ".so" in path:
        return "gpu-libs" if GPU_LIB.search(os.path.basename(path)) else "other-libs"
    return "other"


def main():
    pid = sys.argv[1]
    exe = os.path.realpath(f"/proc/{pid}/exe")
    sums, libs, path = {}, {}, None
    with open(f"/proc/{pid}/smaps") as f:
        for line in f:
            head = line.split()
            if re.match(r"^[0-9a-f]+-[0-9a-f]+ ", line):
                path = " ".join(head[5:]) if len(head) > 5 else ""
                path = path.replace(" (deleted)", "")
            elif head[0] == "Rss:":
                kb = int(head[1])
                c = classify(path, exe)
                sums[c] = sums.get(c, 0) + kb
                if c in ("gpu-libs", "other-libs", "fonts", "gpu-maps"):
                    libs[path] = libs.get(path, 0) + kb
    status = dict(
        l.split(":", 1) for l in open(f"/proc/{pid}/status") if ":" in l
    )
    total = sum(sums.values())
    print(f"pid {pid}: VmRSS {status['VmRSS'].strip()}, VmHWM {status['VmHWM'].strip()}, threads {status['Threads'].strip()}")
    for c in ("heap+anon", "binary", "gpu-libs", "gpu-maps", "fonts", "other-libs", "other"):
        print(f"  {c:<11} {sums.get(c, 0):>8} kB")
    print(f"  {'total':<11} {total:>8} kB")
    print("  top mappings:")
    for p, kb in sorted(libs.items(), key=lambda x: -x[1])[:12]:
        print(f"    {kb:>7} kB  {p}")


if __name__ == "__main__":
    main()
