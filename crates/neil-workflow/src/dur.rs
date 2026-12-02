use std::time::Duration;

/// `90s`, `10m`, `2h`, `1d` (one unit). Zero and overflow rejected.
pub fn parse(s: &str) -> Result<Duration, String> {
    let s = s.trim();
    let (n, unit) = s.split_at(s.find(|c: char| !c.is_ascii_digit()).unwrap_or(s.len()));
    let n: u64 = n.parse().map_err(|_| format!("bad duration {s:?}"))?;
    let mul = match unit {
        "s" => 1,
        "m" => 60,
        "h" => 3600,
        "d" => 86400,
        _ => return Err(format!("bad duration unit in {s:?} (s, m, h, d)")),
    };
    match n.checked_mul(mul) {
        Some(0) | None => Err(format!("duration {s:?} out of range")),
        Some(v) => Ok(Duration::from_secs(v)),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn units() {
        assert_eq!(parse("90s").unwrap().as_secs(), 90);
        assert_eq!(parse("10m").unwrap().as_secs(), 600);
        assert_eq!(parse("2h").unwrap().as_secs(), 7200);
        assert!(parse("0s").is_err());
        assert!(parse("5").is_err());
        assert!(parse("m").is_err());
        assert!(parse("5w").is_err());
        assert!(parse("99999999999999999999d").is_err());
    }
}
