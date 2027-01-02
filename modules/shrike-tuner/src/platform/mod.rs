//! The system side of the Tuner: the platform's media sessions.
//!
//! Windows: the system media transport controls (`Windows.Media.Control`),
//! plus the helper exe that publishes our own session. The worker owns one
//! [`Platform`] (the cached state lives there); the script thread never
//! touches this. Elsewhere the module still loads and answers with an error
//! instead of failing to load.

pub mod track;

#[cfg(windows)]
pub mod windows;
#[cfg(windows)]
pub use windows::Platform;

#[cfg(not(windows))]
mod unsupported;
#[cfg(not(windows))]
pub use unsupported::Platform;
