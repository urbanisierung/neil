//! The kept catch-up state (docs/design/tui/11-strategy-r2.md S2, key `w`): the time focus was
//! last lost and the class each activity had then, so the card can say what changed while
//! Neil was closed. One small text file next to the other view preferences. Pure parse and
//! print; `load` and `save` block, so call them on a job.
//!
//! ```text
//! since 1765540000
//! 12 d
//! 14 f
//! 15 -
//! ```
//! The letters are `d` done, `f` failed, `w` waiting, `m` merged and `-` for nothing to
//! catch up on.

use std::collections::BTreeMap;

pub const FILE: &str = "ui-catchup.txt";
/// The file is not read past this size; a bigger one counts as missing.
const MAX_BYTES: u64 = 512 * 1024;
/// Activities kept.
const MAX_KEPT: usize = 20_000;

/// What was kept: when (unix seconds) and how each activity stood, as a letter or `None`.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Kept {
    pub since: i64,
    pub before: BTreeMap<i64, Option<char>>,
}

const LETTERS: [char; 4] = ['d', 'f', 'w', 'm'];

pub fn to_text(k: &Kept) -> String {
    let mut s = format!("since {}\n", k.since);
    for (id, c) in k.before.iter().take(MAX_KEPT) {
        s.push_str(&format!("{id} {}\n", c.unwrap_or('-')));
    }
    s
}

/// Strict: a `since` line first, then `id letter` lines (blank lines and `#` comments
/// aside); anything else is `None`.
pub fn parse(s: &str) -> Option<Kept> {
    if s.len() as u64 > MAX_BYTES {
        return None;
    }
    let mut lines = s
        .lines()
        .map(str::trim)
        .filter(|l| !l.is_empty() && !l.starts_with('#'));
    let since = lines.next()?.strip_prefix("since ")?.trim().parse().ok()?;
    let mut before = BTreeMap::new();
    for l in lines {
        let (id, c) = l.split_once(' ')?;
        let mut cs = c.trim().chars();
        let c = cs.next()?;
        if cs.next().is_some() {
            return None;
        }
        let c = match c {
            '-' => None,
            c if LETTERS.contains(&c) => Some(c),
            _ => return None,
        };
        if before.len() >= MAX_KEPT {
            return None;
        }
        before.insert(id.parse().ok()?, c);
    }
    Some(Kept { since, before })
}

/// The kept state; `None` when the file is missing, too large, not a regular file or
/// malformed. Blocking: call it on a job.
pub fn load(dir: &std::path::Path) -> Option<Kept> {
    use std::io::Read;
    let f = std::fs::File::open(dir.join(FILE)).ok()?;
    if !f
        .metadata()
        .is_ok_and(|m| m.is_file() && m.len() <= MAX_BYTES)
    {
        return None;
    }
    let mut s = String::new();
    f.take(MAX_BYTES).read_to_string(&mut s).ok()?;
    parse(&s)
}

/// Writes the state (a temp file renamed into place). Blocking: call it on a job.
pub fn save(dir: &std::path::Path, k: &Kept) -> std::io::Result<()> {
    std::fs::create_dir_all(dir)?;
    let tmp = dir.join(format!("{FILE}.tmp"));
    std::fs::write(&tmp, to_text(k))?;
    std::fs::rename(tmp, dir.join(FILE))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn sample() -> Kept {
        Kept {
            since: 1_765_540_000,
            before: [(1, Some('d')), (2, None), (7, Some('f'))].into(),
        }
    }

    #[test]
    fn text_round_trips() {
        let k = sample();
        assert_eq!(parse(&to_text(&k)), Some(k));
    }

    #[test]
    fn malformed_files_are_nothing() {
        for bad in [
            "",
            "since x\n",
            "1 d\n",
            "since 5\n1 q\n",
            "since 5\n1 dd\n",
            "since 5\nx d\n",
        ] {
            assert_eq!(parse(bad), None, "{bad:?}");
        }
    }

    #[test]
    fn it_survives_a_restart() {
        let t = tempfile::tempdir().unwrap();
        assert_eq!(load(t.path()), None);
        save(t.path(), &sample()).unwrap();
        assert_eq!(load(t.path()), Some(sample()));
        std::fs::write(t.path().join(FILE), "junk").unwrap();
        assert_eq!(load(t.path()), None);
    }
}
