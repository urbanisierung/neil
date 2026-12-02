//! Snooze durations as typed: `45m`, `2h`, `1h30m`, `3d`, `1w`.

/// Longest snooze the orchestrator accepts.
pub const MAX_SNOOZE_SECS: u32 = 30 * 86_400;
/// One-key choices offered next to the input.
pub const SNOOZE_PRESETS: [&str; 5] = ["15m", "1h", "4h", "1d", "1w"];

/// Seconds for a typed duration, or a sentence saying what to type instead. Every part
/// needs a unit (`m`, `h`, `d`, `w`); the total must be 1 minute to 30 days.
pub fn parse_duration(s: &str) -> Result<u32, String> {
    const HELP: &str = "Type a duration like 45m, 2h, 1h30m or 3d";
    let t: String = s.chars().filter(|c| !c.is_whitespace()).collect();
    if t.is_empty() {
        return Err(HELP.into());
    }
    let (mut total, mut digits) = (0u64, String::new());
    for c in t.chars() {
        if c.is_ascii_digit() {
            digits.push(c);
            if digits.len() > 6 {
                return Err("At most 30 days".into());
            }
            continue;
        }
        let unit = match c.to_ascii_lowercase() {
            'm' => 60,
            'h' => 3600,
            'd' => 86_400,
            'w' => 7 * 86_400,
            _ => return Err(HELP.into()),
        };
        let n: u64 = digits.parse().map_err(|_| HELP.to_string())?;
        digits.clear();
        total += n * unit;
    }
    if !digits.is_empty() {
        return Err(format!("Add a unit to “{digits}”: m, h, d or w"));
    }
    match total {
        0..60 => Err("At least 1 minute".into()),
        t if t > u64::from(MAX_SNOOZE_SECS) => Err("At most 30 days".into()),
        t => Ok(t as u32),
    }
}
