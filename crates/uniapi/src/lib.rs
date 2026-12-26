//! UniAPI: the thin boundary between Shrike Core and a script/mod host (VISE or another loader).
//!
//! Core never talks to a host ABI directly. It only uses the traits defined here, so a host
//! adapter can map them to VISE's C ABI, a standalone ASI backend or a deterministic mock.

pub mod mock;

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
/// A real adapter (VISE, standalone ASI, ...) implements this on top of the loader's C ABI;
/// `mock::MockHost` implements it for deterministic tests.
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
}
