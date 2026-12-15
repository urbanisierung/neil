//! The remind prompt (docs/research/round-3-plan.md §2.6): what the person types to set a
//! reminder on a row. Pure: the clock and the zone come in as arguments, nothing is stored
//! here. Forms: `1h`, `1h30m check CI`, `tomorrow`, `tomorrow 9`, `tomorrow 9:30 text`.
//! The first words are the time, the rest is the text (kept short, one line).
use neil_ui::duration::parse_duration;

/// Hour used for a bare `tomorrow`.
pub const DEFAULT_HOUR: u32 = 9;
const HELP: &str = "Type 1h, 2d, tomorrow 9, then an optional note";

/// A reminder as typed.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Remind {
    /// Unix seconds.
    pub at: i64,
    pub text: String,
}

fn hour_min(s: &str) -> Option<(u32, u32)> {
    let s = s.to_ascii_lowercase();
    let (s, pm, am) = match (s.strip_suffix("pm"), s.strip_suffix("am")) {
        (Some(r), _) => (r.to_string(), true, false),
        (_, Some(r)) => (r.to_string(), false, true),
        _ => (s, false, false),
    };
    let (h, m) = match s.split_once(':') {
        Some((h, m)) => (h.parse::<u32>().ok()?, m.parse::<u32>().ok()?),
        None => (s.parse::<u32>().ok()?, 0),
    };
    let h = match (am, pm) {
        (false, false) => h,
        _ if !(1..=12).contains(&h) => return None,
        (_, true) => h % 12 + 12,
        (true, _) => h % 12,
    };
    (h < 24 && m < 60).then_some((h, m))
}

/// Parses `input` at `now` (unix s) in a zone `offset` seconds east of UTC.
pub fn parse(input: &str, now: i64, offset: i64) -> Result<Remind, String> {
    let input = input.trim();
    let (first, rest) = input.split_once(char::is_whitespace).unwrap_or((input, ""));
    let rest = rest.trim_start();
    if first.is_empty() {
        return Err(HELP.into());
    }
    if first.eq_ignore_ascii_case("tomorrow") {
        let (hm, text) = match rest.split_once(char::is_whitespace).unwrap_or((rest, "")) {
            (w, t) if !w.is_empty() && hour_min(w).is_some() => (hour_min(w), t.trim()),
            _ => (None, rest),
        };
        let (h, m) = hm.unwrap_or((DEFAULT_HOUR, 0));
        let day = (now + offset).div_euclid(86_400) + 1;
        let at = day * 86_400 + i64::from(h) * 3600 + i64::from(m) * 60 - offset;
        return Ok(Remind {
            at,
            text: text.to_string(),
        });
    }
    let secs = parse_duration(first).map_err(|_| HELP.to_string())?;
    Ok(Remind {
        at: now + i64::from(secs),
        text: rest.to_string(),
    })
}

/// When `at` is, for the person, seen at `now` in a zone `offset` seconds east of UTC:
/// `14:05`, `tomorrow 09:00`, or `in 3 days, 09:00`.
pub fn when(at: i64, now: i64, offset: i64) -> String {
    let local = at + offset;
    let days = local.div_euclid(86_400) - (now + offset).div_euclid(86_400);
    let s = local.rem_euclid(86_400);
    let hm = format!("{:02}:{:02}", s / 3600, s % 3600 / 60);
    match days {
        ..=0 => hm,
        1 => format!("tomorrow {hm}"),
        n => format!("in {n} days, {hm}"),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    // 2026-12-13 10:00:00 UTC.
    const NOW: i64 = 1_797_156_000;

    #[test]
    fn durations() {
        assert_eq!(parse("1h", NOW, 0).unwrap().at, NOW + 3600);
        let r = parse("1h30m  check CI", NOW, 0).unwrap();
        assert_eq!((r.at, r.text.as_str()), (NOW + 5400, "check CI"));
    }

    #[test]
    fn tomorrow_in_the_local_zone() {
        // UTC+2: 12:00 local on the 13th; tomorrow 9:00 local = 07:00 UTC on the 14th.
        let r = parse("tomorrow 9 look at #reviews", NOW, 7200).unwrap();
        let day14 = (NOW + 7200).div_euclid(86_400) * 86_400 + 86_400;
        assert_eq!(r.at, day14 + 9 * 3600 - 7200);
        assert_eq!(r.text, "look at #reviews");
    }

    #[test]
    fn tomorrow_forms() {
        let d = ((NOW).div_euclid(86_400) + 1) * 86_400;
        assert_eq!(parse("tomorrow", NOW, 0).unwrap().at, d + 9 * 3600);
        assert_eq!(
            parse("tomorrow 9:30", NOW, 0).unwrap().at,
            d + 9 * 3600 + 1800
        );
        assert_eq!(parse("tomorrow 5pm", NOW, 0).unwrap().at, d + 17 * 3600);
        assert_eq!(parse("tomorrow 12am", NOW, 0).unwrap().at, d);
        let r = parse("tomorrow ping the team", NOW, 0).unwrap();
        assert_eq!((r.at, r.text.as_str()), (d + 9 * 3600, "ping the team"));
    }

    #[test]
    fn when_reads_as_a_clock() {
        assert_eq!(when(NOW + 300, NOW, 0), "10:05");
        assert_eq!(when(NOW + 300, NOW, 3600), "11:05");
        assert_eq!(when(NOW + 86_400, NOW, 0), "tomorrow 10:00");
        assert_eq!(when(NOW + 3 * 86_400, NOW, 0), "in 3 days, 10:00");
    }

    #[test]
    fn bad_input_says_what_to_type() {
        assert!(parse("", NOW, 0).is_err());
        assert!(parse("soon", NOW, 0).is_err());
        assert!(parse("tomorrow 25", NOW, 0).unwrap().text == "25");
    }
}
