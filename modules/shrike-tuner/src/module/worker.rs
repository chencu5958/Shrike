//! The Tuner's worker: the only place the blocking platform calls run.
//!
//! It owns the session manager, refreshes the snapshot of the current track
//! every [`POLL`] and carries out the transport commands it gets from a
//! channel. The script thread only reads the snapshot and sends commands, so
//! a slow player can never stall the game tick.

use std::sync::mpsc::{self, Receiver, RecvTimeoutError, Sender};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use super::command::Command;
use crate::platform::{self, track::Track};

/// How often the worker refreshes the snapshot while nothing is commanded.
pub const POLL: Duration = Duration::from_millis(250);

/// What the worker last saw.
#[derive(Default)]
pub struct Snapshot {
    pub current: Track,
    pub sessions: Vec<Track>,
    pub error: String,
}

/// The state shared by the Tuner (script thread) and its worker.
pub struct Shared {
    snapshot: Mutex<Snapshot>,
    command: Sender<Command>,
}

impl Shared {
    /// The channel the Tuner sends commands on and the worker takes them from.
    pub fn channel() -> (Sender<Command>, Receiver<Command>) {
        mpsc::channel::<Command>()
    }

    pub fn new(command: Sender<Command>) -> Self {
        Self {
            snapshot: Mutex::new(Snapshot::default()),
            command,
        }
    }

    /// Runs `read` with the last snapshot (never blocks on the worker).
    pub fn with_snapshot<T>(&self, read: impl FnOnce(&Snapshot) -> T) -> Option<T> {
        self.snapshot.lock().ok().map(|s| read(&s))
    }

    pub fn send(&self, command: Command) -> Result<(), Command> {
        self.command.send(command).map_err(|e| e.0)
    }
}

/// The worker loop: refresh the snapshot, carry out commands. Ends when the
/// Tuner is dropped (its command sender goes away).
pub fn run(shared: Arc<Shared>, rx: Receiver<Command>) {
    platform::init();
    refresh(&shared);
    loop {
        match rx.recv_timeout(POLL) {
            Ok(command) => {
                if let Err(e) = platform::apply(&command) {
                    if let Ok(mut s) = shared.snapshot.lock() {
                        s.error = e;
                    }
                }
                refresh(&shared);
            }
            Err(RecvTimeoutError::Timeout) => refresh(&shared),
            Err(RecvTimeoutError::Disconnected) => return,
        }
    }
}

fn refresh(shared: &Shared) {
    let (current, sessions, error) = match platform::snapshot() {
        Ok((current, sessions)) => (current, sessions, String::new()),
        Err(e) => (Track::default(), Vec::new(), e),
    };
    if let Ok(mut s) = shared.snapshot.lock() {
        s.current = current;
        s.sessions = sessions;
        s.error = error;
    }
}
