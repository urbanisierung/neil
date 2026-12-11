//! Small-code sorting for cold paths (CLI, config, view-models built once per event).
//!
//! `slice::sort_by` compiles a whole driftsort per closure: about 0.6 KB to 6 KB each, and
//! the binary had over a thousand of them (692 KB, docs/design/size-2026-12.md). These
//! helpers sort a list of indices with one shared, non-generic sort behind a `dyn`
//! comparator and then move the elements into place: per call site only the comparator and
//! a short permutation loop are compiled.
//!
//! Stable, like `sort_by`. About one indirect call per comparison slower: keep
//! `slice::sort_by` on per-frame paths with large lists (the board, the TUI frame).

use std::cmp::Ordering;

/// Sorts `v` with `cmp`, stable. Same result as `v.sort_by(cmp)`.
pub fn by<T>(v: &mut [T], mut cmp: impl FnMut(&T, &T) -> Ordering) {
    if v.len() < 2 {
        return;
    }
    let mut idx = (0..v.len()).collect::<Vec<usize>>();
    sort_idx(&mut idx, &mut |a, b| cmp(&v[a], &v[b]));
    permute(v, &mut idx);
}

/// Sorts `v` by `key`, stable. Same result as `v.sort_by_key(key)`.
pub fn by_key<T, K: Ord>(v: &mut [T], mut key: impl FnMut(&T) -> K) {
    by(v, |a, b| key(a).cmp(&key(b)));
}

/// `collect()` without the sort: `BTreeMap`/`BTreeSet` `FromIterator` sorts the items before
/// it builds the tree (one more driftsort per item type); `gather` inserts them (`Extend`).
/// Same result, duplicate keys included (the last value wins).
pub trait Gather: Iterator + Sized {
    fn gather<C: Default + Extend<Self::Item>>(self) -> C {
        let mut c = C::default();
        c.extend(self);
        c
    }
}

impl<I: Iterator> Gather for I {}

/// The one compiled sort: indices by a comparator of indices.
#[inline(never)]
fn sort_idx(idx: &mut [usize], cmp: &mut dyn FnMut(usize, usize) -> Ordering) {
    idx.sort_by(|a, b| cmp(*a, *b));
}

/// Puts `v[idx[i]]` at `i` for every `i`, following the permutation's cycles with swaps.
/// `idx` is left as the identity.
fn permute<T>(v: &mut [T], idx: &mut [usize]) {
    for i in 0..idx.len() {
        let mut cur = i;
        while idx[cur] != i {
            let next = idx[cur];
            v.swap(cur, next);
            idx[cur] = cur;
            cur = next;
        }
        idx[cur] = cur;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn small_and_stable() {
        let mut e: Vec<(u8, u8)> = vec![];
        by(&mut e, |a, b| a.cmp(b));
        let mut v = vec![(2, 'a'), (1, 'b'), (2, 'c'), (0, 'd'), (1, 'e')];
        by_key(&mut v, |x| x.0);
        assert_eq!(v, [(0, 'd'), (1, 'b'), (1, 'e'), (2, 'a'), (2, 'c')]);
        let mut s = vec!["b".to_string(), "a".into(), "c".into()];
        by(&mut s, |a, b| b.cmp(a));
        assert_eq!(s, ["c", "b", "a"]);
    }

    #[test]
    fn gather_is_collect() {
        use std::collections::{BTreeMap, BTreeSet};
        let v = [(3, 'a'), (1, 'b'), (3, 'c'), (2, 'd')];
        let a: BTreeMap<_, _> = v.iter().copied().collect();
        let b: BTreeMap<_, _> = v.iter().copied().gather();
        assert_eq!(a, b);
        let a: BTreeSet<_> = v.iter().map(|x| x.0).collect();
        let b: BTreeSet<_> = v.iter().map(|x| x.0).gather();
        assert_eq!(a, b);
    }

    #[test]
    fn same_as_std() {
        let mut x = 0x2545_f491_4f6c_dd1du64;
        for n in 0..300 {
            let v: Vec<(u64, usize)> = (0..n)
                .map(|i| {
                    x ^= x << 13;
                    x ^= x >> 7;
                    x ^= x << 17;
                    (x % 8, i)
                })
                .collect();
            let mut a = v.clone();
            let mut b = v;
            a.sort_by_key(|e| e.0);
            by_key(&mut b, |e| e.0);
            assert_eq!(a, b);
        }
    }
}
