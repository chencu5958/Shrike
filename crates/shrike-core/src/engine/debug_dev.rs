//! Telemetry accessors, DebugUI toggles and the local dev server handle.

use super::*;

impl<H: Host> Engine<H> {
    /// Telemetry for the DebugUI: tick samples, log ring, extensions, metrics.
    pub fn telemetry(&self) -> &debug::Telemetry {
        &self.telemetry
    }

    /// Report a phase of the host adapter's own work after the tick (the
    /// phone display, the overlay, ...) for the Perf and Flame pages: a
    /// `frame.<name>` span `start_us` after the tick ended, lasting `dur_us`
    /// (microseconds); `depth` is the flame row (1 = top level).
    pub fn report_frame_span(&mut self, name: &str, start_us: u32, dur_us: u32, depth: u8) {
        self.telemetry
            .push_frame_span(&format!("frame.{name}"), start_us, dur_us, depth);
    }

    /// F3: show / hide the DebugUI panel.
    pub fn toggle_debug(&mut self) {
        self.debug_view.open = !self.debug_view.open;
    }

    /// True while the DebugUI panel is shown.
    pub fn debug_open(&self) -> bool {
        self.debug_view.open
    }

    /// F4: switch to the next DebugUI page (wraps around); does not open it.
    pub fn debug_next_page(&mut self) {
        self.debug_view.page = (self.debug_view.page + 1) % debug::PAGES.len();
    }

    /// The DebugUI page currently selected.
    pub fn debug_page(&self) -> usize {
        self.debug_view.page
    }

    /// Start the local dev server on `127.0.0.1:port` (`0` = any free port).
    /// Returns the bound port.
    pub fn start_dev(&mut self, port: u16) -> Result<u16, String> {
        let server = dev::DevServer::start(self.ui.clone(), self.phone.clone(), port)?;
        let bound = server.port;
        self.dev = Some(server);
        Ok(bound)
    }

    /// URL of the dev server, when one is running.
    pub fn dev_url(&self) -> Option<String> {
        self.dev.as_ref().map(|server| server.url())
    }

    /// True while the dev page mirrors the phone app screen on the in-game
    /// phone (the default when no dev page is attached).
    pub fn dev_mirror(&self) -> bool {
        self.dev
            .as_ref()
            .map(|server| server.mirror())
            .unwrap_or(true)
    }

    /// True while the dev page takes over the audio: the game's tracks are
    /// muted (still decoding: their clock and spectrum stay live).
    pub fn dev_audio_takeover(&self) -> bool {
        self.dev
            .as_ref()
            .map(|server| server.audio_takeover())
            .unwrap_or(false)
    }
}
