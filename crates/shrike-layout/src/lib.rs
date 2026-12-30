//! Layout and text metrics for the Kestrel UI Engine (Shrike Core's UI kit).
//!
//! `font` (the TrueType face, parsed and rasterized at run time) and `layout`
//! (a Taffy wrapper: CSS-like styles in, pixel boxes out) live here so Core
//! and the dev page's wasm build run exactly the same code.

pub mod font;
pub mod layout;
pub mod layout_flat;

#[cfg(target_arch = "wasm32")]
pub mod wasm;
