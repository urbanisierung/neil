//! The local port a service's output names (lane `tui10-service`, docs/SERVICES.md).
//!
//! Pure: one output line in, the first port of a local address out. Only an address with a
//! host counts (`localhost`, `127.0.0.1`, `0.0.0.0`, `[::1]`, `[::]`), so the `:12:5` of a
//! stack trace or a `file.rs:40` never reads as a port.

/// The hosts that name this machine, lower case, each followed by `:` and the port.
const HOSTS: [&str; 5] = ["localhost", "127.0.0.1", "0.0.0.0", "[::1]", "[::]"];

/// The first port of a local address in `line` (`http://localhost:5173/`, `127.0.0.1:8080`,
/// `[::1]:3000`), or `None`. Port 0 and numbers above 65535 are not ports.
pub fn find(line: &str) -> Option<u16> {
    let low = line.to_ascii_lowercase();
    let b = low.as_bytes();
    let mut best: Option<(usize, u16)> = None;
    for h in HOSTS {
        let mut from = 0;
        while let Some(i) = low[from..].find(h).map(|i| i + from) {
            from = i + 1;
            // A host starts a word: `xlocalhost` or `10.0.0.0` is not one.
            let before = i.checked_sub(1).map(|j| b[j]);
            if before.is_some_and(|c| c.is_ascii_alphanumeric() || c == b'.' || c == b'-') {
                continue;
            }
            let rest = &b[i + h.len()..];
            if rest.first() != Some(&b':') {
                continue;
            }
            let digits: Vec<u8> = (rest[1..].iter())
                .take_while(|c| c.is_ascii_digit())
                .copied()
                .collect();
            if digits.is_empty() || digits.len() > 5 {
                continue;
            }
            let Some(p) = std::str::from_utf8(&digits)
                .ok()
                .and_then(|s| s.parse::<u16>().ok())
                .filter(|p| *p > 0)
            else {
                continue;
            };
            if best.is_none_or(|(at, _)| i < at) {
                best = Some((i, p));
            }
            break;
        }
    }
    best.map(|(_, p)| p)
}

#[cfg(test)]
mod tests {
    use super::find;

    #[test]
    fn names_the_port_of_a_local_address() {
        assert_eq!(find("  ➜  Local:   http://localhost:5173/"), Some(5173));
        assert_eq!(find("Listening on http://127.0.0.1:8080"), Some(8080));
        assert_eq!(find("Server running at 0.0.0.0:3000"), Some(3000));
        assert_eq!(find("bound to [::1]:4000, ready"), Some(4000));
        assert_eq!(find("http://[::]:9000/"), Some(9000));
        assert_eq!(find("LOCALHOST:1234"), Some(1234));
        assert_eq!(
            find("http://localhost:5173/src/main.ts:12:5"),
            Some(5173),
            "the first address wins"
        );
        assert_eq!(find("a 127.0.0.1:81 then localhost:82"), Some(81));
    }

    #[test]
    fn ignores_ports_without_a_host() {
        for l in [
            "    at Object.<anonymous> (/app/src/index.js:12:34)",
            "thread 'main' panicked at src/main.rs:40:5",
            "port 3000",
            "example.com:443",
            "xlocalhost:3000",
            "10.0.0.0:80",
            "my-localhost:80",
            "localhost:",
            "localhost:0",
            "localhost:65536",
            "localhost:123456",
            "localhost 3000",
            "",
        ] {
            assert_eq!(find(l), None, "{l:?}");
        }
    }

    /// A small deterministic generator: no dependency for one property.
    fn lines(n: usize) -> impl Iterator<Item = String> {
        let mut x: u64 = 0x9e37_79b9_7f4a_7c15;
        let alphabet: Vec<char> = "ab:./[]01234567895 localhost127.0.0.1\u{e9}\t"
            .chars()
            .collect();
        (0..n).map(move |_| {
            x ^= x << 13;
            x ^= x >> 7;
            x ^= x << 17;
            let len = (x % 60) as usize;
            (0..len)
                .map(|i| {
                    let k = (x.rotate_left(i as u32 * 7) % alphabet.len() as u64) as usize;
                    alphabet[k]
                })
                .collect()
        })
    }

    #[test]
    fn property_never_panics_and_a_found_port_is_in_the_line_after_a_host() {
        for l in lines(20_000) {
            if let Some(p) = find(&l) {
                assert!(p > 0);
                let low = l.to_ascii_lowercase();
                assert!(
                    super::HOSTS
                        .iter()
                        .any(|h| low.contains(&format!("{h}:{p}"))),
                    "{l:?} -> {p}"
                );
            }
        }
    }

    #[test]
    fn property_a_host_and_port_is_always_found() {
        for (i, h) in super::HOSTS.iter().enumerate() {
            for p in [1u16, 80, 443, 3000, 5173, 8080, 65535] {
                let l = format!("[{i}] ready on http://{h}:{p}/ (pid 4242)");
                assert_eq!(find(&l), Some(p), "{l}");
            }
        }
    }
}
