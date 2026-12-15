//! Price table (USD per million tokens). Longest model-id prefix wins; user overrides win
//! over the built-in table. Unknown model → `None` (tokens are shown, USD is `unknown`).
use std::collections::BTreeMap;

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Price {
    pub input: f64,
    pub output: f64,
    pub cache_read: f64,
    pub cache_write_5m: f64,
    pub cache_write_1h: f64,
}

/// Date the built-in table was taken from the public Anthropic pricing page.
pub const AS_OF: &str = "2026-12-03";

pub(crate) const fn p(i: f64, o: f64, cr: f64, w5: f64, w1: f64) -> Price {
    Price {
        input: i,
        output: o,
        cache_read: cr,
        cache_write_5m: w5,
        cache_write_1h: w1,
    }
}

/// `(model-id prefix, price)`. Haiku 5.5 uses the "prompts up to 100,000 tokens" tier.
/// Cache write multipliers: 1.25x (5m) and 2x (1h) of input.
pub const BUILTIN: &[(&str, Price)] = &[
    ("claude-fable-5-2", p(8.0, 40.0, 0.20, 10.0, 16.0)),
    ("claude-mythos-5-2", p(8.0, 40.0, 0.20, 10.0, 16.0)),
    ("claude-fable-5-1", p(10.0, 50.0, 0.25, 12.5, 20.0)),
    ("claude-mythos-5-1", p(10.0, 50.0, 0.25, 12.5, 20.0)),
    ("claude-fable-5", p(10.0, 50.0, 1.0, 12.5, 20.0)),
    ("claude-mythos-5", p(10.0, 50.0, 1.0, 12.5, 20.0)),
    ("claude-opus-5-5", p(4.0, 20.0, 0.20, 5.0, 8.0)),
    ("claude-opus-5", p(5.0, 25.0, 0.50, 6.25, 10.0)),
    ("claude-opus-4-8", p(5.0, 25.0, 0.50, 6.25, 10.0)),
    ("claude-opus-4-7", p(5.0, 25.0, 0.50, 6.25, 10.0)),
    ("claude-opus-4-6", p(5.0, 25.0, 0.50, 6.25, 10.0)),
    ("claude-opus-4-5", p(5.0, 25.0, 0.50, 6.25, 10.0)),
    ("claude-opus-4-1", p(15.0, 75.0, 1.50, 18.75, 30.0)),
    ("claude-opus-4", p(15.0, 75.0, 1.50, 18.75, 30.0)),
    ("claude-sonnet-5-5", p(2.0, 10.0, 0.10, 2.5, 4.0)),
    ("claude-sonnet-5", p(2.0, 10.0, 0.20, 2.5, 4.0)),
    ("claude-sonnet-4", p(3.0, 15.0, 0.30, 3.75, 6.0)),
    ("claude-haiku-5-5", p(0.10, 0.50, 0.01, 0.125, 0.20)),
    ("claude-haiku-4-5", p(1.0, 5.0, 0.10, 1.25, 2.0)),
];

/// Price of `model`: the longest matching prefix among `overrides` and the built-in table;
/// on equal length an override wins.
pub fn lookup(model: &str, overrides: &BTreeMap<String, Price>) -> Option<Price> {
    let best_o = overrides
        .iter()
        .filter(|(k, _)| !k.is_empty() && model.starts_with(k.as_str()))
        .max_by_key(|(k, _)| k.len());
    let best_b = BUILTIN
        .iter()
        .filter(|(k, _)| model.starts_with(k))
        .max_by_key(|(k, _)| k.len());
    match (best_o, best_b) {
        (Some((ko, po)), Some((kb, pb))) => Some(if ko.len() >= kb.len() { *po } else { *pb }),
        (Some((_, po)), None) => Some(*po),
        (None, Some((_, pb))) => Some(*pb),
        (None, None) => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn pr(i: f64) -> Price {
        p(i, i, i, i, i)
    }

    #[test]
    fn longest_prefix_wins() {
        let none = BTreeMap::new();
        assert_eq!(
            lookup("claude-opus-5-5-20260101", &none).unwrap().input,
            4.0
        );
        assert_eq!(lookup("claude-opus-5-1", &none).unwrap().input, 5.0);
        assert_eq!(lookup("claude-opus-4-1-2025", &none).unwrap().input, 15.0);
    }

    #[test]
    fn override_beats_builtin_and_unknown_is_none() {
        let mut o = BTreeMap::new();
        o.insert("claude-opus-5-5".to_string(), pr(99.0));
        assert_eq!(lookup("claude-opus-5-5-x", &o).unwrap().input, 99.0);
        // a longer built-in prefix still beats a shorter override
        let mut o = BTreeMap::new();
        o.insert("claude-opus".to_string(), pr(99.0));
        assert_eq!(lookup("claude-opus-5-5", &o).unwrap().input, 4.0);
        assert!(lookup("gpt-x", &o).is_none());
        assert!(lookup("", &BTreeMap::new()).is_none());
    }
}
