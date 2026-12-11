//! The Workflows lens data (stage-spec §9.5; PLAN 15.1): the workflow files with their
//! schedule, their recent runs, the steps of the newest runs and the output of each step.
//! Read-only and bounded (`neil_ui::views::workflows` MAX_*); blocking: called off the UI
//! thread by the window. Text from a step passes the redactor again before it is shown.
use super::HubCtx;
use neil_ui::views::workflows::{
    Data, MAX_OUT, MAX_RUNS, MAX_WORKFLOWS, Run, STEP_RUNS, Step, Workflow,
};
use neil_workflow::History;
use serde_json::Value;

/// One workflow as its file (or the demo) defines it, before the runs are read.
pub(crate) struct Def {
    pub name: String,
    pub description: String,
    /// `cron 30 2 * * * UTC`, `every 6h`; empty: manual only.
    pub rule: String,
    pub enabled: bool,
    pub next: String,
    pub problem: String,
}

/// What the window loads: the demo's own table in `neil demo` (it never reads the real
/// workflow folder), else the folder.
pub fn lens(ctx: &HubCtx) -> Data {
    if ctx.config_home.is_some() {
        return demo(ctx);
    }
    load(ctx)
}

/// Demo only: made-up workflows over the runs the demo seeded (`demo.rs::seed_runs`).
fn demo(ctx: &HubCtx) -> Data {
    let Ok(h) = History::new(ctx.db.clone()) else {
        return Data::default();
    };
    let def = |name: &str, description: &str, rule: &str, enabled: bool, next: &str| Def {
        name: name.into(),
        description: description.into(),
        rule: rule.into(),
        enabled,
        next: next.into(),
        problem: String::new(),
    };
    // The next runs from today, so the demo never shows a next run in the past.
    let next = |days_ahead: i64, at: &str| {
        let t = crate::ledger_cmd::now_unix() + days_ahead * 86_400;
        let d = time::OffsetDateTime::from_unix_timestamp(t)
            .map(|t| t.date())
            .unwrap_or(time::Date::MIN);
        format!(
            "next {}-{:02}-{:02} {at} Europe/Berlin",
            d.year(),
            u8::from(d.month()),
            d.day()
        )
    };
    let monday = {
        let today = time::OffsetDateTime::from_unix_timestamp(crate::ledger_cmd::now_unix())
            .map_or(0, |t| i64::from(t.weekday().number_days_from_monday()));
        7 - today
    };
    let (daily, weekly) = (next(1, "02:30"), next(monday, "09:00"));
    let defs = vec![
        def(
            "dependency-audit",
            "Audit the lock files and open a session for each advisory",
            "",
            false,
            "",
        ),
        def(
            "nightly-docs",
            "Rebuild the docs and check every link",
            "cron 30 2 * * * Europe/Berlin",
            true,
            &daily,
        ),
        def(
            "release-notes",
            "Draft the release notes when a release is tagged",
            "",
            false,
            "",
        ),
        def(
            "review-pagination",
            "Ask a session to review the pagination change",
            "",
            false,
            "",
        ),
        def(
            "weekly-metrics",
            "Collect the week's numbers into a report",
            "cron 0 9 * * 1 Europe/Berlin",
            true,
            &weekly,
        ),
    ];
    build(&ctx.redactor, &h, defs, "~/.config/neil/workflows".into())
}

/// The data of the lens: the files of the workflow folder, and the run history.
pub fn load(ctx: &HubCtx) -> Data {
    let h = match History::new(ctx.db.clone()) {
        Ok(h) => h,
        Err(e) => {
            return Data {
                error: Some(ctx.redactor.redact(&e)),
                ..Data::default()
            };
        }
    };
    let dir = crate::workflows::dirs()
        .first()
        .map(|(p, _)| p.display().to_string())
        .unwrap_or_default();
    let (ls, errs) = crate::workflows::load(&h, &ctx.cfg);
    let now = crate::ledger_cmd::now_unix();
    let mut defs: Vec<Def> = ls.iter().map(|l| def_of(&h, l, now)).collect();
    // A file that does not parse is a row that says so (the way to fix it is its file).
    for e in errs {
        let name = e.path.file_stem().map_or_else(
            || e.path.display().to_string(),
            |s| s.to_string_lossy().into(),
        );
        defs.push(Def {
            name,
            description: String::new(),
            rule: String::new(),
            enabled: false,
            next: String::new(),
            problem: e.error,
        });
    }
    neil_core::sort::by(&mut *defs, |a, b| a.name.cmp(&b.name));
    build(&ctx.redactor, &h, defs, dir)
}

fn def_of(h: &History, l: &neil_workflow::Loaded, now: i64) -> Def {
    let mut d = Def {
        name: l.wf.name.clone(),
        description: l.wf.description.clone(),
        rule: String::new(),
        enabled: false,
        next: String::new(),
        problem: l.errors.first().cloned().unwrap_or_default(),
    };
    if !l.trusted && d.problem.is_empty() {
        d.problem = "not trusted".into();
    }
    if let Some(s) = &l.wf.schedule {
        d.rule = neil_workflow::schedule::Spec::rule(s);
        if let Ok(spec) = neil_workflow::schedule::Spec::compile(s)
            && let Ok(st) = h.sched_state(&l.wf.name)
        {
            d.enabled = st.enabled(&spec);
            d.next = crate::workflows::next_label(&spec, &st, &l.wf.name, now);
        }
    }
    d
}

/// The lens data of `defs` over the history `h`: runs, steps, output, all bounded.
pub(crate) fn build(
    redactor: &neil_runner::Redactor,
    h: &History,
    defs: Vec<Def>,
    dir: String,
) -> Data {
    let red = |s: &str| redactor.redact(s);
    let items = defs
        .into_iter()
        .take(MAX_WORKFLOWS)
        .map(|d| {
            let rows = h.runs(Some(&d.name), MAX_RUNS).unwrap_or_default();
            let runs = rows
                .into_iter()
                .enumerate()
                .map(|(i, r)| Run {
                    steps: (i < STEP_RUNS).then(|| steps_of(h, &r.id, &red)),
                    id: r.id,
                    trigger: r.trigger,
                    status: r.status,
                    dry_run: r.dry_run,
                    started: r.started,
                    ended: r.ended,
                    error: r.error.map(|e| red(&e)),
                })
                .collect();
            Workflow {
                name: d.name,
                description: d.description,
                rule: d.rule,
                enabled: d.enabled,
                next: d.next,
                problem: d.problem,
                runs,
            }
        })
        .collect();
    Data {
        items,
        dir,
        error: None,
        loaded: true,
    }
}

fn steps_of(h: &History, run: &str, red: &dyn Fn(&str) -> String) -> Vec<Step> {
    h.steps(run)
        .unwrap_or_default()
        .into_iter()
        .map(|s| {
            let (output, output_total) =
                h.step_output(run, &s.step_id, MAX_OUT).unwrap_or_default();
            Step {
                results: results_of(s.outputs.as_ref(), red),
                output: output.iter().map(|l| red(l)).collect(),
                output_total,
                id: s.step_id,
                attempt: s.attempt,
                status: s.status,
                started: s.started,
                ended: s.ended,
                error: s.error.map(|e| red(&e)),
            }
        })
        .collect()
}

/// What a step returned: its top-level fields as short text, in the file's order of names.
fn results_of(v: Option<&Value>, red: &dyn Fn(&str) -> String) -> Vec<(String, String)> {
    let Some(Value::Object(m)) = v else {
        return vec![];
    };
    m.iter()
        .filter(|(_, v)| !v.is_null())
        .take(8)
        .map(|(k, v)| {
            let text = match v {
                Value::String(s) => s.clone(),
                other => other.to_string(),
            };
            (k.clone(), red(&text))
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use neil_workflow::history::{LogRow, NewRun, StepRow};
    use serde_json::json;

    fn def(name: &str) -> Def {
        Def {
            name: name.into(),
            description: String::new(),
            rule: "every 6h".into(),
            enabled: true,
            next: String::new(),
            problem: String::new(),
        }
    }

    fn history() -> History {
        let h = History::new(neil_storage::Db::open_in_memory().unwrap()).unwrap();
        for (i, id) in ["r1", "r2", "r3", "r4", "r5", "r6"].into_iter().enumerate() {
            h.start(&NewRun {
                id,
                workflow: "w",
                sha256: "x",
                trigger: "palette",
                dedupe: None,
                inputs: &json!({}),
                dry_run: false,
                now: 100 + i as i64,
            })
            .unwrap();
            h.finish(id, "ok", None, 110 + i as i64).unwrap();
        }
        h.step(
            "r6",
            &StepRow {
                step_id: "a".into(),
                attempt: 1,
                status: "ok".into(),
                started: 105,
                ended: Some(106),
                outputs: Some(json!({"pages": 3, "note": "done", "none": null})),
                error: None,
            },
        )
        .unwrap();
        for seq in 1..=(MAX_OUT as i64 + 5) {
            h.log(
                "r6",
                &LogRow {
                    seq,
                    ts: 105,
                    step: Some("a".into()),
                    line: format!("line {seq}"),
                },
            )
            .unwrap();
        }
        h
    }

    #[test]
    fn the_lens_data_is_bounded_and_newest_first() {
        let red = neil_runner::Redactor::default();
        let d = build(&red, &history(), vec![def("w"), def("never")], "/w".into());
        assert!(d.loaded && d.error.is_none());
        assert_eq!(d.items.len(), 2);
        assert!(d.items[1].runs.is_empty());
        let runs = &d.items[0].runs;
        assert_eq!(runs.len(), 6);
        assert_eq!(runs[0].id, "r6");
        // Steps only for the newest runs.
        assert!(runs[0].steps.is_some());
        assert!(runs[STEP_RUNS - 1].steps.is_some());
        assert!(runs[STEP_RUNS].steps.is_none());
        let step = &runs[0].steps.as_ref().unwrap()[0];
        assert_eq!(step.output.len(), MAX_OUT);
        assert_eq!(step.output_total, MAX_OUT + 5);
        assert_eq!(
            step.output.last().unwrap(),
            &format!("line {}", MAX_OUT + 5)
        );
        assert_eq!(
            step.results,
            vec![
                ("note".to_string(), "done".to_string()),
                ("pages".to_string(), "3".to_string())
            ]
        );
    }

    #[test]
    fn a_secret_in_the_output_is_redacted_again() {
        let h = history();
        h.log(
            "r6",
            &LogRow {
                seq: 9_999,
                ts: 105,
                step: Some("a".into()),
                line: "token ghp_abcdefghijklmnopqrstuvwxyz0123456789".into(),
            },
        )
        .unwrap();
        let red = neil_runner::Redactor::default();
        let d = build(&red, &h, vec![def("w")], String::new());
        let out = &d.items[0].runs[0].steps.as_ref().unwrap()[0].output;
        assert!(
            !out.iter().any(|l| l.contains("ghp_abcdefghijkl")),
            "{out:?}"
        );
    }
}
