use neil_core::config::Config;

/// User overlay (pins/mutes/notes/snooze). Mirrors storage row; board stays I/O-free.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Overlay {
    pub pinned: bool,
    pub muted: bool,
    pub note: Option<String>,
    pub snooze_until: Option<i64>,
    /// Name of the declared project (`[[project]]`) the user filed this row under, from a
    /// link row of kind `project`. Not part of the overlay table; read with it.
    pub project: Option<String>,
}

impl Overlay {
    fn allowed(cfg: &Config, k: &str) -> bool {
        cfg.overlay.allow.iter().any(|a| a == k)
    }
    pub fn pinned(&self, cfg: &Config) -> bool {
        self.pinned && Self::allowed(cfg, "pin")
    }
    /// Muted or snoozed (at `now`): excluded from rollup and needs_me.
    pub fn silenced(&self, cfg: &Config, now: i64) -> bool {
        (self.muted && Self::allowed(cfg, "mute"))
            || (Self::allowed(cfg, "snooze") && self.snooze_until.is_some_and(|t| t > now))
    }
}
