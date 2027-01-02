//! Media and resources the extensions can play or show: audio (rodio), video
//! frames (BAF1 files, MP4 through Media Foundation) and picture files (WIC).
//! Nothing here knows about a host or the engine.

pub mod audio;
pub mod radio_inject;
pub mod logo;
pub mod picture;
pub mod video;
#[cfg(windows)]
pub mod video_mp4;
