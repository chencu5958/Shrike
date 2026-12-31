//! The game side of the 911 module: the player, the wanted level, the map
//! waypoint and the units a dispatch spawns, on the game's own natives
//! through the host's native table (`srk_game_api_v1`, the `native`
//! permission). Core knows nothing about any of this: it only hands the
//! module the table.
//!
//! A unit is a vehicle plus its crew. VISE's tracked spawns
//! (`VISE::_CREATE_*_TRACKED`) hand back a request id that resolves to the
//! game's 16-byte entity handle once the game's async create task has
//! finished; the driver is then put in the driver's seat and the game's own
//! driving task takes the vehicle to the scene. The dispatch core only ever
//! sees the small integer ids handed out here: the game handles stay in this
//! module's table.
//!
//! Model names are hashed with [`natives::mm3_64`] and live in [`ROLES`];
//! the hashes are the verified 1.0.2.1 ones (vehicles: the game's vehicle
//! catalog, crew: vise-menu's ped catalog).

use std::collections::HashMap;
use std::sync::{Mutex, MutexGuard, OnceLock};

use srk_abi::{
    NativeArgs, NativeResult, SRK_NATIVE_MAX_RETURNS, SRK_NATIVE_OK, SRK_NATIVE_UNAVAILABLE,
    SrkGameApiV1, SrkHostApiV1,
};

use crate::core::{FLAG_ASSAULT, FLAG_KNEEL};
use crate::natives;

/// The host's tables as this module got them: the game's native surface
/// (`native` / `native_hash`) and the host table (the log). Copies, valid for
/// the life of the module.
pub struct Table {
    api: SrkGameApiV1,
    host: SrkHostApiV1,
}

impl Table {
    pub fn new(api: SrkGameApiV1, host: SrkHostApiV1) -> Self {
        Self { api, host }
    }

    /// True when the host gave a native bridge.
    fn available(&self) -> bool {
        self.api.native.is_some()
    }

    /// One native call on the game's script thread; `None` when the call
    /// failed (no bridge, unknown hash, not on the script thread).
    fn call(&self, hash: u64, args: NativeArgs) -> Option<NativeResult> {
        let native = self.api.native?;
        let slots = args.slots();
        let mut returns = [0u64; SRK_NATIVE_MAX_RETURNS as usize];
        let status = native(
            self.api.ctx,
            hash,
            slots.as_ptr(),
            slots.len() as u32,
            returns.as_mut_ptr(),
        );
        (status == SRK_NATIVE_OK).then(|| NativeResult::from_slots(&returns))
    }

    /// Write a line to Core's log through the host table.
    fn log(&self, _level: u8, msg: &str) {
        if let Some(log) = self.host.log {
            log(self.host.ctx, msg.as_ptr(), msg.len());
        }
    }
}

/// The host table's log levels as this file passes them (the table's `log`
/// has no level; the number only picks the wording).
const LOG_INFO: u8 = 0;
const LOG_WARN: u8 = 1;

/// A 16-byte RAGE entity handle: two consecutive slots.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Handle {
    pub lo: u64,
    pub hi: u64,
}

impl Handle {
    pub fn is_null(&self) -> bool {
        self.lo == 0 && self.hi == 0
    }
}

/// A position in game world space (metres).
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Vec3 {
    pub x: f32,
    pub y: f32,
    pub z: f32,
}

impl Vec3 {
    pub fn distance(self, other: Self) -> f32 {
        let dx = self.x - other.x;
        let dy = self.y - other.y;
        let dz = self.z - other.z;
        (dx * dx + dy * dy + dz * dz).sqrt()
    }
}

/// The unit kinds, in the order of [`ROLES`].
pub const KIND_PATROL: u32 = 0;
pub const KIND_SWAT: u32 = 1;
pub const KIND_AIR: u32 = 2;
pub const KIND_EMS: u32 = 3;
pub const KIND_FIRE: u32 = 4;
pub const KIND_K9: u32 = 5;
pub const KIND_TOW: u32 = 6;
pub const KIND_BOAT: u32 = 7;
pub const KIND_TANK: u32 = 8;

/// What the host knows about a unit: on the way, on scene or gone (the
/// values the dispatch core reads from its host).
pub const UNIT_ENROUTE: u8 = 0;
pub const UNIT_ON_SCENE: u8 = 1;
pub const UNIT_LOST: u8 = 2;

/// A [`NativeResult`] handle: the two slots starting at `at`.
fn handle_at(r: &NativeResult, at: usize) -> Handle {
    let (lo, hi) = r.handle_at(at);
    Handle { lo, hi }
}

/// The handle helpers on the native results.
trait ResultHandle {
    fn h(&self) -> Handle;
    fn h_at(&self, at: usize) -> Handle;
}

impl ResultHandle for NativeResult {
    fn h(&self) -> Handle {
        handle_at(self, 0)
    }
    fn h_at(&self, at: usize) -> Handle {
        handle_at(self, at)
    }
}

/// How far from the scene a unit is spawned (metres), before the closest
/// road node is looked up.
const SPAWN_DIST_M: f32 = 110.0;
/// Seconds a tracked spawn may take before the unit is given up.
const SPAWN_TIMEOUT_S: f32 = 12.0;
/// Seconds a failed unit stays in the table: long enough for Core to read
/// its "gone" state (it polls once a second).
const FORGET_FAILED_S: f32 = 10.0;
/// How close the vehicle has to be to the scene to count as on scene: the
/// same 22 m the dispatch core uses.
const ARRIVE_M: f32 = 22.0;
/// The game's own driving task: cruise speed (m/s), driving mode (0 = forward
/// gear), the eDrivingFlags mask VISE's helper uses (0x00104083), the stop
/// range and the straight-line distance (metres).
const DRIVE_SPEED_MPS: f32 = 20.0;
const DRIVE_FLAGS: i32 = 0x0010_4083;
const STOP_RANGE_M: f32 = 5.0;
const STRAIGHT_DIST_M: f32 = 8.0;
/// `WEAPON::_GIVE_WEAPON_COLLECTION_TO_PED`'s reason: `LoadOut`.
const REASON_LOADOUT: u32 = 0x0665_32DD;
/// `lo_police_officer`: the police officer loadout (pistol).
const LOADOUT_POLICE: u32 = 0xADBC_0C67;
/// The assault rifle item (`_GIVE_ITEM_TO_PED`).
const ITEM_RIFLE: u32 = 0xA13B_CF8E;
/// `kneel_inspect` (vise-menu's scenario catalog): a medic kneeling down.
const SCENARIO_KNEEL: u32 = 0x1A93_38C9;
/// Seconds a unit may drive before it counts as on scene anyway (a car
/// stuck in traffic, a helicopter that never got its task).
const DRIVE_TIMEOUT_S: f32 = 90.0;

/// One crew member a role brings.
struct Crew {
    /// Ped model (a verified 1.0.2.1 model).
    model: &'static str,
    /// `WEAPON::_GIVE_WEAPON_COLLECTION_TO_PED` loadout, `0` for none.
    loadout: u32,
    /// One weapon item to give (`_GIVE_ITEM_TO_PED`), `0` for none.
    item: u32,
}

/// What a role is made of.
struct Role {
    /// Vehicle models to try, in order: a model the game refuses falls
    /// through to the next.
    vehicles: &'static [&'static str],
    crew: &'static [Crew],
}

const POLICE: &str = "s_m_x_vc_policedispatch_00";
const SWAT: &str = "s_m_x_aa_armoredswat_00";
const EMT: &str = "s_m_x_aa_emt_00";
const FIRE: &str = "s_m_x_vd_firefighteruniform_00";
const USCG: &str = "s_m_x_aa_coastguardtacticalheavy_00";
const PILOT: &str = "s_m_x_aa_navypilot_00";
const CIVILIAN: &str = "a_m_y_skater_01";
/// A police dog (Belgian Malinois): the k9 unit's dog.
const DOG: &str = "crm_dog_malinoisbelgian_m_00";

/// The role table, in the order of the `KIND_*` constants.
static ROLES: [Role; 9] = [
    // patrol: a patrol car with one officer.
    Role {
        vehicles: &["stanierg2", "stanier"],
        crew: &[Crew {
            model: POLICE,
            loadout: LOADOUT_POLICE,
            item: 0,
        }],
    },
    // swat: the riot van, two armoured officers with rifles.
    Role {
        vehicles: &["riot"],
        crew: &[
            Crew {
                model: SWAT,
                loadout: 0,
                item: ITEM_RIFLE,
            },
            Crew {
                model: SWAT,
                loadout: 0,
                item: ITEM_RIFLE,
            },
        ],
    },
    // air: the police helicopter with its pilot.
    Role {
        vehicles: &["polmav"],
        crew: &[Crew {
            model: PILOT,
            loadout: 0,
            item: 0,
        }],
    },
    // ems: the ambulance, two paramedics.
    Role {
        vehicles: &["ambulance", "ambulance2"],
        crew: &[
            Crew {
                model: EMT,
                loadout: 0,
                item: 0,
            },
            Crew {
                model: EMT,
                loadout: 0,
                item: 0,
            },
        ],
    },
    // fire: the pumper, two firefighters.
    Role {
        vehicles: &["firetruk2"],
        crew: &[
            Crew {
                model: FIRE,
                loadout: 0,
                item: 0,
            },
            Crew {
                model: FIRE,
                loadout: 0,
                item: 0,
            },
        ],
    },
    // k9: a patrol car with an officer and the dog.
    Role {
        vehicles: &["stanierg2", "stanier"],
        crew: &[
            Crew {
                model: POLICE,
                loadout: LOADOUT_POLICE,
                item: 0,
            },
            Crew {
                model: DOG,
                loadout: 0,
                item: 0,
            },
        ],
    },
    // tow: the tow truck with its driver.
    Role {
        vehicles: &["towtruck"],
        crew: &[Crew {
            model: CIVILIAN,
            loadout: 0,
            item: 0,
        }],
    },
    // boat: the coast guard boat with a tactical officer.
    Role {
        vehicles: &["coastguard"],
        crew: &[Crew {
            model: USCG,
            loadout: 0,
            item: 0,
        }],
    },
    // tank: the tank with its crew.
    Role {
        vehicles: &["rhino"],
        crew: &[Crew {
            model: POLICE,
            loadout: 0,
            item: 0,
        }],
    },
];

/// Where a unit is in its life.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Stage {
    /// Waiting for the game to finish creating the vehicle and the crew.
    Spawning,
    /// On the road: the driver has the driving task.
    Driving,
    /// The vehicle reached the scene.
    Arrived,
    /// The spawn failed: Core sees the unit as gone.
    Failed,
}

struct Unit {
    kind: u32,
    flags: u32,
    target: Vec3,
    vehicle: Option<Handle>,
    /// One slot per crew member of the role (a request may answer out of order).
    crew: Vec<Option<Handle>>,
    stage: Stage,
    /// Seconds since the unit was asked for (or since it failed).
    age: f32,
    /// Index into the role's vehicle list: which model is being tried.
    vehicle_try: usize,
    /// The spawn counter value the unit was created with (which side of the
    /// scene it comes from).
    seq: u32,
    /// True once the driver has the driving task.
    driving: bool,
}

/// Which part of a unit a tracked spawn request is for.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Part {
    Vehicle,
    Crew(usize),
}

struct Pending {
    request: u32,
    id: u64,
    part: Part,
    age: f32,
}

struct Game {
    next_id: u64,
    units: HashMap<u64, Unit>,
    pending: Vec<Pending>,
    /// Counts spawns: each unit leaves from a different side of the scene.
    seq: u32,
}

impl Game {
    fn new() -> Self {
        Self {
            next_id: 1,
            units: HashMap::new(),
            pending: Vec::new(),
            seq: 0,
        }
    }
}

static GAME: OnceLock<Mutex<Game>> = OnceLock::new();

fn game() -> MutexGuard<'static, Game> {
    GAME.get_or_init(|| Mutex::new(Game::new()))
        .lock()
        .unwrap_or_else(|e| e.into_inner())
}

/// A 16-byte aligned out-buffer: some natives write their out-pointers with
/// aligned moves (`vmovaps`) and fault on anything less.
#[repr(align(16))]
struct Aligned16([u8; 16]);

/// The player's position and real wanted level. `None` when the game does
/// not answer (no native bridge, no player ped).
pub fn player(host: &Table) -> Option<([f32; 3], u8)> {
    let ped = player_ped(host)?;
    let pos = coords(host, ped)?;
    let wanted = host.call(
        natives::GET_PLAYER_WANTED_LEVEL,
        NativeArgs::new().handle(ped.lo, ped.hi),
    )?
    .i32()
    .clamp(0, 5);
    Some(([pos.x, pos.y, pos.z], wanted as u8))
}

/// Write the player's wanted level (0 clears it). True when the game took it.
pub fn set_wanted(host: &Table, stars: u8) -> bool {
    let Some(ped) = player_ped(host) else {
        return false;
    };
    host.call(
        natives::SET_PLAYER_WANTED_LEVEL,
        NativeArgs::new().handle(ped.lo, ped.hi).i32(stars.min(5) as i32),
    )
    .is_some()
}

/// The map waypoint, when one is set.
pub fn waypoint(host: &Table) -> Option<Vec3> {
    let active = host.call(natives::IS_WAYPOINT_ACTIVE, NativeArgs::new())?.bool();
    if !active {
        return None;
    }
    let (x, y, z) = host.call(natives::GET_WAYPOINT_COORDS, NativeArgs::new())?.vec3();
    finite(Vec3 { x, y, z })
}

/// Where a scene is: `0` = the player's position, `1` = the map waypoint.
pub fn target(host: &Table, scene: u32) -> Option<Vec3> {
    match scene {
        0 => {
            let (p, _) = player(host)?;
            finite(Vec3 {
                x: p[0],
                y: p[1],
                z: p[2],
            })
        }
        1 => waypoint(host),
        _ => None,
    }
}

/// Spawn a unit near `target` and hand back the id Core tracks it by. `None`
/// when the game refused the spawn outright (no native bridge, all vehicle
/// models refused, queue full): the unit then lives in the model only.
pub fn spawn(host: &Table, kind: u32, target: Vec3, flags: u32) -> Option<u64> {
    if !host.available() {
        return None;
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
            stage: Stage::Spawning,
            age: 0.0,
            vehicle_try: tried - 1,
            seq,
            driving: false,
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
        Stage::Failed => UNIT_LOST,
        Stage::Spawning | Stage::Driving => UNIT_ENROUTE,
        Stage::Arrived => UNIT_ON_SCENE,
    })
}

/// One script tick: resolve the tracked spawn requests in flight and watch
/// the units on the road.
pub fn tick(host: &Table, dt: f32) {
    if !host.available() {
        return;
    }
    let dt = if dt.is_finite() && dt > 0.0 { dt } else { 0.0 };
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
        if unit.stage == Stage::Failed {
            continue;
        }
        let Some(vehicle) = unit.vehicle else {
            continue;
        };
        if !exists(host, vehicle) {
            unit.stage = Stage::Failed;
            unit.age = 0.0;
            continue;
        }
        if unit.stage == Stage::Driving {
            let arrived = coords(host, vehicle)
                .map(|at| at.distance(unit.target) <= ARRIVE_M)
                .unwrap_or(false);
            if arrived {
                unit.stage = Stage::Arrived;
                on_scene(host, unit);
            } else if unit.age > DRIVE_TIMEOUT_S {
                // Stuck on the way (traffic, no route): count it on scene so
                // the scene can still resolve.
                unit.stage = Stage::Arrived;
                host.log(
                    LOG_WARN,
                    &format!(
                        "911: the {} unit did not reach the scene in time; counted on scene",
                        kind_name(unit.kind)
                    ),
                );
                on_scene(host, unit);
            }
        }
    }

    // 3. Failed units are forgotten once Core has had time to read "gone".
    g.units.retain(|_, unit| {
        if unit.stage != Stage::Failed || unit.age < FORGET_FAILED_S {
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
            unit.stage = Stage::Failed;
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

/// Put the driver behind the wheel and send the vehicle to the scene.
fn drive(host: &Table, unit: &mut Unit) {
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
        unit.stage = Stage::Failed;
        unit.age = 0.0;
        return;
    }
    if unit.kind == KIND_AIR {
        let _ = host.call(
            natives::TASK_HELI_GO_TO_COORD,
            NativeArgs::new()
                .handle(vehicle.lo, vehicle.hi)
                .vec3(unit.target.x, unit.target.y, unit.target.z)
                .f32(DRIVE_SPEED_MPS),
        );
        unit.driving = true;
        unit.stage = Stage::Driving;
        host.log(
            LOG_INFO,
            "911: the air unit is on its way",
        );
        return;
    }
    let _ = host.call(
        natives::TASK_VEHICLE_DRIVE_TO_COORD_2,
        NativeArgs::new()
            .handle(vehicle.lo, vehicle.hi)
            .vec3(unit.target.x, unit.target.y, unit.target.z)
            .f32(DRIVE_SPEED_MPS)
            .i32(0)
            .i32(DRIVE_FLAGS)
            .f32(STOP_RANGE_M)
            .f32(STRAIGHT_DIST_M),
    );
    unit.driving = true;
    unit.stage = Stage::Driving;
    if matches!(unit.kind, KIND_PATROL | KIND_SWAT | KIND_K9) {
        let _ = host.call(
            natives::SET_VEHICLE_SIREN,
            NativeArgs::new().handle(vehicle.lo, vehicle.hi).bool(true),
        );
    }
    host.log(
        LOG_INFO,
        &format!("911: the {} unit is on its way", kind_name(unit.kind)),
    );
}

/// The vehicle reached the scene: what the unit was sent to do.
fn on_scene(host: &Table, unit: &Unit) {
    let Some(vehicle) = unit.vehicle else {
        return;
    };
    let engage = unit.flags & FLAG_ASSAULT != 0
        && matches!(unit.kind, KIND_PATROL | KIND_SWAT | KIND_K9);
    let kneel = unit.flags & FLAG_KNEEL != 0 && unit.kind == KIND_EMS;
    if !engage && !kneel {
        return;
    }
    let player = if engage { player_ped(host) } else { None };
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
            continue;
        }
        if let Some(target) = player {
            // Out of the car and on the player.
            let _ = host.call(
                natives::TASK_COMBAT_PED,
                NativeArgs::new()
                    .handle(ped.lo, ped.hi)
                    .handle(target.lo, target.hi)
                    .u32(0)
                    .i32(16)
                    .i32(0)
                    .i32(0),
            );
        } else if kneel {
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
    if engage && player.is_some() {
        host.log(
            LOG_INFO,
            &format!("911: the {} unit is engaging", kind_name(unit.kind)),
        );
    } else if kneel {
        host.log(LOG_INFO, "911: the medics are tending the injured");
    }
}

/// Seat the crew: the first one drives, the rest sit beside it.
fn seat(host: &Table, unit: &Unit) {
    let Some(vehicle) = unit.vehicle else {
        return;
    };
    let mut seat = -1;
    for ped in unit.crew.iter().flatten() {
        let _ = host.call(
            natives::SET_PED_INTO_VEHICLE,
            NativeArgs::new().handle(ped.lo, ped.hi).handle(vehicle.lo, vehicle.hi).i32(seat),
        );
        seat = (seat + 1).max(0);
    }
}

/// Where a unit comes from: a road node about 110 m from the scene, on a
/// different side for each spawn (the golden angle spreads them around). A
/// boat has no road to use: it is put on the water beside the scene.
fn spawn_point(host: &Table, kind: u32, target: Vec3, seq: u32) -> (Vec3, f32) {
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
    let dist = SPAWN_DIST_M + (seq % 5) as f32 * 12.0;
    let x = target.x + angle.cos() * dist;
    let y = target.y + angle.sin() * dist;
    if let Some((at, heading)) = road_node(host, x, y, target.z) {
        return (at, heading);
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
fn road_node(host: &Table, x: f32, y: f32, z: f32) -> Option<(Vec3, f32)> {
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

fn ask_vehicle(host: &Table, model: &str, at: Vec3, heading: f32) -> u32 {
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

fn ask_ped(host: &Table, model: &str, at: Vec3, heading: f32) -> u32 {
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

fn release(host: &Table, request: u32) {
    let _ = host.call(
        natives::CREATE_RELEASE,
        NativeArgs::new().u32(request),
    );
}

fn delete(host: &Table, entity: Handle) {
    let _ = host.call(
        natives::DELETE_ENTITY_DEFERRED,
        NativeArgs::new().handle(entity.lo, entity.hi),
    );
}

fn exists(host: &Table, entity: Handle) -> bool {
    host.call(
        natives::DOES_ENTITY_EXIST,
        NativeArgs::new().handle(entity.lo, entity.hi),
    )
    .map(|r| r.bool())
    .unwrap_or(false)
}

fn player_ped(host: &Table) -> Option<Handle> {
    let ped = host.call(natives::GET_PLAYER_PED, NativeArgs::new().i32(0))?
        .h();
    (!ped.is_null()).then_some(ped)
}

fn coords(host: &Table, entity: Handle) -> Option<Vec3> {
    let (x, y, z) = host.call(
        natives::GET_ENTITY_COORDS,
        NativeArgs::new().handle(entity.lo, entity.hi).bool(true),
    )?
    .vec3();
    finite(Vec3 { x, y, z })
}

fn heading(host: &Table, entity: Handle) -> Option<f32> {
    host.call(
        natives::GET_ENTITY_HEADING,
        NativeArgs::new().handle(entity.lo, entity.hi),
    )
    .map(|r| r.f32())
}

fn finite(v: Vec3) -> Option<Vec3> {
    (v.x.is_finite() && v.y.is_finite() && v.z.is_finite()).then_some(v)
}

fn kind_name(kind: u32) -> &'static str {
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

#[cfg(test)]
mod tests {
    use super::*;
    use std::ffi::c_void;

    const PLAYER: Handle = Handle { lo: 1, hi: 2 };
    const VEHICLE: Handle = Handle { lo: 0x51, hi: 0 };
    const PED: Handle = Handle { lo: 0x61, hi: 0 };
    const SCENE: Vec3 = Vec3 { x: 10.0, y: 20.0, z: 30.0 };
    /// Where the fake vehicle sits once it is created: 200 m from the scene.
    const FAR: Vec3 = Vec3 { x: 210.0, y: 20.0, z: 30.0 };
    const NODE: [f32; 3] = [1000.0, 2000.0, 30.0];
    const NODE_HEADING: f32 = 1.25;

    /// What the fake game knows: the calls it got and what it answers.
    struct Fake {
        calls: Vec<(u64, Vec<u64>)>,
        /// request id -> (state, handle): 1 pending, 2 ready, 3 failed.
        answers: HashMap<u32, (i32, Handle)>,
        /// The requests the game handed out: (request id, model hash).
        handed: Vec<(u32, u64)>,
        /// The model hashes asked for, in order (0 = the game refuses it).
        refuse_models: Vec<u64>,
        next_request: u32,
        vehicle_at: Vec3,
        vehicle_exists: bool,
        waypoint: Option<Vec3>,
        wanted: i32,
        road: bool,
    }

    static FAKE: Mutex<Option<Fake>> = Mutex::new(None);

    fn with<R>(f: impl FnOnce(&mut Fake) -> R) -> R {
        let mut g = FAKE.lock().unwrap_or_else(|e| e.into_inner());
        let fake = g.get_or_insert_with(|| Fake {
            calls: Vec::new(),
            answers: HashMap::new(),
            handed: Vec::new(),
            refuse_models: Vec::new(),
            next_request: 100,
            vehicle_at: SCENE,
            vehicle_exists: true,
            waypoint: None,
            wanted: 2,
            road: true,
        });
        f(fake)
    }

    /// The game table and the fake are process-wide: the tests of this
    /// module run one at a time.
    static SERIAL: Mutex<()> = Mutex::new(());

    fn serial() -> MutexGuard<'static, ()> {
        SERIAL.lock().unwrap_or_else(|e| e.into_inner())
    }

    /// A fresh table and a fresh game.
    fn reset() {
        let mut g = game();
        g.units.clear();
        g.pending.clear();
        g.seq = 0;
        g.next_id = 1;
        drop(g);
        {
            let mut g = FAKE.lock().unwrap_or_else(|e| e.into_inner());
            *g = None;
        }
        with(|_| {});
    }

    fn calls_of(hash: u64) -> Vec<Vec<u64>> {
        with(|f| {
            f.calls
                .iter()
                .filter(|(h, _)| *h == hash)
                .map(|(_, a)| a.clone())
                .collect()
        })
    }

    fn last(hash: u64) -> Vec<u64> {
        calls_of(hash).pop().unwrap_or_else(|| panic!("no call to {hash:#x}"))
    }

    /// The request ids the game handed out for the model `name`, in order.
    fn requests(name: &str) -> Vec<u32> {
        let hash = natives::mm3_64(name);
        with(|f| {
            f.handed
                .iter()
                .filter(|(_, h)| *h == hash)
                .map(|(id, _)| *id)
                .collect()
        })
    }

    fn answer(request: u32, state: i32, handle: Handle) {
        with(|f| {
            f.answers.insert(request, (state, handle));
        });
    }

    fn pack(x: f32, y: f32) -> u64 {
        u64::from(x.to_bits()) | (u64::from(y.to_bits()) << 32)
    }

    /// Write the return slots of the fake native (at most 4).
    fn ret(returns: *mut u64, slots: &[u64]) {
        for (i, v) in slots.iter().enumerate().take(SRK_NATIVE_MAX_RETURNS as usize) {
            unsafe { returns.add(i).write(*v) };
        }
    }

    extern "C" fn fake_invoke(
        _ctx: *mut c_void,
        hash: u64,
        args: *const u64,
        argc: u32,
        returns: *mut u64,
    ) -> i32 {
        let args: Vec<u64> = if argc == 0 {
            Vec::new()
        } else {
            unsafe { std::slice::from_raw_parts(args, argc as usize) }.to_vec()
        };
        with(|f| {
            f.calls.push((hash, args.clone()));
            match hash {
                natives::GET_PLAYER_PED => ret(returns, &[PLAYER.lo, PLAYER.hi]),
                natives::GET_PLAYER_WANTED_LEVEL => ret(returns, &[f.wanted as u32 as u64]),
                natives::SET_PLAYER_WANTED_LEVEL => {
                    f.wanted = args[2] as u32 as i32;
                    ret(returns, &[1]);
                }
                natives::GET_ENTITY_COORDS => {
                    let at = if args[0] == PLAYER.lo { SCENE } else { f.vehicle_at };
                    ret(returns, &[pack(at.x, at.y), u64::from(at.z.to_bits())]);
                }
                natives::DOES_ENTITY_EXIST => ret(returns, &[u64::from(f.vehicle_exists)]),
                natives::IS_WAYPOINT_ACTIVE => ret(returns, &[u64::from(f.waypoint.is_some())]),
                natives::GET_WAYPOINT_COORDS => {
                    let at = f.waypoint.unwrap_or(SCENE);
                    ret(returns, &[pack(at.x, at.y), u64::from(at.z.to_bits())]);
                }
                natives::GET_CLOSEST_VEHICLE_NODE_WITH_HEADING => {
                    if !f.road {
                        ret(returns, &[0]);
                        return SRK_NATIVE_OK;
                    }
                    let pos = args[2] as usize as *mut f32;
                    let heading = args[3] as usize as *mut f32;
                    unsafe {
                        std::ptr::copy_nonoverlapping(NODE.as_ptr(), pos, 3);
                        heading.write(NODE_HEADING);
                    }
                    ret(returns, &[1]);
                }
                natives::CREATE_VEHICLE_TRACKED | natives::CREATE_PED_TRACKED => {
                    if f.refuse_models.contains(&args[0]) {
                        ret(returns, &[0]);
                        return SRK_NATIVE_OK;
                    }
                    let id = f.next_request;
                    f.next_request += 1;
                    f.answers.insert(id, (1, Handle::default()));
                    f.handed.push((id, args[0]));
                    ret(returns, &[u64::from(id)]);
                }
                natives::CREATE_RESULT => {
                    let (state, h) = f
                        .answers
                        .get(&(args[0] as u32))
                        .copied()
                        .unwrap_or((0, Handle::default()));
                    ret(returns, &[state as u32 as u64, h.lo, h.hi]);
                }
                natives::CREATE_RELEASE => ret(returns, &[1]),
                natives::GIVE_ITEM_TO_PED => ret(returns, &[1]),
                natives::SET_PED_INTO_VEHICLE
                | natives::TASK_VEHICLE_DRIVE_TO_COORD_2
                | natives::SET_VEHICLE_ENGINE_ON
                | natives::SET_VEHICLE_SIREN
                | natives::SET_ENTITY_AS_MISSION_ENTITY
                | natives::SET_BLOCKING_OF_NON_TEMPORARY_EVENTS
                | natives::GIVE_WEAPON_COLLECTION_TO_PED
                | natives::DELETE_ENTITY_DEFERRED
                | natives::TASK_COMBAT_PED
                | natives::TASK_LEAVE_VEHICLE
                | natives::TASK_START_SCENARIO_IN_PLACE_HASH
                | natives::TASK_HELI_GO_TO_COORD => ret(returns, &[1]),
                _ => return SRK_NATIVE_UNAVAILABLE,
            }
            SRK_NATIVE_OK
        })
    }

    /// A game table over the fake native, or one with no native bridge.
    fn table(native_bridge: bool) -> Table {
        let api = SrkGameApiV1 {
            size: std::mem::size_of::<SrkGameApiV1>() as u32,
            abi_major: srk_abi::SRK_ABI_MAJOR,
            abi_minor: srk_abi::SRK_ABI_MINOR,
            ctx: std::ptr::null_mut(),
            native: if native_bridge { Some(fake_invoke) } else { None },
            native_hash: None,
        };
        let mut host: SrkHostApiV1 = unsafe { std::mem::zeroed() };
        host.size = std::mem::size_of::<SrkHostApiV1>() as u32;
        Table::new(api, host)
    }

    #[test]
    fn the_player_and_the_waypoint_come_from_the_game() {
        let _serial = serial();
        reset();
        let vh = table(true);
        let (pos, stars) = player(&vh).expect("the player is there");
        assert_eq!(pos, [SCENE.x, SCENE.y, SCENE.z]);
        assert_eq!(stars, 2);
        assert_eq!(waypoint(&vh), None);
        with(|f| f.waypoint = Some(Vec3 { x: 7.0, y: 8.0, z: 9.0 }));
        assert_eq!(
            waypoint(&vh),
            Some(Vec3 { x: 7.0, y: 8.0, z: 9.0 })
        );
        assert!(set_wanted(&vh, 4));
        assert_eq!(last(natives::SET_PLAYER_WANTED_LEVEL), vec![PLAYER.lo, PLAYER.hi, 4]);
        // A level above the game's range is clamped.
        assert!(set_wanted(&vh, 9));
        assert_eq!(last(natives::SET_PLAYER_WANTED_LEVEL)[2], 5);
    }

    #[test]
    fn without_the_native_bridge_nothing_is_spawned_or_known() {
        let _serial = serial();
        reset();
        let vh = table(false);
        assert_eq!(player(&vh), None);
        assert_eq!(waypoint(&vh), None);
        assert!(!set_wanted(&vh, 1));
        assert_eq!(spawn(&vh, KIND_PATROL, SCENE, 0), None);
        assert!(with(|f| f.calls.is_empty()));
    }

    #[test]
    fn a_patrol_unit_is_created_on_a_road_crewed_and_driven_to_the_scene() {
        let _serial = serial();
        reset();
        let vh = table(true);
        let id = spawn(&vh, KIND_PATROL, SCENE, 0).expect("the game took the spawn");
        assert_eq!(state(id), Some(UNIT_ENROUTE));
        assert_eq!(position(&vh, id), None, "no vehicle yet");
        // The vehicle is created 200 m from the scene.
        with(|f| f.vehicle_at = FAR);

        // The vehicle was asked for on the road node, facing along it.
        let asked = last(natives::CREATE_VEHICLE_TRACKED);
        assert_eq!(asked[0], natives::mm3_64("stanierg2"));
        let (x, y, z) = (
            f32::from_bits(asked[1] as u32),
            f32::from_bits((asked[1] >> 32) as u32),
            f32::from_bits(asked[2] as u32),
        );
        assert_eq!([x, y, z], NODE);
        assert_eq!(f32::from_bits(asked[3] as u32), NODE_HEADING);
        // The road node was looked up 110 m from the scene.
        let node = last(natives::GET_CLOSEST_VEHICLE_NODE_WITH_HEADING);
        let nx = f32::from_bits(node[0] as u32);
        let ny = f32::from_bits((node[0] >> 32) as u32);
        let (dx, dy) = (nx - SCENE.x, ny - SCENE.y);
        assert!((dx * dx + dy * dy).sqrt() - 110.0 < 0.01);
        assert_eq!(node[4], 1, "any road");

        // While the game is still creating it, the request is polled.
        tick(&vh, 0.016);
        assert_eq!(state(id), Some(UNIT_ENROUTE));
        let vehicle_request = requests("stanierg2")[0];
        answer(vehicle_request, 2, VEHICLE);
        tick(&vh, 0.016);
        assert!(calls_of(natives::CREATE_RELEASE).iter().any(|a| a[0] as u32 == vehicle_request));
        assert_eq!(position(&vh, id), Some(FAR));

        // The officer was asked for at the vehicle, then seated as the driver.
        let ped_request = requests(POLICE)[0];
        assert_eq!(last(natives::CREATE_PED_TRACKED)[0], natives::mm3_64(POLICE));
        assert_eq!(state(id), Some(UNIT_ENROUTE));
        answer(ped_request, 2, PED);
        tick(&vh, 0.016);
        assert_eq!(last(natives::SET_PED_INTO_VEHICLE), vec![PED.lo, PED.hi, VEHICLE.lo, VEHICLE.hi, 0xFFFF_FFFF]);
        assert_eq!(last(natives::GIVE_WEAPON_COLLECTION_TO_PED)[2], u64::from(LOADOUT_POLICE));
        // The driving task: the vehicle, the scene, and the verified style.
        let drive = last(natives::TASK_VEHICLE_DRIVE_TO_COORD_2);
        assert_eq!(&drive[..4], &[VEHICLE.lo, VEHICLE.hi, pack(SCENE.x, SCENE.y), u64::from(SCENE.z.to_bits())]);
        assert_eq!(f32::from_bits(drive[4] as u32), DRIVE_SPEED_MPS);
        assert_eq!(drive[5], 0);
        assert_eq!(drive[6], DRIVE_FLAGS as u32 as u64);
        assert_eq!(last(natives::SET_VEHICLE_SIREN), vec![VEHICLE.lo, VEHICLE.hi, 1]);

        // It is still on the way, then it reaches the scene.
        tick(&vh, 0.5);
        assert_eq!(state(id), Some(UNIT_ENROUTE));
        with(|f| f.vehicle_at = Vec3 { x: SCENE.x + 10.0, y: SCENE.y, z: SCENE.z });
        tick(&vh, 0.5);
        assert_eq!(state(id), Some(UNIT_ON_SCENE));

        // The scene is over: the vehicle and its crew go.
        despawn(&vh, id);
        assert_eq!(state(id), None);
        let deleted: Vec<u64> = calls_of(natives::DELETE_ENTITY_DEFERRED)
            .iter()
            .map(|a| a[0])
            .collect();
        assert!(deleted.contains(&VEHICLE.lo), "{deleted:x?}");
        assert!(deleted.contains(&PED.lo), "{deleted:x?}");
    }

    #[test]
    fn a_refused_vehicle_model_falls_through_to_the_next() {
        let _serial = serial();
        reset();
        let vh = table(true);
        with(|f| f.refuse_models.push(natives::mm3_64("stanierg2")));
        let id = spawn(&vh, KIND_PATROL, SCENE, 0).expect("the second model is taken");
        let asked: Vec<u64> = calls_of(natives::CREATE_VEHICLE_TRACKED)
            .iter()
            .map(|a| a[0])
            .collect();
        assert_eq!(asked, vec![natives::mm3_64("stanierg2"), natives::mm3_64("stanier")]);
        assert_eq!(state(id), Some(UNIT_ENROUTE));
    }

    #[test]
    fn a_model_the_game_fails_tries_the_next_and_then_the_unit_is_gone() {
        let _serial = serial();
        reset();
        let vh = table(true);
        let id = spawn(&vh, KIND_PATROL, SCENE, 0).expect("spawned");
        let first = requests("stanierg2")[0];
        answer(first, 3, Handle::default());
        tick(&vh, 0.016);
        // The second model was asked for.
        let asked: Vec<u64> = calls_of(natives::CREATE_VEHICLE_TRACKED)
            .iter()
            .map(|a| a[0])
            .collect();
        assert_eq!(asked.len(), 2);
        assert_eq!(asked[1], natives::mm3_64("stanier"));
        assert_eq!(state(id), Some(UNIT_ENROUTE));
        // That one fails too: Core is told the unit is gone.
        let second = requests("stanier")[0];
        answer(second, 3, Handle::default());
        tick(&vh, 0.016);
        assert_eq!(state(id), Some(UNIT_LOST));
        // ... and the table forgets it after a while.
        for _ in 0..20 {
            tick(&vh, 1.0);
        }
        assert_eq!(state(id), None);
    }

    #[test]
    fn a_vehicle_the_game_removed_is_reported_gone() {
        let _serial = serial();
        reset();
        let vh = table(true);
        let id = spawn(&vh, KIND_EMS, SCENE, 0).expect("spawned");
        let vehicle_request = requests("ambulance")[0];
        answer(vehicle_request, 2, VEHICLE);
        tick(&vh, 0.016);
        // Both paramedics were asked for; the first answer drives.
        assert_eq!(calls_of(natives::CREATE_PED_TRACKED).len(), 2);
        let peds = requests(EMT);
        answer(peds[0], 2, PED);
        tick(&vh, 0.016);
        with(|f| f.vehicle_exists = false);
        tick(&vh, 0.016);
        assert_eq!(state(id), Some(UNIT_LOST));
    }

    #[test]
    fn without_a_road_the_vehicle_is_created_above_the_scene_facing_it() {
        let _serial = serial();
        reset();
        let vh = table(true);
        with(|f| f.road = false);
        let _ = spawn(&vh, KIND_FIRE, SCENE, 0).expect("spawned");
        let asked = last(natives::CREATE_VEHICLE_TRACKED);
        let x = f32::from_bits(asked[1] as u32);
        let y = f32::from_bits((asked[1] >> 32) as u32);
        let z = f32::from_bits(asked[2] as u32);
        assert_eq!(z, SCENE.z + 0.5);
        // Heading is in radians: forward is (-sin h, cos h), which points at the scene.
        let heading = f32::from_bits(asked[3] as u32);
        let (fx, fy) = (-heading.sin(), heading.cos());
        let (dx, dy) = (SCENE.x - x, SCENE.y - y);
        let len = (dx * dx + dy * dy).sqrt();
        assert!(fx * dx / len + fy * dy / len > 0.999, "faces the scene");
    }

    /// Bring a unit to the scene: the vehicle and its crew come back ready,
    /// the vehicle is moved to `at` and the unit is ticked there.
    fn bring_to_scene(vh: &Table, id: u64, at: Vec3) {
        let vehicle = requests("stanierg2")
            .first()
            .copied()
            .or_else(|| requests("riot").first().copied())
            .or_else(|| requests("ambulance").first().copied())
            .or_else(|| requests("polmav").first().copied())
            .expect("a vehicle was asked for");
        answer(vehicle, 2, VEHICLE);
        tick(vh, 0.016);
        let peds = with(|f| {
            f.handed
                .iter()
                .filter(|(_, h)| {
                    [
                        POLICE,
                        SWAT,
                        EMT,
                        FIRE,
                        USCG,
                        PILOT,
                        CIVILIAN,
                        DOG,
                    ]
                    .iter()
                    .any(|m| natives::mm3_64(m) == *h)
                })
                .map(|(id, _)| *id)
                .collect::<Vec<_>>()
        });
        for (i, request) in peds.iter().enumerate() {
            answer(*request, 2, Handle { lo: 0x70 + i as u64, hi: 0 });
            tick(vh, 0.016);
        }
        with(|f| f.vehicle_at = at);
        tick(vh, 0.016);
        let _ = id;
    }

    #[test]
    fn an_ems_unit_with_the_kneel_switch_tends_the_injured_on_scene() {
        let _serial = serial();
        reset();
        let vh = table(true);
        let id = spawn(&vh, KIND_EMS, SCENE, FLAG_KNEEL).expect("spawned");
        with(|f| f.vehicle_at = FAR);
        bring_to_scene(&vh, id, SCENE);
        assert_eq!(state(id), Some(UNIT_ON_SCENE));
        // Both medics got out and knelt down.
        assert_eq!(calls_of(natives::TASK_LEAVE_VEHICLE).len(), 2);
        let kneel = calls_of(natives::TASK_START_SCENARIO_IN_PLACE_HASH);
        assert_eq!(kneel.len(), 2);
        for a in &kneel {
            assert_eq!(a[2], u64::from(SCENARIO_KNEEL));
        }
        assert!(calls_of(natives::TASK_COMBAT_PED).is_empty());
        // Without the switch nobody moves.
        reset();
        let vh = table(true);
        let id = spawn(&vh, KIND_EMS, SCENE, 0).expect("spawned");
        with(|f| f.vehicle_at = FAR);
        bring_to_scene(&vh, id, SCENE);
        assert_eq!(state(id), Some(UNIT_ON_SCENE));
        assert!(calls_of(natives::TASK_START_SCENARIO_IN_PLACE_HASH).is_empty());
    }

    #[test]
    fn a_swat_unit_with_the_assault_switch_engages_on_scene() {
        let _serial = serial();
        reset();
        let vh = table(true);
        let id = spawn(&vh, KIND_SWAT, SCENE, FLAG_ASSAULT).expect("spawned");
        with(|f| f.vehicle_at = FAR);
        bring_to_scene(&vh, id, SCENE);
        assert_eq!(state(id), Some(UNIT_ON_SCENE));
        let fight = calls_of(natives::TASK_COMBAT_PED);
        assert_eq!(fight.len(), 2, "both officers engage");
        // Each one targets the player ped, with the threat response VISE uses.
        for a in &fight {
            assert_eq!(&a[2..4], &[PLAYER.lo, PLAYER.hi]);
            assert_eq!(a[4], 0);
            assert_eq!(a[5], 16);
        }
        assert_eq!(calls_of(natives::TASK_LEAVE_VEHICLE).len(), 2);
    }

    #[test]
    fn the_air_unit_is_sent_to_the_scene_by_helicopter() {
        let _serial = serial();
        reset();
        let vh = table(true);
        let id = spawn(&vh, KIND_AIR, SCENE, 0).expect("spawned");
        with(|f| f.vehicle_at = FAR);
        bring_to_scene(&vh, id, SCENE);
        assert_eq!(last(natives::CREATE_VEHICLE_TRACKED)[0], natives::mm3_64("polmav"));
        let go = last(natives::TASK_HELI_GO_TO_COORD);
        assert_eq!(&go[..4], &[VEHICLE.lo, VEHICLE.hi, pack(SCENE.x, SCENE.y), u64::from(SCENE.z.to_bits())]);
        assert_eq!(f32::from_bits(go[4] as u32), DRIVE_SPEED_MPS);
        // The helicopter is not driven like a car.
        assert!(calls_of(natives::TASK_VEHICLE_DRIVE_TO_COORD_2).is_empty());
    }

    #[test]
    fn a_k9_unit_brings_the_dog_and_the_dog_does_not_fight() {
        let _serial = serial();
        reset();
        let vh = table(true);
        let id = spawn(&vh, KIND_K9, SCENE, FLAG_ASSAULT).expect("spawned");
        with(|f| f.vehicle_at = FAR);
        bring_to_scene(&vh, id, SCENE);
        assert_eq!(state(id), Some(UNIT_ON_SCENE));
        assert_eq!(requests(DOG).len(), 1);
        // The officer drives, the dog sits beside it (the last seating).
        let seats: Vec<i32> = calls_of(natives::SET_PED_INTO_VEHICLE)
            .iter()
            .map(|a| a[4] as u32 as i32)
            .collect();
        assert_eq!(&seats[seats.len() - 2..], &[-1, 0]);
        // Both get out; only the officer engages.
        assert_eq!(calls_of(natives::TASK_LEAVE_VEHICLE).len(), 2);
        assert_eq!(calls_of(natives::TASK_COMBAT_PED).len(), 1);
    }

    #[test]
    fn a_boat_is_put_on_the_water_beside_the_scene() {
        let _serial = serial();
        reset();
        let vh = table(true);
        let id = spawn(&vh, KIND_BOAT, SCENE, 0).expect("spawned");
        let asked = last(natives::CREATE_VEHICLE_TRACKED);
        assert_eq!(asked[0], natives::mm3_64("coastguard"));
        let x = f32::from_bits(asked[1] as u32);
        let y = f32::from_bits((asked[1] >> 32) as u32);
        let z = f32::from_bits(asked[2] as u32);
        assert_eq!((x, y, z), (SCENE.x, SCENE.y + 6.0, SCENE.z));
        // No road was looked up for it.
        assert!(calls_of(natives::GET_CLOSEST_VEHICLE_NODE_WITH_HEADING).is_empty());
        assert_eq!(state(id), Some(UNIT_ENROUTE));
    }
}
