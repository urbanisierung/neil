//! Pull request links (`https://github.com/<owner>/<repo>/pull/<n>`) a session prints, read
//! off its screen with the same wrap-safety rule as [`crate::csid`]: a link cut at the right
//! margin is never kept (claude breaks long lines itself, so the rest of the number may be on
//! the next row), and one that ends its line is kept only once it reads the same on two
//! reads (the number may still be printing).
use neil_vt::VtEngine;

const PREFIX: &str = "https://github.com/";

/// Most distinct PR links tracked per session (screen text can name any number).
pub(crate) const MAX_PER_SESSION: usize = 8;

/// Canonical PR links on `vt` known to be whole, first mention first, each once. `pending`
/// holds links seen at the end of a line on the previous read and is updated for the next.
pub(crate) fn harvest(vt: &dyn VtEngine, pending: &mut Vec<String>) -> Vec<String> {
    let mut found: Vec<String> = vec![];
    let mut next_pending = vec![];
    // Most screens have no link at all: skip the row walk.
    if !vt.screen_text().contains("github.com/") && pending.is_empty() {
        return found;
    }
    for (line, full) in crate::csid::lines(vt) {
        for (i, _) in line.match_indices(PREFIX) {
            let rest = &line[i..];
            // the link at this position only (a later one is found at its own index)
            let Some(pr) = neil_github::pr_refs_in(rest).into_iter().next() else {
                continue;
            };
            let url = format!("{PREFIX}{}/pull/{}", pr.repo, pr.number);
            if !rest
                .get(..url.len())
                .is_some_and(|r| r.eq_ignore_ascii_case(&url))
            {
                continue;
            }
            let whole = match rest[url.len()..].chars().next() {
                Some(_) => true,
                None if full => false,
                None if pending.contains(&url) => true,
                None => {
                    next_pending.push(url);
                    continue;
                }
            };
            if whole && found.len() < MAX_PER_SESSION && !found.contains(&url) {
                found.push(url);
            }
        }
    }
    *pending = next_pending;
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
    fn at_most_eight_links_are_taken_from_a_screen() {
        let mut b = String::new();
        // 6 rows on screen: five links a line, four lines
        for n in 1..=20 {
            b.push_str(&format!("https://github.com/acme/api/pull/{n} "));
            if n % 5 == 0 {
                b.push_str("x\r\n");
            }
        }
        let v = vt(250, b.as_bytes());
        let got = harvest(&v, &mut vec![]);
        assert_eq!(got.len(), MAX_PER_SESSION);
        assert_eq!(got[0], "https://github.com/acme/api/pull/1");
    }

    #[test]
    fn link_followed_by_text_is_taken_at_once() {
        let v = vt(
            100,
            b"Opened https://github.com/acme/api/pull/42 and https://github.com/acme/api/pull/42.\r\n",
        );
        let mut p = vec![];
        assert_eq!(harvest(&v, &mut p), ["https://github.com/acme/api/pull/42"]);
    }

    #[test]
    fn link_at_line_end_needs_two_reads_and_may_grow() {
        let mut v = vt(80, b"PR: https://github.com/acme/api/pull/4");
        let mut p = vec![];
        assert!(harvest(&v, &mut p).is_empty());
        v.feed(b"2");
        assert!(harvest(&v, &mut p).is_empty(), "grew since the last read");
        assert_eq!(harvest(&v, &mut p), ["https://github.com/acme/api/pull/42"]);
    }

    #[test]
    fn link_at_the_right_margin_is_never_taken() {
        let url = "https://github.com/acme/api/pull/4";
        let v = vt(url.len() as u16, format!("{url}\r\n2 more\r\n").as_bytes());
        let mut p = vec![];
        for _ in 0..3 {
            assert!(harvest(&v, &mut p).is_empty());
        }
    }

    #[test]
    fn terminal_autowrapped_link_is_read_whole() {
        let v = vt(20, b"https://github.com/acme/api/pull/42 done\r\n");
        let mut p = vec![];
        assert_eq!(harvest(&v, &mut p), ["https://github.com/acme/api/pull/42"]);
    }

    #[test]
    fn issues_and_other_hosts_are_not_prs() {
        let v = vt(
            100,
            b"https://github.com/acme/api/issues/3 . https://gitlab.com/acme/api/pull/3 .\r\n",
        );
        assert!(harvest(&v, &mut vec![]).is_empty());
    }
}
