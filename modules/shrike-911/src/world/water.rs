//! Water: whether a point is on water (a call from the sea, a pier or an
//! island gets the Coast Guard boat instead of a patrol car).

use srk_abi::NativeArgs;

use crate::natives;

use super::math::Vec3;
use super::Table;

/// The water surface height at a point inside water (probes just below and
/// just above the given height; open water has the surface as its ground).
pub(super) fn water_z(host: &Table, at: Vec3) -> Option<f32> {
    for dz in [-2.0f32, 1.0, -8.0] {
        let mut out = [0u8; 8];
        let hit = host
            .call(
                natives::GET_WATER_HEIGHT,
                NativeArgs::new()
                    .vec3(at.x, at.y, at.z + dz)
                    .ptr(out.as_mut_ptr()),
            )
            .map(|r| r.bool())
            .unwrap_or(false);
        if hit {
            let mut b = [0u8; 4];
            b.copy_from_slice(&out[..4]);
            let h = f32::from_le_bytes(b);
            if h.is_finite() && h.abs() < 1_000_000.0 {
                return Some(h);
            }
        }
    }
    None
}
