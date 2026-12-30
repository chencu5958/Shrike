//! The game's pause menu (ESC): what stops while it is open, what keeps
//! running through a `background` capability, and `shrike.onResume`.

use super::*;

impl<H: Host> Engine<H> {
    /// The game's pause menu (ESC) opened or closed. Open: everything stops
    /// that did not declare a `background` capability (`shrike.ext.json`):
    /// tick callbacks, phone app drawing (the glass keeps its last frame),
    /// the phone audio and videos of those extensions. Closing the menu
    /// resumes exactly what this paused and runs `shrike.onResume`.
    pub fn set_paused(&mut self, on: bool) {
        if self.paused == on {
            return;
        }
        self.paused = on;
        if on {
            // A language change the host was reporting is dropped: the game
            // answers with its default language while its menu is open.
            self.pending_language = None;
        }
        self.apps.set_paused(on);
        let _ = self.apps.publish_internal(
            "shrike-core",
            "shrike.menu",
            &format!("{{\"open\":{on}}}"),
        );
        if on {
            self.pause_for_menu();
        } else {
            self.resume_after_menu();
        }
    }

    /// True while the pause menu keeps the extensions stopped.
    pub fn paused(&self) -> bool {
        self.paused
    }

    /// The capability table, pause flag and app bus. Shared with the
    /// extension runtime; UniAPI's external bridge reaches the same bus.
    pub fn apps(&self) -> std::sync::Arc<apps::Apps> {
        self.apps.clone()
    }

    fn pause_for_menu(&mut self) {
        let _ = self.phone.take_keys();
        let _ = self.phone.take_typed();
        {
            let frame = self.phone.glass.lock().unwrap_or_else(|e| e.into_inner());
            self.paused_glass = frame.cmds.clone();
        }
        // Every track that is playing and whose owner did not declare
        // `background: [audio]` pauses (one extension's track never silences
        // another's: each has its own).
        let mut paused = Vec::new();
        for (owner, track) in self.phone.open_tracks() {
            if !self.apps.caps(&owner).bg_audio && track.state().0 {
                track.pause();
                paused.push(owner);
            }
        }
        self.paused_audio = paused;
        let mut videos = self.phone.videos.lock().unwrap_or_else(|e| e.into_inner());
        for (id, v) in videos.iter_mut() {
            if !v.is_playing() {
                continue;
            }
            let keep = self
                .apps
                .video_owner(id)
                .map(|ext| self.apps.caps(&ext).bg_video)
                .unwrap_or(false);
            if !keep {
                v.set_playing(false);
                self.paused_videos.push(id.clone());
            }
        }
    }

    fn resume_after_menu(&mut self) {
        for owner in std::mem::take(&mut self.paused_audio) {
            if let Some(track) = self.phone.track(&owner) {
                if !track.state().0 {
                    track.resume();
                }
            }
        }
        if !self.paused_videos.is_empty() {
            let mut videos = self.phone.videos.lock().unwrap_or_else(|e| e.into_inner());
            for id in self.paused_videos.drain(..) {
                if let Some(v) = videos.get_mut(&id) {
                    v.set_playing(true);
                }
            }
        }
        self.paused_glass.clear();
        if let Some(runtime) = self.ext.as_ref() {
            runtime.fire_resumed();
        }
    }
}
