//! The ledger's numbers: plain data in, grouped and priced lines out. No renderer, no I/O.
//! Used by the view and by `neil ledger`, so both always agree.
//!
//! Rules (plan 3 §3.5): tokens are always shown; the USD estimate is `Σ tokens × price` and
//! is never mixed with the cost a run reported (`usd_actual`); a model without a price keeps
//! its tokens and its USD is unknown; sessions that cannot be measured (cloud, opencode) are
//! listed last and counted, never shown as zero.
use super::period::Range;
use neil_core::SessionId;
use neil_core::ledger::{Tokens, estimate::estimate_usd, prices};
use neil_core::sort::Gather;
use std::collections::BTreeMap;

/// One stored `usage_day` row.
#[derive(Clone, Debug, PartialEq)]
pub struct UsageRow {
    /// `session` | `subscription` | `summariser` | `namer` | `organizer`.
    pub owner_kind: String,
    pub owner_id: String,
    pub day: String,
    pub model: String,
    pub sidechain: bool,
    pub tokens: Tokens,
    pub messages: u64,
    pub usd_actual: Option<f64>,
}

/// How a session ended up (from its pull request trackers).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Result {
    /// Still going, or no verdict yet.
    #[default]
    Active,
    Merged,
    PrOpen,
    PrClosed,
    /// Ended without a pull request.
    NoPr,
}

impl Result {
    pub fn label(self) -> &'static str {
        match self {
            Result::Active => "",
            Result::Merged => "merged",
            Result::PrOpen => "PR open",
            Result::PrClosed => "PR closed",
            Result::NoPr => "no PR",
        }
    }
}

/// What the ledger needs to know of a session.
#[derive(Clone, Debug, PartialEq)]
pub struct SessionMeta {
    pub id: SessionId,
    pub title: String,
    pub repo: Option<String>,
    pub profile: String,
    /// `local` | `cloud`.
    pub location: String,
    /// `claude` | `opencode`.
    pub agent: String,
    /// Local day the session was created.
    pub created_day: String,
    /// Only part of the transcript was readable (a teleported session).
    pub partial: bool,
    pub result: Result,
}

impl SessionMeta {
    /// Neil cannot read what the session cost.
    pub fn unmeasured(&self) -> bool {
        self.location == "cloud" || self.agent == "opencode"
    }
}

/// Everything the ledger view shows, as loaded by the app.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Data {
    pub rows: Vec<UsageRow>,
    pub sessions: Vec<SessionMeta>,
    /// Subscription id → name.
    pub subs: BTreeMap<String, String>,
    /// User overrides of the price table.
    pub prices: BTreeMap<String, prices::Price>,
    /// `[ledger] show_usd`.
    pub show_usd: bool,
    /// Today, `YYYY-MM-DD`, local.
    pub today: String,
    /// Transcript lines that did not parse, summed over every file.
    pub skipped: u64,
    /// Profiles whose transcript folder could not be read: `(profile, folder)`.
    pub unreadable: Vec<(String, String)>,
    /// Plan limits (server numbers; forecasts are estimates).
    pub limits: super::limits::LimitsView,
    /// Charts of this view (`crate::chart`), built and downsampled by the loader off the UI thread.
    pub charts: Vec<crate::chart::Chart>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum By {
    Day,
    Session,
    Model,
    Profile,
    Repo,
}

impl By {
    pub const ALL: [By; 5] = [By::Day, By::Session, By::Model, By::Profile, By::Repo];
    pub fn name(self) -> &'static str {
        match self {
            By::Day => "day",
            By::Session => "session",
            By::Model => "model",
            By::Profile => "profile",
            By::Repo => "repo",
        }
    }
    pub fn parse(s: &str) -> Option<By> {
        By::ALL.into_iter().find(|b| b.name() == s)
    }
}

/// The USD estimate of a line.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Usd {
    /// Nothing to price (no tokens).
    None,
    /// Every model had a price.
    Known(f64),
    /// Some models had no price: the sum of the others.
    Partial(f64),
    /// Tokens, but no model has a price.
    Unknown,
}

impl Usd {
    /// The known part of the estimate.
    pub fn value(self) -> f64 {
        match self {
            Usd::Known(v) | Usd::Partial(v) => v,
            _ => 0.0,
        }
    }
}

/// Sub-agent share of a line.
#[derive(Clone, Debug, PartialEq)]
pub struct Sub {
    pub tokens: Tokens,
    pub messages: u64,
    pub usd: Usd,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Line {
    pub key: String,
    pub label: String,
    pub session: Option<SessionId>,
    pub tokens: Tokens,
    pub messages: u64,
    pub usd: Usd,
    /// Cost the runs themselves reported (subscriptions); never added to `usd`.
    pub actual: Option<f64>,
    /// `≥`: only part of the transcript was read.
    pub partial: bool,
    /// Cloud / opencode: no cost data at all.
    pub no_data: bool,
    pub result: Result,
    pub sub: Option<Sub>,
    /// Models and their tokens, largest first.
    pub models: Vec<(String, Tokens)>,
    /// Days mode: the owners of this day.
    pub children: Vec<Line>,
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Report {
    pub lines: Vec<Line>,
    pub tokens: Tokens,
    /// Sum of the known estimates.
    pub est: f64,
    /// Some tokens could not be priced.
    pub est_incomplete: bool,
    pub actual: Option<f64>,
    pub partial: bool,
    /// Sessions of the period that cannot be measured.
    pub without_cost: usize,
    /// Per model: tokens and known estimate, for the share.
    pub by_model: Vec<(String, Tokens, Usd)>,
    /// Estimate of the sessions that ended merged, and how many.
    pub merged_cost: f64,
    pub merged: usize,
    /// Of `merged`, those whose cost is known.
    pub merged_priced: usize,
    pub no_pr: usize,
    pub ended: usize,
}

pub fn total(t: &Tokens) -> u64 {
    t.input + t.output + t.cache_read + t.cache_write_5m + t.cache_write_1h
}

fn add(a: &mut Tokens, b: &Tokens) {
    a.input += b.input;
    a.output += b.output;
    a.cache_read += b.cache_read;
    a.cache_write_5m += b.cache_write_5m;
    a.cache_write_1h += b.cache_write_1h;
}

/// Price the per-model token sums.
fn price(models: &[(String, Tokens)], over: &BTreeMap<String, prices::Price>) -> Usd {
    let (mut sum, mut priced, mut unpriced) = (0.0, false, false);
    for (m, t) in models {
        if total(t) == 0 {
            continue;
        }
        match prices::lookup(m, over) {
            Some(p) => {
                sum += estimate_usd(t, &p);
                priced = true;
            }
            None => unpriced = true,
        }
    }
    match (priced, unpriced) {
        (false, false) => Usd::None,
        (true, false) => Usd::Known(sum),
        (true, true) => Usd::Partial(sum),
        (false, true) => Usd::Unknown,
    }
}

fn merge(models: &mut Vec<(String, Tokens)>, m: &str, t: &Tokens) {
    match models.iter_mut().find(|(k, _)| k == m) {
        Some((_, x)) => add(x, t),
        None => models.push((m.to_string(), *t)),
    }
}

#[derive(Default)]
struct Acc {
    models: Vec<(String, Tokens)>,
    side: Vec<(String, Tokens)>,
    messages: u64,
    side_messages: u64,
    actual: Option<f64>,
}

impl Acc {
    fn put(&mut self, r: &UsageRow) {
        merge(&mut self.models, &r.model, &r.tokens);
        self.messages += r.messages;
        if r.sidechain {
            merge(&mut self.side, &r.model, &r.tokens);
            self.side_messages += r.messages;
        }
        if let Some(a) = r.usd_actual {
            *self.actual.get_or_insert(0.0) += a;
        }
    }
}

fn sum_models(models: &[(String, Tokens)]) -> Tokens {
    let mut t = Tokens::default();
    for (_, x) in models {
        add(&mut t, x);
    }
    t
}

struct Owner<'a> {
    kind: &'a str,
    id: &'a str,
    meta: Option<&'a SessionMeta>,
}

fn owner_label(d: &Data, o: &Owner) -> String {
    match o.kind {
        "session" => o.meta.map_or_else(
            || format!("session {}", o.id.chars().take(8).collect::<String>()),
            |m| m.title.clone(),
        ),
        "subscription" => format!("sub: {}", d.subs.get(o.id).map_or(o.id, String::as_str)),
        "summariser" => "summariser".into(),
        "namer" => "namer".into(),
        "organizer" => "organizer".into(),
        k => k.into(),
    }
}

fn line_of(key: String, label: String, a: &Acc, d: &Data, o: Option<&Owner>) -> Line {
    let mut models = a.models.clone();
    neil_core::sort::by_key(&mut models, |(_, t)| std::cmp::Reverse(total(t)));
    let sub = (a.side_messages > 0 || !a.side.is_empty()).then(|| Sub {
        tokens: sum_models(&a.side),
        messages: a.side_messages,
        usd: price(&a.side, &d.prices),
    });
    Line {
        key,
        label,
        session: o
            .filter(|o| o.kind == "session")
            .and_then(|o| o.id.parse().ok()),
        tokens: sum_models(&a.models),
        messages: a.messages,
        usd: price(&a.models, &d.prices),
        actual: a.actual,
        partial: o.and_then(|o| o.meta).is_some_and(|m| m.partial),
        no_data: false,
        result: o.and_then(|o| o.meta).map_or(Result::Active, |m| m.result),
        sub,
        models,
        children: vec![],
    }
}

/// Cost order: known estimate (largest first), then tokens; lines without data last.
fn order(lines: &mut [Line]) {
    neil_core::sort::by(&mut *lines, |a, b| {
        a.no_data
            .cmp(&b.no_data)
            .then_with(|| {
                b.usd
                    .value()
                    .partial_cmp(&a.usd.value())
                    .unwrap_or(std::cmp::Ordering::Equal)
            })
            .then_with(|| total(&b.tokens).cmp(&total(&a.tokens)))
            .then_with(|| a.label.cmp(&b.label))
    });
}

/// Group the rows of `range` by `by`.
pub fn report(d: &Data, range: &Range, by: By) -> Report {
    let metas: BTreeMap<&str, &SessionMeta> =
        d.sessions.iter().map(|s| (s.id.as_str(), s)).gather();
    let inr = |day: &str| day >= range.0.as_str() && day <= range.1.as_str();
    // Per (owner) accumulators, then per grouping key.
    let mut per_owner: BTreeMap<(String, String), Acc> = BTreeMap::new();
    let mut per_day_owner: BTreeMap<String, BTreeMap<(String, String), Acc>> = BTreeMap::new();
    let mut all_models: Vec<(String, Tokens)> = vec![];
    let mut tokens = Tokens::default();
    let mut actual: Option<f64> = None;
    for r in d.rows.iter().filter(|r| inr(&r.day)) {
        let k = (r.owner_kind.clone(), r.owner_id.clone());
        per_owner.entry(k.clone()).or_default().put(r);
        per_day_owner
            .entry(r.day.clone())
            .or_default()
            .entry(k)
            .or_default()
            .put(r);
        merge(&mut all_models, &r.model, &r.tokens);
        add(&mut tokens, &r.tokens);
        if let Some(a) = r.usd_actual {
            *actual.get_or_insert(0.0) += a;
        }
    }
    let owner_of = |k: &(String, String)| {
        let r = UsageRow {
            owner_kind: k.0.clone(),
            owner_id: k.1.clone(),
            day: String::new(),
            model: String::new(),
            sidechain: false,
            tokens: Tokens::default(),
            messages: 0,
            usd_actual: None,
        };
        (
            k.0.clone(),
            k.1.clone(),
            metas
                .get(r.owner_id.as_str())
                .copied()
                .filter(|_| k.0 == "session"),
        )
    };
    let mk_owner_line = |k: &(String, String), a: &Acc| {
        let (kind, id, meta) = owner_of(k);
        let o = Owner {
            kind: &kind,
            id: &id,
            meta,
        };
        let label = owner_label(d, &o);
        line_of(format!("{kind}:{id}"), label, a, d, Some(&o))
    };

    // Sessions that cannot be measured but belong to the period.
    let unmeasured: Vec<&SessionMeta> = d
        .sessions
        .iter()
        .filter(|s| s.unmeasured() && inr(&s.created_day))
        .collect();

    let owner_lines: Vec<Line> = per_owner.iter().map(|(k, a)| mk_owner_line(k, a)).collect();
    let mut lines: Vec<Line> = match by {
        By::Session => {
            let mut v = owner_lines.clone();
            for s in &unmeasured {
                v.push(Line {
                    key: format!("session:{}", s.id.as_str()),
                    label: s.title.clone(),
                    session: Some(s.id.clone()),
                    tokens: Tokens::default(),
                    messages: 0,
                    usd: Usd::None,
                    actual: None,
                    partial: false,
                    no_data: true,
                    result: s.result,
                    sub: None,
                    models: vec![],
                    children: vec![],
                });
            }
            order(&mut v);
            v
        }
        By::Day => {
            let mut v = vec![];
            for (day, owners) in &per_day_owner {
                let mut acc = Acc::default();
                let mut kids: Vec<Line> = vec![];
                for (k, a) in owners {
                    let mut l = mk_owner_line(k, a);
                    l.key = format!("{day}/{}", l.key);
                    kids.push(l);
                    acc.models.extend(a.models.iter().cloned());
                    acc.messages += a.messages;
                    if let Some(x) = a.actual {
                        *acc.actual.get_or_insert(0.0) += x;
                    }
                }
                // Merge duplicated models of the owners.
                let mut merged: Vec<(String, Tokens)> = vec![];
                for (m, t) in &acc.models {
                    merge(&mut merged, m, t);
                }
                acc.models = merged;
                // Cloud sessions created that day.
                for s in unmeasured.iter().filter(|s| &s.created_day == day) {
                    kids.push(Line {
                        key: format!("{day}/session:{}", s.id.as_str()),
                        label: s.title.clone(),
                        session: Some(s.id.clone()),
                        tokens: Tokens::default(),
                        messages: 0,
                        usd: Usd::None,
                        actual: None,
                        partial: false,
                        no_data: true,
                        result: s.result,
                        sub: None,
                        models: vec![],
                        children: vec![],
                    });
                }
                order(&mut kids);
                let mut l = line_of(day.clone(), day.clone(), &acc, d, None);
                l.partial = kids.iter().any(|k| k.partial);
                l.children = kids;
                v.push(l);
            }
            v
        }
        By::Model | By::Profile | By::Repo => {
            let mut groups: BTreeMap<String, Acc> = BTreeMap::new();
            for r in d.rows.iter().filter(|r| inr(&r.day)) {
                let meta = (r.owner_kind == "session")
                    .then(|| metas.get(r.owner_id.as_str()).copied())
                    .flatten();
                let o = Owner {
                    kind: r.owner_kind.as_str(),
                    id: r.owner_id.as_str(),
                    meta,
                };
                let key = match by {
                    By::Model => {
                        if r.model.is_empty() {
                            "(unknown model)".to_string()
                        } else {
                            r.model.clone()
                        }
                    }
                    By::Profile => o
                        .meta
                        .map(|m| m.profile.clone())
                        .unwrap_or_else(|| format!("({})", o.kind)),
                    _ => o
                        .meta
                        .and_then(|m| m.repo.clone())
                        .unwrap_or_else(|| "(no repo)".into()),
                };
                groups.entry(key).or_default().put(r);
            }
            let mut v: Vec<Line> = groups
                .iter()
                .map(|(k, a)| line_of(k.clone(), k.clone(), a, d, None))
                .collect();
            order(&mut v);
            v
        }
    };
    if by == By::Day {
        neil_core::sort::by(&mut lines, |a, b| a.key.cmp(&b.key));
    }

    // Totals and efficiency come from the owners, whatever the grouping.
    let mut est = 0.0;
    let mut incomplete = false;
    let mut by_model: Vec<(String, Tokens, Usd)> = all_models
        .iter()
        .map(|(m, t)| (m.clone(), *t, price(&[(m.clone(), *t)], &d.prices)))
        .collect();
    neil_core::sort::by(&mut by_model, |a, b| {
        b.2.value()
            .partial_cmp(&a.2.value())
            .unwrap_or(std::cmp::Ordering::Equal)
            .then(total(&b.1).cmp(&total(&a.1)))
    });
    for (_, _, u) in &by_model {
        est += u.value();
        incomplete |= matches!(u, Usd::Partial(_) | Usd::Unknown);
    }
    let (mut merged_cost, mut merged, mut merged_priced, mut no_pr, mut ended) = (0.0, 0, 0, 0, 0);
    let mut seen: Vec<&str> = vec![];
    let mut count = |m: &SessionMeta, cost: Option<f64>| {
        match m.result {
            Result::Merged => {
                merged += 1;
                if let Some(c) = cost {
                    merged_cost += c;
                    merged_priced += 1;
                }
                ended += 1;
            }
            Result::NoPr => {
                no_pr += 1;
                ended += 1;
            }
            Result::PrOpen | Result::PrClosed => ended += 1,
            Result::Active => {}
        };
    };
    for l in owner_lines.iter().filter(|l| l.session.is_some()) {
        if let Some(m) = l.session.as_ref().and_then(|id| metas.get(id.as_str())) {
            seen.push(m.id.as_str());
            count(m, (!matches!(l.usd, Usd::Unknown)).then(|| l.usd.value()));
        }
    }
    for s in &unmeasured {
        if !seen.contains(&s.id.as_str()) {
            count(s, None);
        }
    }
    Report {
        partial: lines.iter().any(|l| l.partial) || owner_lines.iter().any(|l| l.partial),
        lines,
        tokens,
        est,
        est_incomplete: incomplete,
        actual,
        without_cost: unmeasured.len(),
        by_model,
        merged_cost,
        merged,
        merged_priced,
        no_pr,
        ended,
    }
}

impl Report {
    /// Average cost of a merged PR; `None` when no merged session has cost data.
    pub fn cost_per_merged(&self) -> Option<f64> {
        (self.merged_priced > 0).then(|| self.merged_cost / self.merged_priced as f64)
    }
}

// ---- formatting -----------------------------------------------------------------------------

/// `812`, `48k`, `1.2M`.
pub fn fmt_tokens(n: u64) -> String {
    if n >= 1_000_000 {
        format!("{:.1}M", n as f64 / 1e6)
    } else if n >= 10_000 {
        format!("{}k", (n as f64 / 1e3).round() as u64)
    } else if n >= 1_000 {
        format!("{:.1}k", n as f64 / 1e3)
    } else {
        n.to_string()
    }
}

/// `$9.20`; small amounts keep a third digit so they do not read as zero.
pub fn fmt_usd(v: f64) -> String {
    if v > 0.0 && v < 0.10 {
        format!("${v:.3}")
    } else {
        format!("${v:.2}")
    }
}

/// The estimate as shown: `~$9.20`, `~$9.20+` (some models unpriced), `unknown`, or empty.
pub fn show_usd(u: Usd) -> String {
    match u {
        Usd::None => String::new(),
        Usd::Known(v) => format!("~{}", fmt_usd(v)),
        Usd::Partial(v) => format!("~{}+", fmt_usd(v)),
        Usd::Unknown => "unknown".into(),
    }
}

/// `1.2M in · 48k out · 8.1M cache`; `≥` in front when only part was read.
pub fn show_tokens(t: &Tokens, partial: bool) -> String {
    let cache = t.cache_read + t.cache_write_5m + t.cache_write_1h;
    format!(
        "{}{} in · {} out · {} cache",
        if partial { "≥ " } else { "" },
        fmt_tokens(t.input),
        fmt_tokens(t.output),
        fmt_tokens(cache)
    )
}

#[cfg(test)]
mod merged_cost_tests {
    use super::*;

    fn rep(cost: f64, merged: usize, priced: usize) -> Report {
        Report {
            merged_cost: cost,
            merged,
            merged_priced: priced,
            ..Report::default()
        }
    }

    #[test]
    fn no_cost_data_is_none_not_zero() {
        assert_eq!(rep(0.0, 2, 0).cost_per_merged(), None);
    }

    #[test]
    fn averages_only_the_priced_merged_sessions() {
        assert_eq!(rep(6.0, 3, 2).cost_per_merged(), Some(3.0));
    }
}
