//! The director: the pressure the game side reports raises the call in steps.

/// Director pressure thresholds: a fight, a big fight, a siege, a war.
pub const PRESSURE_TIERS: [u32; 4] = [12, 20, 48, 80];
/// Ground units a scene may hold at once.
pub const MAX_GROUND: usize = 8;

/// The level (0..=4) a pressure value reaches.
pub(super) fn level_of(pressure: u32) -> u8 {
    PRESSURE_TIERS.iter().filter(|t| pressure >= **t).count() as u8
}
