//! Cloud routines (docs/design/cloud-routines.md): stores the runs that rode along with a
//! `cloud_api` poll in the local cache, per profile. Text is redacted before it is stored.
use neil_core::{
    cloud_api::{CloudSession, Unavailable},
    cloud_routines::{Run, RunsAnswer},
};
use neil_storage::Db;

/// The cache status word of a failed runs answer.
pub fn status_word(a: &RunsAnswer) -> &'static str {
    match a {
        RunsAnswer::Ok(_) => "ok",
        RunsAnswer::Unsupported => "unsupported",
        RunsAnswer::Unavailable(Unavailable::NotSignedIn) => "not_signed_in",
        RunsAnswer::Unavailable(Unavailable::Policy) => "policy",
        RunsAnswer::Unavailable(Unavailable::Provider) => "provider",
        RunsAnswer::Unavailable(Unavailable::Temporary) => "temporary",
        RunsAnswer::Unavailable(Unavailable::Unsupported) => "unsupported",
    }
}

/// Writes one answer for the profiles of a login. `route` gives a run's profile (the
/// `cloud_scope` rule; `None` drops it). No answer (`None`) or a temporary failure leaves the
/// cache as it is, so it turns stale. Errors are ignored: the cache is a convenience.
pub fn record(
    db: &Db,
    answer: Option<&RunsAnswer>,
    profiles: &[String],
    route: impl Fn(&CloudSession) -> Option<String>,
    now: i64,
) {
    let Some(answer) = answer else { return };
    let RunsAnswer::Ok(runs) = answer else {
        let w = status_word(answer);
        if w != "temporary" {
            for p in profiles {
                let _ = db.put_routine_fetch_status(p, w, now);
            }
        }
        return;
    };
    let red = neil_runner::Redactor::default();
    let rows: Vec<Run> = runs
        .iter()
        .filter_map(|s| {
            let p = route(s).filter(|p| profiles.contains(p))?;
            let mut r = Run::of(&p, s)?;
            r.title = red.redact(&r.title);
            Some(r)
        })
        .collect();
    for p in profiles {
        let mine: Vec<Run> = rows.iter().filter(|r| &r.profile == p).cloned().collect();
        let _ = db.put_routine_runs(p, &mine, now);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn run(id: &str, repo: &str, title: &str) -> CloudSession {
        CloudSession {
            id: id.into(),
            title: title.into(),
            repo: Some(repo.into()),
            trigger_id: Some("trig_01ABCDEFGH".into()),
            created_at: Some(1000),
            worker: "idle".into(),
            ..Default::default()
        }
    }

    #[test]
    fn routes_redacts_and_keeps_cache_on_failure() {
        let db = Db::open_in_memory().unwrap();
        let ps = vec!["work".to_string(), "home".to_string()];
        let route = |s: &CloudSession| {
            Some(
                if s.repo.as_deref() == Some("acme/app") {
                    "work"
                } else {
                    "home"
                }
                .to_string(),
            )
        };
        let a = RunsAnswer::Ok(vec![
            run(
                "session_01AAAAAAAAAAAAAAAAAAAAAA",
                "acme/app",
                "deploy ghp_0123456789abcdefghijklmnopqrstuvwxyzAB",
            ),
            run("session_01BBBBBBBBBBBBBBBBBBBBBB", "me/dots", "dots"),
        ]);
        record(&db, Some(&a), &ps, route, 2000);
        let w = db.routine_runs(Some("work"), 10).unwrap();
        assert_eq!(w.len(), 1);
        assert!(!w[0].title.contains("ghp_0123"), "{}", w[0].title);
        assert_eq!(db.routine_runs(Some("home"), 10).unwrap().len(), 1);
        // an old CLI: status recorded, runs kept
        record(&db, Some(&RunsAnswer::Unsupported), &ps, route, 3000);
        assert_eq!(db.routine_runs(None, 10).unwrap().len(), 2);
        assert!(
            db.routine_fetches()
                .unwrap()
                .iter()
                .all(|f| f.2 == "unsupported")
        );
        // temporary / no answer: nothing written
        record(&db, None, &ps, route, 4000);
        record(
            &db,
            Some(&RunsAnswer::Unavailable(Unavailable::Temporary)),
            &ps,
            route,
            4000,
        );
        assert!(db.routine_fetches().unwrap().iter().all(|f| f.1 == 3000));
    }
}
