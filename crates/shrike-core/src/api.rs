//! The unified interface between Shrike Core and the host it runs in: the
//! [`Host`] trait plus the plain data types that cross it.
//!
//! Core only ever talks to this trait and never to a particular host: a host
//! adapter (the `uniapi` crate implements one) maps it onto the loader's C
//! ABI, so Core and the extensions it runs stay portable between hosts.

/// A position in game world space (metres).
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Vec3 {
    pub x: f32,
    pub y: f32,
    pub z: f32,
}

impl Vec3 {
    pub const fn new(x: f32, y: f32, z: f32) -> Self {
        Self { x, y, z }
    }

    pub fn distance(self, other: Self) -> f32 {
        let dx = self.x - other.x;
        let dy = self.y - other.y;
        let dz = self.z - other.z;
        (dx * dx + dy * dy + dz * dz).sqrt()
    }
}

/// Opaque host entity handle.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct EntityId(pub u64);

/// What the host exposes. Core and extensions check capabilities instead of assuming a loader.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Capabilities {
    pub native_invoke: bool,
    pub hooks: bool,
    pub spawn_intercept: bool,
    pub ui: bool,
    pub input: bool,
    pub audio: bool,
    pub storage: bool,
}

/// Police unit types Core can ask the host to create.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PoliceRole {
    Patrol,
    Swat,
    Noose,
}

/// Player state as reported by the host each tick.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct PlayerState {
    pub pos: Vec3,
    pub wanted_level: u32,
}

/// What the game's phone is doing, as reported by the host every tick.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct PhoneState {
    /// The phone home is registered (the phone is open on screen).
    pub open: bool,
    /// Normalized (0..1) phone screen rectangle: x, y, w, h.
    pub rect: [f32; 4],
}

impl Default for PhoneState {
    fn default() -> Self {
        Self {
            open: false,
            rect: crate::phone::DEFAULT_RECT,
        }
    }
}

/// The game's current display language, as reported by the host.
///
/// `tag` is the BCP-47-style code extensions see (`shrike.game.language()`):
/// "en", "fr", "de", "it", "es", "pt-BR", "pl", "ru", "ko", "zh-TW", "ja",
/// "es-MX", "zh-CN". The host adapter decides what to answer (the game's own
/// language, a system-language fallback, ...); how the host stores or
/// computes it stays inside the adapter and Core only ever sees the tag.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct GameLanguage {
    pub tag: String,
}

impl GameLanguage {
    /// What Core assumes when the host cannot tell: English.
    pub fn english() -> Self {
        Self {
            tag: "en".to_string(),
        }
    }
}

impl Default for GameLanguage {
    fn default() -> Self {
        Self::english()
    }
}

/// The game's world clock, as the host reports it once per tick
/// (`shrike.game.clock()`). `month` is 1-based, `weekday` is 0 = Sunday
/// through 6 = Saturday; the host adapter maps the game's own natives.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct GameTime {
    pub hour: u32,
    pub minute: u32,
    pub second: u32,
    /// Day of month, 1-based.
    pub day: u32,
    /// Month, 1-based (January = 1).
    pub month: u32,
    pub year: u32,
    /// Day of week: 0 = Sunday .. 6 = Saturday.
    pub weekday: u32,
}

/// Errors returned by a host adapter.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum HostError {
    Unsupported(&'static str),
    Failed(String),
}

impl std::fmt::Display for HostError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Unsupported(what) => write!(f, "unsupported by host: {what}"),
            Self::Failed(msg) => write!(f, "host call failed: {msg}"),
        }
    }
}

impl std::error::Error for HostError {}

/// The host boundary used by Shrike Core.
///
/// A host adapter implements this on top of the loader's C ABI (the `uniapi`
/// crate is that adapter; tests use a local stub). Core and the extensions it
/// runs never see which host is behind it.
pub trait Host {
    /// Capabilities the current loader can provide.
    fn capabilities(&self) -> Capabilities;

    /// Current player snapshot (position and real wanted level).
    fn player(&self) -> PlayerState;

    /// Overwrite the player's wanted level (0 clears it).
    fn set_wanted(&mut self, level: u32) -> Result<(), HostError>;

    /// Spawn a police unit on a road near `target`.
    fn spawn_police(&mut self, role: PoliceRole, target: Vec3) -> Result<EntityId, HostError>;

    /// Remove a unit created by Core.
    fn despawn(&mut self, id: EntityId);

    /// Current position of a live unit, or None if it is gone.
    fn unit_position(&self, id: EntityId) -> Option<Vec3>;

    /// Whether the unit currently has line of sight to the player at `at`.
    fn officer_has_los(&self, id: EntityId, at: Vec3) -> bool;

    /// The game phone's state this tick: open flag and the normalized phone
    /// screen rectangle (used to anchor an overlay to the phone glass).
    fn phone_state(&self) -> PhoneState {
        PhoneState::default()
    }

    /// Register an app tile on the game's phone home grid (`name` is the
    /// host-side id, `label` the text under the tile, `icon` the RGBA8 icon
    /// the extension supplied with `{ icon: "icon.png" }`, `None` for the
    /// host's own generated one). False when the host has no phone tiles or
    /// cannot add one yet.
    fn phone_tile_add(&mut self, name: &str, label: &str, icon: Option<&crate::phone::TileIcon>) -> bool {
        let _ = (name, label, icon);
        false
    }

    /// How many times the tile `name` was opened since the previous call.
    fn phone_tile_poll(&mut self, name: &str) -> u32 {
        let _ = name;
        0
    }

    /// The game's current display language. `None` when the host cannot
    /// tell; Core then treats the game as English ([`GameLanguage::english`]).
    fn language(&self) -> Option<GameLanguage> {
        None
    }

    /// The game's world clock (`shrike.game.clock()`). `None` when the host
    /// cannot tell; Core then keeps the last answer it got.
    fn game_time(&self) -> Option<GameTime> {
        None
    }

    /// Where Core keeps extension data (`shrike.storage`): the host's
    /// per-user data folder. `None`: Core uses `<package>/data` next to the
    /// extension files.
    fn data_dir(&self) -> Option<std::path::PathBuf> {
        None
    }

    /// Open `url` (http or https only) in the player's default browser
    /// (`shrike.host.openUrl`). False when the host has no way to do it.
    fn open_url(&self, url: &str) -> bool {
        let _ = url;
        false
    }

}
