//! What one media session is doing: the shape the Tuner hands to Core.

/// What one media session is doing (playback state, controls, timeline, tags).
#[derive(Clone, Default, Debug)]
pub struct Track {
    pub status: String,
    pub title: String,
    pub artist: String,
    pub album: String,
    /// The player's app id (`SourceAppUserModelId`).
    pub source: String,
    pub position_ms: i64,
    pub duration_ms: i64,
    pub can_play: bool,
    pub can_pause: bool,
    pub can_next: bool,
    pub can_previous: bool,
    pub can_seek: bool,
    /// The cover art (the session's thumbnail) written to a temp file the
    /// phone's picture decoder can read; "" when there is none. Only the
    /// current session gets one.
    pub cover: String,
}
