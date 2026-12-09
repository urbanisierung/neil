//! The Artifacts drawer and inspector block (docs/design/artifacts.md): the claude.ai artifacts
//! that Neil's own sessions published or linked, for the active profile. Pure, except
//! [`read_quick_look`] (a bounded file read the GUI runs on a blocking thread).
//!
//! Every text here came from outside (transcripts, cloud sessions, a local file). It was
//! redacted when it was stored and is redacted again here, control characters are dropped, and
//! it is rendered as text nodes only. Neil never runs artifact HTML or JS: a row opens in the
//! profile's browser through a link rebuilt from the artifact id, and only a plain-text source
//! file (`.md`, `.markdown`, `.txt`) of a published local artifact is shown, as text.
use crate::keymap::{Action, KeyChord};
use crate::model::{UiState, fmt_age};
use crate::view::clip;
use neil_core::SessionId;
use neil_runner::Redactor;
use std::io::Read;

/// The fixed line under the list (docs/design/artifacts.md "Source").
pub const NOTE: &str = "Artifacts made elsewhere (claude.ai chat, other machines, shared with you) are not listed: no supported interface lists them.";
/// Rows the drawer shows at once (it pages around the cursor).
pub const ROWS: usize = 7;
/// Rows of the inspector block.
pub const SESSION_ROWS: usize = 3;
/// Largest file quick look reads.
pub const QUICK_MAX: u64 = 256 * 1024;
/// Lines of the quick look shown at once (`j` / `k` scroll).
pub const QUICK_LINES: usize = 26;
/// Longest title shown.
pub const TITLE_CHARS: usize = 80;

/// One artifact as the window keeps it (the app converts its stored rows).
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Artifact {
    pub id: String,
    /// Canonical `https://claude.ai/...artifact/<id>` URL, rebuilt from the id by the scanner.
    pub url: String,
    pub title: Option<String>,
    /// Published by the session (else only linked in its text).
    pub published: bool,
    /// Neil session id of the session that published or linked it.
    pub session_id: Option<String>,
    /// Found in a cloud transcript (else a local one).
    pub cloud: bool,
    /// Absolute source file of a published local artifact, when the call named one.
    pub local_file: Option<String>,
    /// Unix seconds.
    pub updated_at: i64,
}

/// What one load brought: the rows of `profile`, newest first, and the last scan time.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Loaded {
    pub profile: String,
    pub rows: Vec<Artifact>,
    pub scanned_at: Option<i64>,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Filter {
    #[default]
    All,
    Published,
    Linked,
}

impl Filter {
    pub fn next(self) -> Self {
        match self {
            Filter::All => Filter::Published,
            Filter::Published => Filter::Linked,
            Filter::Linked => Filter::All,
        }
    }
    pub fn label(self) -> &'static str {
        match self {
            Filter::All => "all",
            Filter::Published => "published",
            Filter::Linked => "linked",
        }
    }
    fn keeps(self, a: &Artifact) -> bool {
        match self {
            Filter::All => true,
            Filter::Published => a.published,
            Filter::Linked => !a.published,
        }
    }
}

/// The text of a quick look.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum QuickText {
    Loading,
    Text(String),
    Error(String),
}

/// An open quick look (the drawer body shows it instead of the list).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Quick {
    pub id: String,
    pub text: QuickText,
    /// First line shown.
    pub top: usize,
}

/// Drawer state and the loaded rows (process lifetime; the rows come from the app's cache).
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct State {
    pub open: bool,
    pub choice: usize,
    pub filter: Filter,
    pub data: Loaded,
    pub quick: Option<Quick>,
}

/// An artifact page that may be handed to the system browser: only the canonical URL that
/// `neil_core::artifacts::parse_link` rebuilds from host, form and id. Never free text.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ArtifactLink {
    url: String,
}

impl ArtifactLink {
    pub fn new(url: &str) -> Option<Self> {
        let l = neil_core::artifacts::parse_link(url)?;
        (l.url == url).then_some(Self { url: l.url })
    }
    pub fn url(&self) -> String {
        self.url.clone()
    }
    /// The rebuilt URL is still exactly what the parser accepts.
    pub fn is_valid(u: &str) -> bool {
        Self::new(u).is_some()
    }
}

/// Text from outside on one line: redacted, no control characters, at most `max` characters.
pub fn one_line(red: &Redactor, s: &str, max: usize) -> String {
    let s: String = red
        .redact(s)
        .chars()
        .map(|c| if c.is_control() { ' ' } else { c })
        .collect();
    clip(
        s.split_whitespace().collect::<Vec<_>>().join(" ").trim(),
        max,
    )
}

/// File text as quick look shows it: redacted, tabs as four spaces, every other control
/// character dropped (line breaks kept).
pub fn plain_text(red: &Redactor, s: &str) -> String {
    red.redact(s)
        .replace('\t', "    ")
        .chars()
        .filter(|c| *c == '\n' || !c.is_control())
        .collect()
}

/// Whether quick look may read this artifact's file: published, local, an absolute path with a
/// `.md`, `.markdown` or `.txt` extension. The file itself is checked when it is read.
pub fn quick_ok(a: &Artifact) -> bool {
    let Some(f) = a.local_file.as_deref().filter(|_| a.published && !a.cloud) else {
        return false;
    };
    let p = std::path::Path::new(f);
    p.is_absolute()
        && p.extension()
            .and_then(|e| e.to_str())
            .is_some_and(|e| matches!(e.to_ascii_lowercase().as_str(), "md" | "markdown" | "txt"))
}

/// Read a quick look file: a regular file (not a link, not a device), at most [`QUICK_MAX`]
/// bytes, shown as redacted plain text. Blocking: call off the UI thread.
pub fn read_quick_look(a: &Artifact) -> Result<String, String> {
    if !quick_ok(a) {
        return Err("No quick look for this artifact — Enter opens it in the browser".into());
    }
    let path = std::path::Path::new(a.local_file.as_deref().unwrap_or_default());
    let meta =
        std::fs::symlink_metadata(path).map_err(|_| "The source file is gone".to_string())?;
    if !meta.file_type().is_file() {
        return Err("The source is not a regular file".into());
    }
    if meta.len() > QUICK_MAX {
        return Err(format!(
            "The source file is larger than {} KB — Enter opens it in the browser",
            QUICK_MAX / 1024
        ));
    }
    let mut buf = Vec::new();
    std::fs::File::open(path)
        .and_then(|f| f.take(QUICK_MAX + 1).read_to_end(&mut buf))
        .map_err(|_| "The source file could not be read".to_string())?;
    if buf.len() as u64 > QUICK_MAX {
        return Err("The source file grew past the quick look limit".into());
    }
    Ok(plain_text(
        &Redactor::default(),
        &String::from_utf8_lossy(&buf),
    ))
}

/// One drawer row, ready to render as text.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Row {
    pub id: String,
    pub title: String,
    /// `published` / `linked`.
    pub rel: &'static str,
    /// `local` / `cloud`.
    pub source: &'static str,
    /// The session's title on the board, else a short id, else empty.
    pub session: String,
    pub ago: String,
    pub quick: bool,
}

pub(crate) fn session_title(st: &UiState, red: &Redactor, id: Option<&str>) -> String {
    let Some(id) = id else {
        return String::new();
    };
    match id.parse::<SessionId>().ok().and_then(|s| st.all.find(&s)) {
        Some(n) => one_line(red, &n.title, 40),
        None => format!(
            "session {}",
            one_line(red, &id.chars().take(8).collect::<String>(), 8)
        ),
    }
}

pub(crate) fn row(st: &UiState, red: &Redactor, a: &Artifact, now: i64) -> Row {
    let title = a
        .title
        .as_deref()
        .map(|t| one_line(red, t, TITLE_CHARS))
        .filter(|t| !t.is_empty())
        .unwrap_or_else(|| one_line(red, &a.id, TITLE_CHARS));
    Row {
        id: a.id.clone(),
        title,
        rel: if a.published { "published" } else { "linked" },
        source: if a.cloud { "cloud" } else { "local" },
        session: session_title(st, red, a.session_id.as_deref()),
        ago: fmt_age((now - a.updated_at).max(0) as u64),
        quick: quick_ok(a),
    }
}

/// The loaded rows of the active profile (none while another profile's rows are loaded).
pub fn rows_of(st: &UiState) -> &[Artifact] {
    if st.artifacts.data.profile == st.profile {
        &st.artifacts.data.rows
    } else {
        &[]
    }
}

/// The rows the filter keeps, newest first.
pub fn listed(st: &UiState) -> Vec<&Artifact> {
    let f = st.artifacts.filter;
    let mut v: Vec<&Artifact> = rows_of(st).iter().filter(|a| f.keeps(a)).collect();
    v.sort_by(|a, b| {
        b.updated_at
            .cmp(&a.updated_at)
            .then_with(|| a.id.cmp(&b.id))
    });
    v
}

/// "as of 3m ago" (the last scan), or that none ran yet.
pub fn as_of(scanned_at: Option<i64>, now: i64) -> String {
    match scanned_at {
        Some(t) => format!("as of {} ago", fmt_age((now - t).max(0) as u64)),
        None => "not scanned yet".into(),
    }
}

/// The quick look as drawn.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct QuickView {
    pub title: String,
    /// The shown lines (or the loading / error line).
    pub lines: Vec<String>,
    pub loading: bool,
    pub error: Option<String>,
    pub top: usize,
    pub total: usize,
}

/// The drawer as drawn: the visible window of rows around the cursor.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct DrawerView {
    pub rows: Vec<Row>,
    /// Index of the cursor row within `rows`.
    pub picked: usize,
    pub start: usize,
    pub total: usize,
    pub filter: &'static str,
    pub as_of: String,
    pub note: &'static str,
    /// The cursor row has a quick look (Space); else Space opens in the browser.
    pub quick_here: bool,
    pub quick: Option<QuickView>,
}

pub fn drawer(st: &UiState, now: i64) -> Option<DrawerView> {
    if !st.artifacts.open {
        return None;
    }
    let red = Redactor::default();
    let all = listed(st);
    let total = all.len();
    let at = st.artifacts.choice.min(total.saturating_sub(1));
    let start = at.saturating_sub(ROWS - 1);
    let rows: Vec<Row> = all
        .iter()
        .skip(start)
        .take(ROWS)
        .map(|a| row(st, &red, a, now))
        .collect();
    let quick_here = rows.get(at - start).is_some_and(|r| r.quick);
    let quick = st.artifacts.quick.as_ref().map(|q| {
        let title = rows_of(st)
            .iter()
            .find(|a| a.id == q.id)
            .map(|a| row(st, &red, a, now).title)
            .unwrap_or_default();
        match &q.text {
            QuickText::Loading => QuickView {
                title,
                lines: vec![],
                loading: true,
                error: None,
                top: 0,
                total: 0,
            },
            QuickText::Error(e) => QuickView {
                title,
                lines: vec![],
                loading: false,
                error: Some(one_line(&red, e, 200)),
                top: 0,
                total: 0,
            },
            QuickText::Text(t) => {
                let all: Vec<&str> = t.lines().collect();
                let top = q.top.min(all.len().saturating_sub(1));
                QuickView {
                    title,
                    lines: all
                        .iter()
                        .skip(top)
                        .take(QUICK_LINES)
                        .map(|l| clip(l, 400))
                        .collect(),
                    loading: false,
                    error: None,
                    top,
                    total: all.len(),
                }
            }
        }
    });
    Some(DrawerView {
        rows,
        picked: at - start,
        start,
        total,
        filter: st.artifacts.filter.label(),
        as_of: as_of(st.artifacts.data.scanned_at, now),
        note: NOTE,
        quick_here,
        quick,
    })
}

/// What a drawer key asks of the shell.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Outcome {
    /// Nothing (or a state change only).
    None,
    /// Run this action (open in the browser, go to a session).
    Go(Action),
    /// Read this artifact's file off the UI thread, then [`quick_loaded`].
    Read(Artifact),
}

/// The key / the palette: open or close.
pub fn toggle(st: &mut UiState) {
    st.artifacts.open = !st.artifacts.open;
    st.artifacts.choice = 0;
    st.artifacts.quick = None;
}

/// New rows arrived (a load for `profile`); the cursor stays in range.
pub fn on_load(st: &mut UiState, l: Loaded) {
    st.artifacts.data = l;
    if let Some(q) = &st.artifacts.quick
        && !st.artifacts.data.rows.iter().any(|a| a.id == q.id)
    {
        st.artifacts.quick = None;
    }
}

/// The quick look file of `id` was read.
pub fn quick_loaded(st: &mut UiState, id: &str, r: Result<String, String>) {
    if let Some(q) = st.artifacts.quick.as_mut().filter(|q| q.id == id) {
        q.text = match r {
            Ok(t) => QuickText::Text(t),
            Err(e) => QuickText::Error(e),
        };
    }
}

fn picked(st: &UiState) -> Option<Artifact> {
    listed(st).get(st.artifacts.choice).map(|a| (*a).clone())
}

fn go_session(st: &mut UiState, a: &Artifact) -> Outcome {
    match a
        .session_id
        .as_deref()
        .and_then(|s| s.parse::<SessionId>().ok())
        .filter(|s| st.all.find(s).is_some())
    {
        Some(sid) => {
            st.artifacts.open = false;
            st.artifacts.quick = None;
            Outcome::Go(Action::Select(sid))
        }
        None => {
            st.toast = Some(crate::Toast::warn(
                "The session of this artifact is not on the board",
            ));
            Outcome::None
        }
    }
}

/// A key while the drawer is open (it is modal: other keys go nowhere).
pub fn key(st: &mut UiState, c: &KeyChord) -> Outcome {
    let plain = !c.ctrl && !c.alt;
    let close = matches!((c.key.as_str(), c.shift, plain), ("w", true, true));
    if st.artifacts.quick.is_some() {
        let total = match &st.artifacts.quick {
            Some(Quick {
                text: QuickText::Text(t),
                ..
            }) => t.lines().count(),
            _ => 0,
        };
        let q = st.artifacts.quick.as_mut().expect("quick look open");
        match (c.key.as_str(), c.shift, plain) {
            _ if close => {
                st.artifacts.open = false;
                st.artifacts.quick = None;
            }
            ("esc" | " " | "backspace", _, true) => st.artifacts.quick = None,
            ("j" | "down", false, true) => {
                q.top = (q.top + 1).min(total.saturating_sub(1));
            }
            ("k" | "up", false, true) => q.top = q.top.saturating_sub(1),
            ("]" | "pagedown", _, true) => {
                q.top = (q.top + QUICK_LINES).min(total.saturating_sub(1));
            }
            ("[" | "pageup", _, true) => q.top = q.top.saturating_sub(QUICK_LINES),
            ("enter", false, true) => {
                let id = q.id.clone();
                return Outcome::Go(Action::OpenArtifact(id));
            }
            _ => {}
        }
        return Outcome::None;
    }
    let n = listed(st).len();
    match (c.key.as_str(), c.shift, plain) {
        _ if close => {
            st.artifacts.open = false;
            Outcome::None
        }
        ("esc", _, _) => {
            st.artifacts.open = false;
            Outcome::None
        }
        ("j" | "down", false, true) if n > 0 => {
            st.artifacts.choice = (st.artifacts.choice.min(n - 1) + 1).min(n - 1);
            Outcome::None
        }
        ("k" | "up", false, true) => {
            st.artifacts.choice = st
                .artifacts
                .choice
                .min(n.saturating_sub(1))
                .saturating_sub(1);
            Outcome::None
        }
        ("f", false, true) => {
            st.artifacts.filter = st.artifacts.filter.next();
            st.artifacts.choice = 0;
            Outcome::None
        }
        ("enter", false, true) => match picked(st) {
            Some(a) => Outcome::Go(Action::OpenArtifact(a.id)),
            None => Outcome::None,
        },
        (" ", false, true) => match picked(st) {
            Some(a) if quick_ok(&a) => {
                st.artifacts.quick = Some(Quick {
                    id: a.id.clone(),
                    text: QuickText::Loading,
                    top: 0,
                });
                Outcome::Read(a)
            }
            Some(a) => Outcome::Go(Action::OpenArtifact(a.id)),
            None => Outcome::None,
        },
        ("g", false, true) => match picked(st) {
            Some(a) => go_session(st, &a),
            None => Outcome::None,
        },
        _ => Outcome::None,
    }
}

/// The browser link of a loaded artifact of the active profile (`Action::OpenArtifact`).
/// `None` for an id that is not loaded or a URL that fails the parser.
pub fn link_for(st: &UiState, id: &str) -> Option<(ArtifactLink, String)> {
    let a = rows_of(st).iter().find(|a| a.id == id)?;
    Some((
        ArtifactLink::new(&a.url)?,
        st.artifacts.data.profile.clone(),
    ))
}

/// One row of the inspector block.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SessionRow {
    pub id: String,
    pub title: String,
    pub rel: &'static str,
    pub ago: String,
}

/// The artifacts of session `id`, newest first, at most [`SESSION_ROWS`].
pub fn session_rows(st: &UiState, id: &str, now: i64) -> Vec<SessionRow> {
    let red = Redactor::default();
    let mut v: Vec<&Artifact> = rows_of(st)
        .iter()
        .filter(|a| a.session_id.as_deref() == Some(id))
        .collect();
    v.sort_by(|a, b| {
        b.updated_at
            .cmp(&a.updated_at)
            .then_with(|| a.id.cmp(&b.id))
    });
    v.into_iter()
        .take(SESSION_ROWS)
        .map(|a| {
            let r = row(st, &red, a, now);
            SessionRow {
                id: r.id,
                title: r.title,
                rel: r.rel,
                ago: r.ago,
            }
        })
        .collect()
}

/// Inspector height of the block (nothing when the session has none).
pub fn blocks(rows: &[SessionRow]) -> Vec<(crate::view::InspBlock, f32)> {
    if rows.is_empty() {
        return vec![];
    }
    vec![(
        crate::view::InspBlock::Artifacts,
        (34.0 + 18.0 + 28.0 * rows.len() as f32) * 1.04,
    )]
}

/// Put the block right after the pull requests (round 3 §3.4), before browser checks,
/// workflow results and the timeline.
pub fn insert_blocks(
    all: &mut Vec<(crate::view::InspBlock, f32)>,
    mine: Vec<(crate::view::InspBlock, f32)>,
) {
    use crate::view::InspBlock as B;
    let at = all
        .iter()
        .position(|b| {
            matches!(
                b.0,
                B::Narro(_) | B::Results(_) | B::Timeline(_) | B::TimelineNone
            )
        })
        .unwrap_or(all.len());
    all.splice(at..at, mine);
}

#[cfg(test)]
mod tests {
    use super::*;

    fn art(id: &str, published: bool, cloud: bool, at: i64, file: Option<&str>) -> Artifact {
        Artifact {
            id: id.into(),
            url: format!("https://claude.ai/code/artifact/{id}"),
            title: Some(format!("Title {id}")),
            published,
            session_id: Some("s-1".into()),
            cloud,
            local_file: file.map(str::to_string),
            updated_at: at,
        }
    }

    fn st() -> UiState {
        let mut st = UiState {
            profile: "work".into(),
            ..Default::default()
        };
        on_load(
            &mut st,
            Loaded {
                profile: "work".into(),
                rows: vec![
                    art("aaaaaaaa01", true, false, 900, Some("/tmp/x.md")),
                    art("bbbbbbbb02", false, true, 950, None),
                    art("cccccccc03", true, true, 100, None),
                    art("dddddddd04", false, false, 500, None),
                ],
                scanned_at: Some(940),
            },
        );
        st
    }

    #[test]
    fn newest_first_filtered_and_as_of() {
        let mut st = st();
        toggle(&mut st);
        let v = drawer(&st, 1_000).unwrap();
        let ids: Vec<_> = v.rows.iter().map(|r| r.id.as_str()).collect();
        assert_eq!(
            ids,
            ["bbbbbbbb02", "aaaaaaaa01", "dddddddd04", "cccccccc03"]
        );
        assert_eq!(v.as_of, "as of 1m ago");
        assert_eq!(v.note, NOTE);
        assert_eq!((v.rows[0].rel, v.rows[0].source), ("linked", "cloud"));
        assert_eq!(v.rows[0].ago, "<1m");
        key(&mut st, &KeyChord::plain("f"));
        let v = drawer(&st, 1_000).unwrap();
        assert_eq!(v.filter, "published");
        assert!(v.rows.iter().all(|r| r.rel == "published"));
        key(&mut st, &KeyChord::plain("f"));
        assert!(
            drawer(&st, 1_000)
                .unwrap()
                .rows
                .iter()
                .all(|r| r.rel == "linked")
        );
        assert_eq!(as_of(None, 5), "not scanned yet");
    }

    #[test]
    fn other_profile_rows_are_not_shown() {
        let mut st = st();
        st.profile = "personal".into();
        assert!(listed(&st).is_empty());
        assert!(session_rows(&st, "s-1", 1_000).is_empty());
        assert!(link_for(&st, "aaaaaaaa01").is_none());
    }

    #[test]
    fn keys_move_open_and_close() {
        let mut st = st();
        toggle(&mut st);
        assert_eq!(
            key(&mut st, &KeyChord::plain("enter")),
            Outcome::Go(Action::OpenArtifact("bbbbbbbb02".into()))
        );
        // Space on a row without quick look opens in the browser.
        assert_eq!(
            key(&mut st, &KeyChord::plain(" ")),
            Outcome::Go(Action::OpenArtifact("bbbbbbbb02".into()))
        );
        key(&mut st, &KeyChord::plain("j"));
        let o = key(&mut st, &KeyChord::plain(" "));
        assert!(matches!(o, Outcome::Read(ref a) if a.id == "aaaaaaaa01"));
        assert!(drawer(&st, 1_000).unwrap().quick.unwrap().loading);
        quick_loaded(&mut st, "aaaaaaaa01", Ok("one\ntwo\nthree".into()));
        let q = drawer(&st, 1_000).unwrap().quick.unwrap();
        assert_eq!((q.lines.len(), q.title.as_str()), (3, "Title aaaaaaaa01"));
        key(&mut st, &KeyChord::plain("j"));
        assert_eq!(drawer(&st, 1_000).unwrap().quick.unwrap().top, 1);
        key(&mut st, &KeyChord::plain("esc"));
        assert!(st.artifacts.quick.is_none() && st.artifacts.open);
        let shift_w = KeyChord {
            shift: true,
            ..KeyChord::plain("w")
        };
        key(&mut st, &shift_w);
        assert!(!st.artifacts.open);
    }

    #[test]
    fn g_goes_only_to_a_session_on_the_board() {
        let mut st = st();
        toggle(&mut st);
        assert_eq!(key(&mut st, &KeyChord::plain("g")), Outcome::None);
        assert!(st.toast.is_some());
        assert!(st.artifacts.open);
    }

    #[test]
    fn quick_look_only_for_published_local_text_files() {
        let ok = art("aaaaaaaa01", true, false, 1, Some("/a/b.md"));
        assert!(quick_ok(&ok));
        assert!(quick_ok(&Artifact {
            local_file: Some("/a/b.TXT".into()),
            ..ok.clone()
        }));
        for bad in [
            Artifact {
                published: false,
                ..ok.clone()
            },
            Artifact {
                cloud: true,
                ..ok.clone()
            },
            Artifact {
                local_file: Some("rel/b.md".into()),
                ..ok.clone()
            },
            Artifact {
                local_file: Some("/a/b.html".into()),
                ..ok.clone()
            },
            Artifact {
                local_file: None,
                ..ok.clone()
            },
        ] {
            assert!(!quick_ok(&bad), "{bad:?}");
        }
    }

    #[test]
    fn read_quick_look_bounds_and_cleans() {
        let d = std::env::temp_dir().join(format!("neil-ui-art-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&d);
        std::fs::create_dir_all(&d).unwrap();
        let f = d.join("notes.md");
        std::fs::write(
            &f,
            "# Title\n\tindented\x1b[31m red\ntoken ghp_aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa\n<script>x</script>\n",
        )
        .unwrap();
        let a = art("aaaaaaaa01", true, false, 1, Some(f.to_str().unwrap()));
        let t = read_quick_look(&a).unwrap();
        assert!(t.contains("    indented"), "{t}");
        assert!(!t.contains('\x1b') && !t.contains('\t'));
        assert!(!t.contains("ghp_aaaa"), "{t}");
        // text, escaped by the renderer
        assert!(t.contains("<script>"));
        std::fs::write(&f, vec![b'x'; QUICK_MAX as usize + 1]).unwrap();
        assert!(read_quick_look(&a).is_err());
        let dir = Artifact {
            local_file: Some(d.join("sub.md").to_str().unwrap().into()),
            ..a.clone()
        };
        std::fs::create_dir_all(d.join("sub.md")).unwrap();
        assert!(read_quick_look(&dir).is_err());
        #[cfg(unix)]
        {
            std::fs::write(d.join("real.txt"), "x").unwrap();
            std::os::unix::fs::symlink(d.join("real.txt"), d.join("link.txt")).unwrap();
            let link = Artifact {
                local_file: Some(d.join("link.txt").to_str().unwrap().into()),
                ..a.clone()
            };
            assert!(read_quick_look(&link).is_err());
        }
        let _ = std::fs::remove_dir_all(&d);
    }

    #[test]
    fn titles_are_redacted_one_line_and_bounded() {
        let mut st = st();
        st.artifacts.data.rows[0].title = Some(format!(
            "Report ghp_aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa\x1b[2J\nnext {}",
            "x".repeat(300)
        ));
        st.artifacts.data.rows[1].title = None;
        toggle(&mut st);
        let v = drawer(&st, 1_000).unwrap();
        let t = &v.rows.iter().find(|r| r.id == "aaaaaaaa01").unwrap().title;
        assert!(
            !t.contains("ghp_aaaa") && !t.contains('\x1b') && !t.contains('\n'),
            "{t}"
        );
        assert!(t.chars().count() <= TITLE_CHARS);
        // no title: the id
        assert_eq!(v.rows[0].title, "bbbbbbbb02");
    }

    #[test]
    fn links_are_rebuilt_artifact_urls_only() {
        assert!(ArtifactLink::new("https://claude.ai/code/artifact/abcdefgh12").is_some());
        assert!(ArtifactLink::new("https://claude.ai/artifact/abcdefgh12").is_some());
        for bad in [
            "http://claude.ai/artifact/abcdefgh12",
            "https://evil.example/artifact/abcdefgh12",
            "https://claude.ai/artifact/abcdefgh12?x=1",
            "javascript:alert(1)",
        ] {
            assert!(ArtifactLink::new(bad).is_none(), "{bad}");
        }
        let st = st();
        let (l, p) = link_for(&st, "aaaaaaaa01").unwrap();
        assert_eq!(
            (l.url().as_str(), p.as_str()),
            ("https://claude.ai/code/artifact/aaaaaaaa01", "work")
        );
        assert!(link_for(&st, "nope").is_none());
    }

    #[test]
    fn session_block_has_at_most_three_and_none_when_empty() {
        let st = st();
        let r = session_rows(&st, "s-1", 1_000);
        assert_eq!(r.len(), SESSION_ROWS);
        assert_eq!(r[0].id, "bbbbbbbb02");
        assert_eq!(blocks(&r).len(), 1);
        assert!(session_rows(&st, "s-2", 1_000).is_empty());
        assert!(blocks(&[]).is_empty());
    }

    #[test]
    fn block_sits_after_pull_requests() {
        use crate::view::InspBlock as B;
        let mut all = vec![
            (B::Session, 1.0),
            (B::Pr(0), 1.0),
            (B::Narro(0), 1.0),
            (B::Timeline(0), 1.0),
        ];
        insert_blocks(&mut all, vec![(B::Artifacts, 2.0)]);
        assert_eq!(all[2].0, B::Artifacts);
    }
}
