//! Pure diary model: timeline grouping, topic tree, topic paths, search and learning parsing.
use super::Entry;
use std::collections::BTreeMap;
use std::fmt;

/// A topic: an area (`parent == None`) or a topic inside an area.
#[derive(Clone, Debug, PartialEq, Default)]
pub struct Topic {
    pub id: i64,
    pub parent: Option<i64>,
    pub title: String,
    pub archived: bool,
}

/// A captured learning, rule or todo.
#[derive(Clone, Debug, PartialEq, Default)]
pub struct Learning {
    pub id: i64,
    pub session_id: Option<String>,
    pub topic_id: Option<i64>,
    /// `learning` | `rule` | `todo`.
    pub kind: String,
    pub text: String,
    /// `proposed` | `accepted` | `rejected`.
    pub status: String,
    /// `user` | `summariser`.
    pub origin: String,
    pub created_at: i64,
    pub decided_at: Option<i64>,
}

/// One local day of the timeline.
#[derive(Clone, Debug, PartialEq)]
pub struct Day {
    /// `YYYY-MM-DD` (local).
    pub key: String,
    /// `Wed 2 Dec`.
    pub label: String,
    /// Indices into the slice given to [`timeline`], newest first.
    pub entries: Vec<usize>,
}

/// One ISO week of the timeline.
#[derive(Clone, Debug, PartialEq)]
pub struct Week {
    /// `2026-W49` (ISO week-year and week).
    pub key: String,
    /// `WEEK 49`.
    pub label: String,
    /// Newest day first.
    pub days: Vec<Day>,
}

const WEEKDAYS: [&str; 7] = ["Mon", "Tue", "Wed", "Thu", "Fri", "Sat", "Sun"];
const MONTHS: [&str; 12] = [
    "Jan", "Feb", "Mar", "Apr", "May", "Jun", "Jul", "Aug", "Sep", "Oct", "Nov", "Dec",
];

/// Days since 1970-01-01 of a civil date (proleptic Gregorian).
fn days_from_civil(y: i64, m: i64, d: i64) -> i64 {
    let y = if m <= 2 { y - 1 } else { y };
    let era = y.div_euclid(400);
    let yoe = y - era * 400;
    let doy = (153 * ((m + 9) % 12) + 2) / 5 + d - 1;
    let doe = yoe * 365 + yoe / 4 - yoe / 100 + doy;
    era * 146_097 + doe - 719_468
}

/// Civil date `(year, month, day)` of a day count since 1970-01-01.
fn civil_from_days(z: i64) -> (i64, i64, i64) {
    let z = z + 719_468;
    let era = z.div_euclid(146_097);
    let doe = z - era * 146_097;
    let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let d = doy - (153 * mp + 2) / 5 + 1;
    let m = if mp < 10 { mp + 3 } else { mp - 9 };
    (yoe + era * 400 + i64::from(m <= 2), m, d)
}

/// Monday-based weekday (0 = Mon) of a day count (1970-01-01 was a Thursday).
fn weekday(days: i64) -> i64 {
    (days + 3).rem_euclid(7)
}

/// ISO 8601 `(week-year, week)` of a day count.
fn iso_week(days: i64) -> (i64, i64) {
    let thursday = days - weekday(days) + 3;
    let (year, _, _) = civil_from_days(thursday);
    (year, (thursday - days_from_civil(year, 1, 1)) / 7 + 1)
}

/// Entry indices ordered newest first (ties by id).
fn sort_newest(idx: &mut [usize], entries: &[Entry]) {
    crate::sort::by(&mut *idx, |&a, &b| {
        entries[b]
            .created_at
            .cmp(&entries[a].created_at)
            .then_with(|| entries[a].id.cmp(&entries[b].id))
    });
}

/// Groups entries by local day and ISO week, newest first; archived entries are included.
pub fn timeline(entries: &[Entry], offset: i32) -> Vec<Week> {
    let mut idx: Vec<usize> = (0..entries.len()).collect();
    sort_newest(&mut idx, entries);
    let mut weeks: Vec<Week> = vec![];
    for i in idx {
        let days = (entries[i].created_at + i64::from(offset)).div_euclid(86_400);
        let (y, m, d) = civil_from_days(days);
        let key = format!("{y:04}-{m:02}-{d:02}");
        let (wy, wn) = iso_week(days);
        let wkey = format!("{wy}-W{wn:02}");
        if weeks.last().is_none_or(|w| w.key != wkey) {
            weeks.push(Week {
                key: wkey,
                label: format!("WEEK {wn:02}"),
                days: vec![],
            });
        }
        let week = weeks.last_mut().expect("week pushed above");
        if week.days.last().is_none_or(|x| x.key != key) {
            let label = format!(
                "{} {d} {}",
                WEEKDAYS[weekday(days) as usize],
                MONTHS[m as usize - 1]
            );
            week.days.push(Day {
                key,
                label,
                entries: vec![],
            });
        }
        week.days
            .last_mut()
            .expect("day pushed above")
            .entries
            .push(i);
    }
    weeks
}

/// Why a topic path was rejected.
#[derive(Debug, PartialEq)]
pub enum PathError {
    /// The path or one of its parts is empty.
    Empty,
    /// More than `area / topic`.
    TooDeep,
}

impl fmt::Display for PathError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            PathError::Empty => f.write_str("topic name is empty"),
            PathError::TooDeep => f.write_str("topics go at most two levels deep (area / topic)"),
        }
    }
}

impl std::error::Error for PathError {}

const TITLE_MAX: usize = 60;

/// Trims, collapses inner whitespace runs and caps at [`TITLE_MAX`] chars.
fn clean_title(s: &str) -> String {
    let joined = s.split_whitespace().collect::<Vec<_>>().join(" ");
    joined.chars().take(TITLE_MAX).collect()
}

/// Parses `area` or `area / topic` into cleaned titles.
pub fn parse_topic_path(s: &str) -> Result<(String, Option<String>), PathError> {
    let parts: Vec<String> = s.split('/').map(clean_title).collect();
    if parts.iter().any(String::is_empty) {
        return Err(PathError::Empty);
    }
    let mut it = parts.into_iter();
    let area = it.next().ok_or(PathError::Empty)?;
    let topic = it.next();
    if it.next().is_some() {
        return Err(PathError::TooDeep);
    }
    Ok((area, topic))
}

/// A topic and the entries assigned to it.
#[derive(Clone, Debug, PartialEq)]
pub struct TopicNode {
    pub topic: Topic,
    pub entries: Vec<usize>,
}

/// An area with its directly assigned entries and its topics.
#[derive(Clone, Debug, PartialEq)]
pub struct Area {
    pub topic: Topic,
    /// Entries assigned directly to the area.
    pub entries: Vec<usize>,
    pub children: Vec<TopicNode>,
}

/// Areas (with children) plus the "No topic" entries grouped by repo.
type Tree = (Vec<Area>, Vec<(String, Vec<usize>)>);

fn by_title(a: &Topic, b: &Topic) -> std::cmp::Ordering {
    a.title
        .to_lowercase()
        .cmp(&b.title.to_lowercase())
        .then(a.id.cmp(&b.id))
}

/// Builds the area → topic tree with entries, and the no-topic entries grouped by repo.
pub fn topics_tree(topics: &[Topic], entries: &[Entry]) -> Tree {
    let live = |id: i64| topics.iter().any(|t| t.id == id && !t.archived);
    let mut idx: Vec<usize> = (0..entries.len()).collect();
    sort_newest(&mut idx, entries);
    let mut by_topic: BTreeMap<i64, Vec<usize>> = BTreeMap::new();
    let mut by_repo: BTreeMap<String, Vec<usize>> = BTreeMap::new();
    for i in idx {
        match entries[i].topic.filter(|&t| live(t)) {
            Some(t) => by_topic.entry(t).or_default().push(i),
            None => {
                let repo = entries[i].repo.clone().filter(|r| !r.is_empty());
                by_repo
                    .entry(repo.unwrap_or_else(|| "(no repo)".into()))
                    .or_default()
                    .push(i);
            }
        }
    }
    let mut areas: Vec<&Topic> = topics
        .iter()
        .filter(|t| t.parent.is_none() && !t.archived)
        .collect();
    crate::sort::by(&mut *areas, |a, b| by_title(a, b));
    let areas = areas
        .into_iter()
        .map(|a| {
            let mut kids: Vec<&Topic> = topics
                .iter()
                .filter(|t| t.parent == Some(a.id) && !t.archived)
                .collect();
            crate::sort::by(&mut *kids, |a, b| by_title(a, b));
            Area {
                topic: a.clone(),
                entries: by_topic.remove(&a.id).unwrap_or_default(),
                children: kids
                    .into_iter()
                    .map(|k| TopicNode {
                        topic: k.clone(),
                        entries: by_topic.remove(&k.id).unwrap_or_default(),
                    })
                    .collect(),
            }
        })
        .collect();
    let mut none: Vec<_> = by_repo.into_iter().collect();
    crate::sort::by_key(&mut *none, |(r, _)| r == "(no repo)"); // stable: "(no repo)" last
    (areas, none)
}

/// `area / topic` (or `area`) of a topic id.
pub fn topic_path(topics: &[Topic], id: i64) -> Option<String> {
    let t = topics.iter().find(|t| t.id == id)?;
    match t.parent.and_then(|p| topics.iter().find(|x| x.id == p)) {
        Some(a) => Some(format!("{} / {}", a.title, t.title)),
        None => Some(t.title.clone()),
    }
}

/// The area id of a topic (itself when it is an area).
pub fn area_of(topics: &[Topic], id: i64) -> Option<i64> {
    let t = topics.iter().find(|t| t.id == id)?;
    Some(t.parent.unwrap_or(t.id))
}

fn has(hay: &str, needle_lc: &str) -> bool {
    hay.to_lowercase().contains(needle_lc)
}

/// Case-insensitive search over title, repo, PR titles, note, summary and topic path.
pub fn matches_entry(e: &Entry, topics: &[Topic], q: &str) -> bool {
    let q = q.to_lowercase();
    if q.is_empty() {
        return true;
    }
    let path = e.topic.and_then(|t| topic_path(topics, t));
    [
        Some(&e.title),
        e.repo.as_ref(),
        e.note.as_ref(),
        e.summary.as_ref(),
        path.as_ref(),
    ]
    .into_iter()
    .flatten()
    .chain(&e.pr_titles)
    .any(|s| has(s, &q))
}

/// Case-insensitive search over text, kind and status.
pub fn learning_matches(l: &Learning, q: &str) -> bool {
    let q = q.to_lowercase();
    [&l.text, &l.kind, &l.status]
        .into_iter()
        .any(|s| has(s, &q))
}

const LEARNING_MAX: usize = 500;

/// Splits an optional `rule:` / `todo:` / `learning:` prefix off a captured line.
pub fn parse_learning(s: &str) -> (String, String) {
    let s = s.trim();
    let (mut kind, mut text) = ("learning", s);
    for k in ["rule", "todo", "learning"] {
        let n = k.len();
        if s.len() > n
            && s.is_char_boundary(n)
            && s[..n].eq_ignore_ascii_case(k)
            && let Some(rest) = s[n..].strip_prefix(':')
        {
            (kind, text) = (k, rest);
            break;
        }
    }
    (
        kind.into(),
        text.trim().chars().take(LEARNING_MAX).collect(),
    )
}
