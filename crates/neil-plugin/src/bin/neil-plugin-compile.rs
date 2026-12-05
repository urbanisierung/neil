//! `neil-plugin-compile <plugins dir> [name...]`: precompiles installed plugins into
//! `plugin.cwasm` so a neil built without the compiler (decision D4) can run them.
//!
//! This binary carries cranelift; the main `neil` binary does not. It only compiles
//! components that are installed (recorded sha256 matches), never an arbitrary file.
use neil_plugin::{Registry, host};
use std::process::ExitCode;

fn main() -> ExitCode {
    let mut args = std::env::args().skip(1);
    let Some(root) = args.next() else {
        eprintln!("usage: neil-plugin-compile <plugins dir> [name...]");
        return ExitCode::from(2);
    };
    let only: Vec<String> = args.collect();
    let reg = Registry::open(root);
    let plugins = match reg.list() {
        Ok(p) => p,
        Err(e) => {
            eprintln!("neil-plugin-compile: {e}");
            return ExitCode::FAILURE;
        }
    };
    let mut failed = false;
    for p in plugins
        .iter()
        .filter(|p| only.is_empty() || only.contains(&p.manifest.name))
    {
        match host::precompile_dir(&p.dir, &p.sha256) {
            Ok(()) => println!("compiled {}", p.manifest.name),
            Err(e) => {
                eprintln!("{}: {e}", p.manifest.name);
                failed = true;
            }
        }
    }
    if failed {
        ExitCode::FAILURE
    } else {
        ExitCode::SUCCESS
    }
}
