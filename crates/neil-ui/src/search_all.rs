//! Search everything from the palette: pull requests, Feed events, Diary summaries, topics
//! and learnings next to the commands and sessions. The pure part: a prepared document list
//! and its scoring. Loading the documents (a read connection) and running a query off the UI
//! thread is the shell's job (`gui::app`, `neil-desktop` `search_corpus`).
//!
//! A hit only names a view and a filter text ([`Action::OpenHit`]): Enter shows that view
//! narrowed to the hit. It never runs anything.
use crate::{
    keymap::Action,
    palette::{PaletteItem, subsequence, substring},
    registry::ViewId,
};

/// Longest query used (more is dropped); shortest that searches the corpus.
pub const MAX_QUERY: usize = 64;
pub const MIN_QUERY: usize = 2;
/// Hits kept (the palette shows a window of them).
pub const MAX_HITS: usize = 40;
/// Documents of one kind kept per load, so a huge history cannot make a query slow.
pub const MAX_DOCS: usize = 20_000;

/// What a document is; the palette tags the row with it.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Kind {
    Pr,
    Feed,
    Diary,
    Topic,
    Learning,
}

impl Kind {
    pub fn tag(self) -> &'static str {
        match self {
            Kind::Pr => "pr",
            Kind::Feed => "feed",
            Kind::Diary => "diary",
            Kind::Topic => "topic",
            Kind::Learning => "learning",
        }
    }
    pub fn view(self) -> ViewId {
        match self {
            Kind::Pr => ViewId::Prs,
            Kind::Feed => ViewId::Feed,
            Kind::Diary | Kind::Topic | Kind::Learning => ViewId::Diary,
        }
    }
}

/// One searchable thing, lowercased once when the corpus is built.
#[derive(Clone, Debug)]
pub struct Doc {
    pub kind: Kind,
    pub title: String,
    /// Quiet second column after the tag (`acme/api · open`).
    pub detail: String,
    /// The text the target view's filter is set to (what finds this row there).
    pub key: String,
    /// Unix seconds; newer wins between equal scores.
    pub ts: i64,
    hay: Vec<char>,
}

impl Doc {
    /// `extra` is searched but not shown (a long body).
    pub fn new(kind: Kind, title: &str, detail: &str, key: &str, ts: i64, extra: &str) -> Self {
        let clean = |t: &str| t.chars().filter(|c| !c.is_control()).collect::<String>();
        let (title, detail, key) = (clean(title), clean(detail), clean(key));
        let hay = format!("{title} {detail} {}", clean(extra))
            .to_lowercase()
            .chars()
            .take(600)
            .collect();
        Self {
            kind,
            title,
            detail,
            key,
            ts,
            hay,
        }
    }
}

/// Score of the query words against one document (`None` = a word did not match).
fn score_doc(words: &[Vec<char>], d: &Doc) -> Option<i32> {
    let mut total = 0;
    for w in words {
        total += substring(w, &d.hay).or_else(|| subsequence(w, &d.hay))?;
    }
    Some(total)
}

/// The best [`MAX_HITS`] documents for `query` as palette rows, best first (newer first
/// between equal scores). Empty for a query shorter than [`MIN_QUERY`] characters.
/// `cancelled` is polled between documents: a stale query stops early with what it has.
pub fn search(docs: &[Doc], query: &str, cancelled: &dyn Fn() -> bool) -> Vec<PaletteItem> {
    let q: String = query.chars().take(MAX_QUERY).collect();
    if q.trim().chars().count() < MIN_QUERY {
        return vec![];
    }
    let q = q.to_lowercase();
    let words: Vec<Vec<char>> = q.split_whitespace().map(|w| w.chars().collect()).collect();
    let mut hits: Vec<(i32, i64, usize)> = vec![];
    for (i, d) in docs.iter().enumerate() {
        if i % 512 == 0 && cancelled() {
            break;
        }
        if let Some(s) = score_doc(&words, d) {
            hits.push((s, d.ts, i));
        }
    }
    let by = |a: &(i32, i64, usize), b: &(i32, i64, usize)| b.0.cmp(&a.0).then(b.1.cmp(&a.1));
    if hits.len() > MAX_HITS {
        hits.select_nth_unstable_by(MAX_HITS, by);
        hits.truncate(MAX_HITS);
    }
    neil_core::sort::by(&mut *hits, by);
    hits.into_iter().map(|(_, _, i)| item(&docs[i])).collect()
}

fn item(d: &Doc) -> PaletteItem {
    let detail = if d.detail.is_empty() {
        d.kind.tag().to_string()
    } else {
        format!("{} · {}", d.kind.tag(), d.detail)
    };
    PaletteItem {
        label: d.title.clone(),
        detail,
        keys: None,
        action: Action::OpenHit(d.kind.view(), d.key.clone()),
        light: None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn docs() -> Vec<Doc> {
        vec![
            Doc::new(
                Kind::Pr,
                "Fix flaky login test",
                "acme/api #12",
                "acme/api #12",
                10,
                "",
            ),
            Doc::new(
                Kind::Feed,
                "review #482",
                "acme/web",
                "#482",
                30,
                "please rename the helper",
            ),
            Doc::new(
                Kind::Learning,
                "Run clippy before pushing",
                "learning",
                "clippy",
                20,
                "",
            ),
            Doc::new(
                Kind::Diary,
                "Login rewrite summary",
                "",
                "Login rewrite",
                40,
                "",
            ),
        ]
    }
    fn never() -> bool {
        false
    }

    #[test]
    fn short_queries_search_nothing() {
        assert!(search(&docs(), "", &never).is_empty());
        assert!(search(&docs(), " l ", &never).is_empty());
    }

    #[test]
    fn finds_across_kinds_and_tags_the_row() {
        let h = search(&docs(), "login", &never);
        // Substring hits come first (a loose subsequence may follow).
        assert!(h.len() >= 2);
        assert!(h[..2].iter().any(|i| i.detail.starts_with("pr · ")));
        assert!(h[..2].iter().any(|i| i.detail == "diary"));
    }

    #[test]
    fn body_text_matches_but_is_not_shown() {
        let h = search(&docs(), "rename helper", &never);
        assert_eq!(h.len(), 1);
        assert_eq!(h[0].label, "review #482");
        assert!(!h[0].detail.contains("rename"));
    }

    #[test]
    fn equal_scores_prefer_newer() {
        let d = vec![
            Doc::new(Kind::Pr, "same", "", "a", 1, ""),
            Doc::new(Kind::Pr, "same", "", "b", 9, ""),
        ];
        let h = search(&d, "same", &never);
        assert_eq!(h[0].action, Action::OpenHit(ViewId::Prs, "b".into()));
    }

    #[test]
    fn a_hit_only_navigates() {
        let h = search(&docs(), "clippy", &never);
        assert_eq!(h[0].action, Action::OpenHit(ViewId::Diary, "clippy".into()));
    }

    #[test]
    fn control_characters_are_dropped_and_cancel_stops_early() {
        let d = [Doc::new(Kind::Feed, "a\u{1b}[31mred", "", "k", 0, "")];
        assert_eq!(d[0].title, "a[31mred");
        let many: Vec<Doc> = (0..2000)
            .map(|i| Doc::new(Kind::Pr, "needle", "", &i.to_string(), i, ""))
            .collect();
        assert!(search(&many, "needle", &|| true).is_empty());
        assert_eq!(search(&many, "needle", &never).len(), MAX_HITS);
    }
}
