//! Five-field cron (`m h dom mon dow`): `*`, `n`, `a-b`, `*/n`, `a-b/n`, lists.
//! dom/dow follow classic cron: if both are restricted, either may match.

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Cron {
    min: u64,
    hour: u64,
    dom: u64,
    mon: u64,
    dow: u64,
    dom_star: bool,
    dow_star: bool,
}

fn field(s: &str, lo: u32, hi: u32) -> Result<(u64, bool), String> {
    let mut bits = 0u64;
    for part in s.split(',') {
        let (range, step) = match part.split_once('/') {
            Some((r, st)) => (
                r,
                st.parse::<u32>()
                    .ok()
                    .filter(|n| *n > 0)
                    .ok_or(format!("bad step in {part:?}"))?,
            ),
            None => (part, 1),
        };
        let (a, b) = if range == "*" {
            (lo, hi)
        } else if let Some((a, b)) = range.split_once('-') {
            (num(a)?, num(b)?)
        } else {
            let n = num(range)?;
            (n, if step > 1 { hi } else { n })
        };
        if a < lo || b > hi || a > b {
            return Err(format!("{part:?} out of range {lo}-{hi}"));
        }
        let mut i = a;
        while i <= b {
            bits |= 1 << i;
            i += step;
        }
    }
    Ok((bits, s == "*"))
}
fn num(s: &str) -> Result<u32, String> {
    s.parse().map_err(|_| format!("bad number {s:?}"))
}

impl Cron {
    pub fn parse(s: &str) -> Result<Self, String> {
        let f: Vec<&str> = s.split_whitespace().collect();
        let [mi, h, dom, mon, dow] = f[..] else {
            return Err(format!("cron {s:?} needs 5 fields"));
        };
        let (mut dw, dow_star) = field(dow, 0, 7)?;
        if dw & (1 << 7) != 0 {
            dw |= 1; // 7 = Sunday
        }
        let (dm, dom_star) = field(dom, 1, 31)?;
        Ok(Self {
            min: field(mi, 0, 59)?.0,
            hour: field(h, 0, 23)?.0,
            dom: dm,
            mon: field(mon, 1, 12)?.0,
            dow: dw,
            dom_star,
            dow_star,
        })
    }

    /// `dow`: 0 = Sunday.
    pub fn matches(&self, min: u8, hour: u8, dom: u8, mon: u8, dow: u8) -> bool {
        let b = |m: u64, v: u8| m & (1 << v) != 0;
        let day = match (self.dom_star, self.dow_star) {
            (false, false) => b(self.dom, dom) || b(self.dow, dow),
            _ => b(self.dom, dom) && b(self.dow, dow),
        };
        b(self.min, min) && b(self.hour, hour) && b(self.mon, mon) && day
    }

    pub fn min_ok(&self, min: u8) -> bool {
        self.min & (1 << min) != 0
    }
    pub fn hour_ok(&self, hour: u8) -> bool {
        self.hour & (1 << hour) != 0
    }
    /// Day part only (dom / mon / dow with the classic OR rule). `dow`: 0 = Sunday.
    pub fn day_ok(&self, dom: u8, mon: u8, dow: u8) -> bool {
        self.matches(
            self.min.trailing_zeros() as u8,
            self.hour.trailing_zeros() as u8,
            dom,
            mon,
            dow,
        )
    }

    pub fn matches_at(&self, t: time::OffsetDateTime) -> bool {
        self.matches(
            t.minute(),
            t.hour(),
            t.day(),
            u8::from(t.month()),
            t.weekday().number_days_from_sunday(),
        )
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn weekday_mornings() {
        let c = Cron::parse("30 8 * * 1-5").unwrap();
        assert!(c.matches(30, 8, 3, 12, 3));
        assert!(!c.matches(30, 8, 6, 12, 6));
        assert!(!c.matches(31, 8, 3, 12, 3));
    }
    #[test]
    fn steps_lists_sunday() {
        let c = Cron::parse("*/15 0,12 * * 7").unwrap();
        assert!(c.matches(45, 12, 1, 1, 0));
        assert!(!c.matches(50, 12, 1, 1, 0));
        assert!(Cron::parse("* * *").is_err());
        assert!(Cron::parse("60 * * * *").is_err());
        assert!(Cron::parse("*/0 * * * *").is_err());
        let d = Cron::parse("0 0 1 * 1").unwrap(); // dom OR dow
        assert!(d.matches(0, 0, 1, 5, 4) && d.matches(0, 0, 9, 5, 1));
    }
}
