//! Any other OS: the Tuner has no media session to read or publish.

use crate::module::command::{Command, Update};
use super::track::Track;

const MESSAGE: &str = "tuner: only the Windows SMTC is supported on this platform";

/// The worker-owned platform state (nothing on this platform).
pub struct Platform;

impl Platform {
    pub fn new() -> Self {
        Platform
    }

    pub fn snapshot(&mut self) -> Result<(Track, Vec<Track>), String> {
        Err(MESSAGE.to_string())
    }

    pub fn apply(&mut self, _command: &Command) -> Result<bool, String> {
        Err(MESSAGE.to_string())
    }

    pub fn publish(&mut self, _update: &Update) -> Result<Vec<String>, String> {
        Err(MESSAGE.to_string())
    }

    pub fn poll_buttons(&mut self) -> Vec<String> {
        Vec::new()
    }
}
