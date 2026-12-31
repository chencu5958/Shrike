//! Spawn points and the small entity helpers the world adapter is built on.

use srk_abi::NativeArgs;

use crate::natives;

use super::math::{Handle, ResultHandle, Vec3};
use super::roles::*;
use super::{Aligned16, Table, SPAWN_RINGS};

/// Where a unit comes from: a road node about 110 m from the scene, on a
/// different side for each spawn (the golden angle spreads them around). A
/// boat has no road to use: it is put on the water beside the scene.
pub(super) fn spawn_point(host: &Table, kind: u32, target: Vec3, seq: u32) -> (Vec3, f32) {
    if kind == KIND_BOAT {
        let (dx, dy) = (0.0, 6.0);
        return (
            Vec3 {
                x: target.x + dx,
                y: target.y + dy,
                z: target.z,
            },
            (-dx).atan2(dy),
        );
    }
    let angle = (seq as f32) * 2.399_963;
    // The spawn rings: a city block first, then a town, then the countryside.
    let mut x = target.x;
    let mut y = target.y;
    for dist in SPAWN_RINGS {
        x = target.x + angle.cos() * dist;
        y = target.y + angle.sin() * dist;
        if let Some((at, heading)) = road_node(host, x, y, target.z) {
            return (at, heading);
        }
    }
    // No road found: half a metre above the scene's ground, facing it (a
    // heading h looks along (-sin h, cos h)).
    let dx = target.x - x;
    let dy = target.y - y;
    (
        Vec3 {
            x,
            y,
            z: target.z + 0.5,
        },
        (-dx).atan2(dy),
    )
}

/// The closest road node to a point: its position and heading (radians).
pub(super) fn road_node(host: &Table, x: f32, y: f32, z: f32) -> Option<(Vec3, f32)> {
    let pos = Aligned16([0; 16]);
    let heading = [0u8; 8];
    let found = host.call(
        natives::GET_CLOSEST_VEHICLE_NODE_WITH_HEADING,
        NativeArgs::new()
            .vec3(x, y, z)
            .ptr(pos.0.as_ptr())
            .ptr(heading.as_ptr())
            .i32(1),
    )?
    .bool();
    if !found {
        return None;
    }
    let at = |i: usize| -> f32 {
        let mut b = [0u8; 4];
        b.copy_from_slice(&pos.0[i * 4..i * 4 + 4]);
        f32::from_le_bytes(b)
    };
    let mut h = [0u8; 4];
    h.copy_from_slice(&heading[..4]);
    let heading = f32::from_le_bytes(h);
    let at = finite(Vec3 {
        x: at(0),
        y: at(1),
        z: at(2),
    })?;
    heading.is_finite().then_some((at, heading))
}

pub(super) fn ask_vehicle(host: &Table, model: &str, at: Vec3, heading: f32) -> u32 {
    host.call(
        natives::CREATE_VEHICLE_TRACKED,
        NativeArgs::new()
            .u64(natives::mm3_64(model))
            .vec3(at.x, at.y, at.z)
            .f32(heading),
    )
    .map(|r| r.u64() as u32)
    .unwrap_or(0)
}

pub(super) fn ask_ped(host: &Table, model: &str, at: Vec3, heading: f32) -> u32 {
    host.call(
        natives::CREATE_PED_TRACKED,
        NativeArgs::new()
            .u64(natives::mm3_64(model))
            .vec3(at.x, at.y, at.z)
            .f32(heading),
    )
    .map(|r| r.u64() as u32)
    .unwrap_or(0)
}

pub(super) fn release(host: &Table, request: u32) {
    let _ = host.call(
        natives::CREATE_RELEASE,
        NativeArgs::new().u32(request),
    );
}

pub(super) fn delete(host: &Table, entity: Handle) {
    let _ = host.call(
        natives::DELETE_ENTITY_DEFERRED,
        NativeArgs::new().handle(entity.lo, entity.hi),
    );
}

pub(super) fn exists(host: &Table, entity: Handle) -> bool {
    host.call(
        natives::DOES_ENTITY_EXIST,
        NativeArgs::new().handle(entity.lo, entity.hi),
    )
    .map(|r| r.bool())
    .unwrap_or(false)
}

pub(super) fn player_ped(host: &Table) -> Option<Handle> {
    let ped = host.call(natives::GET_PLAYER_PED, NativeArgs::new().i32(0))?
        .h();
    (!ped.is_null()).then_some(ped)
}

pub(super) fn coords(host: &Table, entity: Handle) -> Option<Vec3> {
    let (x, y, z) = host.call(
        natives::GET_ENTITY_COORDS,
        NativeArgs::new().handle(entity.lo, entity.hi).bool(true),
    )?
    .vec3();
    finite(Vec3 { x, y, z })
}

pub(super) fn heading(host: &Table, entity: Handle) -> Option<f32> {
    host.call(
        natives::GET_ENTITY_HEADING,
        NativeArgs::new().handle(entity.lo, entity.hi),
    )
    .map(|r| r.f32())
}

pub(super) fn finite(v: Vec3) -> Option<Vec3> {
    (v.x.is_finite() && v.y.is_finite() && v.z.is_finite()).then_some(v)
}

/// True when the entity is dead or down (out of the fight).
pub(super) fn dead(host: &Table, entity: Handle) -> bool {
    let gone = host
        .call(
            natives::IS_ENTITY_DEAD,
            NativeArgs::new().handle(entity.lo, entity.hi),
        )
        .map(|r| r.bool())
        .unwrap_or(false);
    if gone {
        return true;
    }
    host.call(
        natives::IS_PED_DEAD_OR_DYING,
        NativeArgs::new().handle(entity.lo, entity.hi).bool(true),
    )
    .map(|r| r.bool())
    .unwrap_or(false)
}

/// True when the ped is fighting the other one.
pub(super) fn in_combat(host: &Table, ped: Handle, other: Handle) -> bool {
    host.call(
        natives::IS_PED_IN_COMBAT,
        NativeArgs::new()
            .handle(ped.lo, ped.hi)
            .handle(other.lo, other.hi),
    )
    .map(|r| r.bool())
    .unwrap_or(false)
}

pub(super) fn shooting(host: &Table, ped: Handle) -> bool {
    host.call(
        natives::IS_PED_SHOOTING,
        NativeArgs::new().handle(ped.lo, ped.hi),
    )
    .map(|r| r.bool())
    .unwrap_or(false)
}

pub(super) fn is_cop(host: &Table, ped: Handle) -> bool {
    host.call(
        natives::IS_PED_A_COP,
        NativeArgs::new().handle(ped.lo, ped.hi),
    )
    .map(|r| r.bool())
    .unwrap_or(false)
}

/// The people the game lists within `r` of a point (`kind`: the entity-list
/// kind that lists people, 1 or 3).
pub(super) fn near_peds(host: &Table, at: Vec3, r: f32, kind: i32) -> Vec<Handle> {
    let mut out = Vec::new();
    let set = host
        .call(natives::CREATE_ITEMSET, NativeArgs::new().bool(true))
        .map(|r| r.i32())
        .unwrap_or(0);
    if set == 0 {
        return out;
    }
    let found = host
        .call(
            natives::GET_ENTITIES_NEAR_POINT,
            NativeArgs::new()
                .vec3(at.x, at.y, at.z)
                .f32(r)
                .i32(set)
                .i32(kind),
        )
        .map(|r| r.i32())
        .unwrap_or(0);
    if found != 0 {
        let n = host
            .call(natives::GET_ITEMSET_SIZE, NativeArgs::new().i32(set))
            .map(|r| r.i32())
            .unwrap_or(0)
            .clamp(0, 64);
        for i in 0..n {
            let item = host
                .call(
                    natives::GET_INDEXED_ITEM_IN_ITEMSET,
                    NativeArgs::new().i32(i).i32(set),
                )
                .map(|r| r.i32())
                .unwrap_or(0);
            if let Some(h) = host
                .call(
                    natives::GET_PED_FROM_INDEXED_ITEM,
                    NativeArgs::new().i32(item),
                )
                .map(|r| r.h())
            {
                if !h.is_null() && !out.contains(&h) {
                    out.push(h);
                }
            }
        }
    }
    let _ = host.call(natives::DESTROY_ITEMSET, NativeArgs::new().i32(set));
    out
}

/// Hand an entity back to the game: no longer a mission entity, no longer
/// needed (the game cleans it up on its own) and, for a ped, the cleanup
/// block lifted.
pub(super) fn leave(host: &Table, entity: Handle, ped: bool) {
    let _ = host.call(
        natives::SET_ENTITY_AS_MISSION_ENTITY,
        NativeArgs::new()
            .handle(entity.lo, entity.hi)
            .bool(false)
            .bool(false),
    );
    if ped {
        let _ = host.call(
            natives::BLOCK_PED_CLEANUP_FOR_TIME,
            NativeArgs::new().handle(entity.lo, entity.hi).i32(0),
        );
    }
    let _ = host.call(
        natives::SET_ENTITY_AS_NO_LONGER_NEEDED,
        NativeArgs::new().handle(entity.lo, entity.hi),
    );
}

pub(super) fn kind_name(kind: u32) -> &'static str {
    match kind {
        KIND_PATROL => "patrol",
        KIND_SWAT => "swat",
        KIND_AIR => "air",
        KIND_EMS => "ems",
        KIND_FIRE => "fire",
        KIND_K9 => "k9",
        KIND_TOW => "tow",
        KIND_BOAT => "boat",
        KIND_TANK => "tank",
        _ => "unit",
    }
}

/// The vehicles the game lists within `r` of a point.
pub(super) fn near_vehicles(host: &Table, at: Vec3, r: f32) -> Vec<Handle> {
    let mut out = Vec::new();
    let set = host
        .call(natives::CREATE_ITEMSET, NativeArgs::new().bool(true))
        .map(|r| r.i32())
        .unwrap_or(0);
    if set == 0 {
        return out;
    }
    let found = host
        .call(
            natives::GET_ENTITIES_NEAR_POINT,
            NativeArgs::new()
                .vec3(at.x, at.y, at.z)
                .f32(r)
                .i32(set)
                .i32(2),
        )
        .map(|r| r.i32())
        .unwrap_or(0);
    if found != 0 {
        let n = host
            .call(natives::GET_ITEMSET_SIZE, NativeArgs::new().i32(set))
            .map(|r| r.i32())
            .unwrap_or(0)
            .clamp(0, 64);
        for i in 0..n {
            let item = host
                .call(
                    natives::GET_INDEXED_ITEM_IN_ITEMSET,
                    NativeArgs::new().i32(i).i32(set),
                )
                .map(|r| r.i32())
                .unwrap_or(0);
            if let Some(h) = host
                .call(
                    natives::GET_VEHICLE_FROM_INDEXED_ITEM,
                    NativeArgs::new().i32(item),
                )
                .map(|r| r.h())
            {
                if !h.is_null() && !out.contains(&h) {
                    out.push(h);
                }
            }
        }
    }
    let _ = host.call(natives::DESTROY_ITEMSET, NativeArgs::new().i32(set));
    out
}
