//! Officer gear: the weapon a crew member carries and drawing it.
//!
//! A scripted ped spawns with whatever its outfit carries, and these outfits
//! carry nothing usable, so an officer with only the combat task stands in the
//! open with his fists. What a crew is handed is remembered per ped: a weapon
//! handed over by the game's give task can leave `GET_BEST_PED_WEAPON` at 0
//! even though the ped owns it, so the remembered weapon is selected directly;
//! the game is only asked for the "best" weapon when nothing is remembered.
//! A weapon knocked loose in a brawl leaves the record behind, so ownership is
//! checked (`HAS_PED_GOT_WEAPON`) before selecting and a miss falls through to
//! a fresh give.

use std::collections::HashMap;
use std::sync::{Mutex, MutexGuard, OnceLock};

use srk_abi::NativeArgs;

use crate::natives;

use super::math::Handle;
use super::roles::KIND_SWAT;
use super::Table;

/// The game's unarmed / no-weapon hash.
pub(super) const UNARMED: u32 = 0xA271_9263;

/// Pistols, revolvers.
pub(super) const PISTOLS: [u32; 14] = [
    0x6370_1876, 0x29EB_8AE0, 0xB46F_4EFE, 0x362C_337E, 0x5875_B5DC, 0x58A6_DAA2, 0x9FCA_D864,
    0xA0F6_D6A7, 0x7F02_43FE, 0x6390_0E61, 0xB094_2FB7, 0x796A_1F2A, 0xA96D_4140, 0x40C2_BFB8,
];
/// Rifles.
pub(super) const RIFLES: [u32; 12] = [
    0xD20C_3144, 0x298D_4E30, 0x1CDD_313E, 0x01B4_2DD9, 0x5DD5_E66D, 0xB371_B958, 0xE685_E32F,
    0xACBF_3E81, 0xCF33_9C0D, 0x7708_0F3E, 0x5694_B416, 0xA13B_CF8E,
];
/// SMGs and shotguns a patrol can roll.
pub(super) const PATROL_HEAVY: [u32; 8] = [
    0x78F7_8BAD, 0x5EA6_E528, 0x3B20_9582, 0x42A2_194A, 0x2E40_179C, 0x73C0_E6BD, 0xF238_661C,
    0xA4C5_1AAE,
];
/// SMGs.
pub(super) const SMGS: [u32; 8] = [
    0x78F7_8BAD, 0x5EA6_E528, 0x3B20_9582, 0x42A2_194A, 0x9B87_7501, 0xEDDA_1BF8, 0x241C_85A2,
    0x817F_229B,
];
/// Marksman rifles.
pub(super) const MARKSMAN: [u32; 5] = [
    0xF6F0_83A9, 0x2F82_4957, 0x13A8_DC79, 0x3DB0_3763, 0xC4E9_D4ED,
];
/// Belt-fed machine guns (the game's heavy pool; the weapon-info group filter
/// the old version ran at startup is not ported yet).
pub(super) const LMGS: [u32; 8] = [
    0xD188_2243, 0xF2FB_85F4, 0x9C77_67FE, 0x7115_D13A, 0x1FEF_3CBD, 0x9A60_5B86, 0xCECD_88AB,
    0x5DDF_8E20,
];

/// How long after a give the same ped is not handed another weapon (s).
const GIVE_AGAIN_S: f32 = 10.0;
/// How long a selected weapon is trusted before it is selected again (s).
const DRAW_AGAIN_S: f32 = 4.0;

type Key = (u64, u64);

struct Armed {
    /// The weapon the ped was given or was seen to carry; 0 = none yet.
    weapon: u32,
    given_at: f32,
    drew_at: f32,
    /// True once the officer was given armour.
    armoured: bool,
}

struct Gear {
    now: f32,
    rng: u32,
    armed: HashMap<Key, Armed>,
}

impl Gear {
    fn new() -> Self {
        Self {
            now: 0.0,
            rng: 0x9E37_79B9,
            armed: HashMap::new(),
        }
    }

    /// A number in `0..n`.
    fn roll(&mut self, n: u32) -> u32 {
        let mut x = self.rng;
        x ^= x << 13;
        x ^= x >> 17;
        x ^= x << 5;
        self.rng = x;
        if n == 0 {
            0
        } else {
            x % n
        }
    }

    /// The pool a crew member draws from: a patrol mostly carries a sidearm
    /// but every so often an SMG or a shotgun; a SWAT entry man mostly a
    /// rifle, with an SMG for close work and the odd marksman rifle.
    fn pool(&mut self, heavy: bool) -> &'static [u32] {
        if !heavy {
            if self.roll(100) <= 25 {
                &PATROL_HEAVY
            } else {
                &PISTOLS
            }
        } else {
            let r = self.roll(100);
            if r <= 15 {
                &MARKSMAN
            } else if r <= 40 {
                &SMGS
            } else {
                &RIFLES
            }
        }
    }
}

static GEAR: OnceLock<Mutex<Gear>> = OnceLock::new();

fn state() -> MutexGuard<'static, Gear> {
    GEAR.get_or_init(|| Mutex::new(Gear::new()))
        .lock()
        .unwrap_or_else(|e| e.into_inner())
}

/// Forget everything (the tests call this between cases).
pub(super) fn reset() {
    *state() = Gear::new();
}

/// Advance the clock.
pub(super) fn advance(dt: f32) {
    state().now += dt;
}

/// Whether a crew member is armed like SWAT.
pub(super) fn heavy(kind: u32) -> bool {
    kind == KIND_SWAT
}

/// Make sure a ped has its weapon in hand.
pub(super) fn ensure(host: &Table, ped: Handle, heavy: bool) {
    let mut g = state();
    let now = g.now;
    let key = (ped.lo, ped.hi);

    // Armour once per officer.
    let armoured = g.armed.get(&key).map(|a| a.armoured).unwrap_or(false);
    if !armoured {
        let _ = host.call(
            natives::SET_PED_ARMOUR,
            NativeArgs::new().handle(ped.lo, ped.hi).i32(100),
        );
        if let Some(a) = g.armed.get_mut(&key) {
            a.armoured = true;
        }
    }

    // 1. What the ped was given (or was seen carrying) wins over "best": the
    //    game ranks a pistol above a shotgun, so a man with both always drew
    //    the pistol.
    let have = g.armed.get(&key).map(|a| a.weapon).unwrap_or(0);
    if have != 0 {
        if has(host, ped, have) {
            let due = now - g.armed.get(&key).map(|a| a.drew_at).unwrap_or(-99.0) >= DRAW_AGAIN_S;
            if due {
                select(host, ped, have);
                if let Some(a) = g.armed.get_mut(&key) {
                    a.drew_at = now;
                }
            }
            return;
        }
        // Knocked loose: forget it and start over.
        g.armed.remove(&key);
    }

    // 2. The best weapon the game says the ped carries.
    if let Some(w) = best(host, ped) {
        select(host, ped, w);
        g.armed.insert(
            key,
            Armed {
                weapon: w,
                given_at: now,
                drew_at: now,
                armoured: true,
            },
        );
        return;
    }

    // 3. Hand one over, then select what the give task accepted.
    let recent = g
        .armed
        .get(&key)
        .map(|a| now - a.given_at < GIVE_AGAIN_S)
        .unwrap_or(false);
    if recent {
        return;
    }
    let pool = g.pool(heavy);
    let start = g.roll(pool.len() as u32) as usize;
    for i in 0..pool.len() {
        let w = pool[(start + i) % pool.len()];
        if give(host, ped, w) {
            select(host, ped, w);
            g.armed.insert(
                key,
                Armed {
                    weapon: w,
                    given_at: now,
                    drew_at: now,
                    armoured: true,
                },
            );
            host.log(
                super::LOG_INFO,
                &format!("911: the crew carried no weapon, giving one (0x{w:X})"),
            );
            return;
        }
    }
    // Nothing was accepted: do not hammer the give task every tick.
    g.armed.insert(
        key,
        Armed {
            weapon: 0,
            given_at: now,
            drew_at: now,
            armoured: true,
        },
    );
}

fn has(host: &Table, ped: Handle, weapon: u32) -> bool {
    host.call(
        natives::HAS_PED_GOT_WEAPON,
        NativeArgs::new()
            .handle(ped.lo, ped.hi)
            .u32(weapon)
            .bool(false),
    )
    .map(|r| r.bool())
    .unwrap_or(false)
}

fn best(host: &Table, ped: Handle) -> Option<u32> {
    let w = host
        .call(
            natives::GET_BEST_PED_WEAPON,
            NativeArgs::new().handle(ped.lo, ped.hi).bool(false),
        )?
        .u32() as u32;
    (w != 0 && w != UNARMED).then_some(w)
}

fn give(host: &Table, ped: Handle, weapon: u32) -> bool {
    host.call(
        natives::GIVE_ITEM_TO_PED,
        NativeArgs::new()
            .handle(ped.lo, ped.hi)
            .u32(weapon)
            .i32(1),
    )
    .map(|r| r.i32() == 1)
    .unwrap_or(false)
}

fn select(host: &Table, ped: Handle, weapon: u32) {
    let _ = host.call(
        natives::SET_CURRENT_PED_WEAPON,
        NativeArgs::new()
            .handle(ped.lo, ped.hi)
            .u32(weapon)
            .bool(true)
            .i32(0)
            .bool(false)
            .bool(false)
            .i32(0),
    );
}
