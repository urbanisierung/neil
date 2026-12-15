//! Title groups (docs/design/tui/11-strategy-r2.md S2): sibling rows whose titles share their
//! first words fold into one group row, `fix flaky test … (4)`. Pure: no I/O, no model call
//! (H15), the same answer for any input order.
//!
//! A title is split into words: runs of alphanumeric characters (any script); everything
//! else is a separator, so case and punctuation never matter. Titles whose first
//! [`MIN_WORDS`] words are equal (lowercased) form a bucket; a bucket of [`MIN_SIZE`] or more
//! is a group. A group's `words` is how many leading words all its members share (at least
//! [`MIN_WORDS`]). Keys are FNV-1a hashes of the normalised words: stable across runs and
//! builds, so a fold state can be kept by key.

use std::collections::HashMap;
use std::hash::{BuildHasherDefault, Hasher};

/// The keys are hashes already: the map uses them as they are.
#[derive(Default)]
struct Ident(u64);

impl Hasher for Ident {
    fn finish(&self) -> u64 {
        self.0
    }
    fn write(&mut self, b: &[u8]) {
        self.0 = fnv(self.0, b);
    }
    fn write_u64(&mut self, x: u64) {
        self.0 = x;
    }
}

/// Leading words a group's members share at least.
pub const MIN_WORDS: usize = 2;
/// Members a group has at least.
pub const MIN_SIZE: usize = 3;

/// One group of the input.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Group {
    /// The bucket key (the class and the first [`MIN_WORDS`] normalised words).
    pub key: u64,
    /// Leading words every member shares (>= [`MIN_WORDS`]).
    pub words: usize,
    /// Indices into the input, ascending.
    pub members: Vec<usize>,
}

const FNV_OFF: u64 = 0xcbf2_9ce4_8422_2325;
const FNV_PRIME: u64 = 0x0000_0100_0000_01b3;

/// FNV-1a over bytes, continuing from `h`.
pub fn fnv(mut h: u64, bytes: &[u8]) -> u64 {
    for b in bytes {
        h ^= u64::from(*b);
        h = h.wrapping_mul(FNV_PRIME);
    }
    h
}

/// A stable hash of a few numbers (a project, a kind, a key): the key of a fold state.
pub fn mix(parts: &[u64]) -> u64 {
    parts.iter().fold(FNV_OFF, |h, p| fnv(h, &p.to_le_bytes()))
}

/// Whether the character starting at byte `i` of `t` is part of a word, and its length.
#[inline]
fn at(t: &str, i: usize) -> (bool, usize) {
    let b = t.as_bytes()[i];
    if b < 0x80 {
        return (b.is_ascii_alphanumeric(), 1);
    }
    let c = t[i..].chars().next().unwrap_or(' ');
    (c.is_alphanumeric(), c.len_utf8())
}

/// The byte ranges of the words of `t`, in order.
pub fn words(t: &str) -> impl Iterator<Item = (usize, usize)> + '_ {
    let n = t.len();
    let mut i = 0;
    std::iter::from_fn(move || {
        while i < n {
            let (w, l) = at(t, i);
            if w {
                break;
            }
            i += l;
        }
        if i >= n {
            return None;
        }
        let s = i;
        while i < n {
            let (w, l) = at(t, i);
            if !w {
                break;
            }
            i += l;
        }
        Some((s, i))
    })
}

fn hash_word(h: u64, w: &str) -> u64 {
    let mut h = h;
    if w.is_ascii() {
        for b in w.bytes() {
            h ^= u64::from(b.to_ascii_lowercase());
            h = h.wrapping_mul(FNV_PRIME);
        }
    } else {
        let mut buf = [0u8; 4];
        for c in w.chars().flat_map(char::to_lowercase) {
            h = fnv(h, c.encode_utf8(&mut buf).as_bytes());
        }
    }
    // A separator, so "ab c" and "a bc" differ.
    fnv(h, &[0xff])
}

/// The key of a title in class `class`: its first [`MIN_WORDS`] words, normalised. `None`
/// when it has fewer words.
pub fn key(class: u64, t: &str) -> Option<u64> {
    let h0 = fnv(FNV_OFF, &class.to_le_bytes());
    // ASCII fast path; the first byte that is not ASCII sends the whole title to the slow
    // path (the same hash: `hash_word` lowercases ASCII the same way).
    let mut h = h0;
    let (mut n, mut inword) = (0, false);
    for &x in t.as_bytes() {
        if x >= 0x80 {
            return key_slow(h0, t);
        }
        if x.is_ascii_alphanumeric() {
            h ^= u64::from(x.to_ascii_lowercase());
            h = h.wrapping_mul(FNV_PRIME);
            inword = true;
        } else if inword {
            h = fnv(h, &[0xff]);
            inword = false;
            n += 1;
            if n == MIN_WORDS {
                return Some(h);
            }
        }
    }
    if inword {
        h = fnv(h, &[0xff]);
        n += 1;
    }
    (n == MIN_WORDS).then_some(h)
}

fn key_slow(mut h: u64, t: &str) -> Option<u64> {
    let mut n = 0;
    for (s, e) in words(t).take(MIN_WORDS) {
        h = hash_word(h, &t[s..e]);
        n += 1;
    }
    (n == MIN_WORDS).then_some(h)
}

fn same_word(a: &str, b: &str) -> bool {
    if a.is_ascii() && b.is_ascii() {
        return a.eq_ignore_ascii_case(b);
    }
    a.chars()
        .flat_map(char::to_lowercase)
        .eq(b.chars().flat_map(char::to_lowercase))
}

/// Leading words all of `ts` share.
fn shared(ts: &[&str]) -> usize {
    let Some((first, rest)) = ts.split_first() else {
        return 0;
    };
    let head: Vec<&str> = words(first).map(|(s, e)| &first[s..e]).collect();
    let mut n = head.len();
    for t in rest {
        // Members share their first MIN_WORDS words by construction: no need to look further.
        if n <= MIN_WORDS {
            break;
        }
        let m = (words(t).map(|(s, e)| &t[s..e]))
            .zip(&head[..n])
            .take_while(|(a, b)| same_word(a, b))
            .count();
        n = n.min(m);
    }
    n
}

/// The groups of `items` (`(class, title)`: only titles of one class group together). Groups
/// come in the order of their first member.
pub fn group_classed(items: &[(u64, &str)]) -> Vec<Group> {
    let mut buckets: HashMap<u64, Vec<usize>, BuildHasherDefault<Ident>> = HashMap::default();
    for (i, (c, t)) in items.iter().enumerate() {
        if let Some(k) = key(*c, t) {
            buckets.entry(k).or_default().push(i);
        }
    }
    let mut out: Vec<Group> = buckets
        .into_iter()
        .filter(|(_, m)| m.len() >= MIN_SIZE)
        .map(|(key, members)| {
            let ts: Vec<&str> = members.iter().map(|&i| items[i].1).collect();
            Group {
                key,
                words: shared(&ts).max(MIN_WORDS),
                members,
            }
        })
        .collect();
    out.sort_unstable_by_key(|g| g.members[0]);
    out
}

/// The groups of `titles` (one class).
pub fn group<S: AsRef<str>>(titles: &[S]) -> Vec<Group> {
    let items: Vec<(u64, &str)> = titles.iter().map(|t| (0, t.as_ref())).collect();
    group_classed(&items)
}

/// `t` up to the end of its `n`-th word (the shared words as the first member wrote them).
pub fn head(t: &str, n: usize) -> &str {
    match words(t).take(n).last() {
        Some((_, e)) => &t[..e],
        None => "",
    }
}

/// What `t` has after its first `n` words and the separators after them; the whole title
/// when nothing is left.
pub fn rest(t: &str, n: usize) -> &str {
    let Some((_, e)) = words(t).take(n).last() else {
        return t;
    };
    let r = t[e..].trim_start_matches(|c: char| !c.is_alphanumeric());
    if r.is_empty() { t } else { r }
}

/// The byte offset of [`rest`] in `t` (0: the whole title).
pub fn rest_at(t: &str, n: usize) -> usize {
    t.len() - rest(t, n).len()
}

/// The label of a group row: the shared words, an ellipsis and the member count.
pub fn label(first: &str, words: usize, n: usize) -> String {
    format!("{} … ({n})", head(first, words))
}

/// The file that keeps which title groups are open (in the configured data dir; no part of
/// the path comes from user input). Only numbers: no title, no text of any kind.
pub const FILE: &str = "ui-lanes.toml";
/// Most open groups kept (past that, the highest keys are not saved).
pub const MAX_KEPT: usize = 256;
/// A valid file is ~16 + 22 per key; anything larger is not ours.
const MAX_BYTES: u64 = 8 * 1024;

/// The file that keeps which title groups of the Left column are folded (same rules).
pub const LEFT_FILE: &str = "ui-left.toml";

/// The file's text: `open_titles = [1, 2, …]`.
pub fn to_text(open: &std::collections::BTreeSet<u64>) -> String {
    to_text_as("open_titles", open)
}

/// The text of a file of numbers under `name`.
pub fn to_text_as(name: &str, set: &std::collections::BTreeSet<u64>) -> String {
    let v: Vec<String> = set.iter().take(MAX_KEPT).map(u64::to_string).collect();
    format!("{name} = [{}]\n", v.join(", "))
}

/// Strict: one `open_titles` line of numbers (blank lines and `#` comments aside); anything
/// else is `None`.
pub fn parse(s: &str) -> Option<std::collections::BTreeSet<u64>> {
    parse_as("open_titles", s)
}

/// [`parse`] for a file whose one line is `name = [numbers]`.
pub fn parse_as(name: &str, s: &str) -> Option<std::collections::BTreeSet<u64>> {
    if s.len() as u64 > MAX_BYTES {
        return None;
    }
    let mut out = None;
    for line in s.lines().map(str::trim) {
        if line.is_empty() || line.starts_with('#') {
            continue;
        }
        let (k, v) = line.split_once('=')?;
        if k.trim() != name || out.is_some() {
            return None;
        }
        let v = v.trim().strip_prefix('[')?.strip_suffix(']')?;
        let set: Option<std::collections::BTreeSet<u64>> = v
            .split(',')
            .map(str::trim)
            .filter(|x| !x.is_empty())
            .map(|x| x.parse().ok())
            .collect();
        out = Some(set?.into_iter().take(MAX_KEPT).collect());
    }
    out
}

/// The kept open groups; empty when the file is missing, too large, not a regular file or
/// malformed. Blocking: call it on a job.
pub fn load(dir: &std::path::Path) -> std::collections::BTreeSet<u64> {
    load_as(dir, FILE, "open_titles")
}

/// Writes the kept open groups (a temp file renamed into place). Blocking: call it on a job.
pub fn save(dir: &std::path::Path, open: &std::collections::BTreeSet<u64>) -> std::io::Result<()> {
    save_as(dir, FILE, "open_titles", open)
}

/// [`load`] of file `file` holding `name`.
pub fn load_as(dir: &std::path::Path, file: &str, name: &str) -> std::collections::BTreeSet<u64> {
    use std::io::Read;
    let Ok(f) = std::fs::File::open(dir.join(file)) else {
        return Default::default();
    };
    if !f
        .metadata()
        .is_ok_and(|m| m.is_file() && m.len() <= MAX_BYTES)
    {
        return Default::default();
    }
    let mut s = String::new();
    if f.take(MAX_BYTES).read_to_string(&mut s).is_err() {
        return Default::default();
    }
    parse_as(name, &s).unwrap_or_default()
}

/// [`save`] to file `file` under `name`.
pub fn save_as(
    dir: &std::path::Path,
    file: &str,
    name: &str,
    set: &std::collections::BTreeSet<u64>,
) -> std::io::Result<()> {
    std::fs::create_dir_all(dir)?;
    let tmp = dir.join(format!("{file}.tmp"));
    std::fs::write(&tmp, to_text_as(name, set))?;
    std::fs::rename(tmp, dir.join(file))
}

/// The number a Left-column title key (a string) is kept under.
pub fn key_hash(key: &str) -> u64 {
    fnv(FNV_OFF, key.as_bytes())
}

/// The folded title groups of the Left column (a job's work).
pub fn load_left(dir: &std::path::Path) -> std::collections::BTreeSet<u64> {
    load_as(dir, LEFT_FILE, "folded_titles")
}

/// Writes the folded title groups of the Left column (a job's work).
pub fn save_left(
    dir: &std::path::Path,
    set: &std::collections::BTreeSet<u64>,
) -> std::io::Result<()> {
    save_as(dir, LEFT_FILE, "folded_titles", set)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn sets(titles: &[&str]) -> Vec<Vec<String>> {
        let mut v: Vec<Vec<String>> = group(titles)
            .into_iter()
            .map(|g| {
                let mut m: Vec<String> = g.members.iter().map(|&i| titles[i].into()).collect();
                m.sort();
                m
            })
            .collect();
        v.sort();
        v
    }

    #[test]
    fn three_titles_sharing_two_words_group() {
        let t = [
            "fix flaky test in parser",
            "Fix flaky: test in lexer",
            "add docs",
            "fix flaky test in cache",
            "fix it",
        ];
        let g = group(&t);
        assert_eq!(g.len(), 1);
        assert_eq!(g[0].members, [0, 1, 3]);
        assert_eq!(g[0].words, 4, "fix flaky test in");
        assert_eq!(label(t[0], g[0].words, 3), "fix flaky test in … (3)");
        assert_eq!(rest(t[1], 4), "lexer");
        assert_eq!(&t[1][rest_at(t[1], 4)..], "lexer");
    }

    #[test]
    fn two_siblings_or_one_shared_word_do_not_group() {
        assert!(group(&["fix a", "fix b", "fix c"]).is_empty());
        assert!(group(&["fix flaky a", "fix flaky b"]).is_empty());
        assert!(group(&["fix", "fix", "fix"]).is_empty());
    }

    #[test]
    fn classes_keep_kinds_apart() {
        let it = [
            (1, "run the tests"),
            (2, "run the build"),
            (1, "run the docs"),
        ];
        assert!(group_classed(&it).is_empty());
        let it = [
            (1, "run the tests"),
            (1, "run the build"),
            (1, "run the docs"),
        ];
        assert_eq!(group_classed(&it)[0].members, [0, 1, 2]);
    }

    #[test]
    fn unicode_words_split_safely() {
        let t = [
            "Größe ändern: Kopf",
            "größe ÄNDERN — Fuß",
            "Größe ändern 日本語",
        ];
        let g = group(&t);
        assert_eq!(g.len(), 1);
        assert_eq!(rest(t[1], 2), "Fuß");
        assert_eq!(rest(t[2], 2), "日本語");
        assert_eq!(head(t[0], 2), "Größe ändern");
        assert_eq!(rest("a b", 2), "a b", "nothing left: the whole title");
        assert_eq!(words("¿qué? ¡sí!").count(), 2);
    }

    #[test]
    fn keys_are_stable_numbers() {
        assert_eq!(key(0, "Fix flaky"), key(0, "fix, FLAKY tests"));
        assert_ne!(key(0, "ab c"), key(0, "a bc"));
        assert_eq!(key(0, "one"), None);
        // The ASCII fast path and the Unicode path hash alike.
        assert_eq!(key(0, "Fix flaky ü"), key(0, "fix FLAKY x"));
        assert_eq!(
            key(0, "Fix flaky"),
            key_slow(fnv(FNV_OFF, &0u64.to_le_bytes()), "fix flaky")
        );
        // Pinned: the fold state is kept by key across runs.
        assert_eq!(key(0, "fix flaky"), Some(0x44f5_d1b6_643d_2e13));
    }

    #[test]
    fn kept_file_round_trips_numbers_only() {
        let set: std::collections::BTreeSet<u64> = [3, 1, u64::MAX].into();
        let t = to_text(&set);
        assert_eq!(t, format!("open_titles = [1, 3, {}]\n", u64::MAX));
        assert_eq!(parse(&t), Some(set));
        assert_eq!(parse("open_titles = []"), Some(Default::default()));
        assert_eq!(parse("open_titles = [x]"), None);
        assert_eq!(parse("other = [1]"), None);
        let dir = std::env::temp_dir().join(format!("neil-tg-{}", std::process::id()));
        let set: std::collections::BTreeSet<u64> = [7, 9].into();
        save(&dir, &set).unwrap();
        assert_eq!(load(&dir), set);
        let _ = std::fs::remove_dir_all(&dir);
        assert!(load(&dir).is_empty());
    }

    /// A small deterministic generator (no dependency).
    fn rng(seed: &mut u64) -> u64 {
        *seed ^= *seed << 13;
        *seed ^= *seed >> 7;
        *seed ^= *seed << 17;
        *seed
    }

    #[test]
    fn property_every_row_in_one_place_any_order() {
        let pool = ["fix", "flaky", "test", "Add", "docs", "ci", "Ünï", "x-y"];
        let mut seed = 0x9e37_79b9_7f4a_7c15;
        for _ in 0..300 {
            let n = (rng(&mut seed) % 24) as usize;
            let titles: Vec<String> = (0..n)
                .map(|_| {
                    let w = 1 + rng(&mut seed) % 4;
                    (0..w)
                        .map(|_| pool[(rng(&mut seed) % pool.len() as u64) as usize])
                        .collect::<Vec<_>>()
                        .join(" ")
                })
                .collect();
            let refs: Vec<&str> = titles.iter().map(String::as_str).collect();
            let g = group(&refs);
            // Every row is in at most one group (the rest stay plain rows: one place each).
            let mut seen = vec![0u8; n];
            for x in &g {
                assert!(x.members.len() >= MIN_SIZE && x.words >= MIN_WORDS);
                assert!(x.members.windows(2).all(|w| w[0] < w[1]));
                for &m in &x.members {
                    seen[m] += 1;
                }
            }
            assert!(seen.iter().all(|&c| c <= 1));
            // The same groups for a reversed and a rotated input.
            let mut rev = refs.clone();
            rev.reverse();
            assert_eq!(sets(&refs), sets(&rev));
            let mut rot = refs.clone();
            if n > 0 {
                rot.rotate_left((rng(&mut seed) % n as u64) as usize);
            }
            assert_eq!(sets(&refs), sets(&rot));
        }
    }
}
