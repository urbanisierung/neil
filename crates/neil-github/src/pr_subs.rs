//! PR subscriptions: the open PRs of one repository that pass a subscription's filters, with
//! the ready verdict `pr_watch` computes. Read-only; titles pass the redactor.
use crate::pr_watch::{assess, clean_title};
use neil_core::RepoSlug;
use neil_runner::{Exec, PrSearchRole, Redactor, Runner, RunnerError, Shape, shape::CommitSha};
use neil_storage::{PrMatch, PrSubRow};
use serde_json::Value;

/// Whether the list row `v` passes the subscription's label, author, draft and base filters
/// and belongs to the repository (its address matches).
pub fn passes(sub: &PrSubRow, v: &Value) -> bool {
    let n = v["number"].as_u64().unwrap_or(0);
    if n == 0
        || v["url"].as_str().map(str::to_lowercase)
            != Some(format!("https://github.com/{}/pull/{n}", sub.repo).to_lowercase())
    {
        return false;
    }
    let eq = |a: &str, b: &str| a.eq_ignore_ascii_case(b);
    if !sub.label.is_empty()
        && !v["labels"].as_array().is_some_and(|l| {
            l.iter()
                .any(|x| x["name"].as_str().is_some_and(|x| eq(x, &sub.label)))
        })
    {
        return false;
    }
    if !sub.author.is_empty()
        && !v["author"]["login"]
            .as_str()
            .is_some_and(|a| eq(a, &sub.author))
    {
        return false;
    }
    let draft = v["isDraft"].as_bool().unwrap_or(false);
    match sub.draft.as_str() {
        "only" if !draft => return false,
        "exclude" if draft => return false,
        _ => {}
    }
    sub.base.is_empty() || v["baseRefName"].as_str().is_some_and(|b| b == sub.base)
}

pub(crate) fn describe(e: &RunnerError) -> String {
    let t = e.to_string().to_lowercase();
    if t.contains("rate limit") {
        "GitHub rate limit; retrying later".into()
    } else if matches!(e, RunnerError::Io(_))
        || t.contains("gh auth login")
        || t.contains("not logged in")
    {
        "gh is not signed in: run gh auth login".into()
    } else {
        "could not list pull requests".into()
    }
}

/// One poll of `sub`: its matches, each with the verdict of the subscription's condition.
pub async fn poll<E: Exec>(
    runner: &Runner<E>,
    red: &Redactor,
    sub: &PrSubRow,
) -> Result<Vec<PrMatch>, String> {
    match sub.condition.as_str() {
        "review" => poll_review(runner, red, sub).await,
        "assigned" => crate::issue::poll_assigned(runner, red, sub).await,
        _ => poll_open(runner, red, sub).await,
    }
}

/// Whether the search row is a pull request of the subscription's repository (by address).
pub fn review_row_passes(sub: &PrSubRow, v: &Value) -> bool {
    let n = v["number"].as_u64().unwrap_or(0);
    n != 0
        && v["url"].as_str().map(str::to_lowercase)
            == Some(format!("https://github.com/{}/pull/{n}", sub.repo).to_lowercase())
}

/// One poll of a `review` subscription: the PRs of the repository whose review is requested
/// from the signed-in user.
pub async fn poll_review<E: Exec>(
    runner: &Runner<E>,
    red: &Redactor,
    sub: &PrSubRow,
) -> Result<Vec<PrMatch>, String> {
    let o = runner
        .run(Shape::GhSearchPrs {
            role: PrSearchRole::ReviewRequested,
        })
        .await
        .map_err(|e| describe(&e))?;
    let rows: Vec<Value> =
        serde_json::from_str(&o.stdout).map_err(|_| "unreadable pull request list".to_string())?;
    Ok(rows
        .iter()
        .filter(|v| review_row_passes(sub, v))
        .map(|v| PrMatch {
            number: v["number"].as_u64().unwrap_or(0),
            title: clean_title(v["title"].as_str().unwrap_or_default(), red),
            ready: true,
            reasons: String::new(),
        })
        .collect())
}

async fn poll_open<E: Exec>(
    runner: &Runner<E>,
    red: &Redactor,
    sub: &PrSubRow,
) -> Result<Vec<PrMatch>, String> {
    let repo: RepoSlug = sub
        .repo
        .parse()
        .map_err(|_| "invalid repository".to_string())?;
    let o = runner
        .run(Shape::GhPrListOpen { repo: repo.clone() })
        .await
        .map_err(|e| describe(&e))?;
    let rows: Vec<Value> =
        serde_json::from_str(&o.stdout).map_err(|_| "unreadable pull request list".to_string())?;
    let mut out = vec![];
    for v in rows.iter().filter(|v| {
        passes(sub, v)
            && v["headRefOid"]
                .as_str()
                .is_some_and(|h| CommitSha::new(h).is_ok())
    }) {
        let number = v["number"].as_u64().unwrap_or(0);
        let reasons = if sub.condition == "ready" {
            // Ready to merge also needs an approval (`assess` only rules out changes
            // requested); checked first, so an unapproved PR costs no further calls.
            if v["reviewDecision"].as_str() == Some("APPROVED") {
                assess(runner, &repo, number, v).await
            } else {
                vec!["not approved".to_string()]
            }
        } else {
            vec![]
        };
        out.push(PrMatch {
            number,
            title: clean_title(v["title"].as_str().unwrap_or_default(), red),
            ready: reasons.is_empty(),
            reasons: reasons.join("; "),
        });
    }
    Ok(out)
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn review_filter_matches_repo_only() {
        let sub = PrSubRow {
            repo: "acme/widgets".into(),
            ..PrSubRow::default()
        };
        let row = |n: u64, u: &str| json!({"number": n, "url": u});
        assert!(review_row_passes(
            &sub,
            &row(3, "https://github.com/Acme/Widgets/pull/3")
        ));
        assert!(!review_row_passes(
            &sub,
            &row(3, "https://github.com/acme/other/pull/3")
        ));
        assert!(!review_row_passes(
            &sub,
            &row(3, "https://github.com/acme/widgets/issues/3")
        ));
        assert!(!review_row_passes(
            &sub,
            &row(0, "https://github.com/acme/widgets/pull/0")
        ));
    }
}
