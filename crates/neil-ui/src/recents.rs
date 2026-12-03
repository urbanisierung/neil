//! Recent repository picks of the new-session picker, per profile. Kept in the data dir
//! (`recent-repos.txt`, one `profile<TAB>owner/name` per line, newest first), never in the
//! config file. Loading never fails: a missing or odd file means no recents.
use neil_core::RepoSlug;
use std::path::Path;

pub const FILE: &str = "recent-repos.txt";
/// Picks kept per profile.
pub const KEEP: usize = 5;
/// Anything larger is not ours.
const MAX_BYTES: u64 = 16 * 1024;

/// `(profile, slug)`, newest first.
pub type Recents = Vec<(String, String)>;

/// Remember `slug` as the newest pick of `profile`.
pub fn note(list: &mut Recents, profile: &str, slug: &str) {
    list.retain(|(p, s)| !(p == profile && s == slug));
    list.insert(0, (profile.to_string(), slug.to_string()));
    let mut seen = 0usize;
    list.retain(|(p, _)| {
        if p != profile {
            return true;
        }
        seen += 1;
        seen <= KEEP
    });
}

/// The picks of `profile`, newest first.
pub fn for_profile(list: &Recents, profile: &str) -> Vec<String> {
    list.iter()
        .filter(|(p, _)| p == profile)
        .map(|(_, s)| s.clone())
        .collect()
}

pub fn to_text(list: &Recents) -> String {
    list.iter().map(|(p, s)| format!("{p}\t{s}\n")).collect()
}

/// Lines that are not `profile<TAB>owner/name` are skipped.
pub fn parse(text: &str) -> Recents {
    let mut out: Recents = Vec::new();
    for l in text.lines() {
        let Some((p, s)) = l.split_once('\t') else {
            continue;
        };
        let (p, s) = (p.trim(), s.trim());
        if p.is_empty() || p.len() > 64 || s.parse::<RepoSlug>().is_err() {
            continue;
        }
        if !out.iter().any(|(a, b)| a == p && b == s)
            && out.iter().filter(|(a, _)| a == p).count() < KEEP
        {
            out.push((p.to_string(), s.to_string()));
        }
    }
    out
}

pub fn load(dir: &Path) -> Recents {
    let f = dir.join(FILE);
    match std::fs::metadata(&f) {
        Ok(m) if m.is_file() && m.len() <= MAX_BYTES => std::fs::read_to_string(&f)
            .map(|t| parse(&t))
            .unwrap_or_default(),
        _ => vec![],
    }
}

pub fn save(dir: &Path, list: &Recents) -> std::io::Result<()> {
    std::fs::create_dir_all(dir)?;
    let tmp = dir.join(format!("{FILE}.tmp"));
    std::fs::write(&tmp, to_text(list))?;
    std::fs::rename(tmp, dir.join(FILE))
}
