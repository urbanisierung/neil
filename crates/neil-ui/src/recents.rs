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
    private_dirs(dir)?;
    let tmp = dir.join(format!("{FILE}.tmp"));
    write_private(&tmp, to_text(list).as_bytes())?;
    std::fs::rename(tmp, dir.join(FILE))
}

/// Create `dir` (and parents) owner-only: 0700 on unix, a looser existing `dir` is tightened.
/// What Neil keeps in its data dir (recents, attachments, thumbnails) is not for other users.
pub(crate) fn private_dirs(dir: &Path) -> std::io::Result<()> {
    let mut b = std::fs::DirBuilder::new();
    b.recursive(true);
    #[cfg(unix)]
    std::os::unix::fs::DirBuilderExt::mode(&mut b, 0o700);
    b.create(dir)?;
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        if std::fs::metadata(dir)?.permissions().mode() & 0o077 != 0 {
            std::fs::set_permissions(dir, std::fs::Permissions::from_mode(0o700))?;
        }
    }
    Ok(())
}

/// Create (or truncate) `path` owner-only: 0600 on unix, even when it already existed.
pub(crate) fn create_private(path: &Path) -> std::io::Result<std::fs::File> {
    let mut o = std::fs::OpenOptions::new();
    o.write(true).create(true).truncate(true);
    #[cfg(unix)]
    std::os::unix::fs::OpenOptionsExt::mode(&mut o, 0o600);
    let f = o.open(path)?;
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        f.set_permissions(std::fs::Permissions::from_mode(0o600))?;
    }
    Ok(f)
}

/// `fs::write` with [`create_private`].
pub(crate) fn write_private(path: &Path, bytes: &[u8]) -> std::io::Result<()> {
    use std::io::Write;
    create_private(path)?.write_all(bytes)
}

/// `fs::copy` that does not keep the source's mode: the copy is owner-only.
#[cfg_attr(not(feature = "gui"), allow(dead_code))]
pub(crate) fn copy_private(src: &Path, dst: &Path) -> std::io::Result<u64> {
    let mut from = std::fs::File::open(src)?;
    std::io::copy(&mut from, &mut create_private(dst)?)
}

#[cfg(all(test, unix))]
mod private_tests {
    use super::*;
    use std::os::unix::fs::PermissionsExt;

    fn mode(p: &Path) -> u32 {
        std::fs::metadata(p).unwrap().permissions().mode() & 0o777
    }

    #[test]
    fn saved_recents_and_their_dirs_are_owner_only() {
        let t = tempfile::tempdir().unwrap();
        let d = t.path().join("a/b");
        save(&d, &vec![("p".into(), "o/n".into())]).unwrap();
        assert_eq!(mode(&d), 0o700);
        assert_eq!(mode(&t.path().join("a")), 0o700);
        assert_eq!(mode(&d.join(FILE)), 0o600);
    }

    #[test]
    fn copy_private_drops_group_and_world_bits_and_tightens_existing() {
        let t = tempfile::tempdir().unwrap();
        let src = t.path().join("src.txt");
        std::fs::write(&src, b"hello").unwrap();
        std::fs::set_permissions(&src, std::fs::Permissions::from_mode(0o644)).unwrap();
        let dst = t.path().join("dst.txt");
        assert_eq!(copy_private(&src, &dst).unwrap(), 5);
        assert_eq!(std::fs::read(&dst).unwrap(), b"hello");
        assert_eq!(mode(&dst), 0o600);
        std::fs::set_permissions(&dst, std::fs::Permissions::from_mode(0o666)).unwrap();
        write_private(&dst, b"x").unwrap();
        assert_eq!(mode(&dst), 0o600);
        let loose = t.path().join("loose");
        std::fs::create_dir(&loose).unwrap();
        std::fs::set_permissions(&loose, std::fs::Permissions::from_mode(0o755)).unwrap();
        private_dirs(&loose).unwrap();
        assert_eq!(mode(&loose), 0o700);
    }
}
