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
    NativeArgs, NativeResult, SRK_NATIVE_MAX_RETURNS, SRK_NATIVE_OK, SrkGameApiV1, SrkHostApiV1,
};

use crate::core::{FLAG_ASSAULT, FLAG_CANNON, FLAG_COAST_GUARD, FLAG_KNEEL};
use crate::natives;

mod doors;
mod drive;
mod life;

mod engage;
mod gear;
mod math;
mod roles;
mod spawn;
mod water;

pub use life::*;
use drive::*;
use spawn::*;

pub use math::{Handle, Vec3};
use math::ResultHandle;
use roles::*;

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
    pub fn log(&self, _level: u8, msg: &str) {
        if let Some(log) = self.host.log {
            log(self.host.ctx, msg.as_ptr(), msg.len());
        }
    }
}

/// The host table's log levels as this file passes them (the table's `log`
/// has no level; the number only picks the wording).
const LOG_INFO: u8 = 0;
pub const LOG_WARN: u8 = 1;

/// How far from the scene a unit is spawned (metres), before the closest
/// road node is looked up.
const SPAWN_DIST_M: f32 = 110.0;
/// Where a unit comes from: city block, town, countryside (m).
const SPAWN_RINGS: [f32; 3] = [80.0, 110.0, 140.0];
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
/// `kneel_inspect` (vise-menu's scenario catalog): a medic kneeling down.
const SCENARIO_KNEEL: u32 = 0x1A93_38C9;
/// Seconds a unit may drive before it counts as on scene anyway (a car
/// stuck in traffic, a helicopter that never got its task).
const DRIVE_TIMEOUT_S: f32 = 90.0;
/// Seconds a vehicle may make less than `STUCK_M` of progress before the
/// drive task is sent again (s).
const STUCK_S: f32 = 6.0;
/// Progress under this counts as stuck (m).
const STUCK_M: f32 = 3.0;
/// A blocked crew gets out and walks the rest when the scene is this close (m).
const WALK_M: f32 = 280.0;
/// How often the drive task is sent again before the crew walks.
const DRIVE_TRIES: u8 = 3;
/// Walking speed (m/s).
const WALK_SPEED: f32 = 2.0;
/// A unit whose scene has moved this far away from it leaves (m).
const AWAY_M: f32 = 140.0;
/// How high the helicopter hovers over the scene (m).
const HOVER_M: f32 = 25.0;
/// Seconds a unit stays on a quiet scene before it leaves (s).
const STAY_S: f32 = 75.0;
/// Seconds a leaving unit stays in the table before it is gone (s).
const LEAVE_S: f32 = 1.0;
/// How far around the tow truck a vehicle to tow is looked for (m).
const TOW_FIND_M: f32 = 40.0;
/// Seconds the tow truck takes to hook a vehicle up (s).
const HOOK_S: f32 = 5.0;

/// Where a unit is in its life.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Stage {
    /// The vehicle was asked for.
    Load,
    /// The vehicle exists; the crew is asked for.
    Car,
    /// The driver has the drive task.
    Drive,
    /// The vehicle reached the scene.
    Stage,
    /// The crew is out of the vehicle, working the scene.
    Out,
    /// The unit is leaving the scene.
    Leave,
    /// The unit is gone (failed or left).
    Gone,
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
    /// Where the vehicle was when progress was last checked.
    last_at: Option<Vec3>,
    /// Seconds since the vehicle last made `STUCK_M` of progress.
    moved_at: f32,
    /// How often the drive task was sent again because the unit was stuck.
    drive_tries: u8,
    /// Seconds spent in the current stage.
    phase_t: f32,
    /// True once an officer of the unit going down was reported.
    down_reported: bool,
    /// The vehicle a tow unit is hooking up, and for how long (s).
    tow_target: Option<Handle>,
    tow_t: f32,
    /// True when the unit was sent to the map waypoint (a distraction call:
    /// everyone around the marker is a target).
    waypoint: bool,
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

/// Set when an officer goes down on a scene (Core asks for it and sends EMS).
static DOWNED: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);

/// True once after an officer went down (Core takes the flag).
pub fn take_officer_down() -> bool {
    DOWNED.swap(false, std::sync::atomic::Ordering::SeqCst)
}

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

































#[cfg(test)]
mod tests {
    use super::*;
    use srk_abi::SRK_NATIVE_UNAVAILABLE;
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
        /// Peds the near-point list answers with, and the list kind that does.
        near: Vec<Handle>,
        near_kind: i32,
        /// The peds the list answered with last.
        listed: Vec<Handle>,
        /// Peds that are shooting / fighting.
        shooting: Vec<Handle>,
        fighting: Vec<Handle>,
        /// What weapon each ped was handed (ped handle lo -> weapon).
        owned: HashMap<u64, u32>,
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
            near: Vec::new(),
            near_kind: 1,
            listed: Vec::new(),
            shooting: Vec::new(),
            fighting: Vec::new(),
            owned: HashMap::new(),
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
        super::engage::reset();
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
                natives::CREATE_ITEMSET => ret(returns, &[7]),
                natives::GET_ENTITIES_NEAR_POINT => {
                    // v3 is two slots: x/y, then z; radius, set, kind.
                    if args[4] as i32 == f.near_kind {
                        f.listed = f.near.clone();
                        ret(returns, &[1]);
                    } else {
                        f.listed.clear();
                        ret(returns, &[0]);
                    }
                }
                natives::GET_ITEMSET_SIZE => ret(returns, &[f.listed.len() as u64]),
                natives::GET_INDEXED_ITEM_IN_ITEMSET => ret(returns, &[args[0]]),
                natives::GET_PED_FROM_INDEXED_ITEM => {
                    let h = f
                        .listed
                        .get(args[0] as usize)
                        .copied()
                        .unwrap_or_default();
                    ret(returns, &[h.lo, h.hi]);
                }
                natives::DESTROY_ITEMSET => ret(returns, &[1]),
                natives::IS_PED_SHOOTING => {
                    let h = Handle { lo: args[0], hi: args[1] };
                    ret(returns, &[u64::from(f.shooting.contains(&h))]);
                }
                natives::IS_PED_IN_COMBAT => {
                    let h = Handle { lo: args[0], hi: args[1] };
                    ret(returns, &[u64::from(f.fighting.contains(&h))]);
                }
                natives::GET_PED_RELATIONSHIP_GROUP_HASH => ret(returns, &[0x1111]),
                natives::IS_PED_A_COP | natives::IS_ENTITY_DEAD | natives::IS_PED_DEAD_OR_DYING => {
                    ret(returns, &[0])
                }
                natives::GIVE_ITEM_TO_PED => {
                    f.owned.insert(args[0], args[2] as u32);
                    ret(returns, &[1]);
                }
                natives::HAS_PED_GOT_WEAPON => {
                    let w = args[2] as u32;
                    let has = f.owned.get(&args[0]).copied() == Some(w);
                    ret(returns, &[u64::from(has)]);
                }
                natives::GET_BEST_PED_WEAPON => ret(returns, &[0]),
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
                | natives::STOP_PED_SPEAKING
                | natives::CLEAR_PED_TASKS
                | natives::SET_CURRENT_PED_WEAPON
                | natives::SET_ENTITY_AS_NO_LONGER_NEEDED
                | natives::BLOCK_PED_CLEANUP_FOR_TIME
                | natives::ADD_RELATIONSHIP_GROUP
                | natives::SET_RELATIONSHIP_BETWEEN_GROUPS
                | natives::SET_PED_RELATIONSHIP_GROUP_HASH
                | natives::TASK_VEHICLE_SHOOT_AT_COORD
                | natives::TASK_GO_TO_COORD_ANY_MEANS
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
        // The road node was looked up on the first ring, 80 m from the scene.
        let node = last(natives::GET_CLOSEST_VEHICLE_NODE_WITH_HEADING);
        let nx = f32::from_bits(node[0] as u32);
        let ny = f32::from_bits((node[0] >> 32) as u32);
        let (dx, dy) = (nx - SCENE.x, ny - SCENE.y);
        assert!((dx * dx + dy * dy).sqrt() - 80.0 < 0.01);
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

        // The scene is over: the unit is handed back to the game, not deleted.
        despawn(&vh, id);
        assert_eq!(state(id), None);
        assert!(calls_of(natives::DELETE_ENTITY_DEFERRED).is_empty());
        let released: Vec<u64> = calls_of(natives::SET_ENTITY_AS_NO_LONGER_NEEDED)
            .iter()
            .map(|a| a[0])
            .collect();
        assert!(released.contains(&VEHICLE.lo), "{released:x?}");
        assert!(released.contains(&PED.lo), "{released:x?}");
        // The ped's cleanup block is lifted (0 ms).
        assert!(calls_of(natives::BLOCK_PED_CLEANUP_FOR_TIME)
            .iter()
            .any(|a| a[0] == PED.lo && a[2] == 0));
        // The last mission-entity call for the vehicle clears the flag.
        let mission: Vec<Vec<u64>> = calls_of(natives::SET_ENTITY_AS_MISSION_ENTITY)
            .into_iter()
            .filter(|a| a[0] == VEHICLE.lo)
            .collect();
        assert_eq!(mission.last().map(|a| (a[2], a[3])), Some((0, 0)));
    }

    #[test]
    fn a_unit_still_on_the_way_is_deleted_not_released() {
        let _serial = serial();
        reset();
        let vh = table(true);
        let id = spawn(&vh, KIND_PATROL, SCENE, 0).expect("spawned");
        with(|f| f.vehicle_at = FAR);
        answer(requests("stanierg2")[0], 2, VEHICLE);
        tick(&vh, 0.016);
        answer(requests(POLICE)[0], 2, PED);
        tick(&vh, 0.016);
        assert_eq!(state(id), Some(UNIT_ENROUTE));
        despawn(&vh, id);
        let deleted: Vec<u64> = calls_of(natives::DELETE_ENTITY_DEFERRED)
            .iter()
            .map(|a| a[0])
            .collect();
        assert!(deleted.contains(&VEHICLE.lo), "{deleted:x?}");
        assert!(deleted.contains(&PED.lo), "{deleted:x?}");
        assert!(calls_of(natives::SET_ENTITY_AS_NO_LONGER_NEEDED).is_empty());
    }

    #[test]
    fn a_waypoint_assault_attacks_the_area() {
        let _serial = serial();
        reset();
        let vh = table(true);
        let id = spawn_at(&vh, KIND_PATROL, SCENE, FLAG_ASSAULT, true).expect("spawned");
        with(|f| f.vehicle_at = FAR);
        bring_to_scene(&vh, id, SCENE);
        assert_eq!(state(id), Some(UNIT_ON_SCENE));
        // A bystander at the waypoint who is not doing anything is a target.
        let bystander = Handle { lo: 0x92, hi: 0 };
        with(|f| f.near = vec![bystander]);
        tick(&vh, 1.2);
        let fight = calls_of(natives::TASK_COMBAT_PED);
        assert_eq!(&fight.last().unwrap()[2..4], &[bystander.lo, bystander.hi]);
        // The bystander is moved into the script-owned hostile group, which
        // hates the game's police group both ways.
        let moved = last(natives::SET_PED_RELATIONSHIP_GROUP_HASH);
        assert_eq!(&moved[..3], &[bystander.lo, bystander.hi, 0x5A1E_0A11]);
        let rel = calls_of(natives::SET_RELATIONSHIP_BETWEEN_GROUPS);
        assert!(rel.iter().any(|a| a[0] == 5 && a[1] == 0x5A1E_0A11 && a[2] == 0xA49E_591C), "{rel:?}");
        // The same call to the player's position leaves a bystander alone.
        reset();
        let vh = table(true);
        let id = spawn_at(&vh, KIND_PATROL, SCENE, FLAG_ASSAULT, false).expect("spawned");
        with(|f| f.vehicle_at = FAR);
        bring_to_scene(&vh, id, SCENE);
        with(|f| f.near = vec![bystander]);
        tick(&vh, 1.2);
        let fight = calls_of(natives::TASK_COMBAT_PED);
        assert_eq!(&fight.last().unwrap()[2..4], &[PLAYER.lo, PLAYER.hi]);
    }

    #[test]
    fn an_officer_with_nobody_to_fight_searches_the_scene() {
        let _serial = serial();
        reset();
        let vh = table(true);
        let id = spawn(&vh, KIND_PATROL, SCENE, FLAG_ASSAULT).expect("spawned");
        with(|f| f.vehicle_at = FAR);
        bring_to_scene(&vh, id, SCENE);
        // The player is not wanted any more and nobody is shooting.
        with(|f| f.wanted = 0);
        tick(&vh, 1.2);
        let go = last(natives::TASK_GO_TO_COORD_ANY_MEANS);
        let x = f32::from_bits(go[2] as u32);
        let y = f32::from_bits((go[2] >> 32) as u32);
        let d = ((x - SCENE.x).powi(2) + (y - SCENE.y).powi(2)).sqrt();
        // The officer searches at the last place a target was seen (the
        // player), or on a 30 m ring when there is no lead.
        assert!(d <= 30.1, "the search point stays within 30 m: {d}");
    }

    #[test]
    fn a_blocked_unit_has_the_task_sent_again_and_then_walks() {
        let _serial = serial();
        reset();
        let vh = table(true);
        let id = spawn(&vh, KIND_PATROL, SCENE, FLAG_ASSAULT).expect("spawned");
        with(|f| f.vehicle_at = FAR);
        answer(requests("stanierg2")[0], 2, VEHICLE);
        tick(&vh, 0.016);
        answer(requests(POLICE)[0], 2, PED);
        tick(&vh, 0.016);
        assert_eq!(state(id), Some(UNIT_ENROUTE));
        assert_eq!(calls_of(natives::TASK_VEHICLE_DRIVE_TO_COORD_2).len(), 1);
        // The car does not move: after six seconds the task is sent again.
        for _ in 0..6 {
            tick(&vh, 1.0);
        }
        assert_eq!(calls_of(natives::TASK_VEHICLE_DRIVE_TO_COORD_2).len(), 2);
        assert_eq!(state(id), Some(UNIT_ENROUTE));
        // Still blocked after the retries: the officer gets out and walks.
        for _ in 0..30 {
            tick(&vh, 1.0);
        }
        assert_eq!(state(id), Some(UNIT_ON_SCENE));
        assert_eq!(calls_of(natives::TASK_LEAVE_VEHICLE).len(), 1);
        let go = last(natives::TASK_GO_TO_COORD_ANY_MEANS);
        assert_eq!(
            &go[..4],
            &[PED.lo, PED.hi, pack(SCENE.x, SCENE.y), u64::from(SCENE.z.to_bits())]
        );
    }

    #[test]
    fn officers_go_in_with_a_weapon_in_hand() {
        let _serial = serial();
        reset();
        let vh = table(true);
        let id = spawn(&vh, KIND_SWAT, SCENE, FLAG_ASSAULT).expect("spawned");
        with(|f| f.vehicle_at = FAR);
        bring_to_scene(&vh, id, SCENE);
        assert_eq!(state(id), Some(UNIT_ON_SCENE));
        // Both officers were handed a weapon and it was selected.
        let selected = calls_of(natives::SET_CURRENT_PED_WEAPON);
        assert_eq!(selected.len(), 2, "{selected:?}");
        for a in &selected {
            let w = a[2] as u32;
            assert!(
                gear::RIFLES.contains(&w) || gear::SMGS.contains(&w) || gear::MARKSMAN.contains(&w),
                "0x{w:X}"
            );
        }
        // A patrol draws from the patrol pools.
        reset();
        let vh = table(true);
        let id = spawn(&vh, KIND_PATROL, SCENE, FLAG_ASSAULT).expect("spawned");
        with(|f| f.vehicle_at = FAR);
        bring_to_scene(&vh, id, SCENE);
        let selected = calls_of(natives::SET_CURRENT_PED_WEAPON);
        assert_eq!(selected.len(), 1, "{selected:?}");
        let w = selected[0][2] as u32;
        assert!(gear::PISTOLS.contains(&w) || gear::PATROL_HEAVY.contains(&w), "0x{w:X}");
        // Without the assault switch nobody is armed on arrival.
        reset();
        let vh = table(true);
        let id = spawn(&vh, KIND_PATROL, SCENE, 0).expect("spawned");
        with(|f| f.vehicle_at = FAR);
        bring_to_scene(&vh, id, SCENE);
        assert!(calls_of(natives::SET_CURRENT_PED_WEAPON).is_empty());
    }

    #[test]
    fn a_shooter_near_the_scene_is_engaged_and_then_let_go() {
        let _serial = serial();
        reset();
        let vh = table(true);
        let id = spawn(&vh, KIND_PATROL, SCENE, FLAG_ASSAULT).expect("spawned");
        with(|f| f.vehicle_at = FAR);
        bring_to_scene(&vh, id, SCENE);
        assert_eq!(state(id), Some(UNIT_ON_SCENE));
        // Before the sweep the officer is on the wanted player.
        let first = calls_of(natives::TASK_COMBAT_PED);
        assert!(!first.is_empty());
        assert_eq!(&first[0][2..4], &[PLAYER.lo, PLAYER.hi]);
        // A man at the scene starts shooting: he is the nearer target.
        let gunman = Handle { lo: 0x91, hi: 0 };
        with(|f| {
            f.shooting.push(gunman);
            f.near = vec![gunman];
        });
        tick(&vh, 1.2);
        let fight = calls_of(natives::TASK_COMBAT_PED);
        let last = fight.last().expect("a combat task");
        assert_eq!(&last[2..4], &[gunman.lo, gunman.hi], "the shooter is engaged");
        // He stops shooting: the officer stays on him for the cool-down.
        with(|f| f.shooting.clear());
        for _ in 0..10 {
            tick(&vh, 1.0);
        }
        let fight = calls_of(natives::TASK_COMBAT_PED);
        assert_eq!(&fight.last().unwrap()[2..4], &[gunman.lo, gunman.hi]);
        // ... and is let go after it, back on the wanted player.
        for _ in 0..20 {
            tick(&vh, 1.0);
        }
        let fight = calls_of(natives::TASK_COMBAT_PED);
        assert_eq!(&fight.last().unwrap()[2..4], &[PLAYER.lo, PLAYER.hi]);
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
        // First the go-to, then the hover over the scene.
        let go = calls_of(natives::TASK_HELI_GO_TO_COORD)[0].clone();
        assert_eq!(&go[..4], &[VEHICLE.lo, VEHICLE.hi, pack(SCENE.x, SCENE.y), u64::from(SCENE.z.to_bits())]);
        assert_eq!(f32::from_bits(go[4] as u32), DRIVE_SPEED_MPS);
        let hover = last(natives::TASK_HELI_GO_TO_COORD);
        assert_eq!(f32::from_bits(hover[3] as u32), SCENE.z + 25.0);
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
