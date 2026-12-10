//! A [`vello_gpu`] backend for the [`anyrender`] 2D drawing abstraction
#![cfg_attr(docsrs, feature(doc_cfg))]

mod common;
#[cfg(all(target_arch = "wasm32", feature = "webgl"))]
mod webgl;
// Not named `wgpu`, which would clash with the `wgpu` crate re-export below.
#[path = "wgpu/mod.rs"]
mod wgpu_backend;

pub use common::{ImageCache, VelloGpuRendererOptions};
#[cfg(all(target_arch = "wasm32", feature = "webgl"))]
pub use webgl::*;
pub use wgpu_backend::*;

pub use wgpu;

// SPIKE PATCH (spikes/hybrid-grid): main-thread CPU marks inside `render` so the spike can
// split scene encode / vello render+submit / present / wait. Read with `spike_marks()`.
thread_local! { static MARKS: std::cell::Cell<[u64; 5]> = const { std::cell::Cell::new([0; 5]) }; }
fn spike_cpu_ns() -> u64 {
    // CLOCK_THREAD_CPUTIME_ID: exact (schedstat only advances at ticks/switches).
    let mut t = libc::timespec { tv_sec: 0, tv_nsec: 0 };
    unsafe { libc::clock_gettime(libc::CLOCK_THREAD_CPUTIME_ID, &mut t) };
    t.tv_sec as u64 * 1_000_000_000 + t.tv_nsec as u64
}
pub(crate) fn spike_mark_start() { MARKS.with(|m| m.set([spike_cpu_ns(), 0, 0, 0, 0])); }
pub(crate) fn spike_mark(i: usize) { MARKS.with(|m| { let mut a = m.get(); a[i + 1] = spike_cpu_ns(); m.set(a); }); }
/// Thread-CPU ns at: start of render, after draw_fn (cmd), after vello render+submit, after present, after wait.
pub fn spike_marks() -> [u64; 5] { MARKS.with(|m| m.get()) }
