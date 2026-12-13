//! `neil digest [--since 24h]`: the digest text on the command line
//! (docs/research/round-3-plan.md §2.6). Reads storage only; no model, no network. The same
//! store and clock give the same output.
use neil_core::digest::{self, Facts};
use neil_storage::Db;

/// Seconds of a `--since` value (`45m`, `24h`, `3d`); at most 30 days.
pub fn parse_since(s: &str) -> Result<i64, String> {
    neil_ui::duration::parse_duration(s).map(i64::from)
}

/// Facts at `now` for events since `now - since_secs`.
pub fn facts(db: &Db, now: i64, since_secs: i64) -> anyhow::Result<Facts> {
    let f = db.digest_facts(now, now - since_secs)?;
    Ok(Facts {
        needs_me: f.needs_me,
        loops: f.loops.into_iter().collect(),
        new_mentions: f.new_mentions,
        failed_sessions: f.failed_sessions,
    })
}

/// Rendered digest for `now`.
pub fn text_at(db: &Db, now: i64, since_secs: i64) -> anyhow::Result<String> {
    Ok(digest::render(&facts(db, now, since_secs)?))
}

pub fn run(w: &crate::wire::Wire, since: &str) -> anyhow::Result<std::process::ExitCode> {
    let secs = parse_since(since).map_err(|e| anyhow::anyhow!("--since: {e}"))?;
    print!("{}", text_at(&w.db, crate::ledger_cmd::now_unix(), secs)?);
    Ok(std::process::ExitCode::SUCCESS)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn output_is_stable_under_a_fixed_clock() {
        let db = Db::open_in_memory().unwrap();
        let a = text_at(&db, 1_700_000_000, 86_400).unwrap();
        let b = text_at(&db, 1_700_000_000, 86_400).unwrap();
        assert_eq!(a, b);
        assert_eq!(a, "Neil digest\nNothing needs you.\n");
    }

    #[test]
    fn since_is_a_duration() {
        assert_eq!(parse_since("24h"), Ok(86_400));
        assert!(parse_since("soon").is_err());
    }
}
