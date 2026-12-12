//! Repeated events in a row are one row `× n` (stage-spec §7.2: "Equal events that follow
//! each other are one row with `× n` and the time of the newest"; §9.3: the peek's
//! Activity shows "equal events in a row are one row with × n").
//!
//! Pure and generic, so the Activity rows of phase 8.1 and the peek's Activity list can
//! share it. Items are given newest first. A run keeps the first (newest) item and counts
//! the equal items that follow it, so the row shows the newest time.
//!
//! Reading: "equal" means equal by a caller-given key (for example the event kind and its
//! subject), not by the whole item, so the caller decides what counts as the same event.
//! Only neighbours are merged: `A B A` stays three runs.

/// One row of a list where equal neighbours are one row (§7.2): the newest item and the
/// number of items it stands for.
#[derive(Debug, PartialEq, Eq)]
pub struct Run<'a, T> {
    pub item: &'a T,
    pub n: usize,
}

/// Groups `items` (newest first) into runs of equal neighbours by `key`. Each run keeps its
/// first item and counts the equal items after it. Allocates only the result vector.
pub fn runs<'a, T, K: PartialEq>(items: &'a [T], key: impl Fn(&T) -> K) -> Vec<Run<'a, T>> {
    let mut out: Vec<Run<'a, T>> = Vec::new();
    let mut last: Option<K> = None;
    for item in items {
        let k = key(item);
        if last.as_ref() == Some(&k) {
            if let Some(run) = out.last_mut() {
                run.n += 1;
            }
        } else {
            out.push(Run { item, n: 1 });
            last = Some(k);
        }
    }
    out
}

/// The `× n` mark of a run: `Some("× 3")` for `n > 1`, `None` for a single event (§7.2).
pub fn times(n: usize) -> Option<String> {
    (n > 1).then(|| format!("× {n}"))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn keyed(items: &[(&'static str, u8)]) -> Vec<(&'static str, u8)> {
        items.to_vec()
    }

    #[test]
    fn empty_has_no_runs() {
        let items: Vec<(&str, u8)> = Vec::new();
        assert!(runs(&items, |i| i.1).is_empty());
    }

    #[test]
    fn single_item_is_one_run_of_one() {
        let items = keyed(&[("a", 1)]);
        let r = runs(&items, |i| i.1);
        assert_eq!(r.len(), 1);
        assert_eq!(r[0].n, 1);
        assert_eq!(r[0].item.0, "a");
    }

    #[test]
    fn all_equal_is_one_run() {
        let items = keyed(&[("c", 7), ("b", 7), ("a", 7), ("z", 7)]);
        let r = runs(&items, |i| i.1);
        assert_eq!(r.len(), 1);
        assert_eq!(r[0].n, 4);
    }

    #[test]
    fn alternating_stays_three_runs() {
        let items = keyed(&[("x", 1), ("y", 2), ("z", 1)]);
        let r = runs(&items, |i| i.1);
        assert_eq!(r.len(), 3);
        assert!(r.iter().all(|run| run.n == 1));
    }

    #[test]
    fn newest_item_is_kept_and_only_neighbours_merge() {
        // Newest first: two equal `1`s, then one `2`, then a `1` again (not merged with the first).
        let items = keyed(&[("new", 1), ("mid", 1), ("old", 2), ("oldest", 1)]);
        let r = runs(&items, |i| i.1);
        assert_eq!(r.len(), 3);
        assert_eq!((r[0].item.0, r[0].n), ("new", 2));
        assert_eq!((r[1].item.0, r[1].n), ("old", 1));
        assert_eq!((r[2].item.0, r[2].n), ("oldest", 1));
    }

    #[test]
    fn times_marks_only_repeats() {
        assert_eq!(times(0), None);
        assert_eq!(times(1), None);
        assert_eq!(times(2).as_deref(), Some("× 2"));
        assert_eq!(times(3).as_deref(), Some("× 3"));
    }
}
