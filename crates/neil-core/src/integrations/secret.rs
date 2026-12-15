//! Secret shape checks (before anything is stored).
//! Errors never contain the value.

use super::spec::Shape;

/// Why a value was refused. The message never quotes the value.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
#[error("{0}")]
pub struct ShapeError(pub String);

fn refuse(m: &str) -> Result<(), ShapeError> {
    Err(ShapeError(m.to_string()))
}

/// Check `value` against `shape`. Surrounding whitespace is ignored (callers trim before
/// storing); anything else that does not fit is refused with the reason.
///
/// # Errors
/// A [`ShapeError`] naming what is wrong, never echoing the value.
pub fn check_shape(shape: Shape, value: &str) -> Result<(), ShapeError> {
    let v = value.trim();
    if v.is_empty() {
        return refuse("the value is empty");
    }
    if v.len() > 4096 {
        return refuse("the value is too long (more than 4096 characters)");
    }
    if v.chars().any(|c| c.is_whitespace() || c.is_control()) {
        return refuse("the value contains spaces or line breaks; paste it as one piece");
    }
    match shape {
        Shape::Opaque => Ok(()),
    }
}

/// Percent-encode everything but RFC 3986 unreserved characters.
pub fn percent_encode(s: &str) -> String {
    let mut out = String::with_capacity(s.len() * 3);
    for b in s.bytes() {
        if b.is_ascii_alphanumeric() || matches!(b, b'-' | b'_' | b'.' | b'~') {
            out.push(b as char);
        } else {
            out.push_str(&format!("%{b:02X}"));
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn opaque_shape() {
        assert!(check_shape(Shape::Opaque, "anu_key_abc").is_ok());
        assert!(check_shape(Shape::Opaque, "two words").is_err());
        assert!(check_shape(Shape::Opaque, &"a".repeat(5000)).is_err());
    }
}
