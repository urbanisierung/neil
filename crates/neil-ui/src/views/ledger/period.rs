//! The period the ledger shows: a size (day, week, month, all) and an anchor day.
use super::date;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Default)]
pub enum Size {
    Day,
    #[default]
    Week,
    Month,
    All,
}

impl Size {
    pub const ALL: [Size; 4] = [Size::Day, Size::Week, Size::Month, Size::All];
    pub fn name(self) -> &'static str {
        match self {
            Size::Day => "day",
            Size::Week => "week",
            Size::Month => "month",
            Size::All => "all",
        }
    }
    pub fn parse(s: &str) -> Option<Size> {
        Size::ALL.into_iter().find(|z| z.name() == s)
    }
    fn step(self, by: i64) -> Size {
        let i = Size::ALL.iter().position(|z| *z == self).unwrap_or(0) as i64;
        Size::ALL[(i + by).rem_euclid(4) as usize]
    }
    pub fn larger(self) -> Size {
        self.step(1)
    }
    pub fn smaller(self) -> Size {
        self.step(-1)
    }
}

/// `anchor`: any day inside the period (`None`: the period holding today).
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Period {
    pub size: Size,
    pub anchor: Option<String>,
}

/// Day range `(from, to)` inclusive, as strings that compare like dates.
pub type Range = (String, String);

impl Period {
    pub fn new(size: Size) -> Self {
        Self { size, anchor: None }
    }

    fn anchor_n(&self, today: &str) -> Option<i64> {
        self.anchor
            .as_deref()
            .and_then(date::parse)
            .or_else(|| date::parse(today))
    }

    /// The days the period covers. `All` is open on both sides.
    pub fn range(&self, today: &str) -> Range {
        let Some(a) = self.anchor_n(today) else {
            return ("0000-00-00".into(), "9999-99-99".into());
        };
        let (from, to) = match self.size {
            Size::Day => (a, a),
            Size::Week => {
                let m = a - date::weekday(a);
                (m, m + 6)
            }
            Size::Month => {
                let s = date::month_start(a, 0);
                (s, date::month_start(a, 1) - 1)
            }
            Size::All => return ("0000-00-00".into(), "9999-99-99".into()),
        };
        (date::format(from), date::format(to))
    }

    /// One period earlier (`All` has none).
    pub fn prev(&self, today: &str) -> Period {
        self.shift(today, -1)
    }

    /// One period later, never past the one holding today.
    pub fn next(&self, today: &str) -> Period {
        self.shift(today, 1)
    }

    fn shift(&self, today: &str, dir: i64) -> Period {
        let Some(a) = self.anchor_n(today) else {
            return self.clone();
        };
        let to = match self.size {
            Size::Day => a + dir,
            Size::Week => a + 7 * dir,
            Size::Month => date::month_start(a, dir),
            Size::All => return self.clone(),
        };
        let t = date::parse(today).unwrap_or(to);
        let max = Period {
            size: self.size,
            anchor: Some(date::format(t)),
        };
        let cand = Period {
            size: self.size,
            anchor: Some(date::format(to)),
        };
        if dir > 0 && cand.range(today).0 > max.range(today).1 {
            return max;
        }
        cand
    }

    pub fn with_size(&self, size: Size) -> Period {
        Period {
            size,
            anchor: self.anchor.clone(),
        }
    }

    /// Whether the period holds today.
    pub fn is_current(&self, today: &str) -> bool {
        let (f, t) = self.range(today);
        f.as_str() <= today && today <= t.as_str()
    }

    /// `this week`, `week of 30 Nov`, `Wed 2 Dec`, `Nov 2026`, `all time`.
    pub fn label(&self, today: &str) -> String {
        let cur = self.is_current(today);
        let Some(a) = self.anchor_n(today) else {
            return "all time".into();
        };
        match self.size {
            Size::All => "all time".into(),
            Size::Day if cur => "today".into(),
            Size::Week if cur => "this week".into(),
            Size::Month if cur => "this month".into(),
            Size::Day => date::short(a),
            Size::Week => {
                let m = a - date::weekday(a);
                let (_, mo, d) = date::civil_from_days(m);
                format!("week of {d} {}", date::MONTHS[(mo - 1) as usize])
            }
            Size::Month => {
                let (y, m, _) = date::civil_from_days(a);
                format!("{} {y}", date::MONTHS[(m - 1) as usize])
            }
        }
    }
}
