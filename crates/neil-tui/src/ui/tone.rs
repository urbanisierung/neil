//! Neil's tone names → cascivo colour roles, in one table (plan E3). Marks stay shapes plus
//! words, so 16-colour and `NO_COLOR` terminals lose nothing.

use super::Role;

/// Tone of a timeline entry (`neil_ui::view::Tone`).
pub fn timeline(t: neil_ui::view::Tone) -> Role {
    use neil_ui::view::Tone as T;
    match t {
        T::Neutral => Role::Muted,
        T::Good => Role::Success,
        T::Attention => Role::Warning,
        T::Warn => Role::Danger,
        T::You => Role::Accent,
    }
}

/// Tone of a Line part (`neil_ui::stage::line::Tone`).
pub fn line(t: neil_ui::stage::line::Tone) -> Role {
    use neil_ui::stage::line::Tone as T;
    match t {
        T::Plain => Role::Fg,
        T::Dim => Role::Muted,
        T::Warn => Role::Warning,
        T::Hot => Role::Danger,
    }
}

/// A CSS tone class name as the view-models carry it (`"good"`, `"warn"`, …).
pub fn class(name: &str) -> Role {
    match name {
        "good" | "ok" | "success" | "running" => Role::Success,
        "attention" | "warn" | "warning" | "waiting" => Role::Warning,
        "hot" | "bad" | "danger" | "error" | "failed" => Role::Danger,
        "you" | "accent" => Role::Accent,
        "info" => Role::Info,
        "dim" | "neutral" | "muted" | "done" => Role::Muted,
        _ => Role::Fg,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn tones_map_to_distinct_roles() {
        use neil_ui::view::Tone as T;
        let mut r: Vec<Role> = [T::Neutral, T::Good, T::Attention, T::Warn, T::You]
            .into_iter()
            .map(timeline)
            .collect();
        r.dedup();
        assert_eq!(r.len(), 5);
        assert_eq!(class("good"), Role::Success);
        assert_eq!(class("nonsense"), Role::Fg);
    }
}
