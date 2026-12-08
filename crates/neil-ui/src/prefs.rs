//! View preferences that survive a restart: theme, fleet order, auto-advance, and the rail
//! groups you opened. Nothing else is ever written to the file — three booleans as fixed
//! words and at most [`MAX_OPEN`] numbers (hashes of group keys, [`crate::rail::key_hash`]),
//! no session data, no text from anywhere. The file lives directly in the configured data dir (`ui-prefs.toml`); no
//! part of the path comes from user input.
//!
//! Zoom is *not* persisted: blitz zooms the document itself and has no API to set a level,
//! so a restored `UiState::zoom` would disagree with the renderer (see `zoom.rs`).
//!
//! The stage layout adds one key: `stage_advance` (stage-spec §2.2 `ui.advance`: `auto`,
//! `key`, `off`). It is written only when it is not `auto`, so a file of the classic
//! layout is byte for byte what it was, and a file without the key loads as before.
//! Classic's `auto_advance` is another preference and is not touched by it.
//!
//! Loading never fails: a missing, oversized, non-regular or malformed file means defaults.
use crate::{model::UiState, stage::Advance};
use std::{
    io::{Read, Write},
    path::{Path, PathBuf},
};

pub const FILE: &str = "ui-prefs.toml";
/// A valid file is ~60 bytes plus ~21 per open group; anything larger is not ours.
pub const MAX_BYTES: u64 = 1024;
/// Most remembered open groups (past that, the highest hashes are not saved).
pub const MAX_OPEN: usize = 32;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Prefs {
    pub light_theme: bool,
    /// Fleet order by name instead of by urgency.
    pub stable: bool,
    /// After an answer, go on to the next session that needs you.
    pub advance: bool,
    /// Open rail groups (hashed keys, ascending); `open_n` of them are used.
    pub open: [u64; MAX_OPEN],
    pub open_n: u8,
    /// The sidebar grouping the user chose (`None` = the config decides).
    pub group_by: Option<crate::rail::GroupBy>,
    /// `ui.advance` of the stage layout (`UiState::stage_vm.advance`).
    pub stage_advance: Advance,
}

impl Prefs {
    pub fn of(st: &UiState) -> Self {
        let mut open = [0u64; MAX_OPEN];
        let mut n = 0;
        for (slot, h) in open.iter_mut().zip(&st.rail_kept) {
            *slot = *h;
            n += 1;
        }
        Self {
            light_theme: st.light_theme,
            stable: st.stable,
            advance: st.advance,
            open,
            open_n: n,
            group_by: st.group_by_chosen.then_some(st.group_by),
            stage_advance: st.stage_vm.advance,
        }
    }

    pub fn apply(self, st: &mut UiState) {
        st.light_theme = self.light_theme;
        st.stable = self.stable;
        st.advance = self.advance;
        if st.stage_vm.advance != self.stage_advance {
            st.stage_vm.advance = self.stage_advance;
        }
        if let Some(g) = self.group_by {
            st.group_by = g;
            st.group_by_chosen = true;
        }
        st.rail_kept = self.open[..usize::from(self.open_n)]
            .iter()
            .copied()
            .collect();
    }

    /// The whole file: three fixed keys with enumerated values, and the open groups as a
    /// list of numbers when there are any.
    pub fn to_toml(self) -> String {
        let mut s = format!(
            "theme = \"{}\"\norder = \"{}\"\nauto_advance = {}\n",
            if self.light_theme { "light" } else { "dark" },
            if self.stable { "name" } else { "urgency" },
            self.advance
        );
        if let Some(g) = self.group_by {
            s.push_str(&format!("rail_group_by = \"{}\"\n", g.word()));
        }
        match self.stage_advance {
            Advance::Auto => {}
            Advance::Key => s.push_str("stage_advance = \"key\"\n"),
            Advance::Off => s.push_str("stage_advance = \"off\"\n"),
        }
        if self.open_n > 0 {
            let v: Vec<String> = self.open[..usize::from(self.open_n)]
                .iter()
                .map(u64::to_string)
                .collect();
            s.push_str(&format!("open_groups = [{}]\n", v.join(", ")));
        }
        s
    }

    /// Strict: every line must be one of the known keys with one of its known values
    /// (blank lines and `#` comments aside). Anything else: `None` (→ defaults).
    pub fn parse(s: &str) -> Option<Self> {
        if s.len() as u64 > MAX_BYTES {
            return None;
        }
        let mut p = Self::default();
        let mut seen = [false; 6];
        for line in s.lines() {
            let line = line.trim();
            if line.is_empty() || line.starts_with('#') {
                continue;
            }
            let (k, v) = line.split_once('=')?;
            let (k, v) = (k.trim(), v.trim());
            let i = match (k, v) {
                ("theme", "\"light\"") => {
                    p.light_theme = true;
                    0
                }
                ("theme", "\"dark\"") => {
                    p.light_theme = false;
                    0
                }
                ("order", "\"name\"") => {
                    p.stable = true;
                    1
                }
                ("order", "\"urgency\"") => {
                    p.stable = false;
                    1
                }
                ("auto_advance", "true") => {
                    p.advance = true;
                    2
                }
                ("auto_advance", "false") => {
                    p.advance = false;
                    2
                }
                ("open_groups", v) => {
                    let inner = v.strip_prefix('[')?.strip_suffix(']')?.trim();
                    if !inner.is_empty() {
                        for (i, n) in inner.split(',').enumerate() {
                            let n = n.trim();
                            if i >= MAX_OPEN
                                || n.is_empty()
                                || !n.bytes().all(|b| b.is_ascii_digit())
                            {
                                return None;
                            }
                            p.open[i] = n.parse().ok()?;
                            p.open_n = (i + 1) as u8;
                        }
                    }
                    3
                }
                ("rail_group_by", "\"repo\"") => {
                    p.group_by = Some(crate::rail::GroupBy::Repo);
                    4
                }
                ("rail_group_by", "\"status\"") => {
                    p.group_by = Some(crate::rail::GroupBy::Status);
                    4
                }
                ("stage_advance", "\"auto\"") => {
                    p.stage_advance = Advance::Auto;
                    5
                }
                ("stage_advance", "\"key\"") => {
                    p.stage_advance = Advance::Key;
                    5
                }
                ("stage_advance", "\"off\"") => {
                    p.stage_advance = Advance::Off;
                    5
                }
                _ => return None,
            };
            if std::mem::replace(&mut seen[i], true) {
                return None;
            }
        }
        Some(p)
    }
}

pub fn path(dir: &Path) -> PathBuf {
    dir.join(FILE)
}

/// The temp file of this process (unique per process, same dir as the file).
pub fn tmp_path(dir: &Path) -> PathBuf {
    dir.join(format!("{FILE}.{}.tmp", std::process::id()))
}

/// Preferences from `dir`, or the defaults for anything unexpected. Never panics, reads at
/// most [`MAX_BYTES`] + 1 bytes of a regular file.
pub fn load(dir: &Path) -> Prefs {
    let read = || -> Option<String> {
        let p = path(dir);
        let meta = std::fs::symlink_metadata(&p).ok()?;
        if !meta.is_file() || meta.len() > MAX_BYTES {
            return None;
        }
        let mut buf = String::new();
        std::fs::File::open(&p)
            .ok()?
            .take(MAX_BYTES + 1)
            .read_to_string(&mut buf)
            .ok()?;
        Some(buf)
    };
    read().and_then(|s| Prefs::parse(&s)).unwrap_or_default()
}

/// Write the file atomically (temp file in the same dir, then rename). The dir is not
/// created here: a missing data dir means nothing is saved.
///
/// The temp file is never opened through a link: a leftover of that name is removed first
/// (the link itself, not its target) and the file is then created with `create_new`
/// (`O_CREAT | O_EXCL`, which refuses an existing name, symlinks included), mode 0600.
pub fn save(dir: &Path, p: Prefs) -> std::io::Result<()> {
    let tmp = tmp_path(dir);
    let _ = std::fs::remove_file(&tmp);
    let res = (|| {
        let mut opts = std::fs::OpenOptions::new();
        opts.write(true).create_new(true);
        #[cfg(unix)]
        {
            use std::os::unix::fs::OpenOptionsExt;
            opts.mode(0o600);
        }
        let mut f = opts.open(&tmp)?;
        f.write_all(p.to_toml().as_bytes())?;
        f.sync_all()?;
        std::fs::rename(&tmp, path(dir))
    })();
    if res.is_err() {
        let _ = std::fs::remove_file(&tmp);
    }
    res
}

/// Bookkeeping for the shell's tick: whether `now` differs from what was last handed to a
/// save. `last` moves on, so each change is written once (the write itself runs off the UI
/// thread).
pub fn changed(last: &mut Prefs, now: Prefs) -> bool {
    if *last == now {
        return false;
    }
    *last = now;
    true
}

/// Save only when something changed since `last` (the shell calls this every tick).
/// Returns whether a write was attempted; `last` moves on either way, so a failing disk is
/// not retried 25 times a second.
pub fn save_if_changed(dir: &Path, last: &mut Prefs, now: Prefs) -> Option<std::io::Result<()>> {
    changed(last, now).then(|| save(dir, now))
}

#[cfg(test)]
mod tests {
    use super::*;

    /// `ui.advance`: a file without the key loads as before, the default writes no line,
    /// and classic's `auto_advance` is a separate preference.
    #[test]
    fn stage_advance_is_a_key_of_its_own() {
        let old = "theme = \"light\"\norder = \"name\"\nauto_advance = true\n";
        let p = Prefs::parse(old).unwrap();
        assert_eq!(p.stage_advance, Advance::Auto);
        assert_eq!(p.to_toml(), old, "the default adds no line");
        for (mode, word) in [(Advance::Key, "key"), (Advance::Off, "off")] {
            let q = Prefs {
                stage_advance: mode,
                ..p
            };
            let text = q.to_toml();
            assert_eq!(text, format!("{old}stage_advance = \"{word}\"\n"));
            assert_eq!(Prefs::parse(&text), Some(q));
            assert!(q.advance, "classic's auto-advance is not changed");
            let mut st = UiState::default();
            q.apply(&mut st);
            assert_eq!((st.stage_vm.advance, st.advance), (mode, true));
            assert_eq!(Prefs::of(&st), q);
        }
        assert_eq!(
            Prefs::parse("stage_advance = \"auto\"\n"),
            Some(Prefs::default())
        );
        for bad in [
            "stage_advance = \"now\"\n",
            "stage_advance = true\n",
            "stage_advance = \"key\"\nstage_advance = \"off\"\n",
        ] {
            assert_eq!(Prefs::parse(bad), None, "{bad:?}");
        }
    }
}
