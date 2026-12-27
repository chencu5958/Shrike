//! Host bridges: every adapter between Shrike Core and a loader lives here.
//!
//! - [`vise`] - the VISE C ABI adapter (`docs/abi.md`): generated ABI,
//!   host table, plugin entry point, event bus, logging, overlay HUD replay,
//!   Game UI table, phone tile, module paths. `vise::modules` is only the
//!   interface-name translation table.

pub mod vise;
