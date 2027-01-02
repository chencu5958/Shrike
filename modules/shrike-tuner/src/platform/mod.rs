//! The system side of the Tuner: the platform's media sessions.
//!
//! Windows: the system media transport controls (`Windows.Media.Control`).
//! Elsewhere the module still loads and answers with an error instead of
//! failing to load.

pub mod track;

#[cfg(windows)]
pub mod windows;
#[cfg(windows)]
pub use windows::{apply, init, snapshot};

#[cfg(not(windows))]
mod unsupported;
#[cfg(not(windows))]
pub use unsupported::{apply, init, snapshot};
