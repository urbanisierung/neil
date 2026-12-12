//! Reading a cloud session's own claude.ai id off its screen without keeping a cut-off id.
//!
//! claude wraps its output itself (hard line breaks, not terminal auto-wrap), so a URL near
//! the right margin is split over two rows and the first row holds a shorter id that is
//! still a valid one. An id is kept only when something shows it is complete.
// TODO: use the VT's unwrapped-text accessor once neil-vt has one.
use neil_vt::VtEngine;

use neil_core::claude_ai::session_id_char as id_char;

/// Logical lines of the screen (rows the terminal auto-wrapped are joined), each with
/// whether its last row reaches the right margin.
pub(crate) fn lines(vt: &dyn VtEngine) -> Vec<(String, bool)> {
    let size = vt.size();
    let mut out: Vec<(String, bool)> = vec![];
    let mut joined = false;
    for r in 0..size.rows {
        let text = vt.row_text(r);
        let full = size.cols > 0
            && vt
                .cell(r, size.cols - 1)
                .is_some_and(|c| !c.ch.trim().is_empty());
        match out.last_mut() {
            Some((l, f)) if joined => {
                l.push_str(&text);
                *f = full;
            }
            _ => out.push((text, full)),
        }
        joined = vt.row_wrapped(r);
    }
    out
}

/// The session's own id on `vt`, once it is known to be whole. An id followed on its line by
/// a character that cannot be part of an id is whole. An id that ends its line is whole only
/// when the line stops short of the right margin and the same id was `pending` on the
/// previous read (the line may still be printing) and does not end in `-` (where claude may
/// have broken the line). An id that runs to the right margin is never taken. `pending` is
/// updated for the next read.
pub(crate) fn harvest(
    vt: &dyn VtEngine,
    ignore: &[String],
    pending: &mut Option<String>,
) -> Option<String> {
    const NEEDLE: &str = "claude.ai/code/";
    let mut next_pending = None;
    let mut found = None;
    'lines: for (line, full) in lines(vt) {
        let mut from = 0;
        while let Some(i) = line[from..].find(NEEDLE) {
            let start = from + i + NEEDLE.len();
            from = start;
            let len = line[start..]
                .find(|c: char| !id_char(c))
                .unwrap_or(line.len() - start);
            let end = start + len;
            let id = &line[start..end];
            // the core scan checks the host and the id's form for this occurrence
            if neil_core::claude_ai::find_session_ids(&line[..end]).last() != Some(&id.to_string())
                || ignore.iter().any(|x| x == id)
            {
                continue;
            }
            match line[end..].chars().next() {
                Some(_) => {
                    found = Some(id.to_string());
                    break 'lines;
                }
                None if full || id.ends_with('-') => {}
                None => {
                    if pending.as_deref() == Some(id) {
                        found = Some(id.to_string());
                        break 'lines;
                    }
                    next_pending.get_or_insert_with(|| id.to_string());
                }
            }
        }
    }
    *pending = if found.is_some() { None } else { next_pending };
    found
}

#[cfg(test)]
mod tests {
    use super::*;
    use neil_vt::{Size, Vt100Engine};

    fn vt(cols: u16, bytes: &[u8]) -> Vt100Engine {
        let mut v = Vt100Engine::new(Size { rows: 6, cols });
        v.feed(bytes);
        v
    }

    #[test]
    fn terminated_id_is_taken_at_once() {
        let v = vt(80, b"see https://claude.ai/code/session_01AbCdEfGh now\r\n");
        let mut p = None;
        assert_eq!(
            harvest(&v, &[], &mut p).as_deref(),
            Some("session_01AbCdEfGh")
        );
    }

    #[test]
    fn id_at_line_end_needs_two_reads() {
        let v = vt(80, b"https://claude.ai/code/session_01AbCdEfGh\r\n");
        let mut p = None;
        assert_eq!(harvest(&v, &[], &mut p), None);
        assert_eq!(
            harvest(&v, &[], &mut p).as_deref(),
            Some("session_01AbCdEfGh")
        );
    }

    #[test]
    fn id_growing_between_reads_is_not_taken_early() {
        let mut v = vt(80, b"https://claude.ai/code/session_01AbCdEf");
        let mut p = None;
        assert_eq!(harvest(&v, &[], &mut p), None);
        v.feed(b"Gh12");
        assert_eq!(harvest(&v, &[], &mut p), None);
        assert_eq!(
            harvest(&v, &[], &mut p).as_deref(),
            Some("session_01AbCdEfGh12")
        );
    }

    #[test]
    fn id_at_the_right_margin_is_never_taken() {
        let url = "https://claude.ai/code/session_01AbCdEf";
        let v = vt(url.len() as u16, format!("{url}\r\nGh\r\n").as_bytes());
        let mut p = None;
        for _ in 0..3 {
            assert_eq!(harvest(&v, &[], &mut p), None);
        }
    }

    #[test]
    fn terminal_autowrapped_url_is_read_whole() {
        let v = vt(30, b"https://claude.ai/code/session_01AbCdEfGh ok\r\n");
        let mut p = None;
        assert_eq!(
            harvest(&v, &[], &mut p).as_deref(),
            Some("session_01AbCdEfGh")
        );
    }

    #[test]
    fn dash_ids_are_read_whole_and_never_cut_at_a_dash() {
        let mut p = None;
        let v = vt(80, b"claude.ai/code/session_01AbCdEfGh-x1 .\r\n");
        assert_eq!(
            harvest(&v, &[], &mut p).as_deref(),
            Some("session_01AbCdEfGh-x1")
        );
        let v = vt(80, b"claude.ai/code/cse_01AbCd_EfGh .\r\n");
        assert_eq!(harvest(&v, &[], &mut p).as_deref(), Some("cse_01AbCd_EfGh"));
        // a line ending in `-` may continue on the next row: never taken
        let v = vt(80, b"https://claude.ai/code/session_01AbCdEfGh-\r\nx1\r\n");
        let mut p = None;
        for _ in 0..3 {
            assert_eq!(harvest(&v, &[], &mut p), None);
        }
    }

    #[test]
    fn lookalike_hosts_and_ignored_ids_are_skipped() {
        let mut p = None;
        let v = vt(80, b"xclaude.ai/code/session_01AbCdEfGh .\r\n");
        assert_eq!(harvest(&v, &[], &mut p), None);
        let v = vt(
            80,
            b"claude.ai/code/session_aaaaaaaa . claude.ai/code/session_bbbbbbbb .\r\n",
        );
        assert_eq!(
            harvest(&v, &["session_aaaaaaaa".into()], &mut p).as_deref(),
            Some("session_bbbbbbbb")
        );
    }
}
