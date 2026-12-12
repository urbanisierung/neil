//! The title key (stage-spec §9.3 "Same title, one row"; PLAN tasks 10b.0, 10b.2). Pure
//! text: no state, no clock. Two titles are similar when their keys are equal, and only
//! then: no word distance, no prefix match.
//!
//! ```text
//! title_key(title):
//!   1. trim white space at both ends
//!   2. repeat: when the text ends with a counter, remove it and trim.
//!      A counter is "(" 1–4 digits ")" or "[" 1–4 digits "]".
//!   3. remove one "." or "…" at the end
//!   4. lower case; every run of white space becomes one space
//! ```
//!
//! The key is made when a title changes and kept as a number with the session
//! ([`KeyTable`], task 10b.2); the row pass of a lens never calls [`title_key`].
//!
//! Reading:
//! - **Steps 2 and 3 run until the text stays as it is.** §18 asks that the key of a key
//!   is the key (`title_key` is idempotent). With one pass that does not hold: "Tidy up
//!   (3)." would give "tidy up (3)", whose key is "tidy up". So "Tidy up (3)." and
//!   "Wait..." have the keys "tidy up" and "wait". A title with one "." or one "…" at its
//!   end, the case the spec names, has the key of the spec.
//! - A digit is an ASCII digit. `#479`, a bare number and a counter of five digits stay.

use crate::rail::Facts;
use neil_core::SessionId;
use std::{collections::HashMap, sync::Arc};

pub use neil_board::title_key::{title_key, without_counters};

/// The number of the empty key: a session with it is in no title row.
pub const NO_KEY: u32 = 0;

/// What the key table keeps for one session: the numbers the row pass of a lens reads.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct KeyRec {
    /// The number of its title key ([`NO_KEY`]: the empty key). Equal numbers, equal keys.
    pub key: u32,
    /// The place of its key in name order (the sort "name" of §9.3 is by title key).
    pub rank: u32,
    /// The number of its repository name (`rail::Fact::repo_full`).
    pub repo: u32,
}

#[derive(Clone, Debug)]
struct Kept {
    title: String,
    key: u32,
    repo: u32,
}

/// The key table (§9.3 "Cost", PLAN task 10b.2): the title key of every session as a
/// number. A key is made when a session is new or its title changed ([`KeyTable::update`],
/// on a board read); the row pass of a lens reads numbers only and never calls
/// [`title_key`]. A number names one key text for the run.
///
/// Reading: the numbers of keys that no session has any more are kept (a title that comes
/// back has its number again); the table grows by the distinct keys of a run.
#[derive(Clone, Debug, Default)]
pub struct KeyTable {
    /// The facts the table was last brought up to.
    of: Option<Arc<Facts>>,
    keys: HashMap<String, u32>,
    texts: Vec<String>,
    /// By key number: its place among the key texts in order.
    ranks: Vec<u32>,
    repos: HashMap<String, u32>,
    repo_texts: Vec<String>,
    recs: HashMap<SessionId, Kept>,
    /// (key, repository) of every session, in the order `of` gives its sessions. The
    /// table holds `of`, so the facts do not change under it and the order stays.
    seq: Vec<(u32, u32)>,
    /// Keys made by the last [`KeyTable::update`] (for the tests and the bench).
    pub made: usize,
}

impl KeyTable {
    /// Whether the table is the table of `rail` (a pointer compare).
    pub fn is_for(&self, rail: &Arc<Facts>) -> bool {
        self.of.as_ref().is_some_and(|o| Arc::ptr_eq(o, rail))
    }

    /// Brings the table up to `rail`: a key is made only for a session that is new or has
    /// a new title; sessions that are gone are dropped. Nothing is done for the facts the
    /// table has already.
    pub fn update(&mut self, rail: &Arc<Facts>) {
        if self.is_for(rail) {
            return;
        }
        if self.texts.is_empty() {
            self.keys.insert(String::new(), NO_KEY);
            self.texts.push(String::new());
        }
        let known = self.texts.len();
        self.made = 0;
        self.seq.clear();
        self.seq.reserve(rail.len());
        for (id, f) in rail.iter() {
            let rec = match self.recs.get_mut(id) {
                Some(r) => {
                    if r.title != f.title {
                        r.key = intern(&mut self.keys, &mut self.texts, title_key(&f.title));
                        r.title.clone_from(&f.title);
                        self.made += 1;
                    }
                    if self.repo_texts[r.repo as usize] != f.repo_full {
                        r.repo = intern(&mut self.repos, &mut self.repo_texts, f.repo_full.clone());
                    }
                    (r.key, r.repo)
                }
                None => {
                    let rec = Kept {
                        title: f.title.clone(),
                        key: intern(&mut self.keys, &mut self.texts, title_key(&f.title)),
                        repo: intern(&mut self.repos, &mut self.repo_texts, f.repo_full.clone()),
                    };
                    self.made += 1;
                    let numbers = (rec.key, rec.repo);
                    self.recs.insert(id.clone(), rec);
                    numbers
                }
            };
            self.seq.push(rec);
        }
        if self.recs.len() > rail.len() {
            self.recs.retain(|id, _| rail.contains_key(id));
        }
        if self.texts.len() != known {
            let mut by_text: Vec<u32> = (0..self.texts.len() as u32).collect();
            neil_core::sort::by(&mut by_text, |a, b| {
                self.texts[*a as usize].cmp(&self.texts[*b as usize])
            });
            self.ranks.resize(self.texts.len(), 0);
            for (place, key) in by_text.into_iter().enumerate() {
                self.ranks[key as usize] = place as u32;
            }
        }
        self.of = Some(rail.clone());
    }

    /// The numbers of session `id`; `None` for a session the table does not have.
    pub fn rec(&self, id: &SessionId) -> Option<KeyRec> {
        let r = self.recs.get(id)?;
        Some(KeyRec {
            key: r.key,
            rank: self.ranks[r.key as usize],
            repo: r.repo,
        })
    }

    /// The numbers of every session, in the order the facts the table is for
    /// ([`KeyTable::is_for`]) give their sessions: the row pass reads them with no look-up.
    pub fn in_order(&self) -> impl Iterator<Item = KeyRec> + '_ {
        self.seq.iter().map(|(key, repo)| KeyRec {
            key: *key,
            rank: self.ranks[*key as usize],
            repo: *repo,
        })
    }

    /// The text of key number `key`.
    pub fn text(&self, key: u32) -> &str {
        self.texts.get(key as usize).map_or("", String::as_str)
    }

    /// The name of repository number `repo`.
    pub fn repo(&self, repo: u32) -> &str {
        self.repo_texts
            .get(repo as usize)
            .map_or("", String::as_str)
    }

    /// How many repository names have a number.
    pub fn repos(&self) -> usize {
        self.repo_texts.len()
    }
}

fn intern(map: &mut HashMap<String, u32>, texts: &mut Vec<String>, text: String) -> u32 {
    if let Some(n) = map.get(&text) {
        return *n;
    }
    let n = texts.len() as u32;
    texts.push(text.clone());
    map.insert(text, n);
    n
}
