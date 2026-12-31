//! Doors and interiors: whether a point is inside a building, and the
//! enterable buildings around a point. A scene inside a building is searched
//! from inside (the game's own navigation handles the doors); the ring search
//! would walk officers around the outside wall.

use srk_abi::NativeArgs;

use crate::natives;

use super::math::Vec3;
use super::Table;

/// The interior a point is in (0 = outside).
pub(super) fn interior_at(host: &Table, at: Vec3) -> u32 {
    host.call(
        natives::GET_INTERIOR_AT_COORDS,
        NativeArgs::new().vec3(at.x, at.y, at.z),
    )
    .map(|r| r.i32().max(0) as u32)
    .unwrap_or(0)
}

/// True when a point is inside a building.
pub(super) fn inside(host: &Table, at: Vec3) -> bool {
    if interior_at(host, at) > 0 {
        return true;
    }
    host.call(
        natives::IS_COLLISION_MARKED_OUTSIDE,
        NativeArgs::new().vec3(at.x, at.y, at.z),
    )
    .map(|r| !r.bool())
    .unwrap_or(false)
}

/// Enterable buildings around a point: probes on rings out to 24 m, the
/// nearest ready probe of each interior kept (the entrance side).
pub(super) fn nearby_interiors(host: &Table, at: Vec3) -> Vec<Vec3> {
    let mut found: Vec<(u32, Vec3, f32)> = Vec::new();
    for &radius in &[8.0f32, 16.0, 24.0] {
        for k in 0..8 {
            let ang = (k as f32) * std::f32::consts::TAU / 8.0;
            let p = Vec3 {
                x: at.x + ang.cos() * radius,
                y: at.y + ang.sin() * radius,
                z: at.z + 1.0,
            };
            let id = interior_at(host, p);
            if id == 0 {
                continue;
            }
            let ready = host
                .call(
                    natives::IS_INTERIOR_READY,
                    NativeArgs::new().i32(id as i32),
                )
                .map(|r| r.bool())
                .unwrap_or(false);
            if !ready {
                continue;
            }
            match found.iter().find(|(i, _, _)| *i == id) {
                Some((_, _, d)) if *d <= radius => {}
                _ => {
                    found.retain(|(i, _, _)| *i != id);
                    found.push((id, Vec3 { z: at.z + 0.5, ..p }, radius));
                }
            }
        }
    }
    found.sort_by(|a, b| a.2.total_cmp(&b.2));
    found.into_iter().take(4).map(|(_, p, _)| p).collect()
}
