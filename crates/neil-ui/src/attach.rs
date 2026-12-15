//! Attachments and inline images (docs/ATTACHMENTS.md). Pure logic: names, limits, the text
//! that hands files to the claude CLI, and finding image paths in a session's output. The
//! GUI (`gui/attach.rs`) does the file work on blocking threads.
//!
//! Files are copied to `<data_dir>/attachments/<session>/`, outside every repository, so an
//! attachment never shows up in anyone's checkout. The CLI gets their paths on its prompt
//! line: an image as a plain path (the CLI reads it as an image), any other file as an
//! `@path` mention.
use neil_core::SessionId;
use std::path::{Component, Path, PathBuf};

/// Largest file that can be attached.
pub const MAX_FILE_BYTES: u64 = 25 * 1024 * 1024;
/// Most files staged for one message.
pub const MAX_STAGED: usize = 10;
/// Largest image Neil decodes for a preview (bigger ones are listed, not shown).
pub const MAX_DECODE_BYTES: u64 = 40 * 1024 * 1024;
/// Largest pixel count decoded (about 64 megapixels); guards against decompression bombs.
pub const MAX_PIXELS: u64 = 64 * 1024 * 1024;
/// Longest side of a chip or strip thumbnail, in pixels.
pub const THUMB_PX: u32 = 160;
/// Longest side of the large preview, in pixels.
pub const VIEW_PX: u32 = 1600;
/// Images kept per session in the image strip, newest first.
pub const MAX_SHOWN: usize = 12;
/// Staged-and-sent folders older than this are removed when the next file is attached.
pub const KEEP_DAYS: u64 = 30;

const IMAGE_EXT: &[&str] = &["png", "jpg", "jpeg", "gif", "webp", "svg"];

/// A file staged for the next message of a session.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Staged {
    /// The copy in the session's attachment folder (what the CLI gets).
    pub path: PathBuf,
    /// The name shown on the chip (the original file name).
    pub name: String,
    pub image: bool,
    pub bytes: u64,
    /// A small preview to show on the chip (`None`: not an image, or not decodable).
    pub thumb: Option<PathBuf>,
}

/// An image the session's output refers to, ready to show.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Shown {
    /// The file the output names (resolved).
    pub path: PathBuf,
    /// Short label: the file name.
    pub name: String,
    /// Small preview for the strip.
    pub thumb: PathBuf,
}

/// Attachments and found images, per session (window state, not saved).
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Tray {
    pub staged: std::collections::HashMap<SessionId, Vec<Staged>>,
    pub shown: std::collections::HashMap<SessionId, Vec<Shown>>,
    /// The large preview that is open (a file the GUI made, at most [`VIEW_PX`]).
    pub viewing: Option<(PathBuf, String)>,
    /// A file is being dragged over the window.
    pub hover: bool,
}

impl Tray {
    pub fn staged_for(&self, id: &SessionId) -> &[Staged] {
        self.staged.get(id).map_or(&[], Vec::as_slice)
    }

    /// Add `s` unless the session already has [`MAX_STAGED`] files or this copy. `false`:
    /// not added.
    pub fn stage(&mut self, id: &SessionId, s: Staged) -> bool {
        let v = self.staged.entry(id.clone()).or_default();
        if v.len() >= MAX_STAGED || v.iter().any(|x| x.path == s.path) {
            return false;
        }
        v.push(s);
        true
    }

    /// Remove one chip; returns it so its copy can be deleted.
    pub fn unstage(&mut self, id: &SessionId, i: usize) -> Option<Staged> {
        let v = self.staged.get_mut(id)?;
        (i < v.len()).then(|| v.remove(i))
    }

    /// Take everything staged for `id` (the message is being sent).
    pub fn take(&mut self, id: &SessionId) -> Vec<Staged> {
        self.staged.remove(id).unwrap_or_default()
    }

    /// Put `found` in front of what the session showed before: newest first, no repeats,
    /// at most [`MAX_SHOWN`]. `true` when something changed.
    pub fn show(&mut self, id: &SessionId, found: Vec<Shown>) -> bool {
        let v = self.shown.entry(id.clone()).or_default();
        let mut next: Vec<Shown> = found;
        for old in v.iter() {
            if !next.iter().any(|n| n.path == old.path) {
                next.push(old.clone());
            }
        }
        next.truncate(MAX_SHOWN);
        if *v == next {
            return false;
        }
        *v = next;
        true
    }
}

/// `true` for a file name with an image extension Neil can preview.
pub fn is_image(p: &Path) -> bool {
    p.extension()
        .and_then(|e| e.to_str())
        .is_some_and(|e| IMAGE_EXT.iter().any(|x| e.eq_ignore_ascii_case(x)))
}

/// The folder of `id`'s attachments under the data dir.
pub fn session_dir(data_dir: &Path, id: &SessionId) -> PathBuf {
    let part = safe_part(id.as_str());
    let part = if part.trim_matches('.').is_empty() {
        "_".into()
    } else {
        part
    };
    data_dir.join("attachments").join(part)
}

/// The folder of cached previews under the data dir.
pub fn thumb_dir(data_dir: &Path) -> PathBuf {
    data_dir.join("thumbs")
}

/// Most bytes the thumbnail cache keeps.
pub const THUMB_CAP_BYTES: u64 = 64 * 1024 * 1024;

/// Prune the thumbnail cache `dir` (blocking; call off the UI thread): delete regular files
/// older than `max_age`, then oldest-first until the rest is at most `cap` bytes. Only
/// direct children that are regular files are touched: symlinks and sub-folders are never
/// followed or removed. Returns the number of files deleted.
pub fn prune_files(dir: &Path, max_age: std::time::Duration, cap: u64) -> usize {
    let Ok(rd) = std::fs::read_dir(dir) else {
        return 0;
    };
    let now = std::time::SystemTime::now();
    let mut files = vec![];
    for e in rd.flatten() {
        // `symlink_metadata`: a link is not a regular file here and is left alone.
        let Ok(m) = std::fs::symlink_metadata(e.path()) else {
            continue;
        };
        if !m.file_type().is_file() {
            continue;
        }
        let t = m.modified().unwrap_or(now);
        files.push((t, m.len(), e.path()));
    }
    neil_core::sort::by_key(&mut files, |f| f.0);
    let mut total: u64 = files.iter().map(|f| f.1).sum();
    let mut removed = 0;
    for (t, len, p) in files {
        let old = now.duration_since(t).is_ok_and(|a| a > max_age);
        if (old || total > cap) && std::fs::remove_file(&p).is_ok() {
            total = total.saturating_sub(len);
            removed += 1;
        }
    }
    removed
}

/// A file name for the copy: `NN-` and the original name with everything but letters,
/// digits, `.`, `-` and `_` replaced by `-` (no spaces, quotes or shell characters reach the
/// CLI's prompt line), at most 64 characters, the extension kept.
pub fn safe_name(original: &str, n: usize) -> String {
    let base = Path::new(original)
        .file_name()
        .and_then(|s| s.to_str())
        .unwrap_or("file");
    let mut s = safe_part(base);
    if s.trim_matches(['.', '-']).is_empty() {
        s = "file".into();
    }
    // keep the extension when cutting
    if s.chars().count() > 60 {
        let ext = Path::new(&s)
            .extension()
            .and_then(|e| e.to_str())
            .filter(|e| e.len() <= 8)
            .map(|e| format!(".{e}"))
            .unwrap_or_default();
        let keep: String = s.chars().take(60 - ext.len()).collect();
        s = format!("{keep}{ext}");
    }
    format!("{:02}-{}", n % 100, s.trim_start_matches('.'))
}

fn safe_part(s: &str) -> String {
    s.chars()
        .map(|c| {
            if c.is_ascii_alphanumeric() || matches!(c, '.' | '-' | '_') {
                c
            } else {
                '-'
            }
        })
        .collect()
}

/// One path as the CLI's prompt line should get it: whitespace and backslashes escaped with
/// a backslash (as a terminal's drag and drop does); a non-image as an `@` mention.
pub fn prompt_token(p: &Path, image: bool) -> String {
    prompt_token_for(p, image, false)
}

/// [`prompt_token`] for an agent: Claude reads a plain image path and `@path` for a file;
/// opencode takes `@path` for both (its file mention).
pub fn prompt_token_for(p: &Path, image: bool, opencode: bool) -> String {
    let mut s = String::new();
    for c in p.to_string_lossy().chars() {
        if c.is_whitespace() || c == '\\' {
            s.push('\\');
        }
        // control characters never reach the prompt line
        if !c.is_control() {
            s.push(c);
        }
    }
    if image && !opencode {
        s
    } else {
        format!("@{s}")
    }
}

/// The text pasted into the prompt line before the user's Enter: a leading space, then one
/// token per file, then a trailing space. Empty when nothing is staged.
pub fn prompt_text(staged: &[Staged]) -> String {
    prompt_text_for(staged, false)
}

/// [`prompt_text`] with the tokens of the session's agent.
pub fn prompt_text_for(staged: &[Staged], opencode: bool) -> String {
    if staged.is_empty() {
        return String::new();
    }
    let toks: Vec<String> = staged
        .iter()
        .map(|s| prompt_token_for(&s.path, s.image, opencode))
        .collect();
    format!(" {} ", toks.join(" "))
}

/// Image references in `text`, in order of appearance, no repeats: markdown images
/// (`![alt](path)`) and bare words that end in an image extension. URLs (`scheme://`,
/// `data:`) are left out: Neil only previews files on this machine.
pub fn image_refs(text: &str) -> Vec<String> {
    let mut out: Vec<String> = vec![];
    let mut push = |s: &str| {
        let s = s.trim();
        if s.is_empty() || s.contains("://") || s.starts_with("data:") {
            return;
        }
        if is_image(Path::new(s)) && !out.iter().any(|o| o == s) {
            out.push(s.to_string());
        }
    };
    // markdown: ![alt](path "title"); its span is blanked for the bare-word pass
    let mut bare = String::with_capacity(text.len());
    let mut rest = text;
    while let Some(i) = rest.find("![") {
        bare.push_str(&rest[..i]);
        let tail = &rest[i + 2..];
        let Some((close, end)) = tail
            .find("](")
            .and_then(|c| tail[c + 2..].find(')').map(|e| (c, c + 2 + e)))
        else {
            bare.push_str(&rest[i..]);
            rest = "";
            break;
        };
        let inner = tail[close + 2..end].trim();
        let target = inner
            .strip_prefix('<')
            .and_then(|s| s.split_once('>').map(|x| x.0))
            .unwrap_or_else(|| inner.split_whitespace().next().unwrap_or(""));
        push(target);
        bare.push(' ');
        rest = &tail[end + 1..];
    }
    bare.push_str(rest);
    // bare paths
    let edge = |c: char| {
        matches!(
            c,
            '"' | '\'' | '`' | ',' | ';' | ':' | '!' | '?' | '<' | '>' | '*' | '…'
        )
    };
    for w in bare.split(|c: char| c.is_whitespace() || matches!(c, '(' | ')' | '[' | ']')) {
        let w = w
            .trim_start_matches(edge)
            .trim_end_matches(|c| edge(c) || c == '.');
        push(w.strip_prefix('@').unwrap_or(w));
    }
    out
}

/// Where a reference points: `~/` against `home`, relative against the session's folder
/// `cwd`. `None` without a folder to resolve against. `..` is folded lexically (no file
/// system access here).
pub fn resolve(r: &str, cwd: Option<&Path>, home: Option<&Path>) -> Option<PathBuf> {
    let p = if let Some(rest) = r.strip_prefix("~/") {
        home?.join(rest)
    } else if Path::new(r).is_absolute() {
        PathBuf::from(r)
    } else {
        cwd?.join(r)
    };
    let mut out = PathBuf::new();
    for c in p.components() {
        match c {
            Component::ParentDir => {
                out.pop();
            }
            Component::CurDir => {}
            c => out.push(c),
        }
    }
    Some(out)
}

/// Most image references of one screen that are opened (the rest are ignored).
pub const MAX_REFS: usize = 8;

/// A path named in session OUTPUT, made safe to open: symlinks and `..` resolved, then it must
/// lie inside the session's work dir or Neil's data dir, and must not be an SVG (the renderer
/// would follow its links). Files the user attaches themselves do not come through here.
pub fn confine(p: &Path, roots: &[PathBuf]) -> Option<PathBuf> {
    let real = std::fs::canonicalize(p).ok()?;
    if real
        .extension()
        .is_some_and(|e| e.eq_ignore_ascii_case("svg"))
    {
        return None;
    }
    roots
        .iter()
        .filter_map(|r| std::fs::canonicalize(r).ok())
        .any(|r| real.starts_with(r))
        .then_some(real)
}

/// `(w, h)` scaled to fit in `max` × `max`, never enlarged, at least 1 × 1.
pub fn fit(w: u32, h: u32, max: u32) -> (u32, u32) {
    if w <= max && h <= max {
        return (w.max(1), h.max(1));
    }
    let s = f64::from(max) / f64::from(w.max(h));
    (
        ((f64::from(w) * s).round() as u32).max(1),
        ((f64::from(h) * s).round() as u32).max(1),
    )
}

/// The cache file name of a preview of `path` (size and change time in the key, so an
/// edited image gets a new preview and the viewer never shows a stale one).
pub fn thumb_name(path: &Path, len: u64, mtime_ns: u128, max: u32) -> String {
    // FNV-1a: stable across runs and platforms (std's hasher is not).
    let mut h: u64 = 0xcbf2_9ce4_8422_2325;
    let mut eat = |b: &[u8]| {
        for x in b {
            h ^= u64::from(*x);
            h = h.wrapping_mul(0x0100_0000_01b3);
        }
    };
    eat(path.to_string_lossy().as_bytes());
    eat(&len.to_le_bytes());
    eat(&mtime_ns.to_le_bytes());
    eat(&max.to_le_bytes());
    format!("{h:016x}.png")
}

/// A `file://` URL for `p` (absolute), percent-encoding everything but unreserved
/// characters and `/`.
pub fn file_url(p: &Path) -> String {
    let mut s = String::from("file://");
    let raw = p.to_string_lossy();
    #[cfg(windows)]
    let raw = format!("/{}", raw.replace('\\', "/"));
    for b in raw.as_bytes() {
        let c = *b as char;
        if c.is_ascii_alphanumeric() || matches!(c, '/' | '-' | '_' | '.' | '~' | ':') {
            s.push(c);
        } else {
            s.push_str(&format!("%{b:02X}"));
        }
    }
    s
}

/// A short size label: `512 B`, `12 KB`, `3.4 MB`.
pub fn size_label(n: u64) -> String {
    const K: u64 = 1024;
    match n {
        n if n < K => format!("{n} B"),
        n if n < K * K => format!("{} KB", n / K),
        n => format!("{:.1} MB", n as f64 / (K * K) as f64),
    }
}

/// `name` cut to `max` characters with `…` in the middle (the extension stays visible;
/// the stylesheet cannot cut text).
pub fn short_name(name: &str, max: usize) -> String {
    let n = name.chars().count();
    if n <= max || max < 5 {
        return name.to_string();
    }
    let tail = (max - 1) / 2;
    let head = max - 1 - tail;
    let s: String = name.chars().take(head).collect();
    let e: String = name.chars().skip(n - tail).collect();
    format!("{s}…{e}")
}

/// `true` when the clipboard bytes are a PNG image.
pub fn is_png(b: &[u8]) -> bool {
    b.starts_with(b"\x89PNG\r\n\x1a\n")
}

#[cfg(test)]
mod tests {
    use super::*;

    fn st(p: &str, image: bool) -> Staged {
        Staged {
            path: p.into(),
            name: p.into(),
            image,
            bytes: 1,
            thumb: None,
        }
    }

    #[test]
    fn names_are_safe_for_the_prompt_line() {
        assert_eq!(safe_name("Screen Shot 1.png", 1), "01-Screen-Shot-1.png");
        assert_eq!(safe_name("/x/y/a$(rm -rf).txt", 2), "02-a--rm--rf-.txt");
        assert_eq!(safe_name("..", 3), "03-file");
        assert_eq!(safe_name(".env", 4), "04-env");
        let long = format!("{}.jpeg", "a".repeat(100));
        let n = safe_name(&long, 5);
        assert!(n.ends_with(".jpeg") && n.len() <= 64, "{n}");
        assert_eq!(safe_name("ü.png", 6), "06--.png");
    }

    #[test]
    fn prompt_text_uses_paths_for_images_and_mentions_for_files() {
        assert_eq!(prompt_text(&[]), "");
        let t = prompt_text(&[st("/d/01-a.png", true), st("/d/02-b.txt", false)]);
        assert_eq!(t, " /d/01-a.png @/d/02-b.txt ");
        assert_eq!(
            prompt_token(Path::new("/My Data/a.png"), true),
            "/My\\ Data/a.png"
        );
        assert_eq!(
            prompt_token(Path::new("/a\x1b[1;b.png"), true),
            "/a[1;b.png"
        );
    }

    #[test]
    fn finds_markdown_and_bare_image_paths() {
        let t = "Saved `out/chart.png`. See ![plot](docs/p.svg \"t\") and ./a.JPG, \
                 not https://x.io/a.png or data:image/png;base64,xx or notes.txt.\n\
                 Wrote /tmp/shot.webp: done. ![x](<my file.gif>) out/chart.png";
        assert_eq!(
            image_refs(t),
            vec![
                "docs/p.svg",
                "my file.gif",
                "out/chart.png",
                "./a.JPG",
                "/tmp/shot.webp"
            ]
        );
        assert!(image_refs("no images here.").is_empty());
        assert!(image_refs("![broken](").is_empty());
    }

    #[test]
    fn resolves_against_the_session_folder() {
        let cwd = Path::new("/w/app");
        let home = Path::new("/home/u");
        assert_eq!(
            resolve("out/a.png", Some(cwd), None),
            Some("/w/app/out/a.png".into())
        );
        assert_eq!(
            resolve("../b/./c.png", Some(cwd), None),
            Some("/w/b/c.png".into())
        );
        assert_eq!(
            resolve("~/x.png", None, Some(home)),
            Some("/home/u/x.png".into())
        );
        assert_eq!(resolve("/abs.png", None, None), Some("/abs.png".into()));
        assert_eq!(resolve("rel.png", None, None), None);
    }

    #[test]
    fn fit_never_enlarges() {
        assert_eq!(fit(100, 50, 160), (100, 50));
        assert_eq!(fit(3200, 1600, 160), (160, 80));
        assert_eq!(fit(10, 4000, 160), (1, 160));
        assert_eq!(fit(0, 0, 160), (1, 1));
    }

    #[test]
    fn tray_limits_and_order() {
        let id = "s1".parse::<SessionId>().unwrap();
        let mut t = Tray::default();
        for i in 0..MAX_STAGED {
            assert!(t.stage(&id, st(&format!("/a/{i}.png"), true)));
        }
        assert!(!t.stage(&id, st("/a/x.png", true)), "over the cap");
        assert!(t.stage(&"s2".parse::<SessionId>().unwrap(), st("/a/0.png", true)));
        assert_eq!(t.unstage(&id, 0).unwrap().path, PathBuf::from("/a/0.png"));
        assert!(t.unstage(&id, 99).is_none());
        assert_eq!(t.take(&id).len(), MAX_STAGED - 1);
        assert!(t.staged_for(&id).is_empty());

        let sh = |p: &str| Shown {
            path: p.into(),
            name: p.into(),
            thumb: "/t".into(),
        };
        assert!(t.show(&id, vec![sh("/a"), sh("/b")]));
        assert!(t.show(&id, vec![sh("/c"), sh("/a")]));
        let order: Vec<_> = t.shown[&id].iter().map(|s| s.path.clone()).collect();
        assert_eq!(order, vec![PathBuf::from("/c"), "/a".into(), "/b".into()]);
        assert!(!t.show(&id, vec![sh("/c")]), "nothing new");
    }

    #[test]
    fn prune_files_age_cap_and_symlinks() {
        let d = tempfile::tempdir().unwrap();
        let t = d.path().join("thumbs");
        std::fs::create_dir(&t).unwrap();
        let mk = |n: &str, age_days: u64, len: usize| {
            let p = t.join(n);
            std::fs::write(&p, vec![0u8; len]).unwrap();
            let f = std::fs::File::options().write(true).open(&p).unwrap();
            let when =
                std::time::SystemTime::now() - std::time::Duration::from_secs(age_days * 86_400);
            f.set_modified(when).unwrap();
        };
        mk("old.png", 40, 10);
        mk("a.png", 3, 10);
        mk("b.png", 2, 10);
        mk("c.png", 1, 10);
        let outside = d.path().join("outside.txt");
        std::fs::write(&outside, "keep").unwrap();
        std::fs::create_dir(t.join("sub")).unwrap();
        #[cfg(unix)]
        std::os::unix::fs::symlink(&outside, t.join("link.png")).unwrap();
        let day = std::time::Duration::from_secs(30 * 86_400);
        assert_eq!(prune_files(&t, day, 1000), 1);
        assert!(!t.join("old.png").exists() && t.join("a.png").exists());
        // Cap 20 bytes: the oldest of the three 10-byte files goes.
        assert_eq!(prune_files(&t, day, 20), 1);
        assert!(!t.join("a.png").exists() && t.join("b.png").exists() && t.join("c.png").exists());
        assert!(t.join("sub").is_dir() && outside.exists());
        #[cfg(unix)]
        assert!(t.join("link.png").symlink_metadata().is_ok());
        assert_eq!(prune_files(&d.path().join("none"), day, 0), 0);
    }

    #[test]
    fn thumb_names_change_with_the_file() {
        let p = Path::new("/a.png");
        let a = thumb_name(p, 10, 1, THUMB_PX);
        assert_eq!(a, thumb_name(p, 10, 1, THUMB_PX));
        assert_ne!(a, thumb_name(p, 11, 1, THUMB_PX));
        assert_ne!(a, thumb_name(p, 10, 2, THUMB_PX));
        assert_ne!(a, thumb_name(p, 10, 1, VIEW_PX));
        assert!(a.ends_with(".png") && a.len() == 20);
    }

    #[test]
    fn urls_and_labels() {
        #[cfg(unix)]
        assert_eq!(
            file_url(Path::new("/a b/c#d.png")),
            "file:///a%20b/c%23d.png"
        );
        assert_eq!(short_name("screenshot-2026-12-05.png", 13), "screen…05.png");
        assert_eq!(short_name("a.png", 13), "a.png");
        assert_eq!(size_label(10), "10 B");
        assert_eq!(size_label(2048), "2 KB");
        assert_eq!(size_label(3 * 1024 * 1024 + 400_000), "3.4 MB");
        assert!(is_png(b"\x89PNG\r\n\x1a\nxxxx"));
        assert!(!is_png(b"GIF89a"));
        assert!(is_image(Path::new("a.SVG")));
        assert!(!is_image(Path::new("a.pdf")));
        let id = "ab/../c".parse::<SessionId>().unwrap();
        let d = session_dir(Path::new("/data"), &id);
        assert_eq!(d, PathBuf::from("/data/attachments/ab-..-c"));
        let d = session_dir(Path::new("/data"), &"..".parse::<SessionId>().unwrap());
        assert_eq!(d, PathBuf::from("/data/attachments/_"));
    }

    #[cfg(unix)]
    #[test]
    fn confine_keeps_output_paths_inside_the_work_dir() {
        let work = tempfile::tempdir().unwrap();
        let out = tempfile::tempdir().unwrap();
        std::fs::write(work.path().join("a.png"), b"x").unwrap();
        std::fs::write(work.path().join("v.svg"), b"x").unwrap();
        std::fs::write(out.path().join("secret.png"), b"x").unwrap();
        std::os::unix::fs::symlink(out.path(), work.path().join("link")).unwrap();
        let roots = [work.path().to_path_buf()];
        assert!(confine(&work.path().join("a.png"), &roots).is_some());
        assert!(confine(&work.path().join("v.svg"), &roots).is_none());
        assert!(confine(&work.path().join("link/secret.png"), &roots).is_none());
        assert!(confine(&out.path().join("secret.png"), &roots).is_none());
        let up = work
            .path()
            .join("../")
            .join(out.path().file_name().unwrap());
        assert!(confine(&up.join("secret.png"), &roots).is_none());
        assert!(confine(&work.path().join("missing.png"), &roots).is_none());
    }
}
