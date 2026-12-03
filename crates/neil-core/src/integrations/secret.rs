//! Secret shape checks (before anything is stored) and the Slack app manifest link.
//! Errors never contain the value.

use super::spec::Shape;

/// User token scopes Slack threads needs (`docs/SLACK_THREADS.md`).
pub const SLACK_USER_SCOPES: &[&str] = &["channels:history", "groups:history", "chat:write"];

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
        Shape::SlackUserToken => {
            if v.starts_with("xoxp-") {
                if v.len() < 20 {
                    return refuse("this Slack token looks cut off");
                }
                return Ok(());
            }
            if v.starts_with("xoxb-") {
                return refuse(
                    "this is a bot token (xoxb-). Neil needs the User OAuth Token (xoxp-), so \
                     follow-ups come from you and Claude answers them",
                );
            }
            if v.starts_with("xapp-") {
                return refuse(
                    "this is an app-level token (xapp-). Copy the User OAuth Token (xoxp-) \
                     from OAuth & Permissions",
                );
            }
            if v.starts_with("xox") {
                return refuse("this Slack token is not a user token (xoxp-)");
            }
            refuse("this is not a Slack user token; it starts with xoxp-")
        }
        Shape::SlackWebhook => {
            if v.starts_with("https://hooks.slack.com/services/") {
                Ok(())
            } else {
                refuse("a Slack webhook starts with https://hooks.slack.com/services/")
            }
        }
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

/// The Slack app manifest with the three user scopes and nothing else (no bot, no events).
pub fn slack_manifest_json(app_name: &str) -> String {
    serde_json::json!({
        "display_information": { "name": app_name },
        "oauth_config": { "scopes": { "user": SLACK_USER_SCOPES } },
        "settings": {
            "org_deploy_enabled": false,
            "socket_mode_enabled": false,
            "token_rotation_enabled": false
        }
    })
    .to_string()
}

/// `https://api.slack.com/apps?new_app=1&manifest_json=…`: creates the app with the scopes
/// prefilled; then "Install to workspace" and copy the User OAuth Token.
pub fn slack_manifest_url(app_name: &str) -> String {
    format!(
        "https://api.slack.com/apps?new_app=1&manifest_json={}",
        percent_encode(&slack_manifest_json(app_name))
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    const USER: &str = "xoxp-1234567890-1234567890-abcdefabcdef";

    #[test]
    fn slack_user_token_shapes() {
        assert!(check_shape(Shape::SlackUserToken, USER).is_ok());
        assert!(check_shape(Shape::SlackUserToken, &format!("  {USER}\n")).is_ok());
        let bot = "xoxb-1234567890-1234567890-abcdefabcdef";
        let e = check_shape(Shape::SlackUserToken, bot).unwrap_err();
        assert!(e.0.contains("bot token") && e.0.contains("xoxp-"), "{e}");
        assert!(!e.0.contains(bot));
        assert!(check_shape(Shape::SlackUserToken, "xapp-1-x").is_err());
        assert!(check_shape(Shape::SlackUserToken, "hunter2").is_err());
        assert!(check_shape(Shape::SlackUserToken, "").is_err());
        assert!(check_shape(Shape::SlackUserToken, "xoxp-1").is_err());
        assert!(check_shape(Shape::SlackUserToken, "xoxp-12345 678901234567890").is_err());
    }

    #[test]
    fn webhook_and_opaque() {
        assert!(
            check_shape(
                Shape::SlackWebhook,
                "https://hooks.slack.com/services/T/B/x"
            )
            .is_ok()
        );
        assert!(check_shape(Shape::SlackWebhook, "http://evil.example/x").is_err());
        assert!(check_shape(Shape::Opaque, "anu_key_abc").is_ok());
        assert!(check_shape(Shape::Opaque, "two words").is_err());
        assert!(check_shape(Shape::Opaque, &"a".repeat(5000)).is_err());
    }

    #[test]
    fn manifest_link_is_encoded_and_has_scopes() {
        let u = slack_manifest_url("Neil");
        let q = u
            .strip_prefix("https://api.slack.com/apps?new_app=1&manifest_json=")
            .unwrap();
        assert!(
            q.bytes()
                .all(|b| b.is_ascii_alphanumeric() || b"-_.~%".contains(&b))
        );
        let decoded = {
            let b = q.as_bytes();
            let mut out = vec![];
            let mut i = 0;
            while i < b.len() {
                if b[i] == b'%' {
                    let h = std::str::from_utf8(&b[i + 1..i + 3]).unwrap();
                    out.push(u8::from_str_radix(h, 16).unwrap());
                    i += 3;
                } else {
                    out.push(b[i]);
                    i += 1;
                }
            }
            String::from_utf8(out).unwrap()
        };
        let v: serde_json::Value = serde_json::from_str(&decoded).unwrap();
        assert_eq!(
            v["oauth_config"]["scopes"]["user"],
            serde_json::json!(["channels:history", "groups:history", "chat:write"])
        );
        assert!(v["oauth_config"]["scopes"].get("bot").is_none());
    }
}
