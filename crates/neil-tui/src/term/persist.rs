//! What a terminal activity's own shell keeps across restarts (docs/design/tui/05-lanes.md
//! L7c): the shell's command history, the last lines of its scrollback and its last working
//! folder, under `<data_dir>/terminals/<activity id>/` (dir 0700, files 0600 on unix).
//!
//! - `history`: the shell's own history file (`HISTFILE` for bash and zsh; fish keeps it
//!   in its own data dir under the session name `neil_<id>`). Neil never reads it.
//! - `scrollback`: plain text, the last [`LINES`] lines, written when the shell ends and when
//!   Neil quits; shown above the next shell with a dim "restored from" line.
//! - `cwd`: the folder the shell last reported (OSC 7), else the one it started in.
//!
//! Blocking std fs: call it from a job thread or `spawn_blocking`, never the loop.

use std::{
    fs,
    io::{self, Write},
    path::{Path, PathBuf},
    time::SystemTime,
};

/// Scrollback lines kept per terminal activity.
pub const LINES: usize = 5000;
const DIR: &str = "terminals";
/// Longest OSC 7 payload kept; a longer one is dropped.
const MAX_OSC: usize = 4096;

/// The folder of activity `id`'s terminal under `data_dir`.
pub fn dir(data_dir: &Path, id: i64) -> PathBuf {
    data_dir.join(DIR).join(id.to_string())
}

/// The activity id of a terminal activity's own shell session (`term:<id>`).
pub fn activity_of(session: &str) -> Option<i64> {
    session.strip_prefix("term:")?.parse().ok()
}

/// Creates `<data_dir>/terminals/<id>/` (both 0700).
pub fn ensure(dir: &Path) -> io::Result<()> {
    fs::create_dir_all(dir)?;
    private_dir(dir)?;
    if let Some(p) = dir.parent() {
        private_dir(p)?;
    }
    Ok(())
}

#[cfg(unix)]
fn private_dir(d: &Path) -> io::Result<()> {
    use std::os::unix::fs::PermissionsExt;
    fs::set_permissions(d, fs::Permissions::from_mode(0o700))
}
#[cfg(not(unix))]
fn private_dir(_: &Path) -> io::Result<()> {
    Ok(())
}

/// Writes `name` in `dir` whole (a temp file renamed over it), 0600.
fn write_private(dir: &Path, name: &str, body: &[u8]) -> io::Result<()> {
    let tmp = dir.join(format!(".{name}.tmp"));
    let mut o = fs::OpenOptions::new();
    o.write(true).create(true).truncate(true);
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt;
        o.mode(0o600);
    }
    let mut f = o.open(&tmp)?;
    f.write_all(body)?;
    f.sync_all()?;
    drop(f);
    fs::rename(&tmp, dir.join(name))
}

/// The environment that points the shell's own history at `dir/history` (bash, zsh) or at a
/// fish session of its own. Other shells: nothing (they keep their usual history).
/// bash also appends each command at once (`history -a`) and reports its folder (OSC 7).
pub fn shell_env(program: &str, dir: &Path, id: i64) -> Vec<(String, String)> {
    let name = Path::new(program)
        .file_name()
        .and_then(|n| n.to_str())
        .unwrap_or("");
    let hist = dir.join("history").to_string_lossy().into_owned();
    let kv = |k: &str, v: &str| (k.to_string(), v.to_string());
    match name {
        "bash" => vec![
            kv("HISTFILE", &hist),
            kv("HISTSIZE", "10000"),
            kv("HISTFILESIZE", "10000"),
            kv(
                "PROMPT_COMMAND",
                r#"history -a; printf '\033]7;file://%s%s\007' "${HOSTNAME-}" "$PWD""#,
            ),
        ],
        "zsh" => vec![
            kv("HISTFILE", &hist),
            kv("HISTSIZE", "10000"),
            kv("SAVEHIST", "10000"),
        ],
        "fish" => vec![kv("fish_history", &format!("neil_{id}"))],
        _ => vec![],
    }
}

/// The names [`shell_env`] may set; an inherited value is replaced, never doubled.
pub const ENV_NAMES: &[&str] = &[
    "HISTFILE",
    "HISTSIZE",
    "HISTFILESIZE",
    "SAVEHIST",
    "PROMPT_COMMAND",
    "fish_history",
];

/// What the last shell of an activity left.
#[derive(Debug, Default, PartialEq, Eq)]
pub struct Saved {
    /// The scrollback text and when it was written.
    pub scrollback: Option<(String, SystemTime)>,
    /// The last working folder, when it still exists.
    pub cwd: Option<PathBuf>,
}

/// Reads what [`save`] wrote (missing or unreadable parts are `None`).
pub fn load(dir: &Path) -> Saved {
    let sb = dir.join("scrollback");
    let scrollback = fs::read(&sb).ok().and_then(|b| {
        let t = String::from_utf8_lossy(&b).into_owned();
        let when = fs::metadata(&sb).and_then(|m| m.modified()).ok()?;
        (!t.trim().is_empty()).then_some((t, when))
    });
    let cwd = fs::read_to_string(dir.join("cwd"))
        .ok()
        .map(|s| PathBuf::from(s.trim_end_matches('\n')))
        .filter(|p| p.is_absolute() && p.is_dir());
    Saved { scrollback, cwd }
}

/// Keeps the last [`LINES`] of `lines` (trailing blank lines dropped) and the folder `cwd`.
pub fn save(dir: &Path, lines: &[String], cwd: Option<&Path>) -> io::Result<()> {
    ensure(dir)?;
    let end = lines
        .iter()
        .rposition(|l| !l.trim().is_empty())
        .map_or(0, |i| i + 1);
    let lines = &lines[end.saturating_sub(LINES)..end];
    if !lines.is_empty() {
        let mut body = lines
            .iter()
            .map(|l| l.trim_end())
            .collect::<Vec<_>>()
            .join("\n");
        body.push('\n');
        write_private(dir, "scrollback", body.as_bytes())?;
    }
    if let Some(c) = cwd.and_then(Path::to_str) {
        write_private(dir, "cwd", format!("{c}\n").as_bytes())?;
    }
    Ok(())
}

/// The bytes that show `text` (saved scrollback) above a new shell, then a dim separator.
/// Control bytes in `text` are dropped: it is shown, never interpreted.
pub fn banner(text: &str, when: SystemTime) -> Vec<u8> {
    let mut out = String::with_capacity(text.len() + 64);
    for l in text.lines() {
        out.extend(l.chars().filter(|c| !c.is_control()));
        out.push_str("\r\n");
    }
    out.push_str(&format!(
        "\x1b[2m— restored from {} —\x1b[0m\r\n",
        utc(when)
    ));
    out.into_bytes()
}

/// `YYYY-MM-DD HH:MM UTC`.
fn utc(t: SystemTime) -> String {
    let s = t
        .duration_since(SystemTime::UNIX_EPOCH)
        .map_or(0, |d| d.as_secs() as i64);
    let (days, rem) = (s.div_euclid(86_400), s.rem_euclid(86_400));
    // Civil from days (H. Hinnant).
    let z = days + 719_468;
    let era = z.div_euclid(146_097);
    let doe = z - era * 146_097;
    let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let d = doy - (153 * mp + 2) / 5 + 1;
    let m = if mp < 10 { mp + 3 } else { mp - 9 };
    let y = yoe + era * 400 + i64::from(m <= 2);
    format!(
        "{y:04}-{m:02}-{d:02} {:02}:{:02} UTC",
        rem / 3600,
        rem % 3600 / 60
    )
}

/// Removes activity `id`'s folder (the activity is gone). Missing: fine.
pub fn remove(data_dir: &Path, id: i64) -> io::Result<()> {
    match fs::remove_dir_all(dir(data_dir, id)) {
        Err(e) if e.kind() != io::ErrorKind::NotFound => Err(e),
        _ => Ok(()),
    }
}

/// Removes the folders of activities not in `live` (deleted since). Returns how many.
pub fn prune(data_dir: &Path, live: &[i64]) -> usize {
    let Ok(rd) = fs::read_dir(data_dir.join(DIR)) else {
        return 0;
    };
    rd.flatten()
        .filter_map(|e| e.file_name().to_str()?.parse::<i64>().ok())
        .filter(|id| !live.contains(id))
        .filter(|id| remove(data_dir, *id).is_ok())
        .count()
}

/// Streaming scanner for OSC 7 (`ESC ] 7 ; file://host/path` ended by BEL or ST) in raw
/// PTY output; keeps the last folder reported.
#[derive(Debug, Default)]
pub struct Osc7 {
    st: u8,
    buf: Vec<u8>,
    pub cwd: Option<PathBuf>,
}

impl Osc7 {
    /// A scanner whose folder is `cwd` until the shell reports one.
    pub fn at(cwd: PathBuf) -> Self {
        Self {
            cwd: Some(cwd),
            ..Self::default()
        }
    }

    pub fn feed(&mut self, bytes: &[u8]) {
        for &b in bytes {
            self.st = match (self.st, b) {
                (5, 0x07) => {
                    self.done();
                    0
                }
                (5, 0x1b) => 6,
                (5, b) if self.buf.len() < MAX_OSC => {
                    self.buf.push(b);
                    5
                }
                (6, b'\\') => {
                    self.done();
                    0
                }
                (_, 0x1b) => 1,
                (1, b']') => 2,
                (2, b'7') => 4,
                (4, b';') => {
                    self.buf.clear();
                    5
                }
                _ => 0,
            };
        }
    }

    fn done(&mut self) {
        let s = String::from_utf8_lossy(&self.buf).into_owned();
        let Some(rest) = s.strip_prefix("file://") else {
            return;
        };
        let Some(i) = rest.find('/') else { return };
        let path = percent_decode(&rest[i..]);
        let p = PathBuf::from(path);
        if p.is_absolute() {
            self.cwd = Some(p);
        }
    }
}

fn percent_decode(s: &str) -> String {
    let b = s.as_bytes();
    let mut out = Vec::with_capacity(b.len());
    let mut i = 0;
    while i < b.len() {
        let hex = |c: u8| (c as char).to_digit(16);
        if b[i] == b'%'
            && i + 2 < b.len()
            && let (Some(h), Some(l)) = (hex(b[i + 1]), hex(b[i + 2]))
        {
            out.push((h * 16 + l) as u8);
            i += 3;
        } else {
            out.push(b[i]);
            i += 1;
        }
    }
    String::from_utf8_lossy(&out).into_owned()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn tmp() -> PathBuf {
        let d = std::env::temp_dir().join(format!(
            "neil-persist-{}-{}",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(SystemTime::UNIX_EPOCH)
                .unwrap()
                .as_nanos()
        ));
        fs::create_dir_all(&d).unwrap();
        d
    }

    #[test]
    fn env_points_history_into_the_activity_folder() {
        let d = Path::new("/data/terminals/7");
        let e = shell_env("/bin/bash", d, 7);
        let get = |k: &str| e.iter().find(|x| x.0 == k).map(|x| x.1.clone());
        assert_eq!(
            get("HISTFILE").as_deref(),
            Some("/data/terminals/7/history")
        );
        assert!(get("PROMPT_COMMAND").unwrap().starts_with("history -a"));
        let z = shell_env("/usr/bin/zsh", d, 7);
        assert!(z.iter().any(|x| x.0 == "SAVEHIST"));
        assert!(z.iter().any(|x| x.0 == "HISTFILE"));
        let f = shell_env("/usr/bin/fish", d, 7);
        assert_eq!(f, vec![("fish_history".into(), "neil_7".into())]);
        assert!(shell_env("/bin/sh", d, 7).is_empty());
        assert!(
            e.iter()
                .chain(&z)
                .chain(&f)
                .all(|x| ENV_NAMES.contains(&x.0.as_str()))
        );
    }

    #[test]
    fn save_then_load_round_trips_and_is_private() {
        let data = tmp();
        let d = dir(&data, 3);
        let mut lines: Vec<String> = (0..LINES + 10).map(|i| format!("line {i}  ")).collect();
        lines.push(String::new());
        save(&d, &lines, Some(&data)).unwrap();
        let s = load(&d);
        let (text, _) = s.scrollback.unwrap();
        assert_eq!(text.lines().count(), LINES);
        assert_eq!(text.lines().next(), Some("line 10"));
        assert_eq!(text.lines().last(), Some(&*format!("line {}", LINES + 9)));
        assert_eq!(s.cwd.as_deref(), Some(data.as_path()));
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            let mode = |p: &Path| fs::metadata(p).unwrap().permissions().mode() & 0o777;
            assert_eq!(mode(&d), 0o700);
            assert_eq!(mode(d.parent().unwrap()), 0o700);
            assert_eq!(mode(&d.join("scrollback")), 0o600);
            assert_eq!(mode(&d.join("cwd")), 0o600);
        }
        let b = String::from_utf8(banner("a\x1b[31mb\nc", SystemTime::UNIX_EPOCH)).unwrap();
        assert_eq!(
            b,
            "a[31mb\r\nc\r\n\x1b[2m— restored from 1970-01-01 00:00 UTC —\x1b[0m\r\n"
        );
        fs::remove_dir_all(data).unwrap();
    }

    #[test]
    fn a_gone_folder_is_not_restored_and_delete_cleans_up() {
        let data = tmp();
        let d = dir(&data, 5);
        save(&d, &["x".into()], Some(Path::new("/no/such/dir/neil"))).unwrap();
        assert_eq!(load(&d).cwd, None);
        save(&dir(&data, 6), &["y".into()], None).unwrap();
        fs::create_dir_all(data.join(DIR).join("not-an-id")).unwrap();
        assert_eq!(prune(&data, &[6]), 1);
        assert!(!d.exists());
        assert!(dir(&data, 6).exists());
        assert!(data.join(DIR).join("not-an-id").exists());
        remove(&data, 6).unwrap();
        remove(&data, 6).unwrap();
        assert!(!dir(&data, 6).exists());
        fs::remove_dir_all(data).unwrap();
    }

    #[test]
    fn osc7_finds_the_folder_split_anywhere() {
        let mut o = Osc7::default();
        let s = b"hi\x1b]7;file://box/tmp/a%20b\x07more\x1b]7;file:///srv\x1b\\";
        for c in s.chunks(3) {
            o.feed(c);
        }
        assert_eq!(o.cwd.as_deref(), Some(Path::new("/srv")));
        let mut o = Osc7::default();
        o.feed(b"\x1b]7;file://box/tmp/a%20b\x07");
        assert_eq!(o.cwd.as_deref(), Some(Path::new("/tmp/a b")));
        o.feed(b"\x1b]0;title\x07\x1b]7;nope\x07");
        assert_eq!(o.cwd.as_deref(), Some(Path::new("/tmp/a b")));
        assert_eq!(activity_of("term:42"), Some(42));
        assert_eq!(activity_of("abc"), None);
    }
}
