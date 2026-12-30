//! The shared asset files under `crates/shrike-common/assets/`, exposed as
//! one set of names so a file can be swapped in one place.
//!
//! - To change a font, replace the file (or point the name below at another
//!   one) and every crate follows: the layout engine's rasterizer embeds
//!   [`fonts::UI`], Core's toast card loads [`fonts::CJK_FILE`] from disk, the
//!   tests read [`media::TESTCARD_FILE`] and [`testkit`].
//! - [`fonts::UI`] is embedded with `include_bytes!` (it is small and every
//!   binary that draws text needs it). The CJK face and the test card stay on
//!   disk: they are big and only loaded at run time / by tests.

use std::path::PathBuf;

/// The `assets/` folder of this crate.
pub fn dir() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("assets")
}

/// Full path of a file under `assets/` (e.g. [`fonts::CJK_FILE`]).
pub fn path(rel: &str) -> PathBuf {
    dir().join(rel)
}

/// The testkit folder the extension tests load (a test-only extension in
/// plain JS: `testkit/kestrel-ui/`).
pub fn testkit() -> PathBuf {
    path(TESTKIT_DIR)
}

/// `assets/testkit/` (relative to [`dir`]).
pub const TESTKIT_DIR: &str = "testkit";

/// Font files (TrueType), relative to [`dir`].
pub mod fonts {
    /// The UI face: HarmonyOS Sans, variable (weight axis, ASCII subset).
    pub const UI_FILE: &str = "fonts/HarmonyOS_Sans.ttf";

    /// The UI face embedded in the binaries: parsed and rasterized at run
    /// time by the layout engine (`shrike_layout::font`).
    pub static UI: &[u8] = include_bytes!("../assets/fonts/HarmonyOS_Sans.ttf");

    /// The CJK face: HarmonyOS Sans SC (GB2312 subset). Loaded from disk at
    /// run time (the package ships it in its asset tier), never embedded.
    pub const CJK_FILE: &str = "fonts/HarmonyOS_Sans_SC.ttf";
}

/// Media files, relative to [`dir`].
pub mod media {
    /// The generated test card (video + audio): the generic media asset the
    /// media tests decode and `phone-test` plays.
    pub const TESTCARD_FILE: &str = "media/testcard.mp4";

    /// The Shrike logo on disk.
    pub const LOGO_FILE: &str = "media/logo.png";

    /// The Shrike logo embedded in the binaries: the toast badge icon and the
    /// default tile icon for apps that bring none (decoded by Core's
    /// `media::logo`, which scales it to the 64x64 icon slot).
    pub static LOGO: &[u8] = include_bytes!("../assets/media/logo.png");
}
