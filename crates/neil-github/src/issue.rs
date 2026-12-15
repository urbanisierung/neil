//! Issues: the list and one issue as `gh issue` reports them, read-only. Titles and bodies pass
//! the redactor; nothing here writes to GitHub.
use crate::pr_watch::clean_title;
use neil_core::RepoSlug;
use neil_core::kind::{ItemState, MAX_ITEM_FACTS, State};
use neil_runner::{Exec, Redactor, Runner, Shape};
use neil_storage::{PrMatch, PrSubRow};
use serde_json::Value;

/// Longest body kept, in characters.
pub const MAX_BODY: usize = 4000;
/// Most body lines shown as facts.
pub const BODY_LINES: usize = 20;

/// One row of the issue list.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct IssueLine {
    pub number: u64,
    pub title: String,
    /// Assigned to the signed-in user.
    pub mine: bool,
}

/// One issue, cleaned and redacted.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct IssueView {
    pub number: u64,
    pub title: String,
    pub url: String,
    pub state: State,
    /// `completed`, `not planned` or empty.
    pub reason: String,
    pub labels: Vec<String>,
    pub assignees: Vec<String>,
    /// Numbers of the PRs that close this issue.
    pub linked: Vec<u64>,
    pub comments: usize,
    pub updated: String,
    pub body: String,
}

fn names(v: &Value, key: &str) -> Vec<String> {
    v.as_array()
        .map(|a| {
            a.iter()
                .filter_map(|x| x[key].as_str().map(str::to_string))
                .collect()
        })
        .unwrap_or_default()
}

/// Rows of `gh issue list` JSON, the user's own first (stable otherwise).
pub fn parse_list(json: &str, red: &Redactor, me: Option<&str>) -> Result<Vec<IssueLine>, String> {
    let rows: Vec<Value> =
        serde_json::from_str(json).map_err(|_| "unreadable issue list".to_string())?;
    let mut out: Vec<IssueLine> = rows
        .iter()
        .filter_map(|v| {
            let number = v["number"].as_u64().unwrap_or(0);
            if number == 0 {
                return None;
            }
            let mine = me.is_some_and(|m| {
                names(&v["assignees"], "login")
                    .iter()
                    .any(|a| a.eq_ignore_ascii_case(m))
            });
            Some(IssueLine {
                number,
                title: clean_title(v["title"].as_str().unwrap_or_default(), red),
                mine,
            })
        })
        .collect();
    out.sort_by_key(|l| !l.mine);
    Ok(out)
}

/// One issue from `gh issue view` JSON.
pub fn parse_view(json: &str, red: &Redactor) -> Result<IssueView, String> {
    let v: Value = serde_json::from_str(json).map_err(|_| "unreadable issue".to_string())?;
    let number = v["number"].as_u64().unwrap_or(0);
    if number == 0 {
        return Err("unreadable issue".into());
    }
    let (state, reason) = match v["state"].as_str().unwrap_or_default() {
        "OPEN" => (State::Open, ""),
        "CLOSED" if v["stateReason"].as_str() == Some("NOT_PLANNED") => {
            (State::Closed, "not planned")
        }
        "CLOSED" => (State::Done, "completed"),
        _ => (State::Unknown, ""),
    };
    let body: String = red
        .redact(v["body"].as_str().unwrap_or_default())
        .chars()
        .filter(|c| *c == '\n' || !c.is_control())
        .take(MAX_BODY)
        .collect();
    Ok(IssueView {
        number,
        title: clean_title(v["title"].as_str().unwrap_or_default(), red),
        url: v["url"].as_str().unwrap_or_default().to_string(),
        state,
        reason: reason.into(),
        labels: names(&v["labels"], "name")
            .iter()
            .map(|l| clean_title(l, red))
            .collect(),
        assignees: names(&v["assignees"], "login")
            .iter()
            .map(|l| clean_title(l, red))
            .collect(),
        linked: v["closedByPullRequestsReferences"]
            .as_array()
            .map(|a| a.iter().filter_map(|x| x["number"].as_u64()).collect())
            .unwrap_or_default(),
        comments: v["comments"].as_array().map_or(0, Vec::len),
        updated: v["updatedAt"].as_str().unwrap_or_default().to_string(),
        body,
    })
}

/// The issue as an activity state. The `comments` fact is always present.
pub fn as_item(v: &IssueView, read_at: i64) -> ItemState {
    let plural = |n: usize, one: &str| format!("{n} {one}{}", if n == 1 { "" } else { "s" });
    let mut parts = vec![];
    if v.comments > 0 {
        parts.push(plural(v.comments, "comment"));
    }
    if !v.linked.is_empty() {
        parts.push(plural(v.linked.len(), "linked PR"));
    }
    let text = if parts.is_empty() {
        "no comments".to_string()
    } else {
        parts.join(" · ")
    };
    let mut facts: Vec<(String, String)> = vec![];
    if !v.labels.is_empty() {
        facts.push(("labels".into(), v.labels.join(", ")));
    }
    if !v.assignees.is_empty() {
        facts.push(("assignees".into(), v.assignees.join(", ")));
    }
    if !v.linked.is_empty() {
        let l: Vec<String> = v.linked.iter().map(|n| format!("#{n}")).collect();
        facts.push(("linked PRs".into(), l.join(" ")));
    }
    facts.push(("comments".into(), v.comments.to_string()));
    let room = MAX_ITEM_FACTS.saturating_sub(facts.len());
    facts.extend(
        v.body
            .lines()
            .map(str::trim_end)
            .filter(|l| !l.trim().is_empty())
            .take(BODY_LINES.min(room))
            .map(|l| ("body".to_string(), l.to_string())),
    );
    ItemState {
        state: v.state,
        needs: false,
        text,
        url: Some(v.url.clone()).filter(|u| u.starts_with("https://")),
        facts,
        read_at,
    }
    .clean()
}

/// A plain prompt for a session about the issue. The body is already redacted and capped.
pub fn brief(v: &IssueView) -> String {
    format!("{}\n{}\n\n{}", v.title, v.url, v.body)
}

fn describe(e: &neil_runner::RunnerError) -> String {
    let d = crate::pr_subs::describe(e);
    if d == "could not list pull requests" {
        "could not read issues".into()
    } else {
        d
    }
}

/// Reads one issue.
pub async fn view<E: Exec>(
    runner: &Runner<E>,
    red: &Redactor,
    repo: &RepoSlug,
    number: u64,
) -> Result<IssueView, String> {
    let o = runner
        .run(Shape::GhIssueView {
            repo: repo.clone(),
            number,
        })
        .await
        .map_err(|e| describe(&e))?;
    parse_view(&o.stdout, red)
}

/// Lists the open issues of `repo` (the user's own first when `me` is known).
pub async fn list<E: Exec>(
    runner: &Runner<E>,
    red: &Redactor,
    repo: &RepoSlug,
    me: Option<&str>,
) -> Result<Vec<IssueLine>, String> {
    let o = runner
        .run(Shape::GhIssueList {
            repo: repo.clone(),
            assigned_to_me: false,
        })
        .await
        .map_err(|e| describe(&e))?;
    parse_list(&o.stdout, red, me)
}

/// Whether the list row belongs to the subscription's repository (by address) and carries
/// its label, when one is set.
pub fn row_passes(sub: &PrSubRow, v: &Value) -> bool {
    let n = v["number"].as_u64().unwrap_or(0);
    if n == 0
        || v["url"].as_str().map(str::to_lowercase)
            != Some(format!("https://github.com/{}/issues/{n}", sub.repo).to_lowercase())
    {
        return false;
    }
    sub.label.is_empty()
        || names(&v["labels"], "name")
            .iter()
            .any(|l| l.eq_ignore_ascii_case(&sub.label))
}

/// One poll of an `assigned` subscription: the open issues assigned to the user.
pub async fn poll_assigned<E: Exec>(
    runner: &Runner<E>,
    red: &Redactor,
    sub: &PrSubRow,
) -> Result<Vec<PrMatch>, String> {
    let repo: RepoSlug = sub
        .repo
        .parse()
        .map_err(|_| "invalid repository".to_string())?;
    let o = runner
        .run(Shape::GhIssueList {
            repo,
            assigned_to_me: true,
        })
        .await
        .map_err(|e| describe(&e))?;
    let rows: Vec<Value> =
        serde_json::from_str(&o.stdout).map_err(|_| "unreadable issue list".to_string())?;
    Ok(rows
        .iter()
        .filter(|v| row_passes(sub, v))
        .map(|v| PrMatch {
            number: v["number"].as_u64().unwrap_or(0),
            title: clean_title(v["title"].as_str().unwrap_or_default(), red),
            ready: true,
            reasons: String::new(),
        })
        .collect())
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn red() -> Redactor {
        Redactor::default()
    }
    fn view_json(state: &str, reason: Option<&str>, body: &str) -> String {
        json!({"number": 7, "title": "Crash on start", "url": "https://github.com/acme/widgets/issues/7",
            "state": state, "stateReason": reason, "assignees": [{"login": "alice"}],
            "labels": [{"name": "bug"}, {"name": "p1"}], "updatedAt": "2026-01-02T03:04:05Z",
            "comments": [{"body": "a"}, {"body": "b"}], "body": body,
            "closedByPullRequestsReferences": []})
        .to_string()
    }

    #[test]
    fn open_issue() {
        let v = parse_view(&view_json("OPEN", None, "line1\nline2"), &red()).unwrap();
        assert_eq!(v.state, State::Open);
        assert_eq!(v.reason, "");
        assert_eq!(v.labels, ["bug", "p1"]);
        assert_eq!(v.assignees, ["alice"]);
        assert_eq!(v.comments, 2);
        let it = as_item(&v, 5);
        assert!(!it.needs);
        assert_eq!(it.text, "2 comments");
        assert_eq!(
            it.url.as_deref(),
            Some("https://github.com/acme/widgets/issues/7")
        );
        assert_eq!(it.facts[0], ("labels".into(), "bug, p1".into()));
        assert_eq!(it.facts[1], ("assignees".into(), "alice".into()));
        assert_eq!(it.facts[2], ("comments".into(), "2".into()));
        assert_eq!(it.facts[3], ("body".into(), "line1".into()));
        assert_eq!(it.facts[4], ("body".into(), "line2".into()));
        assert_eq!(it.read_at, 5);
    }

    #[test]
    fn closed_states() {
        let done = parse_view(&view_json("CLOSED", Some("COMPLETED"), ""), &red()).unwrap();
        assert_eq!(
            (done.state, done.reason.as_str()),
            (State::Done, "completed")
        );
        let np = parse_view(&view_json("CLOSED", Some("NOT_PLANNED"), ""), &red()).unwrap();
        assert_eq!(
            (np.state, np.reason.as_str()),
            (State::Closed, "not planned")
        );
        let old = parse_view(&view_json("CLOSED", None, ""), &red()).unwrap();
        assert_eq!(old.state, State::Done);
    }

    #[test]
    fn linked_prs_and_one_comment() {
        let j =
            json!({"number": 3, "title": "t", "url": "https://github.com/acme/widgets/issues/3",
            "state": "OPEN", "comments": [{}],
            "closedByPullRequestsReferences": [{"number": 14}, {"number": 15}]})
            .to_string();
        let v = parse_view(&j, &red()).unwrap();
        assert_eq!(v.linked, [14, 15]);
        let it = as_item(&v, 0);
        assert_eq!(it.text, "1 comment · 2 linked PRs");
        assert!(it.facts.contains(&("linked PRs".into(), "#14 #15".into())));
        assert!(it.facts.contains(&("comments".into(), "1".into())));
    }

    #[test]
    fn comments_fact_always_and_no_text() {
        let j = json!({"number": 3, "title": "t", "url": "http://x", "state": "OPEN"}).to_string();
        let it = as_item(&parse_view(&j, &red()).unwrap(), 0);
        assert_eq!(it.url, None);
        assert_eq!(it.facts, [("comments".to_string(), "0".to_string())]);
    }

    #[test]
    fn body_is_redacted_and_cleaned() {
        let tok = format!("ghp_{}", "a1B2c3".repeat(6));
        let v = parse_view(
            &view_json("OPEN", None, &format!("key {tok}\u{7}\nok")),
            &red(),
        )
        .unwrap();
        assert!(!v.body.contains(&tok));
        assert!(!v.body.contains('\u{7}'));
        assert!(v.body.contains("\nok"));
        assert!(!brief(&v).contains(&tok));
    }

    #[test]
    fn body_is_capped() {
        let v = parse_view(&view_json("OPEN", None, &"é".repeat(MAX_BODY + 50)), &red()).unwrap();
        assert_eq!(v.body.chars().count(), MAX_BODY);
        assert!(brief(&v).starts_with("Crash on start\nhttps://"));
    }

    #[test]
    fn body_facts_capped() {
        let body: String = (0..40).map(|i| format!("l{i}\n")).collect();
        let it = as_item(
            &parse_view(&view_json("OPEN", None, &body), &red()).unwrap(),
            0,
        );
        assert_eq!(it.facts.len(), MAX_ITEM_FACTS);
    }

    #[test]
    fn list_mine_first() {
        let j = json!([
            {"number": 1, "title": "a", "assignees": []},
            {"number": 2, "title": "b", "assignees": [{"login": "Alice"}]},
            {"number": 0, "title": "skip"},
            {"number": 3, "title": "c", "assignees": [{"login": "bob"}]},
            {"number": 4, "title": "d", "assignees": [{"login": "alice"}]},
        ])
        .to_string();
        let l = parse_list(&j, &red(), Some("alice")).unwrap();
        let got: Vec<(u64, bool)> = l.iter().map(|x| (x.number, x.mine)).collect();
        assert_eq!(got, [(2, true), (4, true), (1, false), (3, false)]);
        let none = parse_list(&j, &red(), None).unwrap();
        assert!(none.iter().all(|x| !x.mine));
        assert!(parse_list("nope", &red(), None).is_err());
    }

    #[test]
    fn row_filter() {
        let mut sub = PrSubRow {
            repo: "acme/widgets".into(),
            ..PrSubRow::default()
        };
        let row = |n: u64, url: &str, label: &str| json!({"number": n, "url": url, "labels": [{"name": label}]});
        let ok = row(5, "https://github.com/Acme/Widgets/issues/5", "bug");
        assert!(row_passes(&sub, &ok));
        assert!(!row_passes(
            &sub,
            &row(5, "https://github.com/acme/other/issues/5", "bug")
        ));
        assert!(!row_passes(
            &sub,
            &row(5, "https://github.com/acme/widgets/pull/5", "bug")
        ));
        assert!(!row_passes(
            &sub,
            &row(0, "https://github.com/acme/widgets/issues/0", "")
        ));
        sub.label = "BUG".into();
        assert!(row_passes(&sub, &ok));
        sub.label = "other".into();
        assert!(!row_passes(&sub, &ok));
    }
}
