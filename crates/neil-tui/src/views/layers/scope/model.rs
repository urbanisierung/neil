//! The pure model of the first-run scope wizard: which repositories Neil may touch.
//!
//! No I/O and no terminal types: the layer (`scope/mod.rs`) feeds it [`Key`]s and loaded
//! candidates, and reads [`Model::rows`] and [`Model::edits`]. Patterns are checked with the
//! same rule as the config validator (`cloud_discovery::valid_scope`), so what the wizard
//! writes always loads.

use neil_core::cloud_discovery::valid_scope;
use neil_core::config::profile::path_ok;
use neil_core::onboard::write::Edits;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Step {
    #[default]
    Allow,
    Deny,
    WorkDirs,
    Review,
}

impl Step {
    pub const ALL: [Step; 4] = [Step::Allow, Step::Deny, Step::WorkDirs, Step::Review];

    pub fn title(self) -> &'static str {
        match self {
            Step::Allow => "Allow",
            Step::Deny => "Deny",
            Step::WorkDirs => "Work folders",
            Step::Review => "Review",
        }
    }

    fn next(self) -> Option<Step> {
        match self {
            Step::Allow => Some(Step::Deny),
            Step::Deny => Some(Step::WorkDirs),
            Step::WorkDirs => Some(Step::Review),
            Step::Review => None,
        }
    }

    fn prev(self) -> Option<Step> {
        match self {
            Step::Allow => None,
            Step::Deny => Some(Step::Allow),
            Step::WorkDirs => Some(Step::Deny),
            Step::Review => Some(Step::WorkDirs),
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Source {
    Local,
    Gh,
}

impl Source {
    pub fn label(self) -> &'static str {
        match self {
            Source::Local => "local",
            Source::Gh => "gh",
        }
    }
}

/// One repository the machine or GitHub knows.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Cand {
    pub slug: String,
    pub source: Source,
    pub allow: bool,
    pub deny: bool,
}

/// A key the model reads (the layer maps terminal keys to these).
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Key {
    Up,
    Down,
    Space,
    Enter,
    Backspace,
    Left,
    Esc,
    /// `Ctrl+S`.
    Save,
    Char(char),
}

/// What a key asks of the layer.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Out {
    Nothing,
    /// "For now": close and remember it.
    Skip,
    /// Write the edits.
    Write,
}

/// One row of the list of the current step.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Row {
    pub label: String,
    pub checked: bool,
    pub tag: &'static str,
}

#[derive(Clone, Debug, Default)]
pub struct Model {
    pub step: Step,
    pub cands: Vec<Cand>,
    pub allow_free: Vec<String>,
    /// Excluded patterns, without the `!`.
    pub deny_free: Vec<String>,
    /// The selected work folders.
    pub work_dirs: Vec<String>,
    /// Work folders to offer (found ones and typed ones).
    pub dir_cands: Vec<String>,
    pub input: String,
    /// Row of the list of the current step.
    pub cursor: usize,
    /// Keys type into `input`.
    pub typing: bool,
    /// Why the last entry was refused, shown under the box.
    pub error: Option<String>,
    pub loading_local: bool,
    pub loading_gh: bool,
    /// `gh` gave nothing (missing, or not signed in).
    pub gh_missing: bool,
    /// Why the last write failed (the layer stays open).
    pub write_error: Option<String>,
    pub writing: bool,
}

pub fn bad_pattern(raw: &str) -> String {
    format!("{raw:?} is not owner/*, owner/name or ! before either")
}

impl Model {
    /// A model with the loads pending.
    pub fn loading() -> Self {
        Self {
            loading_local: true,
            loading_gh: true,
            ..Self::default()
        }
    }

    // ---- loading -------------------------------------------------------------------------

    /// Adds repositories as they arrive; known slugs (any case) are kept, a local one
    /// upgrades the source of a GitHub one.
    pub fn add_cands<I: IntoIterator<Item = String>>(&mut self, slugs: I, source: Source) {
        for s in slugs {
            match self
                .cands
                .iter_mut()
                .find(|c| c.slug.eq_ignore_ascii_case(&s))
            {
                Some(c) => {
                    if source == Source::Local {
                        c.source = Source::Local;
                    }
                }
                None => self.cands.push(Cand {
                    slug: s,
                    source,
                    allow: false,
                    deny: false,
                }),
            }
        }
        self.clamp();
    }

    pub fn add_dirs<I: IntoIterator<Item = String>>(&mut self, dirs: I) {
        for d in dirs {
            if !self.dir_cands.contains(&d) {
                self.dir_cands.push(d);
            }
        }
        self.clamp();
    }

    // ---- reading -------------------------------------------------------------------------

    pub fn rows(&self) -> Vec<Row> {
        match self.step {
            Step::Allow => self
                .allow_free
                .iter()
                .map(|p| Row {
                    label: p.clone(),
                    checked: true,
                    tag: "pattern",
                })
                .chain(self.cands.iter().map(|c| Row {
                    label: c.slug.clone(),
                    checked: c.allow,
                    tag: c.source.label(),
                }))
                .collect(),
            Step::Deny => self
                .deny_free
                .iter()
                .map(|p| Row {
                    label: format!("!{p}"),
                    checked: true,
                    tag: "pattern",
                })
                .chain(self.cands.iter().map(|c| Row {
                    label: c.slug.clone(),
                    checked: c.deny,
                    tag: c.source.label(),
                }))
                .collect(),
            Step::WorkDirs => self
                .dir_cands
                .iter()
                .map(|d| Row {
                    label: d.clone(),
                    checked: self.work_dirs.contains(d),
                    tag: "folder",
                })
                .collect(),
            Step::Review => vec![],
        }
    }

    /// The allow list: free patterns, then the checked candidates.
    pub fn allows(&self) -> Vec<String> {
        let mut v: Vec<String> = Vec::new();
        let all = self.allow_free.iter().cloned().chain(
            self.cands
                .iter()
                .filter(|c| c.allow)
                .map(|c| c.slug.clone()),
        );
        for s in all {
            if !v.iter().any(|x| x.eq_ignore_ascii_case(&s)) {
                v.push(s);
            }
        }
        v
    }

    /// The excluded patterns (without the `!`).
    pub fn denies(&self) -> Vec<String> {
        let mut v: Vec<String> = Vec::new();
        let all = self
            .deny_free
            .iter()
            .cloned()
            .chain(self.cands.iter().filter(|c| c.deny).map(|c| c.slug.clone()));
        for s in all {
            if !v.iter().any(|x| x.eq_ignore_ascii_case(&s)) {
                v.push(s);
            }
        }
        v
    }

    /// `profiles.<p>.repos` and `.cloud_scope` (allows, then `!denies`; only excludes means
    /// everything else) and `.work_dirs`; a key with nothing selected is left out.
    pub fn edits(&self, profile: &str) -> Edits {
        let mut list: Vec<String> = self.allows();
        list.extend(self.denies().into_iter().map(|d| format!("!{d}")));
        let arr =
            |v: &[String]| toml::Value::Array(v.iter().cloned().map(toml::Value::String).collect());
        let mut e = Edits::default();
        if !list.is_empty() {
            e.sets
                .push((format!("profiles.{profile}.repos"), arr(&list)));
            e.sets
                .push((format!("profiles.{profile}.cloud_scope"), arr(&list)));
        }
        if !self.work_dirs.is_empty() {
            e.sets.push((
                format!("profiles.{profile}.work_dirs"),
                arr(&self.work_dirs),
            ));
        }
        e
    }

    /// Nothing is selected: confirming writes nothing.
    pub fn is_empty(&self) -> bool {
        self.edits("p").sets.is_empty()
    }

    fn clamp(&mut self) {
        let n = self.rows().len();
        self.cursor = self.cursor.min(n.saturating_sub(1));
    }

    // ---- keys ----------------------------------------------------------------------------

    pub fn key(&mut self, k: Key) -> Out {
        if self.writing {
            return Out::Nothing;
        }
        if self.typing {
            return self.key_typing(k);
        }
        self.write_error = None;
        match k {
            Key::Up => self.cursor = self.cursor.saturating_sub(1),
            Key::Down => {
                let n = self.rows().len();
                if self.cursor + 1 < n {
                    self.cursor += 1;
                }
            }
            Key::Space => self.toggle(),
            Key::Enter => {
                if self.step == Step::Review {
                    return self.confirm();
                }
                self.go(self.step.next());
            }
            Key::Backspace | Key::Left => self.go(self.step.prev()),
            Key::Esc => return Out::Skip,
            Key::Save => return self.confirm(),
            Key::Char('s') => return Out::Skip,
            Key::Char('/') if self.step != Step::Review => self.begin(""),
            Key::Char('!') if self.step != Step::Review => self.begin("!"),
            Key::Char(c) if self.step != Step::Review && !c.is_control() && c != ' ' => {
                self.begin(&c.to_string());
            }
            Key::Char(_) => {}
        }
        Out::Nothing
    }

    fn confirm(&mut self) -> Out {
        if self.is_empty() {
            Out::Skip
        } else {
            Out::Write
        }
    }

    fn go(&mut self, s: Option<Step>) {
        if let Some(s) = s {
            self.step = s;
            self.cursor = 0;
            self.error = None;
        }
    }

    fn begin(&mut self, first: &str) {
        self.typing = true;
        self.input = first.to_string();
        self.error = None;
    }

    fn key_typing(&mut self, k: Key) -> Out {
        match k {
            Key::Esc => {
                self.typing = false;
                self.input.clear();
                self.error = None;
            }
            Key::Backspace => {
                self.input.pop();
                if self.input.is_empty() {
                    self.typing = false;
                }
                self.error = None;
            }
            Key::Enter => self.commit(),
            Key::Save => {
                self.typing = false;
                self.input.clear();
                return self.confirm();
            }
            Key::Char(c) if !c.is_control() => {
                self.input.push(c);
                self.error = None;
            }
            Key::Space => {}
            _ => {}
        }
        Out::Nothing
    }

    /// Pasted text goes into the box (a paste starts one).
    pub fn paste(&mut self, s: &str) {
        if self.step == Step::Review || self.writing {
            return;
        }
        let clean: String = s.chars().filter(|c| !c.is_control()).collect();
        let clean = clean.trim();
        if clean.is_empty() {
            return;
        }
        if !self.typing {
            self.begin("");
        }
        self.input.push_str(clean);
        self.error = None;
    }

    fn commit(&mut self) {
        let raw = self.input.trim().to_string();
        if raw.is_empty() {
            self.typing = false;
            self.input.clear();
            return;
        }
        if self.step == Step::WorkDirs {
            if !path_ok(&raw) {
                self.error = Some(format!("{raw:?} must be an absolute path or start with ~/"));
                return;
            }
            if !self.dir_cands.contains(&raw) {
                self.dir_cands.push(raw.clone());
            }
            if !self.work_dirs.contains(&raw) {
                self.work_dirs.push(raw);
            }
        } else {
            let (excl, body) = match raw.strip_prefix('!') {
                Some(b) => (true, b),
                None => (self.step == Step::Deny, raw.as_str()),
            };
            if body.starts_with('!') || !valid_scope(body) {
                self.error = Some(bad_pattern(&raw));
                return;
            }
            let list = if excl {
                &mut self.deny_free
            } else {
                &mut self.allow_free
            };
            if !list.iter().any(|x| x.eq_ignore_ascii_case(body)) {
                list.push(body.to_string());
            }
        }
        self.typing = false;
        self.input.clear();
        self.error = None;
        self.cursor = 0;
    }

    fn toggle(&mut self) {
        let i = self.cursor;
        match self.step {
            Step::Allow => {
                if i < self.allow_free.len() {
                    self.allow_free.remove(i);
                } else if let Some(c) = self.cands.get_mut(i - self.allow_free.len()) {
                    c.allow = !c.allow;
                    if c.allow {
                        c.deny = false;
                    }
                }
            }
            Step::Deny => {
                if i < self.deny_free.len() {
                    self.deny_free.remove(i);
                } else if let Some(c) = self.cands.get_mut(i - self.deny_free.len()) {
                    c.deny = !c.deny;
                    if c.deny {
                        c.allow = false;
                    }
                }
            }
            Step::WorkDirs => {
                if let Some(d) = self.dir_cands.get(i).cloned() {
                    match self.work_dirs.iter().position(|x| *x == d) {
                        Some(p) => {
                            self.work_dirs.remove(p);
                        }
                        None => self.work_dirs.push(d),
                    }
                }
            }
            Step::Review => {}
        }
        self.clamp();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn demo() -> Model {
        let mut m = Model::loading();
        m.add_cands(
            ["acme/api", "acme/web", "demo/tools"].map(String::from),
            Source::Local,
        );
        m.add_cands(["acme/infra", "acme/web"].map(String::from), Source::Gh);
        m.add_dirs(["~/src".to_string(), "~/work".to_string()]);
        m
    }

    fn typed(m: &mut Model, s: &str) {
        for c in s.chars() {
            m.key(Key::Char(c));
        }
    }

    #[test]
    fn candidates_merge_without_duplicates_and_local_wins() {
        let m = demo();
        assert_eq!(m.cands.len(), 4);
        let web = m.cands.iter().find(|c| c.slug == "acme/web").unwrap();
        assert_eq!(web.source, Source::Local);
    }

    #[test]
    fn space_toggles_and_allow_deny_exclude_each_other() {
        let mut m = demo();
        m.key(Key::Space);
        assert!(m.cands[0].allow);
        m.key(Key::Enter);
        assert_eq!(m.step, Step::Deny);
        m.key(Key::Space);
        assert!(m.cands[0].deny && !m.cands[0].allow);
        m.key(Key::Space);
        assert!(!m.cands[0].deny);
    }

    #[test]
    fn free_patterns_validate_inline() {
        let mut m = demo();
        typed(&mut m, "/acme/*");
        assert!(m.typing);
        m.key(Key::Enter);
        assert_eq!(m.allow_free, ["acme/*"]);
        assert!(!m.typing && m.error.is_none());
        typed(&mut m, "nonsense");
        m.key(Key::Enter);
        assert!(m.typing);
        assert!(m.error.as_deref().unwrap().contains("owner/*"));
        // Typing again clears the message; Esc cancels the box, not the wizard.
        m.key(Key::Char('x'));
        assert!(m.error.is_none());
        assert_eq!(m.key(Key::Esc), Out::Nothing);
        assert!(!m.typing);
    }

    #[test]
    fn bang_excludes_anywhere_and_deny_step_excludes_plain_patterns() {
        let mut m = demo();
        typed(&mut m, "!demo/*");
        m.key(Key::Enter);
        assert_eq!(m.deny_free, ["demo/*"]);
        assert!(m.allow_free.is_empty());
        typed(&mut m, "!!demo/x");
        m.key(Key::Enter);
        assert!(m.error.is_some());
        m.key(Key::Esc);
        m.key(Key::Enter);
        assert_eq!(m.step, Step::Deny);
        typed(&mut m, "/acme/old");
        m.key(Key::Enter);
        assert_eq!(m.deny_free, ["demo/*", "acme/old"]);
    }

    #[test]
    fn enter_walks_forward_and_backspace_or_left_back() {
        let mut m = demo();
        for s in [Step::Deny, Step::WorkDirs, Step::Review] {
            m.key(Key::Enter);
            assert_eq!(m.step, s);
        }
        m.key(Key::Backspace);
        assert_eq!(m.step, Step::WorkDirs);
        m.key(Key::Left);
        assert_eq!(m.step, Step::Deny);
    }

    #[test]
    fn skip_keys() {
        let mut m = demo();
        assert_eq!(m.key(Key::Char('s')), Out::Skip);
        assert_eq!(m.key(Key::Esc), Out::Skip);
        // Inside the box `s` is a letter.
        typed(&mut m, "/s");
        assert_eq!(m.input, "s");
    }

    #[test]
    fn work_dirs_take_typed_paths_and_refuse_relative_ones() {
        let mut m = demo();
        m.key(Key::Enter);
        m.key(Key::Enter);
        m.key(Key::Space);
        assert_eq!(m.work_dirs, ["~/src"]);
        typed(&mut m, "/rel/dir");
        m.key(Key::Enter);
        assert!(m.error.as_deref().unwrap().contains("absolute"));
        m.key(Key::Esc);
        typed(&mut m, "/~/code");
        m.key(Key::Enter);
        assert_eq!(m.work_dirs, ["~/src", "~/code"]);
    }

    #[test]
    fn confirm_writes_only_when_something_is_selected() {
        let mut m = demo();
        m.step = Step::Review;
        assert_eq!(m.key(Key::Enter), Out::Skip);
        m.step = Step::Allow;
        m.key(Key::Space);
        assert_eq!(m.key(Key::Save), Out::Write);
        m.step = Step::Review;
        assert_eq!(m.key(Key::Enter), Out::Write);
    }

    #[test]
    fn edits_list_allows_then_denies() {
        let mut m = demo();
        m.key(Key::Space); // acme/api
        typed(&mut m, "/demo/*");
        m.key(Key::Enter);
        m.step = Step::Deny;
        m.cursor = 1; // acme/web (row 0 is the free list: none yet)
        m.key(Key::Space);
        typed(&mut m, "/acme/old");
        m.key(Key::Enter);
        let e = m.edits("work");
        let get = |k: &str| {
            e.sets
                .iter()
                .find(|(p, _)| p == k)
                .map(|(_, v)| v.to_string())
        };
        let want = r#"["demo/*", "acme/api", "!acme/old", "!acme/web"]"#;
        assert_eq!(get("profiles.work.repos").as_deref(), Some(want));
        assert_eq!(get("profiles.work.cloud_scope").as_deref(), Some(want));
        assert!(get("profiles.work.work_dirs").is_none());
    }

    #[test]
    fn only_denies_list_only_excludes_and_nothing_omits_keys() {
        let mut m = demo();
        assert!(m.edits("p").sets.is_empty());
        m.deny_free.push("acme/old".into());
        let e = m.edits("p");
        assert_eq!(e.sets[0].1.to_string(), r#"["!acme/old"]"#);
    }

    #[test]
    fn paste_starts_a_box_and_review_ignores_text() {
        let mut m = demo();
        m.paste("acme/*\n");
        assert!(m.typing);
        assert_eq!(m.input, "acme/*");
        m.key(Key::Esc);
        m.step = Step::Review;
        m.key(Key::Char('x'));
        assert!(!m.typing);
    }
}
