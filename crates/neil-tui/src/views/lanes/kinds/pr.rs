//! A pull request a session opened: opens on GitHub; its status shows under its session.

use super::super::open::Target;
use super::KindView;
use crate::App;
use crate::ui::Role;
use neil_storage::ActivityRow;

pub struct Pr;

pub static VIEW: Pr = Pr;

/// `owner/name#12` -> its parts.
pub fn split(key: &str) -> Option<(&str, u64)> {
    let (r, n) = key.rsplit_once('#')?;
    Some((r, n.parse().ok()?))
}

/// The GitHub page of a PR row (key `owner/name#12`), or why not.
pub fn target(x: &ActivityRow) -> Target {
    match split(&x.key).and_then(|(r, n)| neil_ui::PrLink::new(r, n)) {
        Some(l) => Target::Link(neil_ui::BrowserLink::Pr(l)),
        None => Target::Nothing("This pull request has no address Neil can open"),
    }
}

impl KindView for Pr {
    fn role(&self) -> Role {
        Role::Success
    }

    fn target(&self, _app: &App, x: &ActivityRow) -> Result<Target, &'static str> {
        Ok(target(x))
    }
}
