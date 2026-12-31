//! A unit's life: asked for, created, crewed, driven in, on scene, out,
//! leaving, gone. One script tick resolves the spawn requests in flight,
//! watches the units on the road and runs the engagement sweep.

use srk_abi::NativeArgs;

use crate::core::{FLAG_ASSAULT, FLAG_CANNON, FLAG_COAST_GUARD, FLAG_KNEEL};
use crate::natives;

use super::drive::{drive, send_drive, walk};
use super::math::{Handle, ResultHandle};
use super::roles::*;
use super::spawn::*;
use super::game;
use super::{
    engage, gear, water, Game, Part, Pending, Stage, Table, Unit, Vec3, ARRIVE_M, AWAY_M,
    DRIVE_TIMEOUT_S, FORGET_FAILED_S, HOVER_M, LEAVE_S, LOG_INFO, LOG_WARN, SCENARIO_KNEEL,
    DRIVE_SPEED_MPS, DRIVE_TRIES, HOOK_S, SPAWN_TIMEOUT_S, TOW_FIND_M, STAY_S, STUCK_M, STUCK_S, WALK_M, WALK_SPEED,
};

/// One script tick: resolve the tracked spawn requests in flight and watch
/// the units on the road.
pub fn tick(host: &Table, dt: f32) {
    if !host.available() {
        return;
    }
    let dt = if dt.is_finite() && dt > 0.0 { dt } else { 0.0 };
    gear::advance(dt);
    let mut g = game();

    // 1. The spawn requests: the game's async create task has an answer.
    let mut pending = std::mem::take(&mut g.pending);
    let mut keep: Vec<Pending> = Vec::new();
    for mut p in pending.drain(..) {
        p.age += dt;
        let (answer, handle) = match host.call(
            natives::CREATE_RESULT,
            NativeArgs::new().u32(p.request),
        ) {
            Some(r) => (r.i32(), r.h_at(1)),
            // The call itself failed: the request is gone.
            None => (3, Handle::default()),
        };
        match answer {
            1 => {
                if p.age > SPAWN_TIMEOUT_S {
                    release(host, p.request);
                    failed(host, &mut g, &mut keep, p.id, p.part, "timed out");
                } else {
                    keep.push(p);
                }
            }
            2 if !handle.is_null() => {
                release(host, p.request);
                ready(host, &mut g, &mut keep, p.id, p.part, handle);
            }
            other => {
                release(host, p.request);
                let why = if other == 3 {
                    "the game failed it"
                } else {
                    "unknown request"
                };
                failed(host, &mut g, &mut keep, p.id, p.part, why);
            }
        }
    }
    g.pending = keep;

    // 2. The units on the road: arrival and lost vehicles.
    for unit in g.units.values_mut() {
        unit.age += dt;
        unit.phase_t += dt;
        if unit.stage == Stage::Gone {
            continue;
        }
        // Stage timeouts and the stay timer.
        match unit.stage {
            Stage::Load | Stage::Car if unit.phase_t > SPAWN_TIMEOUT_S => {
                host.log(
                    LOG_WARN,
                    &format!(
                        "911: the {} unit took too long to be created",
                        kind_name(unit.kind)
                    ),
                );
                unit.stage = Stage::Gone;
                unit.age = 0.0;
                continue;
            }
            Stage::Leave if unit.phase_t > LEAVE_S => {
                unit.stage = Stage::Gone;
                unit.age = 0.0;
                continue;
            }
            Stage::Out if unit.phase_t > STAY_S && engage::pressure() == 0 => {
                unit.stage = Stage::Leave;
                unit.phase_t = 0.0;
                host.log(
                    LOG_INFO,
                    &format!(
                        "911: the scene is quiet; the {} unit leaves",
                        kind_name(unit.kind)
                    ),
                );
                continue;
            }
            _ => {}
        }
        let Some(vehicle) = unit.vehicle else {
            continue;
        };
        if !exists(host, vehicle) {
            unit.stage = Stage::Gone;
            unit.age = 0.0;
            continue;
        }
        if unit.stage == Stage::Out {
            // The scene moved away from the unit: it leaves.
            if let Some(at) = coords(host, vehicle) {
                if at.distance(unit.target) > AWAY_M {
                    unit.stage = Stage::Leave;
                    unit.phase_t = 0.0;
                    unit.age = 0.0;
                    host.log(
                        LOG_INFO,
                        &format!("911: the {} unit is too far from the scene and leaves", kind_name(unit.kind)),
                    );
                    continue;
                }
            }
        }
        if unit.stage == Stage::Out
            && !unit.down_reported
            && matches!(unit.kind, KIND_PATROL | KIND_SWAT | KIND_K9)
            && unit
                .crew
                .iter()
                .flatten()
                .any(|ped| dead(host, *ped))
        {
            // An officer went down: the scene needs a medic.
            unit.down_reported = true;
            super::DOWNED.store(true, std::sync::atomic::Ordering::SeqCst);
            host.log(
                LOG_WARN,
                &format!("911: an officer of the {} unit is down", kind_name(unit.kind)),
            );
        }
        // The tow truck: hook the nearest vehicle at the scene and tow it away.
        if unit.kind == KIND_TOW && unit.stage == Stage::Out {
            if unit.tow_target.is_none() {
                if let Some(at) = coords(host, vehicle) {
                    let pick = near_vehicles(host, at, TOW_FIND_M)
                        .into_iter()
                        .find(|v| *v != vehicle);
                    if let Some(v) = pick {
                        unit.tow_target = Some(v);
                        unit.tow_t = 0.0;
                        host.log(LOG_INFO, "911: the tow truck is hooking up a vehicle");
                    }
                }
            }
            if let Some(t) = unit.tow_target {
                unit.tow_t += dt;
                if unit.tow_t >= HOOK_S {
                    delete(host, t);
                    unit.tow_target = None;
                    host.log(LOG_INFO, "911: the tow truck towed the vehicle away");
                }
            }
        }
        if unit.stage == Stage::Drive {
            let at = coords(host, vehicle);
            let arrived = at
                .map(|at| at.distance(unit.target) <= ARRIVE_M)
                .unwrap_or(false);
            if arrived {
                unit.stage = Stage::Stage;
                on_scene(host, unit);
            } else if unit.age > DRIVE_TIMEOUT_S {
                // Stuck on the way (traffic, no route): count it on scene so
                // the scene can still resolve.
                unit.stage = Stage::Stage;
                host.log(
                    LOG_WARN,
                    &format!(
                        "911: the {} unit did not reach the scene in time; counted on scene",
                        kind_name(unit.kind)
                    ),
                );
                on_scene(host, unit);
            } else if let Some(at) = at {
                // Progress: a vehicle that has not moved `STUCK_M` in `STUCK_S`
                // has the drive task sent again; a crew still stuck after
                // `DRIVE_TRIES` gets out and walks the rest when it is close.
                match unit.last_at {
                    Some(prev) if prev.distance(at) >= STUCK_M => {
                        unit.last_at = Some(at);
                        unit.moved_at = 0.0;
                    }
                    None => unit.last_at = Some(at),
                    Some(_) => {
                        unit.moved_at += dt;
                        if unit.moved_at >= STUCK_S {
                            unit.moved_at = 0.0;
                            unit.last_at = Some(at);
                            unit.drive_tries += 1;
                            if unit.drive_tries > DRIVE_TRIES && at.distance(unit.target) <= WALK_M {
                                walk(host, unit);
                                unit.stage = Stage::Stage;
                            } else {
                                send_drive(host, vehicle, unit.target, unit.kind);
                                host.log(
                                    LOG_WARN,
                                    &format!(
                                        "911: the {} unit is stuck; drive task sent again ({}/{})",
                                        kind_name(unit.kind),
                                        unit.drive_tries,
                                        DRIVE_TRIES
                                    ),
                                );
                            }
                        }
                    }
                }
            }
        }
    }

    // 3. Failed units are forgotten once Core has had time to read "gone".
    g.units.retain(|_, unit| {
        if unit.stage != Stage::Gone || unit.age < FORGET_FAILED_S {
            return true;
        }
        if let Some(vehicle) = unit.vehicle {
            delete(host, vehicle);
        }
        for ped in unit.crew.iter().flatten() {
            delete(host, *ped);
        }
        false
    });

    // 4. The officers on scene: sweep for threats and keep them fighting.
    engage::tick(host, &mut g, dt);
}

/// A tracked spawn came back with the game's entity handle.
fn ready(
    host: &Table,
    g: &mut Game,
    keep: &mut Vec<Pending>,
    id: u64,
    part: Part,
    handle: Handle,
) {
    let Some(unit) = g.units.get_mut(&id) else {
        // The unit was despawned while its request was in flight.
        delete(host, handle);
        return;
    };
    match part {
        Part::Vehicle => {
            unit.vehicle = Some(handle);
            unit.stage = Stage::Car;
            unit.phase_t = 0.0;
            let _ = host.call(
                natives::SET_ENTITY_AS_MISSION_ENTITY,
                NativeArgs::new().handle(handle.lo, handle.hi).bool(true).bool(true),
            );
            let _ = host.call(
                natives::SET_VEHICLE_ENGINE_ON,
                NativeArgs::new()
                    .handle(handle.lo, handle.hi)
                    .bool(true)
                    .bool(true)
                    .bool(false),
            );
            let role = &ROLES[unit.kind as usize];
            // The crew is created one request each, at the vehicle.
            let at = coords(host, handle).unwrap_or(unit.target);
            host.log(
                LOG_INFO,
                &format!(
                    "911: the {} vehicle exists at ({:.0}, {:.0}, {:.0})",
                    kind_name(unit.kind),
                    at.x,
                    at.y,
                    at.z
                ),
            );
            let heading = heading(host, handle).unwrap_or(0.0);
            for (i, crew) in role.crew.iter().enumerate() {
                let request = ask_ped(host, crew.model, at, heading);
                if request == 0 {
                    host.log(
                        LOG_WARN,
                        &format!(
                            "911: the game refused the {} crew member {}",
                            kind_name(unit.kind),
                            i + 1
                        ),
                    );
                    continue;
                }
                keep.push(Pending {
                    request,
                    id,
                    part: Part::Crew(i),
                    age: 0.0,
                });
            }
            if keep.iter().all(|p| p.id != id) {
                drive(host, unit);
            }
        }
        Part::Crew(index) => {
            if let Some(slot) = unit.crew.get_mut(index) {
                *slot = Some(handle);
            }
            let _ = host.call(
                natives::SET_ENTITY_AS_MISSION_ENTITY,
                NativeArgs::new().handle(handle.lo, handle.hi).bool(true).bool(true),
            );
            let _ = host.call(
                natives::SET_BLOCKING_OF_NON_TEMPORARY_EVENTS,
                NativeArgs::new().handle(handle.lo, handle.hi).bool(true),
            );
            if let Some(crew) = ROLES[unit.kind as usize].crew.get(index) {
                if crew.loadout != 0 {
                    let _ = host.call(
                        natives::GIVE_WEAPON_COLLECTION_TO_PED,
                        NativeArgs::new()
                            .handle(handle.lo, handle.hi)
                            .u32(crew.loadout)
                            .u32(REASON_LOADOUT),
                    );
                }
                if crew.item != 0 {
                    let _ = host.call(
                        natives::GIVE_ITEM_TO_PED,
                        NativeArgs::new().handle(handle.lo, handle.hi).u32(crew.item).i32(1),
                    );
                }
            }
            seat(host, unit);
            // Every request of the unit has been answered: drive.
            if keep.iter().all(|p| p.id != id) {
                drive(host, unit);
            }
        }
    }
}

/// A tracked spawn failed (or timed out).
fn failed(
    host: &Table,
    g: &mut Game,
    keep: &mut Vec<Pending>,
    id: u64,
    part: Part,
    why: &str,
) {
    let Some(unit) = g.units.get_mut(&id) else {
        return;
    };
    match part {
        Part::Vehicle => {
            // Another vehicle model may still be taken.
            let role = &ROLES[unit.kind as usize];
            unit.vehicle_try += 1;
            if let Some(model) = role.vehicles.get(unit.vehicle_try) {
                let (at, heading) = spawn_point(host, unit.kind, unit.target, unit.seq);
                let request = ask_vehicle(host, model, at, heading);
                if request != 0 {
                    keep.push(Pending {
                        request,
                        id,
                        part: Part::Vehicle,
                        age: 0.0,
                    });
                    return;
                }
            }
            host.log(
                LOG_WARN,
                &format!(
                    "911: no {} unit: {} (the unit stays in the model only)",
                    kind_name(unit.kind),
                    why
                ),
            );
            unit.stage = Stage::Gone;
            unit.age = 0.0;
        }
        Part::Crew(index) => {
            host.log(
                LOG_WARN,
                &format!(
                    "911: the {} crew member {} could not be created: {}",
                    kind_name(unit.kind),
                    index + 1,
                    why
                ),
            );
            // No more requests for this unit: let it drive with what it has.
            if keep.iter().all(|p| p.id != id) {
                drive(host, unit);
            }
        }
    }
}

/// The vehicle reached the scene: what the unit was sent to do.
fn on_scene(host: &Table, unit: &mut Unit) {
    let Some(vehicle) = unit.vehicle else {
        return;
    };
    let fight = unit.flags & FLAG_ASSAULT != 0
        && matches!(unit.kind, KIND_PATROL | KIND_SWAT | KIND_K9);
    let kneel = unit.flags & FLAG_KNEEL != 0 && unit.kind == KIND_EMS;
    let fire = unit.kind == KIND_FIRE;
    let tow = unit.kind == KIND_TOW || unit.kind == KIND_TANK;
    if unit.kind == KIND_AIR {
        // The helicopter hovers over the scene.
        let _ = host.call(
            natives::TASK_HELI_GO_TO_COORD,
            NativeArgs::new()
                .handle(vehicle.lo, vehicle.hi)
                .vec3(unit.target.x, unit.target.y, unit.target.z + HOVER_M)
                .f32(DRIVE_SPEED_MPS),
        );
        unit.stage = Stage::Out;
        host.log(LOG_INFO, "911: the air unit is over the scene");
        return;
    }
    if !fight && !kneel && !fire && !tow {
        return;
    }
    if fire && unit.flags & FLAG_CANNON != 0 {
        // The truck's water cannon on the scene.
        let _ = host.call(
            natives::TASK_VEHICLE_SHOOT_AT_COORD,
            NativeArgs::new()
                .handle(vehicle.lo, vehicle.hi)
                .vec3(unit.target.x, unit.target.y, unit.target.z),
        );
    }
    let crew = &ROLES[unit.kind as usize].crew;
    for (i, ped) in unit.crew.iter().enumerate() {
        let Some(ped) = *ped else {
            continue;
        };
        // The dog comes along; the people get the tasks.
        let is_dog = crew.get(i).is_some_and(|c| c.model == DOG);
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
        if is_dog {
            // The dog follows the crew to the scene.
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
            continue;
        }
        if fight {
            // Weapons out on the way in: the outfit carries nothing usable.
            gear::ensure(host, ped, gear::heavy(unit.kind));
        }
        if fire || tow {
            // Firefighters and the tow crew walk to the scene on foot.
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
            continue;
        }
        if kneel {
            // Down on one knee beside the injured.
            let _ = host.call(
                natives::TASK_START_SCENARIO_IN_PLACE_HASH,
                NativeArgs::new()
                    .handle(ped.lo, ped.hi)
                    .u32(SCENARIO_KNEEL)
                    .i32(-1)
                    .bool(true)
                    .u32(0)
                    .f32(0.0)
                    .bool(false),
            );
        }
    }
    unit.stage = Stage::Out;
    unit.phase_t = 0.0;
    if kneel {
        host.log(LOG_INFO, "911: the medics are tending the injured");
    } else if fight {
        host.log(
            LOG_INFO,
            &format!("911: the {} unit is out of the car", kind_name(unit.kind)),
        );
    }
}

/// Seat the crew: the first one drives, the rest sit beside it.
fn seat(host: &Table, unit: &Unit) {
    let Some(vehicle) = unit.vehicle else {
        return;
    };
    let mut seat = -1;
    for ped in unit.crew.iter().flatten() {
        let seated = host.call(
            natives::SET_PED_INTO_VEHICLE,
            NativeArgs::new().handle(ped.lo, ped.hi).handle(vehicle.lo, vehicle.hi).i32(seat),
        );
        if seated.is_none() {
            host.log(
                LOG_WARN,
                &format!(
                    "911: the {} crew could not be seated (seat {seat})",
                    kind_name(unit.kind)
                ),
            );
        }
        seat = (seat + 1).max(0);
    }
}

/// Spawn a unit near `target`; `waypoint` is true for a call to the map
/// waypoint (the crew treats everyone around the marker as a target).
pub fn spawn_at(host: &Table, kind: u32, target: Vec3, flags: u32, waypoint: bool) -> Option<u64> {
    if !host.available() {
        return None;
    }
    // A call on water: the Coast Guard boat instead of a patrol car.
    let mut kind = kind;
    if matches!(kind, KIND_PATROL | KIND_SWAT | KIND_K9)
        && flags & FLAG_COAST_GUARD != 0
        && water::water_z(host, target).is_some()
    {
        kind = KIND_BOAT;
    }
    let role = &ROLES[kind as usize];
    if role.vehicles.is_empty() {
        return None;
    }
    let mut g = game();
    let seq = g.seq;
    g.seq = g.seq.wrapping_add(1);
    let (at, heading) = spawn_point(host, kind, target, seq);
    let mut request = 0;
    let mut tried = 0;
    for (i, model) in role.vehicles.iter().enumerate() {
        request = ask_vehicle(host, model, at, heading);
        tried = i + 1;
        if request != 0 {
            break;
        }
    }
    if request == 0 {
        host.log(
            LOG_WARN,
            &format!(
                "911: the game refused to create a {} unit",
                kind_name(kind)
            ),
        );
        return None;
    }
    host.log(
        LOG_INFO,
        &format!(
            "911: {} unit requested (#{request}) at ({:.0}, {:.0}, {:.0}), {:.0} m from ({:.0}, {:.0}, {:.0})",
            kind_name(kind),
            at.x,
            at.y,
            at.z,
            ((at.x - target.x).powi(2) + (at.y - target.y).powi(2) + (at.z - target.z).powi(2)).sqrt(),
            target.x,
            target.y,
            target.z
        ),
    );
    let id = g.next_id;
    g.next_id += 1;
    g.units.insert(
        id,
        Unit {
            kind,
            flags,
            target,
            vehicle: None,
            crew: vec![None; role.crew.len()],
            stage: Stage::Load,
            age: 0.0,
            vehicle_try: tried - 1,
            seq,
            driving: false,
            last_at: None,
            moved_at: 0.0,
            drive_tries: 0,
            phase_t: 0.0,
            down_reported: false,
            tow_target: None,
            tow_t: 0.0,
            waypoint,
        },
    );
    g.pending.push(Pending {
        request,
        id,
        part: Part::Vehicle,
        age: 0.0,
    });
    Some(id)
}

/// Spawn a unit near `target` and hand back the id Core tracks it by. `None`
/// when the game refused the spawn outright (no native bridge, all vehicle
/// models refused, queue full): the unit then lives in the model only.
pub fn spawn(host: &Table, kind: u32, target: Vec3, flags: u32) -> Option<u64> {
    spawn_at(host, kind, target, flags, false)
}

/// Remove a unit: its vehicle, its crew and any spawn still in flight.
pub fn despawn(host: &Table, id: u64) {
    let mut g = game();
    let Some(unit) = g.units.remove(&id) else {
        return;
    };
    g.pending.retain(|p| {
        if p.id == id {
            release(host, p.request);
            false
        } else {
            true
        }
    });
    if let Some(vehicle) = unit.vehicle {
        if unit.stage == Stage::Stage {
            // On scene: the unit is handed back to the game rather than
            // deleted (it drives off and the game cleans it up), and a
            // helicopter flies away first.
            if unit.kind == KIND_AIR {
                let away = Vec3 {
                    x: unit.target.x + 900.0,
                    y: unit.target.y,
                    z: unit.target.z + 250.0,
                };
                let _ = host.call(
                    natives::TASK_HELI_GO_TO_COORD,
                    NativeArgs::new()
                        .handle(vehicle.lo, vehicle.hi)
                        .vec3(away.x, away.y, away.z)
                        .f32(DRIVE_SPEED_MPS),
                );
            }
            leave(host, vehicle, false);
            for ped in unit.crew.into_iter().flatten() {
                leave(host, ped, true);
            }
            return;
        }
        delete(host, vehicle);
    }
    for ped in unit.crew.into_iter().flatten() {
        delete(host, ped);
    }
}

/// Where a unit's vehicle is, while it exists.
pub fn position(host: &Table, id: u64) -> Option<Vec3> {
    let vehicle = {
        let g = game();
        g.units.get(&id)?.vehicle?
    };
    coords(host, vehicle)
}

/// What the host knows about a unit: on the way, on scene or gone.
pub fn state(id: u64) -> Option<u8> {
    let g = game();
    let unit = g.units.get(&id)?;
    Some(match unit.stage {
        Stage::Gone | Stage::Leave => UNIT_LOST,
        Stage::Load | Stage::Car | Stage::Drive => UNIT_ENROUTE,
        Stage::Stage | Stage::Out => UNIT_ON_SCENE,
    })
}

/// The director's pressure for a scene: how many hot targets the engagement
/// sweep has around it right now.
pub fn pressure() -> u32 {
    engage::pressure()
}
