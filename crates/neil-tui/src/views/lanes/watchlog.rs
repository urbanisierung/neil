//! The Details lane of a command watch: the live log (stdout, stderr, exit status of each
//! run) the scheduler stores as `activity_log` rows, turned into display lines.
//!
//! Rows are `start` (a run began), `out` / `err` (a piece of that stream, not cut at line
//! ends) and `exit` (the status text). Pieces are joined per stream, so a line that spans
//! two pieces is one line; a line still open shows as it is (live).

use neil_storage::ActivityEventRow;

/// Strips what would move the cursor or the colours: ANSI escape sequences, `\r`, other
/// control characters (a tab becomes spaces; newlines stay).
pub fn clean(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    let mut it = s.chars().peekable();
    while let Some(c) = it.next() {
        match c {
            '\x1b' => match it.peek() {
                // CSI: up to a final byte 0x40..=0x7e.
                Some('[') => {
                    it.next();
                    for d in it.by_ref() {
                        if ('\x40'..='\x7e').contains(&d) {
                            break;
                        }
                    }
                }
                // OSC: up to BEL or ST.
                Some(']') => {
                    it.next();
                    while let Some(d) = it.next() {
                        if d == '\x07' || (d == '\x1b' && it.next_if_eq(&'\\').is_some()) {
                            break;
                        }
                    }
                }
                _ => {
                    it.next();
                }
            },
            '\t' => out.push_str("    "),
            '\n' => out.push('\n'),
            c if c.is_control() => {}
            c => out.push(c),
        }
    }
    out
}

fn clock(ts: i64) -> String {
    let d = ts.rem_euclid(86_400);
    format!("{:02}:{:02}:{:02}", d / 3600, d % 3600 / 60, d % 60)
}

/// `ago` as "5 s", "3 min", "2 h".
pub fn ago(secs: i64) -> String {
    match secs.max(0) {
        s if s < 90 => format!("{s} s"),
        s if s < 5400 => format!("{} min", s / 60),
        s => format!("{} h", s / 3600),
    }
}

/// The display lines of `rows` (oldest first). stderr lines start with `! `; each run opens
/// with a marker line and closes with its exit status.
pub fn lines(rows: &[ActivityEventRow]) -> Vec<String> {
    let mut out: Vec<String> = Vec::new();
    // The open (unterminated) line of stdout and stderr.
    let mut open = [String::new(), String::new()];
    let flush = |open: &mut [String; 2], out: &mut Vec<String>| {
        for (i, o) in open.iter_mut().enumerate() {
            if !o.is_empty() {
                let t = std::mem::take(o);
                out.push(if i == 1 { format!("! {t}") } else { t });
            }
        }
    };
    for r in rows {
        match r.kind.as_str() {
            "start" => {
                flush(&mut open, &mut out);
                out.push(format!("── run at {} UTC ──", clock(r.ts)));
            }
            "exit" => {
                flush(&mut open, &mut out);
                out.push(format!("── {} ──", r.text));
            }
            k @ ("out" | "err") => {
                let i = usize::from(k == "err");
                let text = clean(&r.text.replace("\r\n", "\n"));
                let mut parts = text.split('\n');
                if let Some(first) = parts.next() {
                    open[i].push_str(first);
                }
                for p in parts {
                    let done = std::mem::replace(&mut open[i], p.to_string());
                    out.push(if i == 1 { format!("! {done}") } else { done });
                }
            }
            _ => {}
        }
    }
    flush(&mut open, &mut out);
    out
}

/// One line on the newest run: running, or how it ended and how long ago.
pub fn status(rows: &[ActivityEventRow], now: i64) -> String {
    let Some(last) = rows
        .iter()
        .rev()
        .find(|r| matches!(r.kind.as_str(), "start" | "exit"))
    else {
        return "no run yet — the first starts within seconds".into();
    };
    match last.kind.as_str() {
        "start" => format!("running since {} ago…", ago(now - last.ts)),
        _ => format!("last run: {} · {} ago", last.text, ago(now - last.ts)),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn row(i: i64, ts: i64, kind: &str, text: &str) -> ActivityEventRow {
        ActivityEventRow {
            id: i,
            activity_id: 1,
            ts,
            kind: kind.into(),
            text: text.into(),
        }
    }

    #[test]
    fn clean_drops_escapes_and_controls() {
        assert_eq!(clean("\x1b[31mred\x1b[0m ok\r\n"), "red ok\n");
        assert_eq!(clean("a\tb\x1b]0;title\x07c"), "a    bc");
    }

    #[test]
    fn pieces_join_into_lines_and_runs_are_marked() {
        let rows = [
            row(1, 3600, "start", ""),
            row(2, 3600, "out", "hel"),
            row(3, 3600, "out", "lo\nwor"),
            row(4, 3600, "err", "bad\n"),
            row(5, 3600, "out", "ld\n"),
            row(6, 3601, "exit", "exit 3"),
            row(7, 3700, "start", ""),
            row(8, 3700, "out", "live"),
        ];
        assert_eq!(
            lines(&rows),
            [
                "── run at 01:00:00 UTC ──",
                "hello",
                "! bad",
                "world",
                "── exit 3 ──",
                "── run at 01:01:40 UTC ──",
                "live",
            ]
        );
    }

    #[test]
    fn status_says_running_or_how_it_ended() {
        assert!(status(&[], 10).starts_with("no run yet"));
        let r = [row(1, 100, "start", "")];
        assert_eq!(status(&r, 105), "running since 5 s ago…");
        let r = [row(1, 100, "start", ""), row(2, 101, "exit", "exit 0")];
        assert_eq!(status(&r, 221), "last run: exit 0 · 2 min ago");
    }
}
