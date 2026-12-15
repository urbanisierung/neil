//! View preferences that survive a restart: theme, fleet order, auto-advance, and the rail
//! groups you opened. Nothing else is ever written to the file — three booleans as fixed
//! words and at most [`MAX_OPEN`] numbers (hashes of group keys, [`crate::rail::key_hash`]),
//! no session data, no text from anywhere. The file lives directly in the configured data dir (`ui-prefs.toml`); no
//! part of the path comes from user input.
//!
//! The stage layout adds one key: `stage_advance` (stage-spec §2.2 `ui.advance`: `auto`,
//! `key`, `off`). It is written only when it is not `auto`, so a file of the classic
//! layout is byte for byte what it was, and a file without the key loads as before.
//! Classic's `auto_advance` is another preference and is not touched by it.
//!
//! `stage_intro` (stage-spec §9.7 `ui.stage_intro`, the first-run card) is due by default and
//! written as `false` once the card is dismissed.
//!
//! And `stage_send_delay_s` (stage-spec §11 `ui.send_delay_s`, the cancel window): whole
//! seconds, `1` to [`MAX_DELAY_S`]. It is written only when it is on; a file without the
//! key means off.
//!
//! The stage layout also keeps `ui.handled` and `ui.last_stage` (stage-spec §2.2), in a
//! file of their own ([`STAGE_FILE`], [`StagePrefs`]): item keys, fixed words and times,
//! never a title or any text of a question, an answer or a message. The classic layout
//! neither reads nor writes that file.
//!
//! Loading never fails: a missing, oversized, non-regular or malformed file means defaults.
use crate::{
    model::UiState,
    stage::{
        ActKind, Advance, AnswerKey, HANDLED_MAX, HandledAct, LastStage, LensId, StageKind,
        item_overlay::{ItemOverlay, ItemOverlays},
        queue::{ItemKey, ItemKind},
        send_delay::MAX_DELAY_S,
    },
};
use std::{
    io::{Read, Write},
    path::{Path, PathBuf},
};

pub const FILE: &str = "ui-prefs.toml";
/// A valid file is ~60 bytes plus ~21 per open group; anything larger is not ours.
pub const MAX_BYTES: u64 = 1024;
/// Most remembered open groups (past that, the highest hashes are not saved).
pub const MAX_OPEN: usize = 32;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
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
    /// `ui.send_delay_s` of the stage layout (`UiState::stage_vm.send_delay_s`); 0 = off.
    pub stage_send_delay_s: u8,
    /// `ui.stage_intro` (§9.7): the first-run card is due (`UiState::stage_vm.intro`). A
    /// dismissed card is written as `stage_intro = "false"`.
    pub stage_intro: bool,
}

impl Default for Prefs {
    fn default() -> Self {
        Prefs {
            light_theme: false,
            stable: false,
            advance: false,
            open: [0; MAX_OPEN],
            open_n: 0,
            group_by: None,
            stage_advance: Advance::default(),
            stage_send_delay_s: 0,
            stage_intro: true,
        }
    }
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
            stage_send_delay_s: st.stage_vm.send_delay_s.min(MAX_DELAY_S),
            stage_intro: st.stage_vm.intro,
        }
    }

    pub fn apply(self, st: &mut UiState) {
        st.light_theme = self.light_theme;
        st.stable = self.stable;
        st.advance = self.advance;
        if st.stage_vm.advance != self.stage_advance {
            st.stage_vm.advance = self.stage_advance;
        }
        if st.stage_vm.send_delay_s != self.stage_send_delay_s {
            st.stage_vm.send_delay_s = self.stage_send_delay_s;
        }
        st.stage_vm.intro = self.stage_intro;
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
        if !self.stage_intro {
            s.push_str("stage_intro = \"false\"\n");
        }
        if self.stage_send_delay_s > 0 {
            s.push_str(&format!(
                "stage_send_delay_s = {}\n",
                self.stage_send_delay_s
            ));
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
        let mut seen = [false; 8];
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
                ("stage_intro", "\"false\"") => {
                    p.stage_intro = false;
                    7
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
                ("stage_send_delay_s", v) => {
                    // Digits only, no sign and no leading zero; off is the absent key.
                    let n: u8 = v.parse().ok().filter(|_| !v.starts_with(['0', '+']))?;
                    if n > MAX_DELAY_S {
                        return None;
                    }
                    p.stage_send_delay_s = n;
                    6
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

/// The rows of "This device" in Settings: the keys of this file, shown and written through
/// this module (not the config writer, never synced). `(key, words)`: `words` is the fixed
/// set of values, or empty for a whole number of seconds.
pub const DEVICE: [(&str, &[&str]); 5] = [
    ("theme", &["dark", "light"]),
    ("auto_advance", &["auto", "key", "off"]),
    ("send_delay_s", &[]),
    ("group_by", &["config", "repo", "status"]),
    ("intro", &["on", "off"]),
];

impl Prefs {
    /// The value of a [`DEVICE`] key as text.
    pub fn device_get(&self, key: &str) -> Option<String> {
        Some(match key {
            "theme" => if self.light_theme { "light" } else { "dark" }.into(),
            "auto_advance" => match self.stage_advance {
                Advance::Auto => "auto",
                Advance::Key => "key",
                Advance::Off => "off",
            }
            .into(),
            "send_delay_s" => self.stage_send_delay_s.to_string(),
            "group_by" => self.group_by.map_or("config", |g| g.word()).into(),
            "intro" => if self.stage_intro { "on" } else { "off" }.into(),
            _ => return None,
        })
    }

    /// Sets a [`DEVICE`] key from text; an unknown key or value is an error.
    pub fn device_set(mut self, key: &str, v: &str) -> Result<Self, String> {
        let v = v.trim();
        match (key, v) {
            ("theme", "dark" | "light") => self.light_theme = v == "light",
            ("auto_advance", "auto") => self.stage_advance = Advance::Auto,
            ("auto_advance", "key") => self.stage_advance = Advance::Key,
            ("auto_advance", "off") => self.stage_advance = Advance::Off,
            ("send_delay_s", n) => {
                let n: u8 = n
                    .parse()
                    .ok()
                    .filter(|n| *n <= MAX_DELAY_S)
                    .ok_or_else(|| format!("a whole number of seconds, 0 to {MAX_DELAY_S}"))?;
                self.stage_send_delay_s = n;
            }
            ("group_by", "config") => self.group_by = None,
            ("group_by", "repo" | "status") => {
                self.group_by = Some(crate::rail::GroupBy::of(v));
            }
            ("intro", "on" | "off") => self.stage_intro = v == "on",
            _ => return Err(format!("not a value of {key}")),
        }
        Ok(self)
    }
}

pub fn path(dir: &Path) -> PathBuf {
    dir.join(FILE)
}

/// The temp file of this process (unique per process, same dir as the file).
pub fn tmp_path(dir: &Path) -> PathBuf {
    tmp_of(dir, FILE)
}

fn tmp_of(dir: &Path, file: &str) -> PathBuf {
    dir.join(format!("{file}.{}.tmp", std::process::id()))
}

/// Preferences from `dir`, or the defaults for anything unexpected. Never panics, reads at
/// most [`MAX_BYTES`] + 1 bytes of a regular file.
pub fn load(dir: &Path) -> Prefs {
    (read(&path(dir), MAX_BYTES).and_then(|s| Prefs::parse(&s))).unwrap_or_default()
}

/// The text of a regular file of at most `max` bytes; anything else is `None`.
fn read(p: &Path, max: u64) -> Option<String> {
    let meta = std::fs::symlink_metadata(p).ok()?;
    if !meta.is_file() || meta.len() > max {
        return None;
    }
    let mut buf = String::new();
    std::fs::File::open(p)
        .ok()?
        .take(max + 1)
        .read_to_string(&mut buf)
        .ok()?;
    Some(buf)
}

/// Write the file atomically (temp file in the same dir, then rename). The dir is not
/// created here: a missing data dir means nothing is saved.
///
/// The temp file is never opened through a link: a leftover of that name is removed first
/// (the link itself, not its target) and the file is then created with `create_new`
/// (`O_CREAT | O_EXCL`, which refuses an existing name, symlinks included), mode 0600.
pub fn save(dir: &Path, p: Prefs) -> std::io::Result<()> {
    write(dir, FILE, &p.to_toml())
}

/// The atomic write of [`save`], for one of the two files.
fn write(dir: &Path, file: &str, text: &str) -> std::io::Result<()> {
    let tmp = tmp_of(dir, file);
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
        f.write_all(text.as_bytes())?;
        f.sync_all()?;
        std::fs::rename(&tmp, dir.join(file))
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

// ---------------------------------------------------------------------------------------
// The stage layout: `ui.handled` and `ui.last_stage`
// ---------------------------------------------------------------------------------------

pub const STAGE_FILE: &str = "ui-stage.toml";
/// 20 acts and 64 overlay lines of at most ~190 bytes each, and three short lines;
/// anything larger is not ours.
pub const STAGE_MAX_BYTES: u64 = 20480;
/// An item id longer than this is not written.
const ID_MAX: usize = 128;

/// `ui.handled` and `ui.last_stage` (stage-spec §2.2). The whole file is fixed words,
/// item ids and unix times:
///
/// ```text
/// stage = "triage"
/// item = "ask 4f2a…"
/// lens = "queue"
/// handled = "ask 4f2a… answered:y 1765200000"
/// over = "pr acme/api#7 pin 9f3c… 1765203600 1765200000"
/// ```
///
/// `over` is one line per item that is no session and has a pin, a mute or a snooze
/// (`stage::item_overlay`, task 14.5): the key, `pin` or `-`, the muted state as 16 hex
/// digits or `-`, the end of the snooze or `-`, the time of the last edit. At most
/// `item_overlay::MAX` lines.
///
/// `handled` is one line per act, the newest first, at most [`HANDLED_MAX`]. An id is
/// written only when it is made of letters, digits and `- _ . : / # @`, so no line can
/// hold text from a session; an act or an item with another id is left out.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct StagePrefs {
    pub handled: Vec<HandledAct>,
    pub last_stage: Option<LastStage>,
    pub items: ItemOverlays,
}

fn id_ok(id: &str) -> bool {
    let ok = |c: char| c.is_ascii_alphanumeric() || "-_.:/#@".contains(c);
    !id.is_empty() && id.len() <= ID_MAX && id.chars().all(ok)
}

const ITEM_KINDS: [(ItemKind, &str); 6] = [
    (ItemKind::Neil, "neil"),
    (ItemKind::Ask, "ask"),
    (ItemKind::Stuck, "stuck"),
    (ItemKind::Pr, "pr"),
    (ItemKind::Run, "run"),
    (ItemKind::Config, "config"),
];
const STAGE_KINDS: [(StageKind, &str); 3] = [
    (StageKind::Triage, "triage"),
    (StageKind::Focus, "focus"),
    (StageKind::Lens, "lens"),
];
const LENSES: [(LensId, &str); 12] = [
    (LensId::Queue, "queue"),
    (LensId::Sessions, "sessions"),
    (LensId::PullRequests, "prs"),
    (LensId::Workflows, "workflows"),
    (LensId::Feed, "feed"),
    (LensId::Ledger, "ledger"),
    (LensId::Diary, "diary"),
    (LensId::Settings, "settings"),
    (LensId::Artifacts, "artifacts"),
    (LensId::Notices, "notices"),
    (LensId::AllowRules, "allow_rules"),
    (LensId::ReviewQueue, "review_queue"),
];

fn word<T: PartialEq + Copy>(table: &[(T, &'static str)], v: T) -> &'static str {
    table.iter().find(|(t, _)| *t == v).map_or("", |(_, w)| w)
}

fn of_word<T: Copy>(table: &[(T, &'static str)], w: &str) -> Option<T> {
    table.iter().find(|(_, x)| *x == w).map(|(t, _)| *t)
}

fn act_word(a: ActKind) -> String {
    match a {
        ActKind::Answered(AnswerKey::Yes) => "answered:y".into(),
        ActKind::Answered(AnswerKey::No) => "answered:n".into(),
        ActKind::Answered(AnswerKey::Option(n)) => format!("answered:{n}"),
        ActKind::Replied => "replied".into(),
        ActKind::Opened => "opened".into(),
        ActKind::Snoozed => "snoozed".into(),
        ActKind::Pinned => "pinned".into(),
        ActKind::Muted => "muted".into(),
        ActKind::Archived => "archived".into(),
        ActKind::Noted => "noted".into(),
        ActKind::Started => "started".into(),
        ActKind::ClosedPane => "closed_pane".into(),
        ActKind::Kept => "kept".into(),
        ActKind::Discarded => "discarded".into(),
    }
}

fn act_of(w: &str) -> Option<ActKind> {
    Some(match w {
        "answered:y" => ActKind::Answered(AnswerKey::Yes),
        "answered:n" => ActKind::Answered(AnswerKey::No),
        "replied" => ActKind::Replied,
        "opened" => ActKind::Opened,
        "snoozed" => ActKind::Snoozed,
        "pinned" => ActKind::Pinned,
        "muted" => ActKind::Muted,
        "archived" => ActKind::Archived,
        "noted" => ActKind::Noted,
        "started" => ActKind::Started,
        "closed_pane" => ActKind::ClosedPane,
        "kept" => ActKind::Kept,
        "discarded" => ActKind::Discarded,
        w => {
            let n = w.strip_prefix("answered:")?;
            let digit = n.len() == 1 && matches!(n.as_bytes()[0], b'1'..=b'9');
            ActKind::Answered(AnswerKey::Option(digit.then(|| n.parse().ok())??))
        }
    })
}

fn key_text(k: &ItemKey) -> String {
    format!("{} {}", word(&ITEM_KINDS, k.kind), k.id)
}

fn key_of(kind: &str, id: &str) -> Option<ItemKey> {
    id_ok(id).then_some(ItemKey::new(of_word(&ITEM_KINDS, kind)?, id))
}

impl StagePrefs {
    pub fn of(st: &UiState) -> Self {
        StagePrefs {
            handled: st.stage_vm.handled.clone(),
            last_stage: crate::stage::last_stage(st),
            items: st.stage.items.clone(),
        }
    }

    /// Whether the state holds what `self` holds: nothing to write.
    pub fn is(&self, st: &UiState) -> bool {
        self.handled == st.stage_vm.handled
            && self.items == st.stage.items
            && self.last_stage == crate::stage::last_stage(st)
    }

    /// At the start, before anything is on the stage: Handled as it was, and the stage
    /// that `stage::start` restores.
    pub fn apply(self, st: &mut UiState) {
        st.stage_vm.handled = self.handled;
        st.stage_vm.last_stage = self.last_stage;
        st.stage.items = self.items;
    }

    pub fn to_toml(&self) -> String {
        let mut s = String::new();
        if let Some(l) = &self.last_stage {
            s.push_str(&format!("stage = \"{}\"\n", word(&STAGE_KINDS, l.kind)));
            if let Some(k) = l.item.as_ref().filter(|k| id_ok(&k.id)) {
                s.push_str(&format!("item = \"{}\"\n", key_text(k)));
            }
            if let Some(lens) = l.lens {
                s.push_str(&format!("lens = \"{}\"\n", word(&LENSES, lens)));
            }
        }
        let acts = self
            .handled
            .iter()
            .filter(|h| id_ok(&h.key.id) && h.at >= 0);
        for h in acts.take(HANDLED_MAX) {
            let (key, act) = (key_text(&h.key), act_word(h.act));
            s.push_str(&format!("handled = \"{key} {act} {}\"\n", h.at));
        }
        let time = |t: Option<i64>| t.map_or_else(|| "-".to_string(), |t| t.to_string());
        for (k, o) in self.items.iter().filter(|(k, o)| id_ok(&k.id) && o.at >= 0) {
            let pin = if o.pinned { "pin" } else { "-" };
            let mute = (o.muted).map_or_else(|| "-".to_string(), |m| format!("{m:016x}"));
            let snooze = time(o.snooze_until.filter(|t| *t >= 0));
            let key = key_text(k);
            s.push_str(&format!(
                "over = \"{key} {pin} {mute} {snooze} {}\"\n",
                o.at
            ));
        }
        s
    }

    /// Strict, like [`Prefs::parse`]: every line is one of the five keys with a value made
    /// of the known words, a valid id and a time. Anything else: `None` (→ defaults).
    pub fn parse(s: &str) -> Option<Self> {
        if s.len() as u64 > STAGE_MAX_BYTES {
            return None;
        }
        let mut p = Self::default();
        let (mut kind, mut item, mut lens) = (None, None, None);
        for line in s.lines() {
            let line = line.trim();
            if line.is_empty() || line.starts_with('#') {
                continue;
            }
            let (k, v) = line.split_once('=')?;
            let v = v.trim().strip_prefix('"')?.strip_suffix('"')?;
            let parts: Vec<&str> = v.split(' ').collect();
            let once = |seen: bool| (!seen).then_some(());
            match (k.trim(), &parts[..]) {
                ("stage", [w]) => {
                    once(kind.is_some())?;
                    kind = Some(of_word(&STAGE_KINDS, w)?);
                }
                ("item", [k, id]) => {
                    once(item.is_some())?;
                    item = Some(key_of(k, id)?);
                }
                ("lens", [w]) => {
                    once(lens.is_some())?;
                    lens = Some(of_word(&LENSES, w)?);
                }
                ("handled", [k, id, act, at]) if p.handled.len() < HANDLED_MAX => {
                    if at.is_empty() || !at.bytes().all(|b| b.is_ascii_digit()) {
                        return None;
                    }
                    p.handled.push(HandledAct {
                        key: key_of(k, id)?,
                        act: act_of(act)?,
                        at: at.parse().ok()?,
                    });
                }
                ("over", [k, id, pin, mute, snooze, at]) => {
                    let time = |w: &str| -> Option<i64> {
                        (!w.is_empty() && w.bytes().all(|b| b.is_ascii_digit()))
                            .then(|| w.parse().ok())?
                    };
                    let hex = |b: u8| b.is_ascii_digit() || (b'a'..=b'f').contains(&b);
                    let o = ItemOverlay {
                        pinned: match *pin {
                            "pin" => true,
                            "-" => false,
                            _ => return None,
                        },
                        muted: match *mute {
                            "-" => None,
                            m if m.len() == 16 && m.bytes().all(hex) => {
                                Some(u64::from_str_radix(m, 16).ok()?)
                            }
                            _ => return None,
                        },
                        snooze_until: match *snooze {
                            "-" => None,
                            t => Some(time(t)?),
                        },
                        at: time(at)?,
                    };
                    // One line for an item, with something set, of a kind that is no
                    // session, and no more than the store holds: else it is not ours.
                    let key = key_of(k, id)?;
                    if p.items.get(&key).is_some() || !p.items.put(key, o) {
                        return None;
                    }
                }
                _ => return None,
            }
        }
        p.last_stage = match kind {
            Some(kind) => Some(LastStage { kind, item, lens }),
            // An item or a lens of no stage is not ours.
            None if item.is_some() || lens.is_some() => return None,
            None => None,
        };
        Some(p)
    }
}

/// `ui.handled` and `ui.last_stage` from `dir`, or nothing for anything unexpected.
pub fn load_stage(dir: &Path) -> StagePrefs {
    (read(&dir.join(STAGE_FILE), STAGE_MAX_BYTES).and_then(|s| StagePrefs::parse(&s)))
        .unwrap_or_default()
}

/// Writes [`STAGE_FILE`] as [`save`] writes its file. It has an `fsync`: the caller runs it
/// off the UI thread.
pub fn save_stage(dir: &Path, p: &StagePrefs) -> std::io::Result<()> {
    write(dir, STAGE_FILE, &p.to_toml())
}

/// Bookkeeping for the shell's tick, like [`changed`]: what to write when the state
/// differs from what was last handed to a save. `last` moves on, so each change is
/// written once. Nothing is cloned while nothing changed.
pub fn stage_changed(last: &mut StagePrefs, st: &UiState) -> Option<StagePrefs> {
    if last.is(st) {
        return None;
    }
    *last = StagePrefs::of(st);
    Some(last.clone())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn act(kind: ItemKind, id: &str, act: ActKind, at: i64) -> HandledAct {
        HandledAct {
            key: ItemKey::new(kind, id),
            act,
            at,
        }
    }

    /// `ui.handled` and `ui.last_stage` (stage-spec §2.2): what is written is read back,
    /// the file holds fixed words, ids and times only, and a file that is not ours loads
    /// as nothing.
    #[test]
    fn stage_prefs_round_trip_and_hold_no_text() {
        let all = [
            ActKind::Answered(AnswerKey::Yes),
            ActKind::Answered(AnswerKey::No),
            ActKind::Answered(AnswerKey::Option(7)),
            ActKind::Replied,
            ActKind::Opened,
            ActKind::Snoozed,
            ActKind::Pinned,
            ActKind::Muted,
            ActKind::Archived,
            ActKind::Noted,
        ];
        let handled: Vec<_> = (all.iter().zip(ITEM_KINDS).enumerate())
            .map(|(i, (a, (k, _)))| act(k, &format!("id-{i}"), *a, 1_765_200_000 - i as i64))
            .chain(all.iter().map(|a| act(ItemKind::Ask, "acme/api#12", *a, 5)))
            .collect();
        for last_stage in [
            None,
            Some(LastStage {
                kind: StageKind::Triage,
                item: Some(ItemKey::new(ItemKind::Ask, "s1")),
                lens: None,
            }),
            Some(LastStage {
                kind: StageKind::Focus,
                item: Some(ItemKey::new(ItemKind::Pr, "acme/api#12")),
                lens: Some(LensId::PullRequests),
            }),
            Some(LastStage {
                kind: StageKind::Lens,
                item: None,
                lens: Some(LensId::Settings),
            }),
        ] {
            let p = StagePrefs {
                handled: handled.clone(),
                last_stage,
                items: ItemOverlays::default(),
            };
            let text = p.to_toml();
            assert!((text.len() as u64) < STAGE_MAX_BYTES);
            assert_eq!(StagePrefs::parse(&text), Some(p), "{text}");
        }
        for (lens, w) in LENSES {
            assert_eq!(of_word(&LENSES, w), Some(lens));
        }
        assert_eq!(
            StagePrefs::default().to_toml(),
            "",
            "nothing to keep, no line"
        );
        assert_eq!(StagePrefs::parse(""), Some(StagePrefs::default()));

        // An id that could be text is never written; more than 20 acts are not either.
        let odd = [
            "what is the answer?",
            "a\"b",
            "",
            "é",
            &"x".repeat(ID_MAX + 1),
        ];
        let mut p = StagePrefs {
            handled: odd
                .iter()
                .map(|id| act(ItemKind::Ask, id, ActKind::Muted, 1))
                .collect(),
            last_stage: Some(LastStage {
                kind: StageKind::Triage,
                item: Some(ItemKey::new(ItemKind::Ask, "two words")),
                lens: None,
            }),
            items: ItemOverlays::default(),
        };
        assert_eq!(p.to_toml(), "stage = \"triage\"\n");
        p.handled = (0..HANDLED_MAX as i64 + 5)
            .map(|i| act(ItemKind::Ask, "s", ActKind::Pinned, 100 - i))
            .collect();
        let back = StagePrefs::parse(&p.to_toml()).unwrap();
        assert_eq!(back.handled, p.handled[..HANDLED_MAX], "the newest 20");

        for bad in [
            "stage = \"board\"\n",
            "stage = triage\n",
            "stage = \"triage\"\nstage = \"focus\"\n",
            "item = \"ask s1\"\n",
            "lens = \"queue\"\n",
            "stage = \"triage\"\nitem = \"ask two words\"\n",
            "stage = \"triage\"\nitem = \"task s1\"\n",
            "handled = \"ask s1 answered:0 5\"\n",
            "handled = \"ask s1 answered:12 5\"\n",
            "handled = \"ask s1 answered:yes 5\"\n",
            "handled = \"ask s1 muted -5\"\n",
            "handled = \"ask s1 muted\"\n",
            "handled = \"ask s1 muted 5 Will you ship it?\"\n",
            "title = \"Fix the retry loop\"\n",
            "theme = \"light\"\n",
        ] {
            assert_eq!(StagePrefs::parse(bad), None, "{bad:?}");
        }
        let line = "handled = \"ask s1 muted 5\"\n";
        assert_eq!(StagePrefs::parse(&line.repeat(HANDLED_MAX + 1)), None);
    }

    /// The overlay of the items that are no session (task 14.5): what is written is read
    /// back, a full store with a full Handled fits the file, and a line that is not ours
    /// loads as nothing.
    #[test]
    fn stage_prefs_keep_the_item_overlay() {
        use crate::stage::item_overlay::{ItemEdit, MAX};
        let mut p = StagePrefs::default();
        let pr = ItemKey::new(ItemKind::Pr, "acme/api#7");
        p.items.edit(&pr, ItemEdit::Pin(true), 1_765_200_000);
        p.items
            .edit(&pr, ItemEdit::Mute(Some(0x9f3c)), 1_765_200_001);
        let run = ItemKey::new(ItemKind::Run, "run-1");
        p.items
            .edit(&run, ItemEdit::Snooze(Some(1_765_203_600)), 1_765_200_002);
        let neil = ItemKey::new(ItemKind::Neil, "integration:github");
        p.items.edit(&neil, ItemEdit::Mute(Some(u64::MAX)), 5);
        let text = p.to_toml();
        assert_eq!(
            text,
            concat!(
                "over = \"neil integration:github - ffffffffffffffff - 5\"\n",
                "over = \"pr acme/api#7 pin 0000000000009f3c - 1765200001\"\n",
                "over = \"run run-1 - - 1765203600 1765200002\"\n",
            )
        );
        assert_eq!(StagePrefs::parse(&text), Some(p.clone()));
        // An id that could be text is never written.
        let odd = ItemKey::new(ItemKind::Config, "two words");
        p.items.edit(&odd, ItemEdit::Pin(true), 1);
        assert_eq!(p.to_toml(), text);

        // The largest file: every act and every entry with the longest id.
        let mut full = StagePrefs::default();
        for i in 0..MAX {
            let id = format!("{i:03}{}", "x".repeat(ID_MAX - 3));
            let key = ItemKey::new(ItemKind::Config, id.as_str());
            full.items.edit(&key, ItemEdit::Pin(true), i64::MAX);
            full.items
                .edit(&key, ItemEdit::Mute(Some(u64::MAX)), i64::MAX);
            full.items
                .edit(&key, ItemEdit::Snooze(Some(i64::MAX)), i64::MAX);
        }
        full.handled = (0..HANDLED_MAX)
            .map(|_| {
                let a = ActKind::Answered(AnswerKey::Option(9));
                act(ItemKind::Config, &"x".repeat(ID_MAX), a, i64::MAX)
            })
            .collect();
        let text = full.to_toml();
        assert!((text.len() as u64) < STAGE_MAX_BYTES, "{}", text.len());
        assert_eq!(StagePrefs::parse(&text), Some(full));

        let line = "over = \"pr a/b#1 pin - - 5\"\n";
        assert!(StagePrefs::parse(line).is_some());
        for bad in [
            "over = \"ask s1 pin - - 5\"\n",
            "over = \"stuck s1 pin - - 5\"\n",
            "over = \"pr a/b#1 - - - 5\"\n",
            "over = \"pr a/b#1 yes - - 5\"\n",
            "over = \"pr a/b#1 pin 9F3C000000000000 - 5\"\n",
            "over = \"pr a/b#1 pin 9f3c - 5\"\n",
            "over = \"pr a/b#1 pin - -7 5\"\n",
            "over = \"pr a/b#1 pin - - -5\"\n",
            "over = \"pr a/b#1 pin - -\"\n",
            "over = \"pr a/b#1 pin - - 5 Will you ship it?\"\n",
            "over = \"pr a/b#1 pin - - 5\"\nover = \"pr a/b#1 pin - - 6\"\n",
        ] {
            assert_eq!(StagePrefs::parse(bad), None, "{bad:?}");
        }
        let many: String = (0..=MAX)
            .map(|i| format!("over = \"run r{i} pin - - 5\"\n"))
            .collect();
        assert_eq!(StagePrefs::parse(&many), None, "more than the store holds");
    }

    /// The file: its own name beside the view preferences, written whole, loaded as
    /// nothing when it is missing or not ours; the view preferences are not touched.
    #[test]
    fn stage_prefs_file_is_its_own() {
        let d = std::env::temp_dir().join(format!("neil-stage-prefs-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&d);
        std::fs::create_dir_all(&d).unwrap();
        assert_eq!(load_stage(&d), StagePrefs::default(), "missing file");
        let p = StagePrefs {
            handled: vec![act(ItemKind::Ask, "s1", ActKind::Opened, 7)],
            last_stage: Some(LastStage {
                kind: StageKind::Triage,
                item: Some(ItemKey::new(ItemKind::Stuck, "s2")),
                lens: Some(LensId::Queue),
            }),
            items: ItemOverlays::default(),
        };
        save_stage(&d, &p).unwrap();
        assert_eq!(load_stage(&d), p);
        let names: Vec<_> = (std::fs::read_dir(&d).unwrap())
            .map(|e| e.unwrap().file_name().into_string().unwrap())
            .collect();
        assert_eq!(
            names,
            [STAGE_FILE],
            "one file, no temp file, no ui-prefs.toml"
        );
        assert_eq!(load(&d), Prefs::default());
        std::fs::write(d.join(STAGE_FILE), "x".repeat(STAGE_MAX_BYTES as usize + 1)).unwrap();
        assert_eq!(load_stage(&d), StagePrefs::default(), "oversized");
        std::fs::write(d.join(STAGE_FILE), "stage = 1\n").unwrap();
        assert_eq!(load_stage(&d), StagePrefs::default(), "malformed");
        assert!(save_stage(&d.join("nope"), &p).is_err());

        // The tick's bookkeeping: one write per change.
        let mut st = UiState::default();
        let mut last = StagePrefs::of(&st);
        assert_eq!(stage_changed(&mut last, &st), None);
        p.clone().apply(&mut st);
        assert_eq!(
            stage_changed(&mut last, &st),
            Some(p),
            "the stored stage is kept"
        );
        assert_eq!(stage_changed(&mut last, &st), None);
        let _ = std::fs::remove_dir_all(&d);
    }

    /// `ui.stage_intro` (§9.7): the first-run card is due on a fresh file; a dismissed card
    /// is written as `stage_intro = "false"` and only then; the stage state carries it.
    #[test]
    fn stage_intro_is_a_key_of_its_own() {
        assert!(Prefs::default().stage_intro, "due on a fresh install");
        let old = Prefs::default().to_toml();
        let p = Prefs::parse(&old).unwrap();
        assert!(p.stage_intro);
        assert_eq!(p.to_toml(), old, "the due card adds no line");
        let dismissed = Prefs {
            stage_intro: false,
            ..p
        };
        let text = dismissed.to_toml();
        assert_eq!(text, format!("{old}stage_intro = \"false\"\n"));
        assert_eq!(Prefs::parse(&text), Some(dismissed));
        let mut st = UiState::default();
        dismissed.apply(&mut st);
        assert!(!st.stage_vm.intro);
        assert_eq!(Prefs::of(&st), dismissed);
        for bad in ["stage_intro = \"seen\"\n", "stage_intro = false\n"] {
            assert_eq!(Prefs::parse(bad), None, "{bad:?}");
        }
    }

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

    /// `ui.send_delay_s`: off writes no line (the file is what it was), a delay is one
    /// line of whole seconds, and nothing but `1` to the limit is read.
    #[test]
    fn stage_send_delay_is_a_key_of_its_own() {
        let old = "theme = \"light\"\norder = \"name\"\nauto_advance = true\n";
        let p = Prefs::parse(old).unwrap();
        assert_eq!(p.stage_send_delay_s, 0);
        assert_eq!(p.to_toml(), old, "off adds no line");
        for n in [1, 2, MAX_DELAY_S] {
            let q = Prefs {
                stage_send_delay_s: n,
                ..p
            };
            let text = q.to_toml();
            assert_eq!(text, format!("{old}stage_send_delay_s = {n}\n"));
            assert_eq!(Prefs::parse(&text), Some(q));
            let mut st = UiState::default();
            q.apply(&mut st);
            assert_eq!(st.stage_vm.send_delay_s, n);
            assert_eq!(Prefs::of(&st), q);
            // Turned off again: the state follows.
            p.apply(&mut st);
            assert_eq!(st.stage_vm.send_delay_s, 0);
        }
        // A state beyond the limit (never written by the prefs) is saved as the limit.
        let mut st = UiState::default();
        st.stage_vm.send_delay_s = 200;
        assert_eq!(Prefs::of(&st).stage_send_delay_s, MAX_DELAY_S);
        for bad in [
            "stage_send_delay_s = 0\n",
            "stage_send_delay_s = 61\n",
            "stage_send_delay_s = -1\n",
            "stage_send_delay_s = +2\n",
            "stage_send_delay_s = 02\n",
            "stage_send_delay_s = 2.5\n",
            "stage_send_delay_s = \"2\"\n",
            "stage_send_delay_s = 2\nstage_send_delay_s = 3\n",
        ] {
            assert_eq!(Prefs::parse(bad), None, "{bad:?}");
        }
    }
}
