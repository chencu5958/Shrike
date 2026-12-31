//! Driving a unit to the scene: the drive task, sending it again when the
//! unit is stuck, and the crew walking the rest.

use srk_abi::NativeArgs;

use crate::natives;

use super::math::Handle;
use super::{kind_name, Stage, Table, Unit, Vec3};
use super::{
    DRIVE_FLAGS, DRIVE_SPEED_MPS, KIND_AIR, KIND_K9, KIND_PATROL, KIND_SWAT, LOG_INFO, LOG_WARN,
    STOP_RANGE_M, STRAIGHT_DIST_M, WALK_SPEED,
};

/// Put the driver behind the wheel and send the vehicle to the scene.
pub(super) fn drive(host: &Table, unit: &mut Unit) {
    if unit.driving {
        return;
    }
    let Some(vehicle) = unit.vehicle else {
        return;
    };
    if unit.crew.first().and_then(|c| *c).is_none() {
        // Without a driver the vehicle stays where it was created: the unit
        // is gone as far as Core is concerned.
        host.log(
            LOG_WARN,
            &format!(
                "911: the {} unit has no driver and cannot come",
                kind_name(unit.kind)
            ),
        );
        unit.stage = Stage::Gone;
        unit.age = 0.0;
        return;
    }
    send_drive(host, vehicle, unit.target, unit.kind);
    unit.driving = true;
    unit.stage = Stage::Drive;
    host.log(
        LOG_INFO,
        &format!("911: the {} unit is on its way", kind_name(unit.kind)),
    );
}

/// Send the vehicle (or the helicopter) to the scene.
pub(super) fn send_drive(host: &Table, vehicle: Handle, target: Vec3, kind: u32) {
    if kind == KIND_AIR {
        let _ = host.call(
            natives::TASK_HELI_GO_TO_COORD,
            NativeArgs::new()
                .handle(vehicle.lo, vehicle.hi)
                .vec3(target.x, target.y, target.z)
                .f32(DRIVE_SPEED_MPS),
        );
        return;
    }
    let tasked = host.call(
        natives::TASK_VEHICLE_DRIVE_TO_COORD_2,
        NativeArgs::new()
            .handle(vehicle.lo, vehicle.hi)
            .vec3(target.x, target.y, target.z)
            .f32(DRIVE_SPEED_MPS)
            .i32(0)
            .i32(DRIVE_FLAGS)
            .f32(STOP_RANGE_M)
            .f32(STRAIGHT_DIST_M),
    );
    if tasked.is_none() {
        host.log(
            LOG_WARN,
            &format!("911: the {} drive task was refused by the game", kind_name(kind)),
        );
    }
    if matches!(kind, KIND_PATROL | KIND_SWAT | KIND_K9) {
        let _ = host.call(
            natives::SET_VEHICLE_SIREN,
            NativeArgs::new().handle(vehicle.lo, vehicle.hi).bool(true),
        );
    }
}

/// A blocked crew gets out and walks the rest of the way to the scene.
pub(super) fn walk(host: &Table, unit: &Unit) {
    let Some(vehicle) = unit.vehicle else {
        return;
    };
    for ped in unit.crew.iter().flatten() {
        let _ = host.call(
            natives::TASK_LEAVE_VEHICLE,
            NativeArgs::new()
                .handle(ped.lo, ped.hi)
                .handle(vehicle.lo, vehicle.hi)
                .i32(0)
                .handle(0, 0)
                .u64(0)
                .i32(0),
        );
        let _ = host.call(
            natives::TASK_GO_TO_COORD_ANY_MEANS,
            NativeArgs::new()
                .handle(ped.lo, ped.hi)
                .vec3(unit.target.x, unit.target.y, unit.target.z)
                .f32(WALK_SPEED)
                .handle(0, 0)
                .bool(false)
                .u32(0)
                .f32(-1.0),
        );
    }
    host.log(
        LOG_WARN,
        &format!(
            "911: the {} unit is blocked; the crew is walking the rest",
            kind_name(unit.kind)
        ),
    );
}
