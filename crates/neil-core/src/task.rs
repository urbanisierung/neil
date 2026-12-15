//! Boxed futures for `spawn` on cold paths: tokio compiles its task harness (poll, join,
//! shutdown, drop) once per future type, about 100-200 B each, over 3,000 symbols in the
//! binary. Spawning `boxed(fut)` gives every call site the same future type per output type.
//! One allocation per spawn; keep plain `spawn` where a future is spawned per event in bulk.

use std::future::Future;
use std::pin::Pin;

/// A spawned future behind one type: `Pin<Box<dyn Future<Output = T> + Send>>`.
pub type Boxed<T> = Pin<Box<dyn Future<Output = T> + Send + 'static>>;

/// `fut`, boxed: pass it to `tokio::spawn` / `Handle::spawn` / `Runtime::spawn`.
pub fn boxed<T>(fut: impl Future<Output = T> + Send + 'static) -> Boxed<T> {
    Box::pin(fut)
}

/// `f`, boxed, for `spawn_blocking`: one blocking-task type per return type.
pub fn blocking<T>(f: impl FnOnce() -> T + Send + 'static) -> Box<dyn FnOnce() -> T + Send> {
    Box::new(f)
}
