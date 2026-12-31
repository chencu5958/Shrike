//! The game natives the 911 module calls (1.0.2.1 hashes) and the model-name
//! hash. The hashes are the verified 1.0.2.1 ones: vehicles from the game's
//! vehicle catalog, ped models from vise-menu's ped catalog; the `VISE::_*`
//! ones are VISE's own synthetic natives (not in the build's native map, so
//! they are only reachable by hash).
//! The game's own constants are checked against `profiles/natives.1.0.2.1.json`
//! (name -> hash); the `VISE::_*` ones are not in that map.

// --- The game side of the SRK game table (1.0.2.1) -------------------------

/// `PLAYER::GET_PLAYER_PED(i32 player)` -> `h`.
pub const GET_PLAYER_PED: u64 = 0x2DFE_46C8_D8A0_DAA1;
/// `PLAYER::GET_PLAYER_WANTED_LEVEL(h ped)` -> i32.
pub const GET_PLAYER_WANTED_LEVEL: u64 = 0xF674_0262_543A_CD06;
/// `PLAYER::SET_PLAYER_WANTED_LEVEL(h ped, i32 level)` (immediate).
pub const SET_PLAYER_WANTED_LEVEL: u64 = 0x88C9_7E5E_37D8_2C5F;
/// `ENTITY::GET_ENTITY_COORDS(h entity, b alive)` -> `v3`.
pub const GET_ENTITY_COORDS: u64 = 0x6C66_0BB2_5792_A0F9;
/// `ENTITY::GET_ENTITY_HEADING(h entity)` -> f32 (radians).
pub const GET_ENTITY_HEADING: u64 = 0x91D0_AAF8_3DCF_226A;
/// `ENTITY::_DELETE_ENTITY_DEFERRED(h entity)`: deletes the entity.
pub const DELETE_ENTITY_DEFERRED: u64 = 0x18DF_83E9_A16B_15F6;
/// `ENTITY::SET_ENTITY_AS_MISSION_ENTITY(h entity, b, b)`.
pub const SET_ENTITY_AS_MISSION_ENTITY: u64 = 0xF7D1_A791_23E6_3D77;
/// `ENTITY::DOES_ENTITY_EXIST(h entity)` -> bool.
pub const DOES_ENTITY_EXIST: u64 = 0xD1F0_E988_2BD4_2914;
/// `MAP::IS_WAYPOINT_ACTIVE()` -> bool.
pub const IS_WAYPOINT_ACTIVE: u64 = 0x3954_A11B_DFD4_E440;
/// `MAP::_GET_WAYPOINT_COORDS()` -> `v3`.
pub const GET_WAYPOINT_COORDS: u64 = 0x3C08_78C4_D64C_F2F8;
/// `PATH::GET_CLOSEST_VEHICLE_NODE_WITH_HEADING(v3 pos, v3* out_pos,
/// f32* out_heading_rad, i32 flags)` -> bool. `out_pos` must be 16-byte
/// aligned (`vmovaps`).
pub const GET_CLOSEST_VEHICLE_NODE_WITH_HEADING: u64 = 0x34DB_CCAB_DC30_02B3;
/// `PED::SET_PED_INTO_VEHICLE(h ped, h vehicle, i32 seat)` (-1 = driver).
pub const SET_PED_INTO_VEHICLE: u64 = 0x61E3_F9C2_08A4_F29D;
/// `TASK::_TASK_VEHICLE_DRIVE_TO_COORD_2(h vehicle, v3 target, f32 speed,
/// i32 mode, i32 driving_flags, f32 stop_range, f32 straight_dist)`.
pub const TASK_VEHICLE_DRIVE_TO_COORD_2: u64 = 0x04EF_A25D_0FEF_70FE;
/// `VEHICLE::SET_VEHICLE_ENGINE_ON(h vehicle, b on, b instant, b unknown)`.
pub const SET_VEHICLE_ENGINE_ON: u64 = 0x3465_D187_49B3_05EB;
/// `VEHICLE::SET_VEHICLE_SIREN(h vehicle, b on)`.
pub const SET_VEHICLE_SIREN: u64 = 0xBF8D_B170_0AE9_3DC1;
/// `PED::SET_BLOCKING_OF_NON_TEMPORARY_EVENTS(h ped, b block)`.
pub const SET_BLOCKING_OF_NON_TEMPORARY_EVENTS: u64 = 0x9268_240B_6075_56B2;
/// `WEAPON::_GIVE_WEAPON_COLLECTION_TO_PED(h ped, u32 loadout, u32 reason)`.
pub const GIVE_WEAPON_COLLECTION_TO_PED: u64 = 0x338D_A2FB_7665_FB50;
/// `VISE::_CREATE_VEHICLE_TRACKED(u64 model, v3 pos, f32 heading)` -> u32
/// request id (0 = refused).
pub const CREATE_VEHICLE_TRACKED: u64 = 0x5649_5345_5452_5631;
/// `VISE::_CREATE_PED_TRACKED(u64 model, v3 pos, f32 heading)` -> u32
/// request id (0 = refused).
pub const CREATE_PED_TRACKED: u64 = 0x5649_5345_5452_5031;
/// `VISE::_CREATE_RESULT(u32 request)` -> (i32 state, `h` handle):
/// 0 unknown, 1 pending, 2 ready, 3 failed.
pub const CREATE_RESULT: u64 = 0x5649_5345_5452_5231;
/// `VISE::_CREATE_RELEASE(u32 request)` -> bool.
pub const CREATE_RELEASE: u64 = 0x5649_5345_5452_5831;
/// `VISE::_GIVE_ITEM_TO_PED(h ped, u32 item, i32 count)` -> i32.
pub const GIVE_ITEM_TO_PED: u64 = 0x5649_5345_4749_5631;
/// `TASK::TASK_COMBAT_PED(h ped, h target, u32 flags, i32 threat_response,
/// i32, i32)`: the ped engages the target.
pub const TASK_COMBAT_PED: u64 = 0xF845_3B7B_0E99_1B7B;
/// `TASK::TASK_LEAVE_VEHICLE(h ped, h vehicle, i32 duration, h, u64, i32)`:
/// the ped gets out of the vehicle.
pub const TASK_LEAVE_VEHICLE: u64 = 0x5B6F_41FD_2C24_319E;
/// `TASK::TASK_START_SCENARIO_IN_PLACE_HASH(h ped, u32 scenario, i32 duration,
/// b enter_anim, u32, f32, b)`.
pub const TASK_START_SCENARIO_IN_PLACE_HASH: u64 = 0xEDD6_EAB0_ADB4_ABC9;
/// `TASK::_TASK_HELI_GO_TO_COORD(h heli, v3 target, f32 speed)`.
pub const TASK_HELI_GO_TO_COORD: u64 = 0x7A6D_F518_FE8F_00DA;

/// `ITEMSETS::CREATE_ITEMSET(b)` -> i32 set handle (0 = none).
pub const CREATE_ITEMSET: u64 = 0xCCDF_F9A5_5E50_E9F7;
/// `ENTITY::_GET_ENTITIES_NEAR_POINT(v3 pos, f32 radius, i32 set, i32 kind)`
/// -> i32: fills the set with the entities of that kind around the point.
pub const GET_ENTITIES_NEAR_POINT: u64 = 0xF9AC_E1E1_A64A_83B4;
/// `ITEMSETS::GET_ITEMSET_SIZE(i32 set)` -> i32.
pub const GET_ITEMSET_SIZE: u64 = 0x539F_E756_AA0D_1C8A;
/// `ITEMSETS::GET_INDEXED_ITEM_IN_ITEMSET(i32 index, i32 set)` -> i32 item.
pub const GET_INDEXED_ITEM_IN_ITEMSET: u64 = 0xF054_89ED_D8A5_D1D3;
/// `MISC::_GET_PED_FROM_INDEXED_ITEM(i32 item)` -> `h`.
pub const GET_PED_FROM_INDEXED_ITEM: u64 = 0xBF98_232B_C004_EAAC;
/// `ITEMSETS::DESTROY_ITEMSET(i32 set)`.
pub const DESTROY_ITEMSET: u64 = 0xEFAB_646D_8ED4_3960;
/// `PED::_IS_PED_A_COP(h ped)` -> bool.
pub const IS_PED_A_COP: u64 = 0xCC53_2654_BF7A_E433;
/// `PED::IS_PED_IN_COMBAT(h ped, h target)` -> bool.
pub const IS_PED_IN_COMBAT: u64 = 0x9959_D871_B7A6_0E03;
/// `PED::IS_PED_SHOOTING(h ped)` -> bool.
pub const IS_PED_SHOOTING: u64 = 0x32F8_0E5E_CB9E_97D7;
/// `ENTITY::IS_ENTITY_DEAD(h entity)` -> bool.
pub const IS_ENTITY_DEAD: u64 = 0x18AF_B445_82A4_E077;
/// `PED::IS_PED_DEAD_OR_DYING(h ped, b)` -> bool (down, not yet dead).
pub const IS_PED_DEAD_OR_DYING: u64 = 0x7736_AFC7_CCE8_2124;
/// `ENTITY::HAS_ENTITY_CLEAR_LOS_TO_ENTITY(h, h, b, b)` -> bool.
pub const HAS_ENTITY_CLEAR_LOS_TO_ENTITY: u64 = 0xD2DC_5E53_0320_0848;
/// `TASK::CLEAR_PED_TASKS(h ped, b)`.
pub const CLEAR_PED_TASKS: u64 = 0xE950_0D32_1E10_C3ED;
/// `WEAPON::SET_CURRENT_PED_WEAPON(h ped, u32 weapon, b, i32, b, b, i32)`.
pub const SET_CURRENT_PED_WEAPON: u64 = 0xAB68_83F3_5209_6D4D;
/// `WEAPON::GET_BEST_PED_WEAPON(h ped, b)` -> u32.
pub const GET_BEST_PED_WEAPON: u64 = 0x7477_751D_7B7C_1671;
/// `WEAPON::HAS_PED_GOT_WEAPON(h ped, u32 weapon, b)` -> bool.
pub const HAS_PED_GOT_WEAPON: u64 = 0x770B_D743_7213_4FD0;
/// `AUDIO::STOP_PED_SPEAKING(h ped, b)`.
pub const STOP_PED_SPEAKING: u64 = 0xAADF_1C2C_629B_28BF;
/// `ENTITY::SET_ENTITY_AS_NO_LONGER_NEEDED(h entity)`: hand the entity back
/// to the game (it is cleaned up on its own).
pub const SET_ENTITY_AS_NO_LONGER_NEEDED: u64 = 0xE9D4_698B_B68E_2D07;
/// `PED::_BLOCK_PED_CLEANUP_FOR_TIME(h ped, i32 time)`: 0 releases a cleanup
/// block set earlier.
pub const BLOCK_PED_CLEANUP_FOR_TIME: u64 = 0xF9F9_2877_E2DC_2C08;

/// `TASK::TASK_GO_TO_COORD_ANY_MEANS(h ped, v3 coords, f32 speed, h vehicle,
/// b use_long_range, u32 flags, f32)`.
pub const TASK_GO_TO_COORD_ANY_MEANS: u64 = 0x8705_C177_A43B_B734;

/// `PED::GET_PED_RELATIONSHIP_GROUP_HASH(h ped)` -> u32.
pub const GET_PED_RELATIONSHIP_GROUP_HASH: u64 = 0x9D26_A0FB_8242_2FB7;
/// `PED::ADD_RELATIONSHIP_GROUP(u32 group, u32* out)` -> bool.
pub const ADD_RELATIONSHIP_GROUP: u64 = 0xD6A6_DBC9_C781_CF9A;
/// `PED::SET_RELATIONSHIP_BETWEEN_GROUPS(i32 relation, u32 a, u32 b)`.
pub const SET_RELATIONSHIP_BETWEEN_GROUPS: u64 = 0xC8A5_C852_40DA_1476;
/// `PED::SET_PED_RELATIONSHIP_GROUP_HASH(h ped, u32 group)`.
pub const SET_PED_RELATIONSHIP_GROUP_HASH: u64 = 0x7D62_226D_37F5_8B53;

/// The game's 32-bit joaat hash (relationship groups, weapon groups): the
/// name folded to lower case.
pub fn joaat(name: &str) -> u32 {
    let mut h: u32 = 0;
    for b in name.bytes() {
        h = h.wrapping_add(b.to_ascii_lowercase() as u32);
        h = h.wrapping_add(h << 10);
        h ^= h >> 6;
    }
    h = h.wrapping_add(h << 3);
    h ^= h >> 11;
    h.wrapping_add(h << 15)
}

/// `TASK::TASK_VEHICLE_SHOOT_AT_COORD(h vehicle, v3 coords)`: the fire
/// truck's water cannon.
pub const TASK_VEHICLE_SHOOT_AT_COORD: u64 = 0x2C63_6492_AE6F_8691;

/// `INTERIOR::GET_INTERIOR_AT_COORDS(v3)` -> i32 interior id (0 = outside).
pub const GET_INTERIOR_AT_COORDS: u64 = 0xA3B9_6F8F_322C_9361;
/// `INTERIOR::IS_COLLISION_MARKED_OUTSIDE(v3)` -> bool.
pub const IS_COLLISION_MARKED_OUTSIDE: u64 = 0xAE81_DA4D_0D6E_C694;
/// `INTERIOR::IS_INTERIOR_READY(i32 interior)` -> bool.
pub const IS_INTERIOR_READY: u64 = 0x2BA2_4037_6BEA_9F2D;

/// `WATER::GET_WATER_HEIGHT(v3 pos, f32* out)` -> bool: the water surface
/// height at a point inside water.
pub const GET_WATER_HEIGHT: u64 = 0xD77E_C096_0357_4DC0;

/// `PED::SET_PED_ARMOUR(h ped, i32 armour)`.
pub const SET_PED_ARMOUR: u64 = 0x3447_39AA_F8F2_9535;

/// `MISC::_GET_VEHICLE_FROM_INDEXED_ITEM(i32 item)` -> `h`.
pub const GET_VEHICLE_FROM_INDEXED_ITEM: u64 = 0xE8C8_E64C_1A87_3751;

/// The game's 64-bit model hash: MurmurHash3 (x64_128, seed 0, low 64 bits)
/// of the model name, folded to lower case with a backslash read as a slash
/// (the game's own model-name table does the same). This is what
/// `STREAMING::REQUEST_MODEL` and `VISE::_CREATE_*_TRACKED` take.
pub fn mm3_64(name: &str) -> u64 {
    const C1: u64 = 0x87c3_7b91_1142_53d5;
    const C2: u64 = 0x4cf5_ad43_2745_937f;
    let data: Vec<u8> = name
        .bytes()
        .map(|b| match b {
            b'A'..=b'Z' => b + 32,
            b'\\' => b'/',
            other => other,
        })
        .collect();
    let len = data.len();
    let mut h1: u64 = 0;
    let mut h2: u64 = 0;
    let blocks = len / 16;
    for i in 0..blocks {
        let base = i * 16;
        let mut k1 = u64::from_le_bytes(data[base..base + 8].try_into().unwrap_or_default());
        let mut k2 = u64::from_le_bytes(data[base + 8..base + 16].try_into().unwrap_or_default());
        k1 = k1.wrapping_mul(C1).rotate_left(31).wrapping_mul(C2);
        h1 ^= k1;
        h1 = h1
            .rotate_left(27)
            .wrapping_add(h2)
            .wrapping_mul(5)
            .wrapping_add(0x52dc_e729);
        k2 = k2.wrapping_mul(C2).rotate_left(33).wrapping_mul(C1);
        h2 ^= k2;
        h2 = h2
            .rotate_left(31)
            .wrapping_add(h1)
            .wrapping_mul(5)
            .wrapping_add(0x3849_5ab5);
    }
    let tail = &data[blocks * 16..];
    let mut k1: u64 = 0;
    let mut k2: u64 = 0;
    for (j, &b) in tail.iter().enumerate() {
        if j < 8 {
            k1 |= u64::from(b) << (8 * j);
        } else {
            k2 |= u64::from(b) << (8 * (j - 8));
        }
    }
    if tail.len() > 8 {
        k2 = k2.wrapping_mul(C2).rotate_left(33).wrapping_mul(C1);
        h2 ^= k2;
    }
    if !tail.is_empty() {
        k1 = k1.wrapping_mul(C1).rotate_left(31).wrapping_mul(C2);
        h1 ^= k1;
    }
    let len64 = len as u64;
    h1 ^= len64;
    h2 ^= len64;
    h1 = h1.wrapping_add(h2);
    h2 = h2.wrapping_add(h1);
    let fmix = |mut k: u64| -> u64 {
        k ^= k >> 33;
        k = k.wrapping_mul(0xff51_afd7_ed55_8ccd);
        k ^= k >> 33;
        k = k.wrapping_mul(0xc4ce_b9fe_1a85_ec53);
        k ^= k >> 33;
        k
    };
    h1 = fmix(h1);
    h2 = fmix(h2);
    h1.wrapping_add(h2)
}


#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn joaat_is_the_games_32_bit_hash() {
        // The game's police relationship group, and a model name.
        assert_eq!(joaat("COP"), 0xA49E_591C);
        assert_eq!(joaat("adder"), 0xB779_A091);
    }

    #[test]
    fn the_model_hash_is_the_games_64_bit_murmur3() {
        // Verified 1.0.2.1 model hashes: vehicles (scarlett asset catalog),
        // ped models (vise-menu's ped catalog) and the VISE example model.
        assert_eq!(mm3_64("banshee"), 0x4892_BE1F_9E76_DE37);
        assert_eq!(mm3_64("ambulance"), 0x3B06_70BE_A710_2573);
        assert_eq!(mm3_64("firetruk2"), 0x9F17_4535_F077_6A5B);
        assert_eq!(mm3_64("riot"), 0x0BB9_FDEF_C4BD_E3DB);
        assert_eq!(mm3_64("polmav"), 0x58FC_7079_F9A3_0ABA);
        assert_eq!(mm3_64("coastguard"), 0x12AD_0BEC_CB5D_E87C);
        assert_eq!(mm3_64("towtruck"), 0x3F0D_910B_190D_B6FC);
        assert_eq!(mm3_64("stanierg2"), 0xBF0A_70C5_2349_C98F);
        assert_eq!(mm3_64("s_m_x_aa_emt_00"), 0x9039_78ED_51A7_B94A);
        assert_eq!(
            mm3_64("s_m_x_vd_firefighteruniform_00"),
            0x49CB_EA11_ECC6_03FC
        );
        // The k9 unit's dog.
        assert_eq!(
            mm3_64("crm_dog_malinoisbelgian_m_00"),
            0x9358_E3A8_4ADD_3C63
        );
        // The game folds the name: case does not matter, a backslash is a slash.
        assert_eq!(mm3_64("BANSHEE"), mm3_64("banshee"));
        assert_eq!(mm3_64("a/b"), mm3_64("a\\b"));
    }
}
