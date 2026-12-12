//! Text from outside (GitHub, the cloud service, a terminal) is shown and confirmed on by
//! people. Invisible format characters can reorder or hide what a title says, so every such
//! text goes through [`strip_invisible`] first.

/// Invisible format characters that change how text reads without being seen: soft hyphen,
/// Arabic letter mark, Mongolian vowel separator, zero-width and direction marks, bidi
/// embeddings / overrides / isolates, word joiner and invisible operators, BOM, interlinear
/// annotation marks, tags.
pub fn is_invisible(c: char) -> bool {
    matches!(
        c,
        '\u{00AD}'
            | '\u{061C}'
            | '\u{180E}'
            | '\u{200B}'..='\u{200F}'
            | '\u{202A}'..='\u{202E}'
            | '\u{2060}'..='\u{2064}'
            | '\u{2066}'..='\u{206F}'
            | '\u{FEFF}'
            | '\u{FFF9}'..='\u{FFFB}'
            | '\u{E0000}'..='\u{E007F}'
    )
}

/// `s` without any [`is_invisible`] character.
pub fn strip_invisible(s: &str) -> String {
    s.chars().filter(|c| !is_invisible(*c)).collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn no_format_char_survives() {
        // Every scalar value, one by one and all in one string.
        let all: String = (0..=0x10FFFFu32).filter_map(char::from_u32).collect();
        let out = strip_invisible(&all);
        assert!(!out.chars().any(is_invisible));
        for c in all.chars() {
            let one = strip_invisible(&c.to_string());
            assert_eq!(one.is_empty(), is_invisible(c), "{:04X}", c as u32);
        }
        // Named members of the set.
        for c in [
            '\u{202E}',
            '\u{2066}',
            '\u{00AD}',
            '\u{061C}',
            '\u{180E}',
            '\u{200B}',
            '\u{FEFF}',
            '\u{E0041}',
        ] {
            assert_eq!(strip_invisible(&format!("a{c}b")), "ab");
        }
        assert_eq!(strip_invisible("héllo 日本 ✓\n\t"), "héllo 日本 ✓\n\t");
    }
}
