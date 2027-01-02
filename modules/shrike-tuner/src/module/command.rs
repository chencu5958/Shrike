//! The commands the worker carries out, and the media update a module call
//! publishes.

/// An update the module publishes: one app's playback state going up to the
/// system (the Windows media flyout, the keyboard media keys). Pure data: it
/// travels over the worker channel, so the script thread never blocks on it.
#[derive(Clone, Debug, Default)]
pub struct Update {
    pub title: String,
    pub artist: String,
    pub album: String,
    pub status: String,
    /// Milliseconds from the start of the track.
    pub position_ms: i64,
    pub duration_ms: i64,
    /// A path the flyout can read (or "" for none).
    pub cover: String,
    /// The extension app that published this: the flyout shows this name.
    pub app: String,
}

/// A command the worker carries out.
#[derive(Clone, Debug)]
pub enum Command {
    Play,
    Pause,
    Toggle,
    Next,
    Previous,
    /// Milliseconds from the start of the track.
    Seek(i64),
    /// Publish `Update` as the system media session (via the helper exe).
    /// Boxed so the command stays small: `Shared::send` returns it in its
    /// `Err` variant when the worker is gone.
    Publish(Box<Update>),
}
