//! `neil keyprobe`: a bare window that prints one tab-separated row per key event, so the key
//! delivery of each OS, layout and window system can be tabulated (stage-spec §13.2). No UI,
//! no renderer; only what winit reports.

use crate::cli::OptionAsAlt;
use std::process::ExitCode;

/// Without the GUI build there is no window to receive keys.
#[cfg(not(feature = "gui"))]
pub fn run(_option_as_alt: Option<OptionAsAlt>) -> anyhow::Result<ExitCode> {
    eprintln!("neil keyprobe needs the GUI build (cargo build --features gui)");
    Ok(ExitCode::FAILURE)
}

#[cfg(feature = "gui")]
pub use gui::run;

#[cfg(feature = "gui")]
mod gui {
    use super::*;
    use winit::application::ApplicationHandler;
    use winit::event::{ElementState, KeyEvent, Modifiers, WindowEvent};
    use winit::event_loop::{ActiveEventLoop, EventLoop};
    use winit::keyboard::{Key, ModifiersKeyState, NamedKey};
    use winit::raw_window_handle::{HasWindowHandle, RawWindowHandle};
    use winit::window::{Window, WindowAttributes, WindowId};

    pub const TITLE: &str = "neil keyprobe — press keys, Esc twice or close to quit";
    pub const COLUMNS: &str =
        "state\tlogical\twithout_modifiers\tphysical\ttext\tlocation\trepeat\tmods";

    /// `ctrl+shift+alt:L+super:R`, or `-` with none. `:L`/`:R` only where winit knows the side.
    pub fn format_mods(m: &Modifiers) -> String {
        let s = m.state();
        let parts = [
            (
                "ctrl",
                s.control_key(),
                m.lcontrol_state(),
                m.rcontrol_state(),
            ),
            ("shift", s.shift_key(), m.lshift_state(), m.rshift_state()),
            ("alt", s.alt_key(), m.lalt_state(), m.ralt_state()),
            ("super", s.meta_key(), m.lsuper_state(), m.rsuper_state()),
        ];
        let out: Vec<String> = parts
            .iter()
            .filter(|p| p.1)
            .map(|&(name, _, l, r)| {
                let side = |k: ModifiersKeyState, c: &str| {
                    (k == ModifiersKeyState::Pressed).then(|| c.to_string())
                };
                let sides: Vec<String> =
                    [side(l, "L"), side(r, "R")].into_iter().flatten().collect();
                if sides.is_empty() {
                    name.to_string()
                } else {
                    format!("{name}:{}", sides.join(""))
                }
            })
            .collect();
        if out.is_empty() {
            "-".into()
        } else {
            out.join("+")
        }
    }

    /// One row: state, logical key, key without modifiers, physical key, text, location,
    /// repeat, modifiers. Tab-separated; `text` is `-` or a quoted, escaped string.
    pub fn format_row(e: &KeyEvent, mods: &Modifiers) -> String {
        let text = e
            .text
            .as_deref()
            .map_or("-".to_string(), |t| format!("{t:?}"));
        format!(
            "{:?}\t{:?}\t{:?}\t{:?}\t{}\t{:?}\t{}\t{}",
            e.state,
            e.logical_key,
            e.key_without_modifiers,
            e.physical_key,
            text,
            e.location,
            e.repeat,
            format_mods(mods)
        )
    }

    pub fn header(backend: &str) -> String {
        let env = |k: &str| std::env::var(k).unwrap_or_else(|_| "-".into());
        format!(
            "# neil keyprobe\tos={}\tXDG_CURRENT_DESKTOP={}\tXDG_SESSION_TYPE={}\tbackend={backend}\twinit=0.31.0-beta.4",
            std::env::consts::OS,
            env("XDG_CURRENT_DESKTOP"),
            env("XDG_SESSION_TYPE"),
        )
    }

    fn backend(w: &dyn Window) -> &'static str {
        match w.window_handle().map(|h| h.as_raw()) {
            Ok(RawWindowHandle::Xlib(_) | RawWindowHandle::Xcb(_)) => "x11",
            Ok(RawWindowHandle::Wayland(_)) => "wayland",
            Ok(RawWindowHandle::AppKit(_)) => "appkit",
            Ok(RawWindowHandle::Win32(_)) => "win32",
            _ => "unknown",
        }
    }

    struct Probe {
        window: Option<Box<dyn Window>>,
        mods: Modifiers,
        escapes: u8,
        option_as_alt: Option<OptionAsAlt>,
    }

    impl ApplicationHandler for Probe {
        fn can_create_surfaces(&mut self, el: &dyn ActiveEventLoop) {
            #[allow(unused_mut)]
            let mut attrs = WindowAttributes::default().with_title(TITLE);
            #[cfg(target_os = "macos")]
            if let Some(o) = self.option_as_alt {
                use winit::platform::macos::{OptionAsAlt as W, WindowAttributesMacOS};
                let w = if matches!(o, OptionAsAlt::Both) {
                    W::Both
                } else {
                    W::OnlyLeft
                };
                attrs = attrs.with_platform_attributes(Box::new(
                    WindowAttributesMacOS::default().with_option_as_alt(w),
                ));
            }
            #[cfg(not(target_os = "macos"))]
            if self.option_as_alt.is_some() {
                eprintln!("note: --macos-option-as-alt is ignored outside macOS");
            }
            match el.create_window(attrs) {
                Ok(w) => {
                    println!("{}\n{COLUMNS}", header(backend(w.as_ref())));
                    self.window = Some(w);
                }
                Err(e) => {
                    eprintln!("neil keyprobe: cannot open a window: {e}");
                    el.exit();
                }
            }
        }

        fn window_event(&mut self, el: &dyn ActiveEventLoop, _: WindowId, ev: WindowEvent) {
            match ev {
                WindowEvent::CloseRequested => el.exit(),
                WindowEvent::ModifiersChanged(m) => self.mods = m,
                WindowEvent::KeyboardInput { event, .. } => {
                    println!("{}", format_row(&event, &self.mods));
                    if event.state == ElementState::Pressed && !event.repeat {
                        let esc = event.logical_key == Key::Named(NamedKey::Escape);
                        self.escapes = if esc { self.escapes + 1 } else { 0 };
                        if self.escapes >= 2 {
                            el.exit();
                        }
                    }
                }
                _ => {}
            }
        }
    }

    pub fn run(option_as_alt: Option<OptionAsAlt>) -> anyhow::Result<ExitCode> {
        let el = EventLoop::new()?;
        el.run_app(Probe {
            window: None,
            mods: Modifiers::default(),
            escapes: 0,
            option_as_alt,
        })?;
        Ok(ExitCode::SUCCESS)
    }

    #[cfg(test)]
    mod tests {
        use super::*;
        use winit::keyboard::{
            KeyCode, KeyLocation, ModifiersKeys, ModifiersState, PhysicalKey, SmolStr,
        };

        fn mods(s: ModifiersState, k: ModifiersKeys) -> Modifiers {
            Modifiers::new(s, k)
        }

        #[test]
        fn no_modifiers_is_a_dash() {
            assert_eq!(format_mods(&Modifiers::default()), "-");
        }

        #[test]
        fn modifiers_show_known_sides_only() {
            let m = mods(
                ModifiersState::CONTROL | ModifiersState::ALT | ModifiersState::SHIFT,
                ModifiersKeys::LALT | ModifiersKeys::RALT,
            );
            assert_eq!(format_mods(&m), "ctrl+shift+alt:LR");
        }

        #[test]
        fn row_has_eight_tab_separated_columns() {
            let e = KeyEvent {
                physical_key: PhysicalKey::Code(KeyCode::KeyA),
                logical_key: Key::Character(SmolStr::new("å")),
                text: Some(SmolStr::new("å")),
                location: KeyLocation::Standard,
                state: ElementState::Pressed,
                repeat: false,
                text_with_all_modifiers: None,
                key_without_modifiers: Key::Character(SmolStr::new("a")),
            };
            let m = mods(ModifiersState::ALT, ModifiersKeys::LALT);
            let row = format_row(&e, &m);
            let cols: Vec<&str> = row.split('\t').collect();
            assert_eq!(cols.len(), COLUMNS.split('\t').count());
            assert_eq!(cols[0], "Pressed");
            assert_eq!(cols[3], "Code(KeyA)");
            assert_eq!(cols[4], "\"å\"");
            assert_eq!(cols[5], "Standard");
            assert_eq!(cols[6], "false");
            assert_eq!(cols[7], "alt:L");
        }

        #[test]
        fn header_names_os_and_session() {
            let h = header("x11");
            assert!(h.starts_with("# neil keyprobe\tos="));
            assert!(h.contains("\tXDG_SESSION_TYPE="));
            assert!(h.contains("\tbackend=x11\t"));
        }
    }
}
