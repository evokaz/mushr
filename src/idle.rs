use super::*;

impl Session {
    fn idle_settings(&self) -> (u32, &str) {
        let world = &self.profile.world;
        match &self.profile.character {
            Some(c) => (c.idle_minutes, &c.idle_send),
            None => (world.idle_minutes, &world.idle_send),
        }
    }

    pub(super) fn tick_idle(&mut self, now: Instant) -> Result<()> {
        let (minutes, command) = self.idle_settings();
        if minutes == 0 || !self.connected || command.trim().is_empty() {
            return Ok(());
        }
        if self.sensitive() || !self.player.idle_ready() {
            self.last_send = now;
            return Ok(());
        }
        if now.duration_since(self.last_send) < Duration::from_secs(u64::from(minutes) * 60) {
            return Ok(());
        }
        let command = command.to_owned();
        // Wait a full interval even if the worker queue is busy.
        self.last_send = now;
        self.send(&command)
    }
}

impl App {
    pub(super) fn refresh_idle_settings(&mut self) -> Result<()> {
        let worlds = self.store.load_worlds().map_err(|e| e.to_string())?;
        for session in &mut self.sessions {
            let SessionTarget::World {
                world_id,
                character_id,
            } = &session.target
            else {
                continue;
            };
            let settings = worlds
                .iter()
                .find(|w| w.id == *world_id)
                .and_then(|w| match character_id {
                    Some(id) => w
                        .characters
                        .iter()
                        .find(|c| c.id == *id)
                        .map(|c| (c.idle_minutes, c.idle_send.as_str())),
                    None => Some((w.idle_minutes, w.idle_send.as_str())),
                })
                .unwrap_or_default();
            if session.idle_settings() != settings {
                if let Some(c) = &mut session.profile.character {
                    c.idle_minutes = settings.0;
                    settings.1.clone_into(&mut c.idle_send);
                } else {
                    session.profile.world.idle_minutes = settings.0;
                    settings.1.clone_into(&mut session.profile.world.idle_send);
                }
                session.last_send = Instant::now();
            }
        }
        Ok(())
    }
}
