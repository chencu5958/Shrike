//! Windows: the system media session (SMTC, `Windows.Media.Control`) and the
//! helper exe that publishes our own.
//!
//! Everything here blocks; the module calls it from its worker thread only,
//! through the worker-owned [`Platform`].

pub mod publish;
pub mod smtc;

use crate::module::command::{Command, Update};
use crate::platform::track::Track;

/// The worker-owned platform state: the cached session manager (created once,
/// not re-requested every poll) and the helper-exe client.
#[derive(Default)]
pub struct Platform {
    smtc: smtc::Smtc,
}

impl Platform {
    pub fn new() -> Self {
        smtc::init();
        smtc::clean_covers();
        Self {
            smtc: smtc::Smtc::new(),
        }
    }

    /// The current session (what the Windows flyout shows) and every session
    /// the system has.
    pub fn snapshot(&mut self) -> Result<(Track, Vec<Track>), String> {
        self.smtc.snapshot()
    }

    /// Carries out a transport command on the current session. `Ok(accepted)`
    /// tells whether the player took it.
    pub fn apply(&mut self, command: &Command) -> Result<bool, String> {
        self.smtc.apply(command)
    }

    /// Publishes one update to the helper exe (which owns the media session);
    /// returns the buttons its reply carried.
    pub fn publish(&mut self, update: &Update) -> Result<Vec<String>, String> {
        publish::publish(update)
    }

    /// The buttons the helper has queued since the last poll.
    pub fn poll_buttons(&mut self) -> Vec<String> {
        publish::poll_buttons()
    }
}
