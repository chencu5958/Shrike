//! Shrike Core: incidents, units, a minimal response director and the wanted/evade loop.
//!
//! All game interaction goes through the [`Host`] trait (`api`); this crate has
//! no loader-specific code.

pub mod anim;
pub mod api;
pub mod apps;
pub mod debug;
pub mod dev;
pub mod engine;
pub mod ext;
pub mod loader;
pub mod media;
pub mod net;
pub mod phone;
pub mod raster;
pub mod srk;
pub mod storage;
pub mod ui;

pub use api::*;
pub use engine::{Engine, Incident, Unit, UnitState};
pub use loader::extpkg;
pub use media::{audio, video};
pub use shrike_layout::layout;
pub use shrike_common::json;
pub use shrike_layout::font;

/// Public ABI version exposed to Rust/C++ extensions and host adapters.
pub const ABI_VERSION: u32 = 1;

/// Install the CJK fallback face from a TrueType file (the package's
/// `textures/media/fonts/HarmonyOS_Sans_SC.ttf` subset): glyphs missing from
/// the embedded ASCII face are drawn with it. False when the file is missing
/// or not a font (the ASCII face keeps working).
pub fn load_cjk_font(path: &std::path::Path) -> bool {
    shrike_layout::font::load_fallback(path)
}

/// Convenience accessor for the player snapshot.
pub fn player_of<H: Host>(engine: &Engine<H>) -> PlayerState {
    engine.host().player()
}

/// Distance helper used by host adapters.
pub fn distance(a: Vec3, b: Vec3) -> f32 {
    a.distance(b)
}
