//! USD estimate: Σ tokens × price(model), computed at read time.
//! Not modelled: fast mode, service tiers, server tool fees, batch discounts.
use super::{Tokens, prices::Price};

pub fn estimate_usd(t: &Tokens, p: &Price) -> f64 {
    (t.input as f64 * p.input
        + t.output as f64 * p.output
        + t.cache_read as f64 * p.cache_read
        + t.cache_write_5m as f64 * p.cache_write_5m
        + t.cache_write_1h as f64 * p.cache_write_1h)
        / 1_000_000.0
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::ledger::prices::p;

    #[test]
    fn sums_each_counter_per_million() {
        let t = Tokens {
            input: 1_000_000,
            output: 500_000,
            cache_read: 2_000_000,
            cache_write_5m: 1_000_000,
            cache_write_1h: 1_000_000,
        };
        let usd = estimate_usd(&t, &p(1.0, 2.0, 0.5, 1.25, 2.0));
        assert!((usd - (1.0 + 1.0 + 1.0 + 1.25 + 2.0)).abs() < 1e-9);
    }
}
