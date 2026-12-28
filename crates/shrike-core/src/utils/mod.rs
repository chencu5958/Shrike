//! Plain helpers: no game, host or engine state in here.
//!
//! `json` (parse / print), `raster` (software rasterizer for the phone
//! display), `font` (the TrueType face the rasterizer draws text with; lives
//! in `shrike-layout`). Re-exported at the crate root, so
//! `shrike_core::raster` and friends keep working.

pub use shrike_layout::{font, json};

pub mod raster;
