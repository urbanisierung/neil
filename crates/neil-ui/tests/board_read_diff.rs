//! The 1 Hz board read is a change only when something shown changed (perf, idle repaint).
#[path = "../benches/common/mod.rs"]
mod common;
use neil_ui::model::{age_shown, fmt_age, same_shown_views, same_views};

#[test]
fn age_buckets_match_what_fmt_age_prints() {
    let mut prev = 0;
    for s in (0..200_000u64).chain([86_399, 86_400, 10 * 86_400 - 1, 10 * 86_400]) {
        assert_eq!(
            age_shown(s) == age_shown(prev),
            fmt_age(s) == fmt_age(prev),
            "{prev} vs {s}"
        );
        prev = s;
    }
}

#[test]
fn ticking_ages_inside_their_text_are_no_shown_change() {
    let a = common::fleet(50);
    let mut b = a.clone();
    for v in &mut b {
        v.facts.age_secs = 3600 + v.facts.age_secs % 60; // "1h" either way below
    }
    let mut c = b.clone();
    for v in &mut c {
        v.facts.age_secs += 1;
    }
    assert!(!same_views(&b, &c), "exact ages differ");
    assert!(same_shown_views(&b, &c), "both print 1h");
    // Seconds under a minute are not shown ("<1m"); crossing the minute is.
    let mut d = b.clone();
    d[0].facts.age_secs = 5;
    let mut e = d.clone();
    e[0].facts.age_secs = 59;
    assert!(same_shown_views(&d, &e), "both print <1m");
    e[0].facts.age_secs = 60;
    assert!(!same_shown_views(&d, &e));
    // Any other field is a change.
    let mut f = c.clone();
    f[3].title.push('!');
    assert!(!same_shown_views(&c, &f));
    let mut g = c.clone();
    g[7].facts.unread += 1;
    assert!(!same_shown_views(&c, &g));
    assert!(!same_shown_views(&c, &c[1..]), "length");
}

#[test]
fn age_flip_in_is_the_next_change_of_the_printed_age() {
    use neil_ui::model::age_flip_in;
    for s in (0..100_000u64)
        .chain(86_390..86_410)
        .chain([200_000, 400_000])
    {
        let d = age_flip_in(s);
        assert!(d >= 1);
        assert_eq!(
            fmt_age(s),
            fmt_age(s + d - 1),
            "{s}: same text until the flip"
        );
        assert_ne!(fmt_age(s), fmt_age(s + d), "{s}: flips after {d} s");
    }
}
