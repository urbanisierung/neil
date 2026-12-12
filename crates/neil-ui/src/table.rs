//! The table center kind (round 3 §3.3, D12, D13, WP7): what a selected rail line that is not
//! a session stands for. Read-only, no cursor: a filled box means the bulk action takes the
//! row; a kept row says why in a tag. Pure; the rows come from [`crate::rail::members`].
use crate::rail::{self, Bucket, Fact, Facts, Mark, Section, Stop};
use neil_core::SessionId;
use std::collections::BTreeSet;

/// Row height and the fixed part of the table (verdict, actions, column head, help) in px.
pub const ROW_PX: f32 = 32.0;
pub const CHROME_PX: f32 = 44.0 + 64.0 + 40.0 + 30.0 + 40.0;

/// One table row.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Row {
    pub id: SessionId,
    pub mark: Mark,
    /// `Some(true)`: the bulk action takes it (filled box); `Some(false)`: kept (empty
    /// box and a tag); `None`: the table has no bulk action.
    pub take: Option<bool>,
    pub cells: Vec<String>,
    /// "kept · PR open".
    pub tag: Option<String>,
    pub check: Option<rail::Check>,
}

/// What `Enter` does on the table.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Primary {
    /// Archive these (through the existing bulk confirm).
    Archive(Vec<SessionId>),
    /// Select the oldest session of the bucket.
    Open(SessionId),
    /// Open the PRs view.
    Prs,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Table {
    pub verdict: String,
    /// (key, label) buttons; the first is the primary.
    pub actions: Vec<(&'static str, String)>,
    pub cols: Vec<&'static str>,
    pub rows: Vec<Row>,
    /// Rows that did not fit.
    pub more: usize,
    pub help: &'static str,
    pub primary: Option<Primary>,
}

fn plural(n: usize, one: &str, many: &str) -> String {
    format!("{n} {}", if n == 1 { one } else { many })
}

/// Why the archive leaves a row out (`None`: it takes the row).
fn kept(f: &Fact, id: &SessionId, marked: &BTreeSet<SessionId>) -> Option<&'static str> {
    if !marked.is_empty() && !marked.contains(id) {
        return Some("kept · not marked");
    }
    match f.bucket {
        Bucket::Needs => return Some("kept · needs you"),
        Bucket::Stuck => return Some("kept · stuck"),
        Bucket::Moving => return Some("kept · moving"),
        _ => {}
    }
    if f.archived {
        return Some("kept · archived");
    }
    if f.pinned {
        return Some("kept · pinned");
    }
    if f.pr.is_some() {
        return Some("kept · PR open");
    }
    None
}

/// Rows that fit in a center `h` px tall.
pub fn rows_fit(h: f32) -> usize {
    if h <= 0.0 {
        return 12;
    }
    (((h - CHROME_PX) / ROW_PX).floor().max(3.0)) as usize
}

/// The table of `stop` over its sessions `ids` (rail order). `fit`: rows that fit.
pub fn table(
    stop: &Stop,
    ids: &[SessionId],
    facts: &Facts,
    marked: &BTreeSet<SessionId>,
    now: i64,
    fit: usize,
) -> Table {
    let get = |id: &SessionId| facts.get(id).cloned().unwrap_or_default();
    let fit = fit.max(1);
    let shown: Vec<&SessionId> = ids.iter().take(fit).collect();
    let more = ids.len().saturating_sub(shown.len());
    match stop {
        Stop::Fold(_) | Stop::Group(_) => {
            let taken: Vec<SessionId> = ids
                .iter()
                .filter(|id| kept(&get(id), id, marked).is_none())
                .cloned()
                .collect();
            let prs = ids
                .iter()
                .filter(|id| kept(&get(id), id, marked) == Some("kept · PR open"))
                .count();
            let mut verdict = format!(
                "{}, {} safe to archive.",
                plural(ids.len(), "session", "sessions"),
                taken.len()
            );
            if prs > 0 {
                verdict.push_str(&format!(
                    " {} an open PR.",
                    if prs == 1 {
                        "1 has".to_string()
                    } else {
                        format!("{prs} have")
                    }
                ));
            }
            let rows = shown
                .into_iter()
                .map(|id| {
                    let f = get(id);
                    let why = kept(&f, id, marked);
                    Row {
                        id: id.clone(),
                        mark: f.mark,
                        take: Some(why.is_none()),
                        cells: vec![
                            f.title.clone(),
                            f.branch.clone().unwrap_or_default(),
                            f.pr.map(|n| format!("#{n}")).unwrap_or_default(),
                            rail::age(now, f.last_change),
                        ],
                        tag: why.map(str::to_string),
                        check: f.check,
                    }
                })
                .collect();
            let mut actions = vec![];
            if !taken.is_empty() {
                actions.push(("Enter", format!("archive {}…", taken.len())));
            }
            if matches!(stop, Stop::Fold(_)) {
                actions.push(("l", "unfold".to_string()));
            }
            actions.push(("x", "mark in the rail".to_string()));
            Table {
                verdict,
                actions,
                cols: vec!["", "Session", "Branch", "PR", "Changed"],
                rows,
                more,
                help: "Read-only. l unfolds, x marks rows in the rail; the table follows the marks.",
                primary: (!taken.is_empty()).then_some(Primary::Archive(taken)),
            }
        }
        Stop::Head(sec) | Stop::More(sec) => {
            let verdict = match sec {
                Section::Needs => {
                    let perms = ids.iter().filter(|id| get(id).permission).count();
                    let asks = ids.len() - perms;
                    let mut v = format!(
                        "{} for you.",
                        plural(ids.len(), "session waits", "sessions wait")
                    );
                    if perms > 0 {
                        v.push_str(&format!(
                            " {}, {}.",
                            plural(asks, "asks a question", "ask a question"),
                            plural(perms, "needs a permission", "need a permission")
                        ));
                    }
                    v
                }
                Section::Stuck => format!(
                    "{}.",
                    plural(ids.len(), "session is stuck", "sessions are stuck")
                ),
            };
            let rows = shown
                .into_iter()
                .map(|id| {
                    let f = get(id);
                    Row {
                        id: id.clone(),
                        mark: f.mark,
                        take: None,
                        cells: vec![
                            f.title.clone(),
                            f.cause.clone(),
                            f.repo.clone(),
                            rail::age(now, f.since),
                        ],
                        tag: None,
                        check: None,
                    }
                })
                .collect();
            let primary = ids.first().cloned().map(Primary::Open);
            Table {
                verdict,
                actions: if primary.is_some() {
                    vec![
                        ("Enter", "open the oldest".to_string()),
                        ("g", "next".to_string()),
                    ]
                } else {
                    vec![]
                },
                cols: vec!["", "Session", "Waits for", "Repo", "Wait"],
                rows,
                more,
                help: "Oldest first. g walks the queue.",
                primary,
            }
        }
        Stop::Ready => {
            let oldest = ids
                .first()
                .map(|id| rail::age(now, get(id).since))
                .unwrap_or_default();
            let mut verdict = format!("{} ready for review.", ids.len());
            if !oldest.is_empty() {
                verdict.push_str(&format!(" Oldest {oldest}."));
            }
            let rows = shown
                .into_iter()
                .map(|id| {
                    let f = get(id);
                    Row {
                        id: id.clone(),
                        mark: f.mark,
                        take: None,
                        cells: vec![
                            f.title.clone(),
                            f.repo.clone(),
                            f.pr.map(|n| format!("#{n}")).unwrap_or_default(),
                            rail::age(now, f.since),
                        ],
                        tag: None,
                        check: f.check,
                    }
                })
                .collect();
            Table {
                verdict,
                actions: vec![("Enter", "open PRs view".to_string())],
                cols: vec!["", "Session", "Repo", "PR", "Ready since"],
                rows,
                more,
                help: "Oldest first. Review happens in the PRs view.",
                primary: Some(Primary::Prs),
            }
        }
    }
}

/// The table of the selected rail line, if one is selected (and the rail is the round-3 one).
pub fn for_state(st: &crate::model::UiState) -> Option<Table> {
    let stop = st.rail_stop.as_ref()?;
    let empty = BTreeSet::new();
    let tree = crate::view::fleet_rows_with(&st.board, None, &empty, &BTreeSet::new());
    let cx = crate::view::rail_cx(st);
    let ids = rail::members(&tree, &cx, stop);
    let t = table(
        stop,
        &ids,
        &st.rail,
        &st.marked,
        st.rail_now,
        rows_fit(st.rail_px),
    );
    Some(t)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::rail::{Check, Fact};

    fn id(s: &str) -> SessionId {
        s.parse().unwrap()
    }

    fn quiet(pr: Option<u64>) -> Fact {
        Fact {
            bucket: Bucket::Quiet,
            title: "T".into(),
            pr,
            last_change: 100,
            ..Fact::default()
        }
    }

    fn facts() -> (Vec<SessionId>, Facts) {
        let mut f = Facts::new();
        let mut ids = vec![];
        for i in 0..9 {
            let k = id(&format!("q{i}"));
            f.insert(k.clone(), quiet((i == 4).then_some(479)));
            ids.push(k);
        }
        (ids, f)
    }

    #[test]
    fn fold_table_verdict_tags_and_archive() {
        let (ids, f) = facts();
        let t = table(&Stop::Fold("g".into()), &ids, &f, &BTreeSet::new(), 200, 20);
        assert_eq!(
            t.verdict,
            "9 sessions, 8 safe to archive. 1 has an open PR."
        );
        assert_eq!(t.actions[0], ("Enter", "archive 8…".to_string()));
        assert_eq!(t.rows[4].tag.as_deref(), Some("kept · PR open"));
        assert_eq!(t.rows[4].take, Some(false));
        assert_eq!(t.rows[0].take, Some(true));
        match t.primary {
            Some(Primary::Archive(v)) => assert_eq!(v.len(), 8),
            p => panic!("{p:?}"),
        }
    }

    #[test]
    fn marks_change_the_table() {
        let (ids, f) = facts();
        let marked: BTreeSet<_> = [id("q0"), id("q1")].into();
        let t = table(&Stop::Fold("g".into()), &ids, &f, &marked, 200, 20);
        assert_eq!(t.actions[0].1, "archive 2…");
        assert_eq!(t.rows[2].tag.as_deref(), Some("kept · not marked"));
    }

    #[test]
    fn only_rows_that_fit_are_drawn() {
        let (ids, f) = facts();
        let t = table(&Stop::Group("g".into()), &ids, &f, &BTreeSet::new(), 200, 5);
        assert_eq!((t.rows.len(), t.more), (5, 4));
        assert_eq!(rows_fit(0.0), 12);
        assert!(rows_fit(700.0) >= 10);
    }

    #[test]
    fn waiting_and_ready_tables() {
        let mut f = Facts::new();
        f.insert(
            id("a"),
            Fact {
                bucket: Bucket::Needs,
                mark: Mark::Blocked,
                title: "Dark mode".into(),
                cause: "waits for an answer".into(),
                repo: "web".into(),
                since: 1000 - 720,
                ..Fact::default()
            },
        );
        let t = table(
            &Stop::Head(Section::Needs),
            &[id("a")],
            &f,
            &BTreeSet::new(),
            1000,
            10,
        );
        assert_eq!(t.verdict, "1 session waits for you.");
        assert_eq!(
            t.rows[0].cells,
            vec!["Dark mode", "waits for an answer", "web", "12m"]
        );
        assert_eq!(t.primary, Some(Primary::Open(id("a"))));
        f.insert(
            id("r"),
            Fact {
                bucket: Bucket::Ready,
                title: "Paginate".into(),
                pr: Some(479),
                check: Some(Check::Ok),
                since: 1_000_000 - 3 * 86_400,
                ..Fact::default()
            },
        );
        let t = table(
            &Stop::Ready,
            &[id("r")],
            &f,
            &BTreeSet::new(),
            1_000_000,
            10,
        );
        assert_eq!(t.verdict, "1 ready for review. Oldest 3d.");
        assert_eq!(t.primary, Some(Primary::Prs));
    }

    #[test]
    fn waiting_table_splits_questions_and_permissions() {
        let mut f = Facts::new();
        let mut ids = vec![];
        for (i, perm) in [false, false, true].into_iter().enumerate() {
            let k = id(&format!("w{i}"));
            f.insert(
                k.clone(),
                Fact {
                    bucket: Bucket::Needs,
                    permission: perm,
                    since: 100 + i as i64,
                    ..Fact::default()
                },
            );
            ids.push(k);
        }
        let t = table(
            &Stop::Head(Section::Needs),
            &ids,
            &f,
            &BTreeSet::new(),
            1000,
            10,
        );
        assert_eq!(
            t.verdict,
            "3 sessions wait for you. 2 ask a question, 1 needs a permission."
        );
    }

    #[test]
    fn permission_prompts() {
        use neil_core::Event;
        let ev = |kind: &str, data: serde_json::Value| Event {
            id: 1,
            session_id: id("s"),
            ts: time::OffsetDateTime::from_unix_timestamp(1).unwrap(),
            kind: kind.into(),
            data,
        };
        let q = ev(
            "vt.decision",
            serde_json::json!({"question": "Which palette for the charts?"}),
        );
        let p = ev(
            "vt.decision",
            serde_json::json!({"question": "Do you want to run cargo test?"}),
        );
        let c = ev(
            "session.cloud_status",
            serde_json::json!({"pending_action": "Bash: npm ci"}),
        );
        assert!(!crate::needs::is_permission(&[q]));
        assert!(crate::needs::is_permission(&[p]));
        assert!(crate::needs::is_permission(&[c]));
        assert!(!crate::needs::is_permission(&[]));
    }
}
