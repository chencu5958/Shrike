//! VISE host bridge: the C ABI adapter between Shrike Core and VISE
//! (`VISE-main/docs/abi.md`, `sdk/include/vise.h`, ABI 1.10).
//!
//! - [`abi`] - every VISE C struct, enum constant and callback typedef,
//!   generated from the VISE headers by `tools/vise-sync` (`build.rs`
//!   refreshes it whenever a local `VISE-main/` checkout is present).
//! - [`host`] - [`ViseHost`], the plugin entry point, the event bus and logging.
//! - [`entry`] - the `vise_plugin_init` handshake and tick / event dispatch.
//! - [`build`] - plugin metadata (`META`, read from `Cargo.toml`) and the
//!   exported `vise_plugin_init`.
//! - [`plugin`] - the Shrike plugin: builds a `shrike_core::Engine`, loads the
//!   extensions, registers the HUD, the F3 / F4 DebugUI keys and forwards
//!   tick / events.
//! - [`hud`] - replays Core's draw list through `vise_draw_api_v1` (drawing and
//!   canvas upload live here, on the UniAPI side).
//! - [`gameui`] - the `vise_gameui_api_v1` table (`vise_core_get_gameui_api`).
//! - [`phone`] - the built-in phone tile (Core's own app).
//! - [`native`] - `invoke_native`: calling game natives by hash (ABI 1.1).
//! - [`game`] - the game side of the SRK game table: the player, the wanted
//!   level, the waypoint and the dispatched units (vehicles, crew, driving).
//! - [`bus_abi`] - the `shrike_bus_*` C exports: the external bridge surface
//!   of the app bus for VISE plugins / Luau (whitelisted reads, `vise.*`
//!   writes, cursor-polled events, generation-checked lifetime).
//! - [`glass`] - drawing an app screen on the player's phone display: its
//!   render target, bound to the phone entity in the player's hand.
//! - [`paths`] - where the plugin was loaded from and where its extensions are.
//! - [`modules`] - only the interface-name translation table (VISE slot ->
//!   UniAPI interface).
//!
//! Shrike Core only ever sees [`crate::Host`]; nothing above this folder
//! talks to VISE directly.

pub mod abi;
pub mod bus_abi;
pub mod build;
pub mod controls;
pub mod entry;
pub mod gameui;
pub mod glass;
pub mod host;
pub mod hud;
pub mod modules;
pub mod native;
pub mod paths;
pub mod phone;
pub mod plugin;

pub use entry::VisePlugin;
pub use host::*;
