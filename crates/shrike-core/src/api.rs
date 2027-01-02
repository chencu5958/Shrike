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

/// The game operations a module reaches through the SRK game table (`native`
/// permission): the game's own natives, called by hash. Core knows nothing
/// about what a module does with them.
pub trait GameOps {
    /// Call a game native by its hash: `args` are the 64-bit argument slots
    /// (the game's script stack cells), `returns` (at most
    /// [`srk_abi::SRK_NATIVE_MAX_RETURNS`] slots) receives the return slots.
    /// Returns a `srk_abi::SRK_NATIVE_*` code.
    fn native(&mut self, hash: u64, args: &[u64], returns: &mut [u64]) -> i32 {
        let _ = (hash, args, returns);
        srk_abi::SRK_NATIVE_UNAVAILABLE
    }

    /// The hash of the game native called `name` in the loaded build's native
    /// map, when the host has one.
    fn native_hash(&mut self, name: &str) -> Option<u64> {
        let _ = name;
        None
    }

    /// Add a station to the game's own radio station list and wheel; the
    /// station's id when the host's game UI took it, `None` otherwise.
    fn radio_station_add(&mut self, label: &str, icon_key: u64) -> Option<u32> {
        let _ = (label, icon_key);
        None
    }

    /// Remove a station added with [`Self::radio_station_add`].
    fn radio_station_remove(&mut self, id: u32) -> bool {
        let _ = id;
        false
    }

    /// Set the wheel tile picture of an added station (0 clears it).
    fn radio_tile_set(&mut self, id: u32, icon_key: u64) -> bool {
        let _ = (id, icon_key);
        false
    }
}

/// The [`GameOps`] a host provides, over the [`Host`] trait.
pub struct HostGame<'a, H: Host>(pub &'a mut H);

impl<H: Host> GameOps for HostGame<'_, H> {
    fn native(&mut self, hash: u64, args: &[u64], returns: &mut [u64]) -> i32 {
        if hash == 0 || args.len() > srk_abi::SRK_NATIVE_MAX_ARGS as usize {
            return srk_abi::SRK_NATIVE_INVALID;
        }
        for r in returns.iter_mut() {
            *r = 0;
        }
        match Host::invoke_native(self.0, hash, args, returns) {
            Ok(()) => srk_abi::SRK_NATIVE_OK,
            Err(HostError::Unsupported(_)) => srk_abi::SRK_NATIVE_UNAVAILABLE,
            Err(HostError::NotFound(_)) => srk_abi::SRK_NATIVE_NOT_FOUND,
            Err(HostError::Failed(_)) => srk_abi::SRK_NATIVE_FAILED,
        }
    }

    fn native_hash(&mut self, name: &str) -> Option<u64> {
        Host::native_hash(self.0, name)
    }

    fn radio_station_add(&mut self, label: &str, icon_key: u64) -> Option<u32> {
        Host::radio_station_add(self.0, label, icon_key)
    }

    fn radio_station_remove(&mut self, id: u32) -> bool {
        Host::radio_station_remove(self.0, id)
    }

    fn radio_tile_set(&mut self, id: u32, icon_key: u64) -> bool {
        Host::radio_tile_set(self.0, id, icon_key)
    }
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
    /// The host knows no such thing (a native its map lacks, ...).
    NotFound(String),
    Failed(String),
}

impl std::fmt::Display for HostError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Unsupported(what) => write!(f, "unsupported by host: {what}"),
            Self::NotFound(what) => write!(f, "not found on this host: {what}"),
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

    /// Call a game native by hash with raw 64-bit slots: `args` are the
    /// argument slots (at most `srk_abi::SRK_NATIVE_MAX_ARGS`), `returns`
    /// receives the return slots (the caller zeroed it; the host fills at
    /// most `srk_abi::SRK_NATIVE_MAX_RETURNS`). `Unsupported`: the host has
    /// no native bridge or the call is not on the game's script thread;
    /// `NotFound`: the loaded build has no such native; `Failed`: the call
    /// itself failed.
    fn invoke_native(
        &mut self,
        hash: u64,
        args: &[u64],
        returns: &mut [u64],
    ) -> Result<(), HostError> {
        let _ = (hash, args, returns);
        Err(HostError::Unsupported("invoke_native"))
    }

    /// The hash of the native called `name` in the host's native map, when
    /// it has one.
    fn native_hash(&self, name: &str) -> Option<u64> {
        let _ = name;
        None
    }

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

    /// Add a station to the game's own radio station list and wheel (`label`
    /// is its display name; a station with the same label answers its
    /// existing id); `icon_key` is a host picture key for the wheel tile, 0
    /// for none. `None` when the host has no game UI radio bridge or the
    /// call failed.
    fn radio_station_add(&mut self, label: &str, icon_key: u64) -> Option<u32> {
        let _ = (label, icon_key);
        None
    }

    /// Remove a station added with [`Self::radio_station_add`].
    fn radio_station_remove(&mut self, id: u32) -> bool {
        let _ = id;
        false
    }

    /// Set the wheel tile picture of an added station (0 clears it).
    fn radio_tile_set(&mut self, id: u32, icon_key: u64) -> bool {
        let _ = (id, icon_key);
        false
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A host whose native answers the test scripts: `0xDEAD` is unknown,
    /// `0xBAD` failed, `0x00FF` unsupported, anything else returns the
    /// argument count and 7.
    struct StubHost;

    impl Host for StubHost {
        fn capabilities(&self) -> Capabilities {
            Capabilities::default()
        }
        fn invoke_native(
            &mut self,
            hash: u64,
            args: &[u64],
            returns: &mut [u64],
        ) -> Result<(), HostError> {
            match hash {
                0xDEAD => Err(HostError::NotFound("0xDEAD".into())),
                0xBAD => Err(HostError::Failed("0xBAD".into())),
                0x00FF => Err(HostError::Unsupported("natives")),
                _ => {
                    returns[0] = args.len() as u64;
                    returns[1] = 7;
                    Ok(())
                }
            }
        }
        fn native_hash(&self, name: &str) -> Option<u64> {
            (name == "A::B").then_some(0x1234)
        }
    }

    #[test]
    fn host_game_maps_the_hosts_answer_to_native_codes_and_zeroes_the_slots() {
        let mut host = StubHost;
        let mut game = HostGame(&mut host);
        let mut returns = [9u64; 4];
        assert_eq!(
            game.native(0x1234, &[1, 2], &mut returns),
            srk_abi::SRK_NATIVE_OK
        );
        assert_eq!(returns, [2, 7, 0, 0]);
        assert_eq!(
            game.native(0xDEAD, &[], &mut returns),
            srk_abi::SRK_NATIVE_NOT_FOUND
        );
        assert_eq!(returns, [0, 0, 0, 0]);
        assert_eq!(
            game.native(0xBAD, &[], &mut returns),
            srk_abi::SRK_NATIVE_FAILED
        );
        assert_eq!(
            game.native(0x00FF, &[], &mut returns),
            srk_abi::SRK_NATIVE_UNAVAILABLE
        );
        // Bad arguments never reach the host.
        assert_eq!(
            game.native(0, &[], &mut returns),
            srk_abi::SRK_NATIVE_INVALID
        );
        let too_many = [0u64; srk_abi::SRK_NATIVE_MAX_ARGS as usize + 1];
        assert_eq!(
            game.native(0x1234, &too_many, &mut returns),
            srk_abi::SRK_NATIVE_INVALID
        );
        assert_eq!(game.native_hash("A::B"), Some(0x1234));
        assert_eq!(game.native_hash("C::D"), None);
    }
}
