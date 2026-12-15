//! `load_only <plugins dir> <plugin> <command>`: loads installed plugins and runs one
//! palette command. Built with `--no-default-features --features runtime` it has no
//! compiler and runs only what `neil-plugin-compile` precompiled (decision D4).
use neil_plugin::{
    Registry,
    host::{HostConfig, PluginHost},
};
use std::time::{Duration, Instant};

fn main() {
    let a: Vec<String> = std::env::args().collect();
    let reg = Registry::open(&a[1]);
    let (ok, errs) = reg.loadable();
    for e in &errs {
        eprintln!("skipped: {e}");
    }
    let (host, mut rx, errs) = PluginHost::start(ok, HostConfig::default());
    for e in &errs {
        eprintln!("load error: {e}");
    }
    if host.run_command(&a[2], &a[3], None).is_err() {
        eprintln!("no such command");
        std::process::exit(1);
    }
    let t = Instant::now();
    while t.elapsed() < Duration::from_secs(5) {
        if let Ok(e) = rx.try_recv() {
            println!("{e:?}");
            return;
        }
        std::thread::sleep(Duration::from_millis(5));
    }
    eprintln!("no effect");
    std::process::exit(1);
}
