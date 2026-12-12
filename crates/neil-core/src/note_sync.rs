//! Note sync (opt-in, `notes.sync_dir`): each note is mirrored as one markdown file.
//!
//! The file is front matter (`id`, `title`, `updated`) and then the note text as it is, so a
//! checklist stays `- [ ] item`. [`sync`] compares three things per note: the text in the
//! database, the text in the file, and the text both had at the last sync (a hash in
//! [`State`], kept in Neil's data folder, never in the synced folder). One side changed: it
//! wins. Both changed: the newer `updated` wins and the other text is saved as a conflict
//! copy file next to it, so nothing is lost.
//!
//! This module only reads and writes files. It is called from a background poll, never from
//! the UI loop. It never deletes a file, never follows a symlink, never touches a file whose
//! name starts with `.` and writes only inside the one folder the user named.

use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, BTreeSet};
use std::io::Write as _;
use std::path::{Path, PathBuf};
use time::OffsetDateTime;
use time::format_description::well_known::Rfc3339;

/// Largest file read (a note is at most 4 KiB; front matter and slack on top).
const MAX_FILE: u64 = 16 * 1024;

/// What was synced last for one note.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Entry {
    /// Hash of the text (see [`hash`]) both sides had.
    pub hash: String,
    /// Unix seconds of that text.
    pub updated: i64,
}

/// The sync memory: one [`Entry`] per note key. Lives in the data folder.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct State {
    #[serde(default)]
    pub notes: BTreeMap<String, Entry>,
}

impl State {
    /// The state at `path`; a missing or damaged file is an empty state (the next sync then
    /// treats every difference as a conflict, which keeps both texts).
    pub fn load(path: &Path) -> State {
        std::fs::read_to_string(path)
            .ok()
            .and_then(|s| serde_json::from_str(&s).ok())
            .unwrap_or_default()
    }

    pub fn save(&self, path: &Path) -> std::io::Result<()> {
        let s = serde_json::to_string(self).map_err(std::io::Error::other)?;
        write_atomic(path, s.as_bytes())
    }
}

/// A note as the database holds it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Local {
    pub key: String,
    pub title: String,
    pub text: String,
}

/// A text to store in the database.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Import {
    pub key: String,
    pub text: String,
}

#[derive(Debug, Default, PartialEq, Eq)]
pub struct Report {
    /// Texts to store (a known key replaces its text; an unknown key adds a note).
    pub to_db: Vec<Import>,
    /// Files written.
    pub wrote: usize,
    /// Conflict copies written.
    pub conflicts: usize,
    /// Files not imported, with the reason (too long, looks like a secret, empty).
    pub refused: Vec<(String, String)>,
}

/// FNV-1a over the text without trailing newlines, in hex. Not a secret, only a change check.
pub fn hash(text: &str) -> String {
    let mut h: u64 = 0xcbf2_9ce4_8422_2325;
    for b in text.trim_end_matches('\n').bytes() {
        h ^= u64::from(b);
        h = h.wrapping_mul(0x0100_0000_01b3);
    }
    format!("{h:016x}")
}

fn iso(t: i64) -> String {
    OffsetDateTime::from_unix_timestamp(t)
        .ok()
        .and_then(|d| d.format(&Rfc3339).ok())
        .unwrap_or_else(|| "1970-01-01T00:00:00Z".into())
}

/// The file text of a note.
pub fn render(key: &str, title: &str, updated: i64, text: &str) -> String {
    let title = serde_json::to_string(title).unwrap_or_else(|_| "\"\"".into());
    format!(
        "---\nid: {key}\ntitle: {title}\nupdated: {}\n---\n{}\n",
        iso(updated),
        text.trim_end_matches('\n')
    )
}

/// A note file, read.
#[derive(Debug, PartialEq, Eq)]
pub struct Parsed {
    pub id: Option<String>,
    pub updated: Option<i64>,
    /// Set on conflict copies: they are never imported.
    pub conflict_of: Option<String>,
    pub text: String,
}

/// Reads front matter (a `---` block of `key: value` lines at the top) and the text after it.
/// A file without front matter is all text.
pub fn parse(s: &str) -> Parsed {
    let s = s.strip_prefix('\u{feff}').unwrap_or(s);
    let mut out = Parsed {
        id: None,
        updated: None,
        conflict_of: None,
        text: String::new(),
    };
    let norm = s.replace("\r\n", "\n");
    let body = match norm.strip_prefix("---\n") {
        Some(rest) => match rest.split_once("\n---\n").or_else(|| {
            rest.strip_suffix("\n---")
                .map(|h| (h, ""))
                .or_else(|| rest.strip_prefix("---\n").map(|b| ("", b)))
        }) {
            Some((head, body)) => {
                for l in head.lines() {
                    let Some((k, v)) = l.split_once(':') else {
                        continue;
                    };
                    let v = v.trim();
                    let v = serde_json::from_str::<String>(v).unwrap_or_else(|_| v.to_string());
                    match k.trim() {
                        "id" if !v.is_empty() => out.id = Some(v),
                        "conflict_of" if !v.is_empty() => out.conflict_of = Some(v),
                        "updated" => {
                            out.updated = OffsetDateTime::parse(&v, &Rfc3339)
                                .ok()
                                .map(OffsetDateTime::unix_timestamp);
                        }
                        _ => {}
                    }
                }
                body.to_string()
            }
            None => norm.clone(),
        },
        None => norm.clone(),
    };
    out.text = body.trim_end_matches('\n').to_string();
    out
}

/// Writes `bytes` to `path` through a hidden temporary file and a rename, so a reader (an
/// editor, a sync tool) never sees half a file.
fn write_atomic(path: &Path, bytes: &[u8]) -> std::io::Result<()> {
    let name = path
        .file_name()
        .map(|n| n.to_string_lossy().into_owned())
        .unwrap_or_default();
    let tmp = path.with_file_name(format!(".{name}.neil-tmp"));
    {
        let mut f = std::fs::File::create(&tmp)?;
        f.write_all(bytes)?;
        f.sync_all()?;
    }
    std::fs::rename(&tmp, path).inspect_err(|_| {
        let _ = std::fs::remove_file(&tmp);
    })
}

/// A file of the folder.
struct Found {
    path: PathBuf,
    parsed: Parsed,
    /// Front matter `updated` or the file's modification time, whichever is later.
    updated: i64,
}

/// Regular `*.md` files of `dir` (no symlinks, no dot files, no conflict copies, not too big).
fn scan(dir: &Path) -> std::io::Result<Vec<Found>> {
    let mut names: Vec<PathBuf> = std::fs::read_dir(dir)?
        .filter_map(Result::ok)
        .map(|e| e.path())
        .collect();
    names.sort();
    let mut v = vec![];
    for p in names {
        let name = p.file_name().map(|n| n.to_string_lossy().into_owned());
        let Some(name) = name else { continue };
        if name.starts_with('.') || !name.ends_with(".md") || name.contains(".conflict-") {
            continue;
        }
        let Ok(meta) = std::fs::symlink_metadata(&p) else {
            continue;
        };
        if !meta.is_file() || meta.len() > MAX_FILE {
            continue;
        }
        let Ok(s) = std::fs::read_to_string(&p) else {
            continue;
        };
        let parsed = parse(&s);
        if parsed.conflict_of.is_some() {
            continue;
        }
        let mtime = meta
            .modified()
            .ok()
            .and_then(|m| m.duration_since(std::time::UNIX_EPOCH).ok())
            .map_or(0, |d| i64::try_from(d.as_secs()).unwrap_or(0));
        let updated = parsed.updated.unwrap_or(0).max(mtime);
        v.push(Found {
            path: p,
            parsed,
            updated,
        });
    }
    Ok(v)
}

/// Why `text` may not become a note, if it may not.
fn refuse(text: &str) -> Option<String> {
    if text.trim().is_empty() {
        return Some("empty".into());
    }
    let v = serde_json::json!({ "text": text });
    if v.to_string().len() > crate::plan::MAX_ITEM_SPEC {
        return Some(format!(
            "too long: a note holds at most {} KiB",
            crate::plan::MAX_ITEM_SPEC / 1024
        ));
    }
    crate::plan::check_item_spec(&v).err()
}

/// A conflict copy of `text` next to `base` (`<key>.conflict-<time>[-n].md`).
fn write_conflict(dir: &Path, key: &str, updated: i64, text: &str) -> std::io::Result<()> {
    let body = format!(
        "---\nconflict_of: {key}\nupdated: {}\n---\n{}\n",
        iso(updated),
        text.trim_end_matches('\n')
    );
    for n in 0..1000 {
        let suffix = if n == 0 {
            String::new()
        } else {
            format!("-{n}")
        };
        let p = dir.join(format!("{key}.conflict-{updated}{suffix}.md"));
        if !p.exists() {
            return write_atomic(&p, body.as_bytes());
        }
    }
    Err(std::io::Error::other("too many conflict copies"))
}

/// One pass. `locals` are the notes of the database; `now` is unix seconds.
///
/// Creates `dir` when it is missing. The caller applies [`Report::to_db`] and saves `state`.
pub fn sync(dir: &Path, locals: &[Local], state: &mut State, now: i64) -> std::io::Result<Report> {
    std::fs::create_dir_all(dir)?;
    let mut rep = Report::default();
    let files = scan(dir)?;
    let known: BTreeSet<&str> = locals.iter().map(|l| l.key.as_str()).collect();
    // One file per id: a copied file with the same id is left alone.
    let mut by_id: BTreeMap<String, usize> = BTreeMap::new();
    for (i, f) in files.iter().enumerate() {
        if let Some(id) = &f.parsed.id {
            by_id.entry(id.clone()).or_insert(i);
        }
    }
    for l in locals {
        let lh = hash(&l.text);
        let path = match by_id.get(&l.key) {
            Some(i) => files[*i].path.clone(),
            None => dir.join(format!("{}.md", safe_name(&l.key))),
        };
        let st = state.notes.get(&l.key).cloned();
        let Some(&i) = by_id.get(&l.key) else {
            // No file. Never synced, or the database text moved on: write it. Otherwise the
            // user removed the file: leave it removed.
            if st.as_ref().is_none_or(|s| s.hash != lh) {
                write_atomic(&path, render(&l.key, &l.title, now, &l.text).as_bytes())?;
                state.notes.insert(
                    l.key.clone(),
                    Entry {
                        hash: lh,
                        updated: now,
                    },
                );
                rep.wrote += 1;
            }
            continue;
        };
        let f = &files[i];
        let fh = hash(&f.parsed.text);
        if fh == lh {
            let e = state.notes.entry(l.key.clone()).or_default();
            if e.hash != lh {
                *e = Entry {
                    hash: lh,
                    updated: f.updated,
                };
            }
            continue;
        }
        let local_changed = st.as_ref().is_none_or(|s| s.hash != lh);
        let file_changed = st.as_ref().is_none_or(|s| s.hash != fh);
        let take_file = if local_changed && file_changed {
            // Both moved: the newer one wins, the other is kept as a conflict copy first.
            let file_wins = f.updated > now;
            let (loser, at) = if file_wins {
                (&l.text, now)
            } else {
                (&f.parsed.text, f.updated)
            };
            write_conflict(dir, &l.key, at, loser)?;
            rep.conflicts += 1;
            file_wins
        } else {
            file_changed
        };
        if take_file {
            if let Some(why) = refuse(&f.parsed.text) {
                rep.refused.push((file_label(&f.path), why));
                continue;
            }
            rep.to_db.push(Import {
                key: l.key.clone(),
                text: f.parsed.text.clone(),
            });
            state.notes.insert(
                l.key.clone(),
                Entry {
                    hash: fh,
                    updated: f.updated,
                },
            );
        } else {
            write_atomic(&path, render(&l.key, &l.title, now, &l.text).as_bytes())?;
            state.notes.insert(
                l.key.clone(),
                Entry {
                    hash: lh,
                    updated: now,
                },
            );
            rep.wrote += 1;
        }
    }
    // Files of notes the database does not have.
    let mut taken: BTreeSet<String> = known.iter().map(|k| (*k).to_string()).collect();
    for (i, f) in files.iter().enumerate() {
        match &f.parsed.id {
            Some(id) if by_id.get(id) != Some(&i) => {}
            Some(id) if known.contains(id.as_str()) => {}
            // Archived or removed here earlier: do not bring it back.
            Some(id) if state.notes.contains_key(id) => {}
            Some(id) => {
                if let Some(why) = refuse(&f.parsed.text) {
                    rep.refused.push((file_label(&f.path), why));
                    continue;
                }
                rep.to_db.push(Import {
                    key: id.clone(),
                    text: f.parsed.text.clone(),
                });
                state.notes.insert(
                    id.clone(),
                    Entry {
                        hash: hash(&f.parsed.text),
                        updated: f.updated,
                    },
                );
            }
            None => {
                if let Some(why) = refuse(&f.parsed.text) {
                    rep.refused.push((file_label(&f.path), why));
                    continue;
                }
                let key = fresh_key(now, &taken);
                // The id goes into the file first: if that fails the note is not added, so
                // the next pass cannot add it twice.
                let title = first_line(&f.parsed.text);
                if write_atomic(
                    &f.path,
                    render(&key, &title, now, &f.parsed.text).as_bytes(),
                )
                .is_err()
                {
                    continue;
                }
                taken.insert(key.clone());
                state.notes.insert(
                    key.clone(),
                    Entry {
                        hash: hash(&f.parsed.text),
                        updated: now,
                    },
                );
                rep.to_db.push(Import {
                    key,
                    text: f.parsed.text.clone(),
                });
                rep.wrote += 1;
            }
        }
    }
    Ok(rep)
}

fn first_line(t: &str) -> String {
    let l = t.lines().map(str::trim).find(|l| !l.is_empty());
    l.unwrap_or("Note").chars().take(80).collect()
}

fn file_label(p: &Path) -> String {
    p.file_name()
        .map(|n| n.to_string_lossy().into_owned())
        .unwrap_or_default()
}

/// A file name from a key: letters, digits, `-` and `_` only.
fn safe_name(key: &str) -> String {
    key.chars()
        .map(|c| {
            if c.is_ascii_alphanumeric() || c == '-' || c == '_' {
                c
            } else {
                '_'
            }
        })
        .collect()
}

fn fresh_key(now: i64, taken: &BTreeSet<String>) -> String {
    (0u32..)
        .map(|n| format!("note-file-{now:x}-{n}"))
        .find(|k| !taken.contains(k))
        .unwrap_or_default()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn local(key: &str, text: &str) -> Local {
        Local {
            key: key.into(),
            title: first_line(text),
            text: text.into(),
        }
    }

    fn file(dir: &Path, key: &str) -> PathBuf {
        dir.join(format!("{key}.md"))
    }

    #[test]
    fn render_parse_round_trip() {
        let t = "Release checklist\n- [ ] tag widgets\n- [x] notes\n";
        let s = render("note-1", "Release \"checklist\"", 1_800_000_000, t);
        assert!(
            s.starts_with("---\nid: note-1\ntitle: \"Release \\\"checklist\\\"\"\nupdated: 20")
        );
        let p = parse(&s);
        assert_eq!(p.id.as_deref(), Some("note-1"));
        assert_eq!(p.updated, Some(1_800_000_000));
        assert_eq!(p.text, t.trim_end());
        assert!(p.text.contains("- [ ] tag widgets"));
        // No front matter: all text. CRLF is read as LF.
        assert_eq!(parse("a\r\nb\r\n").text, "a\nb");
        assert_eq!(parse("a\r\nb\r\n").id, None);
    }

    #[test]
    fn export_then_nothing_to_do() {
        let d = tempfile::tempdir().unwrap();
        let mut st = State::default();
        let l = [local("note-1", "Plan\n- [ ] one")];
        let r = sync(d.path(), &l, &mut st, 100).unwrap();
        assert_eq!(r.wrote, 1);
        assert!(r.to_db.is_empty());
        let s = std::fs::read_to_string(file(d.path(), "note-1")).unwrap();
        assert!(s.contains("id: note-1") && s.contains("- [ ] one"));
        // A second pass changes nothing.
        let r = sync(d.path(), &l, &mut st, 101).unwrap();
        assert_eq!(r, Report::default());
    }

    #[test]
    fn an_edit_of_the_database_reaches_the_file() {
        let d = tempfile::tempdir().unwrap();
        let mut st = State::default();
        sync(d.path(), &[local("n", "a")], &mut st, 100).unwrap();
        let r = sync(d.path(), &[local("n", "a\n- [x] done")], &mut st, 200).unwrap();
        assert_eq!(r.wrote, 1);
        assert!(r.to_db.is_empty());
        let s = std::fs::read_to_string(file(d.path(), "n")).unwrap();
        assert!(s.contains("- [x] done"));
    }

    #[test]
    fn an_external_edit_is_picked_up() {
        let d = tempfile::tempdir().unwrap();
        let mut st = State::default();
        sync(d.path(), &[local("n", "a")], &mut st, 100).unwrap();
        let p = file(d.path(), "n");
        let s = std::fs::read_to_string(&p)
            .unwrap()
            .replace("\na\n", "\nb\n- [ ] x\n");
        std::fs::write(&p, s).unwrap();
        let r = sync(d.path(), &[local("n", "a")], &mut st, 200).unwrap();
        assert_eq!(
            r.to_db,
            vec![Import {
                key: "n".into(),
                text: "b\n- [ ] x".into()
            }]
        );
        assert_eq!(r.conflicts, 0);
        // Once the database has it, the next pass is quiet.
        let r = sync(d.path(), &[local("n", "b\n- [ ] x")], &mut st, 201).unwrap();
        assert_eq!(r, Report::default());
    }

    #[test]
    fn both_changed_keeps_both_texts() {
        let d = tempfile::tempdir().unwrap();
        let mut st = State::default();
        sync(d.path(), &[local("n", "a")], &mut st, 100).unwrap();
        let p = file(d.path(), "n");
        let s = std::fs::read_to_string(&p)
            .unwrap()
            .replace("\na\n", "\nfrom file\n");
        std::fs::write(&p, s).unwrap();
        // The file's time (now) is far later than `now = 200`: the file wins.
        let r = sync(d.path(), &[local("n", "from app")], &mut st, 200).unwrap();
        assert_eq!(r.conflicts, 1);
        assert_eq!(r.to_db.len(), 1);
        assert_eq!(r.to_db[0].text, "from file");
        let copy = std::fs::read_to_string(d.path().join("n.conflict-200.md")).unwrap();
        assert!(copy.contains("conflict_of: n") && copy.contains("from app"));
        // The copy is never imported, and a second pass is quiet.
        let r = sync(d.path(), &[local("n", "from file")], &mut st, 201).unwrap();
        assert_eq!(r, Report::default());
    }

    #[test]
    fn the_app_wins_when_it_is_newer() {
        let d = tempfile::tempdir().unwrap();
        let mut st = State::default();
        sync(d.path(), &[local("n", "a")], &mut st, 100).unwrap();
        let p = file(d.path(), "n");
        let s = std::fs::read_to_string(&p)
            .unwrap()
            .replace("\na\n", "\nfrom file\n");
        std::fs::write(&p, s).unwrap();
        let far = i64::MAX / 4;
        let r = sync(d.path(), &[local("n", "from app")], &mut st, far).unwrap();
        assert_eq!(r.conflicts, 1);
        assert!(r.to_db.is_empty());
        assert!(std::fs::read_to_string(&p).unwrap().contains("from app"));
        let copy = std::fs::read_dir(d.path())
            .unwrap()
            .filter_map(Result::ok)
            .map(|e| e.path())
            .find(|p| p.to_string_lossy().contains(".conflict-"))
            .unwrap();
        assert!(std::fs::read_to_string(copy).unwrap().contains("from file"));
    }

    #[test]
    fn a_new_file_becomes_a_note_once() {
        let d = tempfile::tempdir().unwrap();
        std::fs::write(d.path().join("todo.md"), "Groceries\n- [ ] milk\n").unwrap();
        let mut st = State::default();
        let r = sync(d.path(), &[], &mut st, 100).unwrap();
        assert_eq!(r.to_db.len(), 1);
        let key = r.to_db[0].key.clone();
        assert!(key.starts_with("note-file-"));
        // The id was written into the file.
        let s = std::fs::read_to_string(d.path().join("todo.md")).unwrap();
        assert!(s.contains(&format!("id: {key}")) && s.contains("- [ ] milk"));
        // The database now has it: nothing more to do, and no second copy.
        let r = sync(
            d.path(),
            &[local(&key, "Groceries\n- [ ] milk")],
            &mut st,
            101,
        )
        .unwrap();
        assert_eq!(r, Report::default());
    }

    #[test]
    fn a_file_of_another_machine_is_imported_but_a_removed_note_is_not_revived() {
        let d = tempfile::tempdir().unwrap();
        std::fs::write(
            d.path().join("x.md"),
            render("note-9", "T", 50, "T\n- [ ] a"),
        )
        .unwrap();
        let mut st = State::default();
        let r = sync(d.path(), &[], &mut st, 100).unwrap();
        assert_eq!(r.to_db[0].key, "note-9");
        // The user archives the note here: the file stays, the note stays gone.
        let r = sync(d.path(), &[], &mut st, 200).unwrap();
        assert!(r.to_db.is_empty());
        assert!(d.path().join("x.md").exists());
    }

    #[test]
    fn a_removed_file_stays_removed_until_the_note_changes() {
        let d = tempfile::tempdir().unwrap();
        let mut st = State::default();
        sync(d.path(), &[local("n", "a")], &mut st, 100).unwrap();
        std::fs::remove_file(file(d.path(), "n")).unwrap();
        let r = sync(d.path(), &[local("n", "a")], &mut st, 200).unwrap();
        assert_eq!(r, Report::default());
        assert!(!file(d.path(), "n").exists());
        let r = sync(d.path(), &[local("n", "b")], &mut st, 300).unwrap();
        assert_eq!(r.wrote, 1);
    }

    #[test]
    fn refuses_secrets_big_files_and_empty_text_and_skips_odd_files() {
        let d = tempfile::tempdir().unwrap();
        std::fs::write(
            d.path().join("s.md"),
            "token: ghp_abcdefghijklmnopqrstuvwxyz0123456789\n",
        )
        .unwrap();
        std::fs::write(d.path().join("e.md"), "\n\n").unwrap();
        std::fs::write(d.path().join(".hidden.md"), "secret note\n").unwrap();
        std::fs::write(d.path().join("readme.txt"), "not markdown\n").unwrap();
        std::fs::write(d.path().join("big.md"), "x".repeat(20_000)).unwrap();
        let mut st = State::default();
        let r = sync(d.path(), &[], &mut st, 100).unwrap();
        assert!(r.to_db.is_empty());
        assert_eq!(r.refused.len(), 2, "{:?}", r.refused);
        // The refused files are untouched.
        assert!(
            std::fs::read_to_string(d.path().join("s.md"))
                .unwrap()
                .starts_with("token:")
        );
    }

    #[cfg(unix)]
    #[test]
    fn symlinks_are_not_followed() {
        let d = tempfile::tempdir().unwrap();
        let other = tempfile::tempdir().unwrap();
        std::fs::write(other.path().join("o.md"), "outside\n").unwrap();
        std::os::unix::fs::symlink(other.path().join("o.md"), d.path().join("link.md")).unwrap();
        let mut st = State::default();
        let r = sync(d.path(), &[], &mut st, 100).unwrap();
        assert!(r.to_db.is_empty());
    }

    #[test]
    fn state_round_trips_and_a_damaged_file_is_empty() {
        let d = tempfile::tempdir().unwrap();
        let p = d.path().join("s.json");
        let mut st = State::default();
        st.notes.insert(
            "n".into(),
            Entry {
                hash: "ab".into(),
                updated: 5,
            },
        );
        st.save(&p).unwrap();
        assert_eq!(State::load(&p), st);
        std::fs::write(&p, "{ nope").unwrap();
        assert_eq!(State::load(&p), State::default());
        assert_eq!(State::load(&d.path().join("missing")), State::default());
    }
}
