//! Schedules in words (Z, stage rubric "no raw codes"): `cron 30 2 * * * Europe/Berlin`
//! reads `daily 02:30 Berlin`, `cron 0 9 * * 1 Europe/Berlin` reads `Mondays 09:00 Berlin`.
//! A small local formatter for the shapes workflow files use; anything else is shown as
//! written. Pure; no clock, no time zone database.

const DAYS: [&str; 7] = [
    "Sundays",
    "Mondays",
    "Tuesdays",
    "Wednesdays",
    "Thursdays",
    "Fridays",
    "Saturdays",
];
const SHORT: [&str; 7] = ["Sun", "Mon", "Tue", "Wed", "Thu", "Fri", "Sat"];

/// The place of a time zone: `Europe/Berlin` → `Berlin`, `America/New_York` → `New York`.
pub fn zone(tz: &str) -> String {
    tz.rsplit('/').next().unwrap_or(tz).replace('_', " ")
}

fn num(s: &str, max: u32) -> Option<u32> {
    s.parse::<u32>().ok().filter(|n| *n <= max)
}

fn day(s: &str) -> Option<usize> {
    num(s, 7).map(|d| (d % 7) as usize)
}

/// The days of a day-of-week field: `1` → `Mondays`, `1-5` → `weekdays`, `0,6` / `6,0` →
/// `weekends`, `1,3` → `Mon, Wed`.
fn days(f: &str) -> Option<String> {
    if f == "*" {
        return Some("daily".into());
    }
    if let Some(d) = day(f) {
        return Some(DAYS[d].into());
    }
    if f == "1-5" {
        return Some("weekdays".into());
    }
    let mut v: Vec<usize> = f.split(',').map(day).collect::<Option<_>>()?;
    v.sort_unstable();
    v.dedup();
    if v == [0, 6] {
        return Some("weekends".into());
    }
    Some(v.iter().map(|d| SHORT[*d]).collect::<Vec<_>>().join(", "))
}

fn ordinal(n: u32) -> String {
    let suf = match (n % 10, n % 100) {
        (_, 11..=13) => "th",
        (1, _) => "st",
        (2, _) => "nd",
        (3, _) => "rd",
        _ => "th",
    };
    format!("{n}{suf}")
}

/// The five fields in words, with no zone; `None` for a shape it does not know.
fn fields(f: &[&str]) -> Option<String> {
    let [m, h, dom, mon, dow] = f else {
        return None;
    };
    if *mon != "*" {
        return None;
    }
    // Every n minutes / every hour.
    if let Some(n) = m.strip_prefix("*/").and_then(|n| num(n, 59)) {
        return (*h == "*" && *dom == "*" && *dow == "*").then(|| format!("every {n} min"));
    }
    let m = num(m, 59)?;
    if *h == "*" {
        return (*dom == "*" && *dow == "*").then(|| format!("hourly at :{m:02}"));
    }
    if let Some(n) = h.strip_prefix("*/").and_then(|n| num(n, 23)) {
        return (*dom == "*" && *dow == "*").then(|| format!("every {n} h at :{m:02}"));
    }
    let h = num(h, 23)?;
    let at = format!("{h:02}:{m:02}");
    match (*dom, *dow) {
        ("*", dow) => Some(format!("{} {at}", days(dow)?)),
        (d, "*") => Some(format!("monthly on the {} {at}", ordinal(num(d, 31)?))),
        _ => None,
    }
}

/// A schedule rule in words. `cron <5 fields> [zone]` is read; any other rule (`every 6h`)
/// and any cron it cannot read is returned as written.
pub fn words(rule: &str) -> String {
    let Some(rest) = rule.strip_prefix("cron ") else {
        return rule.to_string();
    };
    let parts: Vec<&str> = rest.split_whitespace().collect();
    let (f, tz) = match parts.len() {
        5 => (&parts[..], None),
        6 => (&parts[..5], Some(parts[5])),
        _ => return rule.to_string(),
    };
    match fields(f) {
        Some(w) => match tz {
            Some(z) => format!("{w} {}", zone(z)),
            None => w,
        },
        None => rule.to_string(),
    }
}

const MONTHS: [&str; 12] = [
    "Jan", "Feb", "Mar", "Apr", "May", "Jun", "Jul", "Aug", "Sep", "Oct", "Nov", "Dec",
];

/// The day of the week of a date, 0 Sunday (Sakamoto).
fn weekday(y: i64, m: i64, d: i64) -> usize {
    const T: [i64; 12] = [0, 3, 2, 5, 0, 3, 5, 1, 4, 6, 2, 4];
    let y = if m < 3 { y - 1 } else { y };
    ((y + y / 4 - y / 100 + y / 400 + T[m as usize - 1] + d).rem_euclid(7)) as usize
}

/// A next-run text in words: `next 2026-12-10 02:30 Europe/Berlin` → `next Thu 10 Dec 02:30
/// Berlin`. A text of another shape (`off`, why there is none) is returned as written.
pub fn next_words(next: &str) -> String {
    let (lead, rest) = match next.strip_prefix("next ") {
        Some(r) => ("next ", r),
        None => ("", next),
    };
    let parts: Vec<&str> = rest.split_whitespace().collect();
    let (Some(date), Some(at)) = (parts.first(), parts.get(1)) else {
        return next.to_string();
    };
    if parts.len() > 3 || at.len() != 5 || at.as_bytes()[2] != b':' {
        return next.to_string();
    }
    let ymd: Vec<i64> = date.split('-').filter_map(|p| p.parse().ok()).collect();
    let [y, mo, d] = ymd[..] else {
        return next.to_string();
    };
    if !(1..=12).contains(&mo) || !(1..=31).contains(&d) {
        return next.to_string();
    }
    let wd = SHORT[weekday(y, mo, d)];
    let mon = MONTHS[mo as usize - 1];
    let z = parts
        .get(2)
        .map(|z| format!(" {}", zone(z)))
        .unwrap_or_default();
    format!("{lead}{wd} {d} {mon} {at}{z}")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn common_shapes_read_as_words() {
        for (rule, want) in [
            ("cron 30 2 * * * Europe/Berlin", "daily 02:30 Berlin"),
            ("cron 0 9 * * 1 Europe/Berlin", "Mondays 09:00 Berlin"),
            ("cron 0 9 * * 7", "Sundays 09:00"),
            ("cron 0 9 * * 1-5 UTC", "weekdays 09:00 UTC"),
            ("cron 0 10 * * 6,0", "weekends 10:00"),
            ("cron 15 8 * * 1,3", "Mon, Wed 08:15"),
            ("cron 5 * * * *", "hourly at :05"),
            ("cron */15 * * * *", "every 15 min"),
            ("cron 0 */6 * * *", "every 6 h at :00"),
            (
                "cron 0 7 1 * * America/New_York",
                "monthly on the 1st 07:00 New York",
            ),
            ("cron 0 7 22 * *", "monthly on the 22nd 07:00"),
        ] {
            assert_eq!(words(rule), want, "{rule}");
        }
    }

    #[test]
    fn unknown_shapes_stay_raw() {
        for rule in [
            "every 6h",
            "cron 0 9 * 1 *",
            "cron 0 9 1 * 1",
            "cron 61 9 * * *",
            "cron 0 9 * * MON",
            "cron 0 9 * *",
            "cron 0 9 * * * UTC extra",
            "",
        ] {
            assert_eq!(words(rule), rule);
        }
    }

    #[test]
    fn next_run_reads_as_a_day() {
        assert_eq!(
            next_words("next 2026-12-10 02:30 Europe/Berlin"),
            "next Thu 10 Dec 02:30 Berlin"
        );
        assert_eq!(next_words("2026-12-14 09:00"), "Mon 14 Dec 09:00");
        for raw in [
            "off",
            "disabled (would run 2026-12-07 09:00 Europe/Berlin)",
            "next soon",
        ] {
            assert_eq!(next_words(raw), raw);
        }
    }
}
