//! Direct typing into a session's terminal from the local GUI ("terminal focus"): the
//! user's own keystrokes, already encoded as terminal bytes by the UI. Separate from the
//! guarded answer / line paths, which stay the only ones a non-local surface can reach.
use super::{OrchError, Orchestrator, lock};
use neil_board::{Surface, Verb};
use neil_core::SessionId;
use neil_vt::InputModes;

/// Largest single write (a paste is cut by the UI well below this).
pub const MAX_KEYS_LEN: usize = 1 << 20;

impl Orchestrator {
    /// Write `bytes` (keys, a paste, a mouse report the user made) to the session's PTY as
    /// they are. Local only and gated like a typed line (`send_line`); refused for a
    /// session that is not running here or is being terminated. No guard: the user sees
    /// the screen they type into, keystroke by keystroke. Nothing is recorded (not even a
    /// length): one event per key would flood the log.
    pub async fn send_keys(
        &self,
        id: &SessionId,
        bytes: &[u8],
        via: Surface,
    ) -> Result<(), OrchError> {
        if via != Surface::Local {
            return Err(OrchError::Denied("raw keys are typed at this machine only"));
        }
        self.allow(via, Verb::SendLine)?;
        if bytes.len() > MAX_KEYS_LEN {
            return Err(OrchError::Denied("input too large"));
        }
        {
            let live = lock(&self.live);
            let l = live.get(id).ok_or(OrchError::NotRunning)?;
            if l.terminating {
                return Err(OrchError::NotRunning);
            }
        }
        if bytes.is_empty() {
            return Ok(());
        }
        self.d.backend.send_input(id, bytes).await?;
        Ok(())
    }

    /// The input modes the session's application set (cursor keys, bracketed paste,
    /// mouse), after everything received so far. `None` when it is not running here.
    pub fn input_modes(&self, id: &SessionId) -> Option<InputModes> {
        Some(self.live_pump(id)?.input_modes())
    }

    /// The cursor row, the rows of the grid and whether the alternate screen is shown
    /// (DEC mode 1049), after everything received so far (stage-spec §8.3: where a visit
    /// is placed). Never waits for the parser. `None` when the session is not running
    /// here, or nothing could be read yet.
    pub fn cursor_place(&self, id: &SessionId) -> Option<neil_vt::CursorPlace> {
        self.live_pump(id)?.cursor_place()
    }

    /// The generation of the session's screen after everything received so far: it moves
    /// when the screen changed (stage-spec §8: a pane out of the focus reads its snapshot
    /// again only then). Never waits for the parser. `None` when the session is not
    /// running here ([`Self::is_live`] tells), or while its terminal is taking output
    /// right now: the screen is changing.
    pub fn screen_generation(&self, id: &SessionId) -> Option<u64> {
        self.live_pump(id)?.generation()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{Deps, SpawnRequest, TestClock};
    use neil_backend::FakeBackend;
    use neil_board::Gate;
    use neil_core::{EventBus, config::GuardCeiling};
    use neil_rules::Rules;
    use neil_runner::Redactor;
    use neil_storage::Db;
    use std::sync::Arc;

    const CEIL: GuardCeiling = GuardCeiling {
        verbs: &[
            "view",
            "answer",
            "send_line",
            "archive",
            "spawn",
            "terminate",
        ],
        shapes: &[],
        fields: &["id", "title", "light", "state", "repo", "unread", "pinned"],
        overlay: &["pin", "mute", "note", "snooze"],
    };

    fn orch(script: Vec<Vec<u8>>) -> (Arc<Orchestrator>, FakeBackend) {
        let cfg =
            neil_core::config::load_str(include_str!("../../../../examples/neil.toml")).unwrap();
        let fake = FakeBackend::new(script);
        let o = Orchestrator::new(Deps {
            profile: neil_core::config::active_profile_name(&cfg, None, None).unwrap(),
            gate: Gate::from_config(&cfg, &CEIL).unwrap(),
            rules: Arc::new(Rules::compile(&cfg).unwrap()),
            cfg: Arc::new(cfg),
            db: Db::open_in_memory().unwrap(),
            bus: EventBus::new(16),
            backend: Arc::new(fake.clone()),
            bridges: vec![],
            clock: Arc::new(TestClock::new(1_000_000)),
            redactor: Arc::new(Redactor::default()),
        });
        (o, fake)
    }

    fn req(task: &str) -> SpawnRequest {
        SpawnRequest {
            task: task.into(),
            ..Default::default()
        }
    }

    #[tokio::test]
    async fn local_keys_reach_the_pty_as_they_are() {
        let (o, fake) = orch(vec![b"\x1b[?2004h\x1b[?1hready".to_vec()]);
        let id = o.spawn(req("t")).await.unwrap();
        o.tick().await;
        o.send_keys(&id, b"\x1b[A\x03", Surface::Local)
            .await
            .unwrap();
        assert!(fake.inputs(&id).iter().any(|b| b == b"\x1b[A\x03"));
        let m = o.input_modes(&id).unwrap();
        assert!(m.bracketed_paste && m.app_cursor);
    }

    #[tokio::test]
    async fn the_cursor_place_follows_the_output() {
        let (o, _fake) = orch(vec![b"one\r\ntwo\r\n$ ".to_vec()]);
        let id = o.spawn(req("t")).await.unwrap();
        o.tick().await;
        let p = o.cursor_place(&id).unwrap();
        assert_eq!((p.alt_screen, p.cursor_row), (Some(false), 2));
        assert!(p.rows > 2);
        assert!(o.cursor_place(&SessionId::new()).is_none());
    }

    #[tokio::test]
    async fn the_screen_generation_moves_only_with_the_screen() {
        let (o, _fake) = orch(vec![b"one\r\n$ ".to_vec()]);
        let id = o.spawn(req("t")).await.unwrap();
        o.tick().await;
        let g = o.screen_generation(&id).unwrap();
        // Reads change nothing.
        let _ = (o.vt_html(&id), o.screen_text(&id), o.cursor_place(&id));
        assert_eq!(o.screen_generation(&id), Some(g));
        assert!(o.screen_generation(&SessionId::new()).is_none());
    }

    #[tokio::test]
    async fn other_surfaces_and_unknown_sessions_are_refused() {
        let (o, fake) = orch(vec![b"ready".to_vec()]);
        let id = o.spawn(req("t")).await.unwrap();
        for s in [Surface::Web, Surface::Remote] {
            assert!(matches!(
                o.send_keys(&id, b"y\r", s).await,
                Err(OrchError::Denied(_))
            ));
        }
        assert!(fake.inputs(&id).iter().all(|b| b != b"y\r"));
        let other = SessionId::new();
        assert!(matches!(
            o.send_keys(&other, b"x", Surface::Local).await,
            Err(OrchError::NotRunning)
        ));
        assert!(o.input_modes(&other).is_none());
    }
}
