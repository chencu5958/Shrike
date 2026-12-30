//! Shared low-level code and assets used across the Shrike crates.
//!
//! - [`assets`]: the files under `crates/shrike-common/assets/` (fonts, the
//!   test-card video, the testkit) as one set of names: change a font there
//!   and every crate follows.
//! - [`json`]: the JSON reader/writer (manifests, layout requests, SRK call
//!   arguments).
//! - [`sha256`]: package and module audit hashes.
//!
//! The crate has no dependencies, so every crate (and the wasm build of the
//! layout engine) can link it.

pub mod assets;
pub mod json;
pub mod sha256;
