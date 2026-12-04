//! The documents the palette searches besides commands and sessions: PRs, Feed events,
//! Diary summaries, topics and learnings. Read through the database's read connection (never
//! the writer), on the blocking thread the window asks from; cached for a few seconds so
//! typing does not re-read. Text is data: control characters are dropped (`Doc::new`) and a
//! hit only names a view (`Action::OpenHit`), nothing runs.
use crate::hub::feed;
use neil_core::config::Config;
use neil_storage::Db;
use neil_ui::search_all::{Doc, Kind, MAX_DOCS, search};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

/// How long a loaded corpus is reused.
const TTL: Duration = Duration::from_secs(5);

fn first_line(t: &str, n: usize) -> String {
    t.lines()
        .find(|l| !l.trim().is_empty())
        .unwrap_or("")
        .trim()
        .chars()
        .take(n)
        .collect()
}

/// Every document, newest sources first, each kind capped at [`MAX_DOCS`].
pub fn load(db: &Db, cfg: &Config) -> Vec<Doc> {
    let mut v = vec![];
    let short = |repo: &str| repo.rsplit('/').next().unwrap_or(repo).to_string();
    for p in db
        .list_ext_prs(None)
        .unwrap_or_default()
        .into_iter()
        .take(MAX_DOCS)
    {
        v.push(Doc::new(
            Kind::Pr,
            &p.title,
            &format!("{}#{} · {} · {}", p.repo, p.number, p.state, p.author),
            &format!("{} #{}", short(&p.repo), p.number),
            p.updated_at,
            "",
        ));
    }
    for (repo, n, stage, title, ts) in db.pr_search_rows(MAX_DOCS).unwrap_or_default() {
        v.push(Doc::new(
            Kind::Pr,
            &format!("{repo} #{n}"),
            &format!("{stage} · {title}"),
            &format!("{} #{n}", short(&repo)),
            ts,
            "",
        ));
    }
    let hub = feed_ctx_decls(cfg);
    let kinds = feed::kinds(&hub);
    let kinds: Vec<&str> = kinds.iter().map(String::as_str).collect();
    for e in db.recent_events(&kinds, 2000).unwrap_or_default() {
        let (title, body) = feed::compose(&e, &hub);
        let sub = e.data.get("sub").and_then(|s| s.as_str()).unwrap_or("");
        v.push(Doc::new(
            Kind::Feed,
            &title,
            sub,
            &title,
            e.ts.unix_timestamp(),
            &body,
        ));
    }
    for t in db.list_topics().unwrap_or_default() {
        v.push(Doc::new(
            Kind::Topic,
            &t.title,
            "",
            &t.title,
            t.created_at,
            "",
        ));
    }
    for s in db
        .list_session_summaries()
        .unwrap_or_default()
        .into_iter()
        .take(MAX_DOCS)
    {
        let head = first_line(&s.text, 90);
        v.push(Doc::new(
            Kind::Diary,
            &head,
            "summary",
            "",
            s.created_at,
            &s.text,
        ));
    }
    for l in db
        .list_learnings(None)
        .unwrap_or_default()
        .into_iter()
        .take(MAX_DOCS)
    {
        let head = first_line(&l.text, 90);
        v.push(Doc::new(
            Kind::Learning,
            &head,
            &format!("{} · {}", l.kind, l.status),
            "",
            l.created_at,
            &l.text,
        ));
    }
    v
}

fn feed_ctx_decls(cfg: &Config) -> Vec<neil_plugin::manifest::EmitDecl> {
    neil_plugin::Registry::open(&crate::wire::data_dir(cfg).join("plugins"))
        .list()
        .unwrap_or_default()
        .into_iter()
        .flat_map(|p| p.manifest.emits)
        .collect()
}

/// The palette's search hook: blocking, cached corpus, stops early when told it is stale.
pub fn hook(db: Db, cfg: Arc<Config>) -> Arc<neil_ui::gui::SearchFn> {
    let cache: Mutex<Option<(Instant, Arc<Vec<Doc>>)>> = Mutex::new(None);
    Arc::new(move |q, cancelled| {
        let docs = {
            let mut c = cache.lock().unwrap_or_else(|p| p.into_inner());
            match c.as_ref() {
                Some((at, d)) if at.elapsed() < TTL => d.clone(),
                _ => {
                    let d = Arc::new(load(&db, &cfg));
                    *c = Some((Instant::now(), d.clone()));
                    d
                }
            }
        };
        search(&docs, q, cancelled)
    })
}
