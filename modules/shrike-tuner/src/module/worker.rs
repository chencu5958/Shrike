//! The Tuner's worker: the only place the blocking platform calls run.
//!
//! It owns the platform ([`crate::platform::Platform`]: the cached session
//! manager and the helper-exe client), refreshes the snapshot of the current
//! track every [`POLL`], polls the system's media buttons and carries out the
//! commands it gets from a channel — including `publish`, which would
//! otherwise block the script thread on the helper. The script thread only
//! reads the snapshot and the button queue, so a slow player can never stall
//! the game tick.

use std::sync::mpsc::{self, Receiver, RecvTimeoutError, Sender};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use super::command::Command;
use crate::platform::{Platform, track::Track};

/// How often the worker refreshes the snapshot and drains the buttons while
/// nothing is commanded.
pub const POLL: Duration = Duration::from_millis(250);

/// Where the snapshot's [`Snapshot::error`] came from: a command error stays
/// until the next command succeeds, a refresh error until the next refresh
/// succeeds — a successful refresh no longer wipes a command error.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Source {
    #[default]
    None,
    Command,
    Refresh,
}

/// What the worker last saw.
#[derive(Default)]
pub struct Snapshot {
    pub current: Track,
    pub sessions: Vec<Track>,
    pub error: String,
    pub error_source: Source,
}

/// The state shared by the Tuner (script thread) and its worker.
pub struct Shared {
    snapshot: Mutex<Snapshot>,
    command: Sender<Command>,
    /// The system's media buttons (`play`, `pause`, ...) the worker drained
    /// from the helper since the script thread last asked.
    buttons: Mutex<Vec<String>>,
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
            buttons: Mutex::new(Vec::new()),
        }
    }

    /// Runs `read` with the last snapshot (never blocks on the worker).
    pub fn with_snapshot<T>(&self, read: impl FnOnce(&Snapshot) -> T) -> Option<T> {
        self.snapshot.lock().ok().map(|s| read(&s))
    }

    pub fn send(&self, command: Command) -> Result<(), Command> {
        self.command.send(command).map_err(|e| e.0)
    }

    /// The buttons the system sent since the last call (script thread side).
    pub fn take_buttons(&self) -> Vec<String> {
        match self.buttons.lock() {
            Ok(mut queue) => std::mem::take(&mut *queue),
            Err(_) => Vec::new(),
        }
    }

    /// Queues buttons the worker drained from the helper.
    fn push_buttons(&self, list: Vec<String>) {
        if let Ok(mut queue) = self.buttons.lock() {
            queue.extend(list);
        }
    }

    /// Records a sticky error attributed to `source`.
    fn note_error(&self, message: String, source: Source) {
        if let Ok(mut s) = self.snapshot.lock() {
            s.error = message;
            s.error_source = source;
        }
    }

    /// Clears the error only if it came from `source`.
    fn clear_error(&self, source: Source) {
        if let Ok(mut s) = self.snapshot.lock()
            && s.error_source == source
        {
            s.error.clear();
            s.error_source = Source::None;
        }
    }
}

/// The worker loop: refresh the snapshot, drain the buttons, carry out
/// commands. Ends when the Tuner is dropped (its command sender goes away).
pub fn run(shared: Arc<Shared>, rx: Receiver<Command>) {
    let mut platform = Platform::new();
    refresh(&shared, &mut platform);
    loop {
        match rx.recv_timeout(POLL) {
            Ok(Command::Publish(update)) => {
                match platform.publish(&update) {
                    Ok(buttons) => {
                        shared.push_buttons(buttons);
                        shared.clear_error(Source::Command);
                    }
                    Err(e) => shared.note_error(format!("tuner: publish failed: {e}"), Source::Command),
                }
                drain_buttons(&shared, &mut platform);
                refresh(&shared, &mut platform);
            }
            Ok(command) => {
                match platform.apply(&command) {
                    Ok(true) => shared.clear_error(Source::Command),
                    Ok(false) => {
                        shared.note_error("tuner: the player rejected the command".to_string(), Source::Command)
                    }
                    Err(e) => shared.note_error(e, Source::Command),
                }
                drain_buttons(&shared, &mut platform);
                refresh(&shared, &mut platform);
            }
            Err(RecvTimeoutError::Timeout) => {
                drain_buttons(&shared, &mut platform);
                refresh(&shared, &mut platform);
            }
            Err(RecvTimeoutError::Disconnected) => return,
        }
    }
}

/// Drains the system's media buttons from the helper into the shared queue.
fn drain_buttons(shared: &Shared, platform: &mut Platform) {
    let buttons = platform.poll_buttons();
    if !buttons.is_empty() {
        shared.push_buttons(buttons);
    }
}

fn refresh(shared: &Shared, platform: &mut Platform) {
    match platform.snapshot() {
        Ok((current, sessions)) => {
            if let Ok(mut s) = shared.snapshot.lock() {
                s.current = current;
                s.sessions = sessions;
            }
            shared.clear_error(Source::Refresh);
        }
        Err(e) => shared.note_error(e, Source::Refresh),
    }
}
