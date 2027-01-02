//! Windows: the system media session (SMTC, `Windows.Media.Control`).
//!
//! Everything here blocks; the module calls it from its worker thread only.

pub mod smtc;

pub use smtc::{apply, init, snapshot};
