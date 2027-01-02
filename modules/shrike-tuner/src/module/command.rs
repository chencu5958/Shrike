//! The transport commands the worker carries out on the current session.

/// A transport command the worker carries out on the current session.
#[derive(Clone, Copy, Debug)]
pub enum Command {
    Play,
    Pause,
    Toggle,
    Next,
    Previous,
    /// Milliseconds from the start of the track.
    Seek(i64),
}
