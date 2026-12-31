//! Engagement: who the officers on a scene fight.
//!
//! A crew that has reached the scene leaves its vehicle; from then on a
//! shared sweep looks around the scene and around the officers (about once a
//! second) and marks anyone who is not police and is shooting, fighting the
//! player or fighting an officer as *hot*. Every officer takes the nearest
//! hot target and gets the game's combat task; the task is re-issued while
//! the target stays hot (a task that is not refreshed is dropped by the game
//! when the fight stalls), and the officer moves to a nearer target when one
//! turns up. A hot target that has not fought or shot for `THREAT_COOL_S` is
//! let go. The player himself is a target while the wanted level is up (the
//! `assault` switch).

use std::collections::HashMap;
use std::sync::{Mutex, MutexGuard, OnceLock};

use srk_abi::NativeArgs;

use crate::core::FLAG_ASSAULT;
use crate::natives;

use super::math::Handle;
use super::roles::{DOG, KIND_K9, KIND_PATROL, KIND_SWAT, ROLES};
use super::{coords, dead, in_combat, is_cop, near_peds, player_ped, shooting};
use super::{Stage, Table};

/// How far around the scene and the officers the sweep looks for threats (m).
pub(super) const THREAT_M: f32 = 70.0;
/// A hot target further than this from an officer is not worth chasing (m).
pub(super) const THREAT_FAR_M: f32 = 130.0;
/// A hot target that has not fought or shot for this long is let go (s).
pub(super) const THREAT_COOL_S: f32 = 20.0;
/// The sweep runs at most this often (s).
const SCAN_EVERY_S: f32 = 1.1;
/// The combat task is re-issued this often while the target is still hot (s).
pub(super) const ENGAGE_AGAIN_S: f32 = 4.0;
/// An officer takes the nearest target again this often (s).
pub(super) const RETARGET_S: f32 = 10.0;
/// Hot targets a scene keeps at once.
const MAX_TARGETS: usize = 10;
/// How far around the scene an officer searches when there is nobody to
/// fight (m).
const SEARCH_M: f32 = 30.0;
/// Seconds between two search waypoints (s).
const SEARCH_TASK_S: f32 = 10.0;
/// How far around the map waypoint a distraction call looks (m).
const AREA_M: f32 = 60.0;
/// A person further than this from the waypoint is out of the sweep (m).
const AREA_FAR_M: f32 = 100.0;
/// How many people around the waypoint are marked at once.
const MARK_CAP: usize = 6;
/// The game's police relationship group, and the script-owned group a
/// waypoint target is moved into so every officer hates it (and it hates
/// them) without touching single-ped relationships.
const COP_GROUP: u32 = 0xA49E_591C;
const HOSTILE_GROUP: u32 = 0x5A1E_0A11;
/// `TASK_COMBAT_PED`: flags 0, threat response 16 (advance and shoot rather
/// than take cover), duration -1 (until done), last argument 0.
pub(super) const COMBAT_FLAGS: i32 = 0;
pub(super) const COMBAT_THREAT: i32 = 16;
pub(super) const COMBAT_DURATION: i32 = -1;

/// A handle as a map key.
type Key = (u64, u64);

fn key(h: Handle) -> Key {
    (h.lo, h.hi)
}

#[derive(Default)]
struct Officer {
    target: Option<Handle>,
    tasked_at: f32,
    retarget_at: f32,
    /// When the officer gets the next search waypoint.
    search_at: f32,
    /// How many search waypoints were given.
    search_i: u32,
}

pub(super) struct Engage {
    now: f32,
    /// ped -> the last time it was seen fighting or shooting.
    hot: HashMap<Key, f32>,
    officers: HashMap<Key, Officer>,
    last_scan: f32,
    /// The entity-list kind that lists people (1 or 3); 0 = not known yet.
    ped_kind: i32,
    /// Where a target was last seen (the search follows these leads).
    leads: Vec<(super::Vec3, f32)>,
}

impl Engage {
    fn new() -> Self {
        Self {
            now: 0.0,
            hot: HashMap::new(),
            officers: HashMap::new(),
            last_scan: 0.0,
            ped_kind: 0,
            leads: Vec::new(),
        }
    }
}

static ENGAGE: OnceLock<Mutex<Engage>> = OnceLock::new();

fn state() -> MutexGuard<'static, Engage> {
    ENGAGE
        .get_or_init(|| Mutex::new(Engage::new()))
        .lock()
        .unwrap_or_else(|e| e.into_inner())
}

/// How many hot targets there are around the scene (the director's pressure).
pub(super) fn pressure() -> u32 {
    state().hot.len() as u32
}

/// Forget everything (the tests call this between cases).
pub(super) fn reset() {
    *state() = Engage::new();
    *hostile() = Hostile {
        ready: false,
        ok: false,
    };
}

/// Give an officer the combat task on a target.
pub(super) fn task_combat(host: &Table, o: Handle, t: Handle) {
    let _ = host.call(
        natives::STOP_PED_SPEAKING,
        NativeArgs::new().handle(o.lo, o.hi).bool(true),
    );
    let _ = host.call(
        natives::TASK_COMBAT_PED,
        NativeArgs::new()
            .handle(o.lo, o.hi)
            .handle(t.lo, t.hi)
            .u32(COMBAT_FLAGS as u32)
            .i32(COMBAT_THREAT)
            .i32(COMBAT_DURATION)
            .i32(0),
    );
}

/// One script tick: sweep for threats, then keep every officer on a target.
pub(super) fn tick(host: &Table, g: &mut super::Game, dt: f32) {
    let mut e = state();
    e.now += dt;
    let now = e.now;

    // The officers of every unit that is on scene and was sent to fight.
    let mut officers: Vec<(Handle, bool)> = Vec::new();
    let mut spots: Vec<(Handle, super::Vec3)> = Vec::new();
    let mut ours: Vec<Key> = Vec::new();
    for unit in g.units.values() {
        if !matches!(unit.stage, Stage::Stage | Stage::Out) || unit.flags & FLAG_ASSAULT == 0 {
            continue;
        }
        if !matches!(unit.kind, KIND_PATROL | KIND_SWAT | KIND_K9) {
            continue;
        }
        let crew = &ROLES[unit.kind as usize].crew;
        for (i, ped) in unit.crew.iter().enumerate() {
            let Some(ped) = *ped else {
                continue;
            };
            ours.push(key(ped));
            // The dog comes along; it does not get the combat task.
            if crew.get(i).is_some_and(|c| c.model == DOG) {
                continue;
            }
            officers.push((ped, super::gear::heavy(unit.kind)));
            spots.push((ped, unit.target));
        }
    }

    e.hot
        .retain(|k, at| now - *at <= THREAT_COOL_S && !dead(host, Handle { lo: k.0, hi: k.1 }));
    if officers.is_empty() {
        e.officers.clear();
        return;
    }
    // The map waypoint calls: everyone around the marker is a target.
    let mut areas: Vec<super::Vec3> = Vec::new();
    for unit in g.units.values() {
        if !matches!(unit.stage, Stage::Stage | Stage::Out) || unit.flags & FLAG_ASSAULT == 0 || !unit.waypoint {
            continue;
        }
        if !matches!(unit.kind, KIND_PATROL | KIND_SWAT | KIND_K9) {
            continue;
        }
        if !areas.contains(&unit.target) {
            areas.push(unit.target);
        }
    }
    let Some(you) = player_ped(host) else {
        return;
    };
    ours.push(key(you));
    if now - e.last_scan >= SCAN_EVERY_S {
        e.last_scan = now;
        scan(host, &mut e, you, &officers, &ours, &areas);
    }
    e.officers
        .retain(|k, _| officers.iter().any(|o| key(o.0) == *k));

    // What there is to fight: the hot peds, plus the player while he is
    // wanted (the assault call is about him).
    let mut targets: Vec<Handle> = e
        .hot
        .keys()
        .map(|k| Handle { lo: k.0, hi: k.1 })
        .collect();
    let wanted = super::player(host).map(|(_, w)| w).unwrap_or(0);
    if wanted > 0 && !targets.contains(&you) {
        targets.push(you);
    }

    let mut leads: Vec<(super::Vec3, f32)> = Vec::new();
    for (o, heavy) in officers {
        let spot = spots.iter().find(|(p, _)| *p == o).map(|(_, at)| *at);
        let Some(op) = coords(host, o) else {
            continue;
        };
        // The nearest target within reach.
        let mut best: Option<(Handle, f32)> = None;
        for t in &targets {
            let Some(tp) = coords(host, *t) else {
                continue;
            };
            let d = op.distance(tp);
            if d <= THREAT_FAR_M && best.map_or(true, |(_, bd)| d < bd) {
                best = Some((*t, d));
            }
        }
        let rec = e.officers.entry(key(o)).or_default();
        // Keep the current target while it is still hot; otherwise take the
        // nearest one.
        let pick = best
            .map(|(t, _)| t)
            .or_else(|| rec.target.filter(|t| targets.contains(t)));
        match pick {
            Some(t) => {
                let changed = rec.target != Some(t);
                if changed || now >= rec.retarget_at || now - rec.tasked_at >= ENGAGE_AGAIN_S {
                    // Remember where the target was last seen.
                    if let Some(at) = coords(host, t) {
                        leads.push((at, now));
                    }
                    task_combat(host, o, t);
                    super::gear::ensure(host, o, heavy);
                    rec.target = Some(t);
                    rec.tasked_at = now;
                    rec.retarget_at = now + RETARGET_S;
                }
            }
            None => {
                rec.target = None;
                // Nobody to fight: search around the scene.
                if let Some(at) = spot {
                    // Only an officer who is actually at the scene searches
                    // (one still on the way in has its drive task).
                    if op.distance(at) <= 60.0 && now >= rec.search_at {
                        let ang = (rec.search_i as f32) * 2.399_963;
                        rec.search_i = rec.search_i.wrapping_add(1);
                        rec.search_at = now + SEARCH_TASK_S;
                        // Inside a building the officers search from inside
                        // (the game's navigation opens the doors); outside
                        // they walk a ring around the scene.
                        let lead = e
                            .leads
                            .iter()
                            .rev()
                            .find(|(_, at)| now - *at < 120.0)
                            .map(|(p, _)| *p);
                        let point = if super::doors::inside(host, at) {
                            at
                        } else if let Some(p) = lead {
                            p
                        } else {
                            super::Vec3 {
                                x: at.x + ang.cos() * SEARCH_M,
                                y: at.y + ang.sin() * SEARCH_M,
                                z: at.z,
                            }
                        };
                        walk_to(host, o, point);
                    }
                }
            }
        }
    }
    for l in leads {
        e.leads.push(l);
        if e.leads.len() > 12 {
            e.leads.remove(0);
        }
    }
}

/// The shared sweep: mark hot anyone around the scene or the officers who is
/// fighting or shooting.
fn scan(
    host: &Table,
    e: &mut Engage,
    you: Handle,
    officers: &[(Handle, bool)],
    ours: &[Key],
    areas: &[super::Vec3],
) {
    let now = e.now;
    let mut centers: Vec<super::Vec3> = Vec::new();
    if let Some((p, _)) = super::player(host) {
        centers.push(super::Vec3 {
            x: p[0],
            y: p[1],
            z: p[2],
        });
    }
    for o in officers {
        if centers.len() >= 6 {
            break;
        }
        if let Some(c) = coords(host, o.0) {
            if centers.iter().all(|x| x.distance(c) >= 35.0) {
                centers.push(c);
            }
        }
    }
    if e.ped_kind == 0 {
        e.ped_kind = ped_kind(host, you);
    }
    let kind = e.ped_kind;
    let mut fresh: Vec<Handle> = Vec::new();
    for c in &centers {
        for p in near_peds(host, *c, THREAT_M, kind) {
            if ours.contains(&key(p)) || fresh.contains(&p) || dead(host, p) || is_cop(host, p) {
                continue;
            }
            let mut hot = in_combat(host, p, you) || shooting(host, p);
            // A waypoint call: a gang member or security guard is a target
            // even when he is just standing there.
            if !hot && !areas.is_empty() && is_faction(host, p) {
                hot = true;
            }
            if !hot {
                for o in officers {
                    if in_combat(host, p, o.0) {
                        hot = true;
                        break;
                    }
                }
            }
            if hot {
                fresh.push(p);
            }
        }
    }
    for p in fresh {
        e.hot.insert(key(p), now);
    }
    // A waypoint call attacks the area itself: anyone around the marker who
    // is not police is a target (the nearest `MARK_CAP` at a time).
    for area in areas {
        let mut near: Vec<(Handle, f32)> = Vec::new();
        for p in near_peds(host, *area, AREA_M, kind) {
            if ours.contains(&key(p)) || dead(host, p) || is_cop(host, p) {
                continue;
            }
            let Some(at) = coords(host, p) else {
                continue;
            };
            let d = at.distance(*area);
            if d <= AREA_FAR_M {
                near.push((p, d));
            }
        }
        near.sort_by(|a, b| a.1.total_cmp(&b.1));
        for (p, _) in near.into_iter().take(MARK_CAP) {
            e.hot.insert(key(p), now);
            mark_hostile(host, p);
        }
        // Inside the buildings around the waypoint as well.
        for sp in super::doors::nearby_interiors(host, *area).into_iter().take(3) {
            for p in near_peds(host, sp, 15.0, kind) {
                if ours.contains(&key(p)) || dead(host, p) || is_cop(host, p) {
                    continue;
                }
                e.hot.insert(key(p), now);
                mark_hostile(host, p);
            }
        }
    }
    // Only the nearest few to the player are kept at once.
    if e.hot.len() > MAX_TARGETS {
        let Some((pp, _)) = super::player(host) else {
            return;
        };
        let at = super::Vec3 {
            x: pp[0],
            y: pp[1],
            z: pp[2],
        };
        let mut ranked: Vec<(Key, f32)> = e
            .hot
            .keys()
            .map(|k| {
                let d = coords(host, Handle { lo: k.0, hi: k.1 })
                    .map(|c| c.distance(at))
                    .unwrap_or(f32::MAX);
                (*k, d)
            })
            .collect();
        ranked.sort_by(|a, b| a.1.total_cmp(&b.1));
        for (k, _) in ranked.into_iter().skip(MAX_TARGETS) {
            e.hot.remove(&k);
        }
    }
}

/// Which entity-list kind lists people: the one whose list by the player has
/// the player in it.
fn ped_kind(host: &Table, you: Handle) -> i32 {
    if let Some(at) = coords(host, you) {
        for kind in [1, 3] {
            if near_peds(host, at, 5.0, kind).contains(&you) {
                return kind;
            }
        }
    }
    1
}

/// Move a waypoint target into the script-owned hostile group, which hates
/// the game's police group both ways (relationship groups are the only
/// relationship that propagates in this build). The group is registered
/// once; the target is moved once per group check.
fn mark_hostile(host: &Table, target: Handle) {
    let mut h = hostile();
    if !h.ready {
        h.ready = true;
        // ADD_RELATIONSHIP_GROUP(u32 group, u32* out) -> bool: the out hash
        // needs a buffer passed by address (a null out pointer faults).
        let mut out = super::Aligned16([0; 16]);
        h.ok = host
            .call(
                natives::ADD_RELATIONSHIP_GROUP,
                NativeArgs::new()
                    .u32(HOSTILE_GROUP)
                    .ptr(out.0.as_mut_ptr()),
            )
            .map(|r| r.bool())
            .unwrap_or(false);
        if h.ok {
            for (a, b) in [(HOSTILE_GROUP, COP_GROUP), (COP_GROUP, HOSTILE_GROUP)] {
                let _ = host.call(
                    natives::SET_RELATIONSHIP_BETWEEN_GROUPS,
                    NativeArgs::new().i32(5).u32(a).u32(b),
                );
            }
            // The player's own group ignores the hostile group: the fight
            // stays cop-vs-target.
            if let Some(group) = group_of(host, target) {
                if group != 0 && group != HOSTILE_GROUP && group != COP_GROUP {
                    for (a, b) in [(HOSTILE_GROUP, group), (group, HOSTILE_GROUP)] {
                        let _ = host.call(
                            natives::SET_RELATIONSHIP_BETWEEN_GROUPS,
                            NativeArgs::new().i32(3).u32(a).u32(b),
                        );
                    }
                }
            }
        }
        host.log(
            super::LOG_INFO,
            &format!("911: hostile relationship group ready (added={})", h.ok),
        );
    }
    if !h.ok {
        return;
    }
    match group_of(host, target) {
        Some(group) if group != 0 && group != HOSTILE_GROUP && group != COP_GROUP => {
            let _ = host.call(
                natives::SET_PED_RELATIONSHIP_GROUP_HASH,
                NativeArgs::new()
                    .handle(target.lo, target.hi)
                    .u32(HOSTILE_GROUP),
            );
        }
        _ => {}
    }
}

fn group_of(host: &Table, ped: Handle) -> Option<u32> {
    host.call(
        natives::GET_PED_RELATIONSHIP_GROUP_HASH,
        NativeArgs::new().handle(ped.lo, ped.hi),
    )
    .map(|r| r.u32())
}

struct Hostile {
    ready: bool,
    ok: bool,
}

static HOSTILE: OnceLock<Mutex<Hostile>> = OnceLock::new();

fn hostile() -> MutexGuard<'static, Hostile> {
    HOSTILE
        .get_or_init(|| {
            Mutex::new(Hostile {
                ready: false,
                ok: false,
            })
        })
        .lock()
        .unwrap_or_else(|e| e.into_inner())
}

/// The game's gang and security relationship groups (32-bit joaat of the
/// group name).
static FACTIONS: OnceLock<Vec<u32>> = OnceLock::new();

fn factions() -> &'static [u32] {
    FACTIONS.get_or_init(|| {
        const NAMES: [&str; 43] = [
            "AMBIENT_GANG_BALLAS",
            "AMBIENT_GANG_FAMILY",
            "AMBIENT_GANG_MARABUNTE",
            "AMBIENT_GANG_SALVA",
            "AMBIENT_GANG_LOST",
            "AMBIENT_GANG_MEXICAN",
            "AMBIENT_GANG_WEICHENG",
            "AMBIENT_GANG_HILLBILLY",
            "SECURITY_GUARD",
            "SECUROBOB",
            "GANG_1",
            "GANG_2",
            "GANG_9",
            "GANG_10",
            "GANG_11",
            "GANG_12",
            "GANG_13",
            "GANG_14",
            "GANG_15",
            "GANG_16",
            "GANG_17",
            "GANG_18",
            "GANG_19",
            "GANG_20",
            "GANG_21",
            "GANG_22",
            "GANG_23",
            "GANG_24",
            "GANG_25",
            "GANG_26",
            "GANG_27",
            "GANG_28",
            "GANG_29",
            "GANG_30",
            "GANG_31",
            "GANG_32",
            "GANG_33",
            "GANG_34",
            "GANG_35",
            "GANG_36",
            "GANG_37",
            "GANG_38",
            "GANG_39",
        ];
        NAMES.iter().map(|n| natives::joaat(n)).collect()
    })
}

fn is_faction(host: &Table, ped: Handle) -> bool {
    match group_of(host, ped) {
        Some(g) if g != 0 => factions().contains(&g),
        _ => false,
    }
}

/// Send an officer to a point on foot.
fn walk_to(host: &Table, ped: Handle, to: super::Vec3) {
    let _ = host.call(
        natives::TASK_GO_TO_COORD_ANY_MEANS,
        NativeArgs::new()
            .handle(ped.lo, ped.hi)
            .vec3(to.x, to.y, to.z)
            .f32(1.5)
            .handle(0, 0)
            .bool(false)
            .u32(0)
            .f32(-1.0),
    );
}
