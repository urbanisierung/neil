//! Stand-in for neil-ui's `perf` (the two probe calls of `term_paint.rs`): no probe here,
//! the harness times the widget itself.
pub fn painted() {}
pub fn count(_: usize) {}
