//! UniAPI: the host adapter layer between Shrike Core and a loader (VISE or
//! another script/mod host).
//!
//! Shrike Core owns the unified interface (`shrike_core::Host`,
//! `shrike_core::ui`, `shrike_core::Engine`). UniAPI translates a loader's C
//! ABI into that interface and builds the plugin entry point
//! (`bridge::vise::build` is the exported `vise_plugin_init`).

pub mod bridge;

pub use shrike_core::{Capabilities, EntityId, Host, HostError, PlayerState, PoliceRole, Vec3};
