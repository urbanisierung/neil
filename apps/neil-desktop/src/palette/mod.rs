//! `neil palette serve`: the neil plugin for the `magic` command palette (protocol v1).
//! Lives in the plugin dir `plugins/magic-palette`; talks to Neil only through the `Neil`
//! contract in `backend` (C1–C9), answered in-process by `store` (CLI fallback, docs/MAGIC.md).

pub mod backend;
pub mod proto;
pub mod store;
pub mod ui;

use backend::Neil;
use clap::Subcommand;
use std::collections::HashSet;
use std::io::{BufRead, Write};
use std::sync::mpsc;

#[derive(Subcommand)]
pub enum PaletteCmd {
    /// Run as the magic palette plugin (JSON lines on stdin/stdout)
    Serve,
}

pub fn run(cmd: PaletteCmd) -> std::process::ExitCode {
    match cmd {
        PaletteCmd::Serve => {
            let neil = store::default_backend();
            match serve(
                std::io::BufReader::new(std::io::stdin()),
                std::io::stdout(),
                &*neil,
            ) {
                Ok(()) => std::process::ExitCode::SUCCESS,
                Err(e) => {
                    eprintln!("neil palette: {e}");
                    // 2 is the shim's "too old neil" signal: never use it here.
                    std::process::ExitCode::from(1)
                }
            }
        }
    }
}

/// Read lines until `shutdown` or EOF. A reader thread lets `cancel` for a queued request
/// be seen before the request runs (the request is then dropped, no answer needed).
pub fn serve<R, W>(r: R, mut w: W, neil: &dyn Neil) -> std::io::Result<()>
where
    R: BufRead + Send + 'static,
    W: Write,
{
    let (tx, rx) = mpsc::channel::<String>();
    std::thread::spawn(move || {
        for l in r.lines() {
            match l {
                Ok(l) => {
                    if tx.send(l).is_err() {
                        break;
                    }
                }
                Err(_) => break,
            }
        }
    });
    let ui = ui::Ui::new(neil);
    let mut queue = std::collections::VecDeque::new();
    let mut cancelled = HashSet::new();
    loop {
        let line = match queue.pop_front() {
            Some(l) => l,
            None => match rx.recv() {
                Ok(l) => l,
                Err(_) => return Ok(()),
            },
        };
        while let Ok(l) = rx.try_recv() {
            queue.push_back(l);
        }
        // Cancels already waiting in the queue apply to requests before them.
        for l in &queue {
            if let Some(q) = proto::parse(l).filter(|q| q.ty == "cancel") {
                cancelled.extend(q.id);
            }
        }
        let Some(req) = proto::parse(&line) else {
            eprintln!("neil palette: bad line dropped");
            continue;
        };
        if req.ty == "shutdown" {
            return Ok(());
        }
        if req.id.is_some_and(|i| cancelled.remove(&i)) && req.ty != "cancel" {
            continue;
        }
        for m in ui.handle(&req) {
            writeln!(w, "{m}")?;
            w.flush()?;
        }
    }
}

#[cfg(test)]
mod tests;
