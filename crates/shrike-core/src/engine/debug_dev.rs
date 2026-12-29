//! Telemetry accessors, DebugUI toggles and the local dev server handle.

use super::*;

impl<H: Host> Engine<H> {
    /// Telemetry for the DebugUI: tick samples, log ring, extensions, metrics.
    pub fn telemetry(&self) -> &debug::Telemetry {
        &self.telemetry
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
        let server = dev::DevServer::start(self.ui.clone(), port)?;
        let bound = server.port;
        self.dev = Some(server);
        Ok(bound)
    }

    /// URL of the dev server, when one is running.
    pub fn dev_url(&self) -> Option<String> {
        self.dev.as_ref().map(|server| server.url())
    }
}
