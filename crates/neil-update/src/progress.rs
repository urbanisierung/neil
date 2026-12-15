//! Text progress for `neil update`: a redrawn bar on a terminal, plain lines otherwise.

use crate::Event;
use std::io::Write;

const BAR: usize = 24;

/// `1.5 MiB`, `812 KiB`, `40 B`.
pub fn human(n: u64) -> String {
    const K: f64 = 1024.0;
    let f = n as f64;
    if f >= K * K {
        format!("{:.1} MiB", f / (K * K))
    } else if f >= K {
        format!("{:.0} KiB", f / K)
    } else {
        format!("{n} B")
    }
}

/// One progress line (no newline): bar and percent when the size is known.
pub fn bar_line(done: u64, total: Option<u64>) -> String {
    match total.filter(|t| *t > 0) {
        Some(t) => {
            let pct = (done.min(t) * 100 / t) as usize;
            let fill = pct * BAR / 100;
            format!(
                "  [{}{}] {pct:>3}%  {} / {}",
                "#".repeat(fill),
                "-".repeat(BAR - fill),
                human(done),
                human(t)
            )
        }
        None => format!("  {} received", human(done)),
    }
}

/// Renders [`Event`]s to `out`. `tty` redraws one bar line; otherwise each step (and every
/// 25% of a download) is its own line, so logs and pipes stay readable.
pub struct Reporter<W: Write> {
    out: W,
    tty: bool,
    step: &'static str,
    /// Last percent (tty: drawn; plain: quarter) shown for the current download.
    shown: Option<u64>,
    in_bar: bool,
}

impl<W: Write> Reporter<W> {
    pub fn new(out: W, tty: bool) -> Self {
        Self {
            out,
            tty,
            step: "starting",
            shown: None,
            in_bar: false,
        }
    }

    /// The step in progress (or last finished), for "failed while …".
    pub fn step(&self) -> &'static str {
        self.step
    }

    pub fn into_inner(self) -> W {
        self.out
    }

    fn line(&mut self, s: &str) {
        if self.in_bar {
            let _ = writeln!(self.out);
            self.in_bar = false;
        }
        let _ = writeln!(self.out, "{s}");
    }

    /// Ends a half-drawn bar line (call before printing an error).
    pub fn finish(&mut self) {
        if self.in_bar {
            let _ = writeln!(self.out);
            self.in_bar = false;
        }
        let _ = self.out.flush();
    }

    pub fn event(&mut self, e: &Event) {
        self.step = e.step();
        match e {
            Event::Checking => self.line("Checking for the latest version…"),
            Event::Found { current, latest } => {
                self.line(&format!("  installed: {current}\n  latest:    {latest}"))
            }
            Event::Download { name, total } => {
                self.shown = None;
                let size = total
                    .map(|t| format!(" ({})", human(t)))
                    .unwrap_or_default();
                self.line(&format!("Downloading {name}{size}…"));
            }
            Event::Progress { done, total } => self.progress(*done, *total),
            Event::Downloaded { bytes } => {
                if self.tty {
                    self.in_bar = false;
                    let _ = writeln!(self.out, "\r{}", bar_line(*bytes, Some(*bytes)));
                } else {
                    self.line(&format!("  downloaded {}", human(*bytes)));
                }
            }
            Event::Verifying => self.line("Verifying checksum…"),
            Event::Extracting => self.line("Extracting…"),
            Event::Installing { path } => self.line(&format!("Installing to {}…", path.display())),
        }
        let _ = self.out.flush();
    }

    fn progress(&mut self, done: u64, total: Option<u64>) {
        let pct = total.filter(|t| *t > 0).map(|t| done.min(t) * 100 / t);
        if self.tty {
            // Redraw on a percent change (or every chunk when the size is unknown).
            if pct.is_some() && pct == self.shown {
                return;
            }
            self.shown = pct;
            self.in_bar = true;
            let _ = write!(self.out, "\r{}", bar_line(done, total));
        } else if let Some(p) = pct {
            let q = p / 25 * 25;
            if q > 0 && q < 100 && Some(q) != self.shown {
                self.shown = Some(q);
                self.line(&format!(
                    "  {q}% ({} / {})",
                    human(done),
                    human(total.unwrap_or(0))
                ));
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::Version;

    fn v(s: &str) -> Version {
        s.parse().unwrap()
    }

    fn run(tty: bool) -> String {
        let mut r = Reporter::new(Vec::new(), tty);
        for e in [
            Event::Checking,
            Event::Found {
                current: v("0.2.0"),
                latest: v("0.3.0"),
            },
            Event::Download {
                name: "neil.tar.gz".into(),
                total: Some(1000),
            },
            Event::Progress {
                done: 300,
                total: Some(1000),
            },
            Event::Progress {
                done: 600,
                total: Some(1000),
            },
            Event::Progress {
                done: 1000,
                total: Some(1000),
            },
            Event::Downloaded { bytes: 1000 },
            Event::Verifying,
        ] {
            r.event(&e);
        }
        assert_eq!(r.step(), "verifying the checksum and signature");
        String::from_utf8(r.into_inner()).unwrap()
    }

    #[test]
    fn plain_output_has_no_carriage_returns() {
        let s = run(false);
        assert!(!s.contains('\r'));
        assert!(s.contains("installed: 0.2.0"));
        assert!(s.contains("latest:    0.3.0"));
        assert!(s.contains("Downloading neil.tar.gz (1000 B)"));
        assert!(s.contains("  25% "));
        assert!(s.contains("  50% "));
        assert!(!s.contains("  75% "));
        assert!(s.contains("downloaded 1000 B"));
        assert!(s.contains("Verifying checksum"));
    }

    #[test]
    fn tty_output_redraws_a_bar() {
        let s = run(true);
        assert!(s.contains("\r  [#######"));
        assert!(s.contains("100%"));
        // The bar line is ended before the next step.
        assert!(s.contains("\nVerifying checksum"));
    }

    #[test]
    fn bar_line_shapes() {
        assert_eq!(bar_line(0, None), "  0 B received");
        assert!(bar_line(512, Some(1024)).contains(" 50%"));
        assert!(bar_line(5, Some(0)).contains("received"));
        assert_eq!(human(3 * 1024 * 1024 / 2), "1.5 MiB");
    }
}
