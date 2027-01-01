//! Plugin metadata and the `vise_plugin_init` export.
//!
//! [`META`] is read from `Cargo.toml` (`CARGO_PKG_*`), so the plugin's name,
//! version and author are the package's own and live in one place. The plugin
//! itself (engine, extensions, phone tile, event forwarding) is in
//! [`super::plugin`].
//!
//! Layout (one VISE package, see `packages/shrike/vise.mod.json`):
//!
//! ```text
//! packages/shrike/               the VISE package (never grows)
//!   vise.mod.json
//!   shrike.ini                   trust list; `root = ../../shrike` names the data root
//!   plugins/shrike_core.asi      this crate's cdylib (target/release/uniapi.dll)
//! shrike/                        the data root named by `root =`
//!   extensions/                  compiled TypeScript bundles (QuickJS)
//!   modules/                     SRK module folders
//!   textures/media/              big files, fonts, cache
//! ```
//!
//! Without the `root =` line the package folder is the data root (the layout
//! of the dev checkout).

use super::plugin;
use super::{PluginMeta, ViseHostApiV1, VisePluginInfoV1, entry};

/// Plugin metadata, straight from `Cargo.toml`.
pub const META: PluginMeta = PluginMeta {
    name: env!("CARGO_PKG_NAME"),
    version: env!("CARGO_PKG_VERSION"),
    author: env!("CARGO_PKG_AUTHORS"),
};

/// `vise_plugin_init`: the export VISE looks for in every `.asi`.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn vise_plugin_init(
    host: *const ViseHostApiV1,
    info: *mut VisePluginInfoV1,
) -> i32 {
    unsafe { entry::init(host, info, META, plugin::EVENTS, plugin::create) }
}
