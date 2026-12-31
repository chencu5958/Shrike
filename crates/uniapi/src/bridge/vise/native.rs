//! Native calls through `vise_host_api_v1::invoke_native` (ABI 1.1).
//!
//! Slot encoding follows `VISE-main/docs/natives-abi-1.1.md`: one 64-bit slot
//! per `u64` / `i32` / `f32` (IEEE-754 bits in the low 32 bits), two slots for
//! an entity handle (`lo`, `hi`). The hashes are the 1.0.2.1 native hashes
//! from `VISE-main/sdk/include/vise_natives.hpp`; they are sent by hash, never
//! by name (some names are not in the game's name table at run time).
//!
//! Only the script tick thread may call these: the host rejects calls from
//! the overlay render thread.

use super::abi::{
    VISE_ERR_NOT_SUPPORTED, VISE_NATIVE_MAX_ARGS, VISE_NATIVE_MAX_RETURNS, VISE_OK, ViseNativeCtxV1,
    ViseStrView,
};
use super::host::ViseHost;
use shrike_core::Host;

/// A 16-byte RAGE entity handle (`h`): two consecutive stack slots.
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

/// The arguments of one native call.
#[derive(Clone, Copy, Debug)]
pub struct NativeCall {
    args: [u64; VISE_NATIVE_MAX_ARGS as usize],
    len: usize,
}

impl Default for NativeCall {
    fn default() -> Self {
        Self::new()
    }
}

impl NativeCall {
    pub fn new() -> Self {
        Self {
            args: [0; VISE_NATIVE_MAX_ARGS as usize],
            len: 0,
        }
    }

    fn push(mut self, slot: u64) -> Self {
        if self.len < self.args.len() {
            self.args[self.len] = slot;
            self.len += 1;
        }
        self
    }

    pub fn u64(self, v: u64) -> Self {
        self.push(v)
    }

    pub fn u32(self, v: u32) -> Self {
        self.push(u64::from(v))
    }

    pub fn i32(self, v: i32) -> Self {
        self.push(v as u32 as u64)
    }

    pub fn bool(self, v: bool) -> Self {
        self.push(u64::from(v))
    }

    pub fn f32(self, v: f32) -> Self {
        self.push(v.to_bits() as u64)
    }

    /// Two slots: a packed `Vec3` (`x` in the low 32 bits of the first slot,
    /// `y` in its high 32 bits, `z` in the second).
    pub fn vec3(self, x: f32, y: f32, z: f32) -> Self {
        let xy = u64::from(x.to_bits()) | (u64::from(y.to_bits()) << 32);
        self.push(xy).push(u64::from(z.to_bits()))
    }

    /// One slot: a pointer to memory the native reads or writes during the
    /// call (the `buf` argument of the script ABI). The caller keeps that
    /// memory alive and aligned for the whole call.
    pub fn ptr(self, p: *const u8) -> Self {
        self.push(p as usize as u64)
    }

    /// Two slots: `lo`, then `hi`.
    pub fn handle(self, h: Handle) -> Self {
        self.push(h.lo).push(h.hi)
    }

    pub fn arg_count(&self) -> u32 {
        self.len as u32
    }
}

/// What a native returned (`returns[0]` first; a handle is `returns[0..2]`).
#[derive(Clone, Copy, Debug, Default)]
pub struct NativeResult {
    returns: [u64; VISE_NATIVE_MAX_RETURNS as usize],
}

impl NativeResult {
    pub fn i32(&self) -> i32 {
        self.returns[0] as u32 as i32
    }

    pub fn u64(&self) -> u64 {
        self.returns[0]
    }

    pub fn bool(&self) -> bool {
        self.returns[0] as u32 != 0
    }

    pub fn f32(&self) -> f32 {
        f32::from_bits(self.returns[0] as u32)
    }

    /// The packed `Vec3` in `returns[0..2]`.
    pub fn vec3(&self) -> (f32, f32, f32) {
        let xy = self.returns[0];
        let z = self.returns[1];
        (
            f32::from_bits(xy as u32),
            f32::from_bits((xy >> 32) as u32),
            f32::from_bits(z as u32),
        )
    }

    pub fn handle(&self) -> Handle {
        self.handle_at(0)
    }

    /// The handle that starts at `returns[at]` (`lo`, then `hi`): a native
    /// that returns a value before its handle (`VISE::_CREATE_RESULT`).
    pub fn handle_at(&self, at: usize) -> Handle {
        if at + 1 >= self.returns.len() {
            return Handle::default();
        }
        Handle {
            lo: self.returns[at],
            hi: self.returns[at + 1],
        }
    }
}

/// Call the native `hash` with `call`. `None` when the host has no native
/// bridge (`query_capability("natives")` was 0) or the call failed.
pub fn call(host: &ViseHost, hash: u64, call: NativeCall) -> Option<NativeResult> {
    call_result(host, hash, call).ok()
}

/// Like [`call`], but keeps why a call failed: `Err(VISE_ERR_NOT_SUPPORTED)`
/// when the host has no native bridge, otherwise the host's status code.
pub fn call_result(host: &ViseHost, hash: u64, call: NativeCall) -> Result<NativeResult, i32> {
    // Cached at init (`query_capability("natives")`): the sprite path calls
    // this once per sprite, so no host round trip per call.
    if !host.capabilities().native_invoke {
        return Err(VISE_ERR_NOT_SUPPORTED);
    }
    let h = unsafe { &*host.raw() };
    let invoke = h.invoke_native.ok_or(VISE_ERR_NOT_SUPPORTED)?;
    let mut ctx = ViseNativeCtxV1 {
        size: std::mem::size_of::<ViseNativeCtxV1>() as u32,
        arg_count: call.arg_count(),
        return_count: 0,
        flags: 0,
        args: call.args,
        returns: [0; VISE_NATIVE_MAX_RETURNS as usize],
    };
    let status = unsafe { invoke(h.ctx, hash, &mut ctx) };
    if status != VISE_OK {
        return Err(status);
    }
    Ok(NativeResult {
        returns: ctx.returns,
    })
}

/// Call the native `hash` with raw slots: `args` are the argument slots (only
/// the first [`VISE_NATIVE_MAX_ARGS`] are sent), `returns` receives the
/// native's return slots (at most [`VISE_NATIVE_MAX_RETURNS`]). The slot
/// encoding is the same one [`NativeCall`] builds. Keeps why a call failed:
/// `Err(VISE_ERR_NOT_SUPPORTED)` when the host has no native bridge,
/// otherwise the host's status code (`VISE_ERR_NOT_FOUND` for a hash the
/// loaded build lacks, `VISE_ERR_UNAVAILABLE` outside the script thread, ...).
pub fn call_slots(
    host: &ViseHost,
    hash: u64,
    args: &[u64],
    returns: &mut [u64],
) -> Result<(), i32> {
    if !host.capabilities().native_invoke {
        return Err(VISE_ERR_NOT_SUPPORTED);
    }
    let h = unsafe { &*host.raw() };
    let invoke = h.invoke_native.ok_or(VISE_ERR_NOT_SUPPORTED)?;
    let mut ctx = ViseNativeCtxV1 {
        size: std::mem::size_of::<ViseNativeCtxV1>() as u32,
        arg_count: args.len().min(VISE_NATIVE_MAX_ARGS as usize) as u32,
        return_count: 0,
        flags: 0,
        args: [0; VISE_NATIVE_MAX_ARGS as usize],
        returns: [0; VISE_NATIVE_MAX_RETURNS as usize],
    };
    let argc = ctx.arg_count as usize;
    ctx.args[..argc].copy_from_slice(&args[..argc]);
    let status = unsafe { invoke(h.ctx, hash, &mut ctx) };
    if status != VISE_OK {
        return Err(status);
    }
    for (to, from) in returns
        .iter_mut()
        .take(VISE_NATIVE_MAX_RETURNS as usize)
        .zip(ctx.returns)
    {
        *to = from;
    }
    Ok(())
}

/// The hash of the native called `name` in the loaded build's native map
/// (`resolve_native_name`, exact spelling such as `"PLAYER::GET_PLAYER_PED"`);
/// `None` when the host has no map or no such native.
pub fn resolve(host: &ViseHost, name: &str) -> Option<u64> {
    let h = unsafe { &*host.raw() };
    let resolve = h.resolve_native_name?;
    let mut hash = 0u64;
    let status = unsafe { resolve(h.ctx, ViseStrView::new(name), &mut hash) };
    (status == VISE_OK && hash != 0).then_some(hash)
}

// Native hashes, 1.0.2.1 (`VISE-main/sdk/include/vise_natives.hpp`).
pub const PLAYER_PED_ID: u64 = 0x6471_F11F_F69D_8A77;
pub const DOES_ENTITY_EXIST: u64 = 0xD1F0_E988_2BD4_2914;
pub const GET_ENTITY_MODEL: u64 = 0x6DEF_2C9A_2589_560C;
pub const GET_MOBILE_PHONE_MODEL_FOR_PED: u64 = 0xC9C4_698B_3094_82AE;
pub const GET_ENTITY_ATTACHED_TO_PED_RIGHT_HAND: u64 = 0x562E_4C2A_72A2_0A2F;
pub const GET_ENTITY_ATTACHED_TO_PED_LEFT_HAND: u64 = 0xECDA_45FE_2912_BC38;
pub const ALLOCATE_RENDER_TARGET: u64 = 0x1C97_BB4B_5767_1734;
pub const DEALLOCATE_RENDER_TARGET: u64 = 0xB349_B422_3936_5CDF;
pub const UPDATE_RENDER_TARGET_ON_ENTITY: u64 = 0x8322_B519_6D98_C143;
pub const GET_ENTITY_RENDER_TARGET_ID: u64 = 0x05DB_53CE_80F9_4EE6;
pub const SET_TEXT_RENDER_ID: u64 = 0xD72A_98A8_1AAF_321E;
pub const DRAW_SCRIPT_SPRITE_WITH_UV: u64 = 0x9F47_B86C_D5A2_8148;
pub const SET_SCRIPT_GFX_DRAW_ORDER: u64 = 0xE374_C7EB_3033_87C6;
/// `PAD::DISABLE_CONTROL_ACTION(inputGroup, control, disable)`.
pub const DISABLE_CONTROL_ACTION: u64 = 0xF863_0943_0166_4992;
/// `LOCALIZATION::GET_CURRENT_LANGUAGE()` -> i32: the game's display
/// language. See [`language_from_native`] for what the value means.
pub const GET_CURRENT_LANGUAGE: u64 = 0x397C_A033_246E_825A;
/// `CLOCK::GET_CLOCK_HOURS()` -> i32: the game world's hour (0..=23).
pub const GET_CLOCK_HOURS: u64 = 0x3D4E_6E66_37D3_0DF7;
/// `CLOCK::GET_CLOCK_MINUTES()` -> i32 (0..=59).
pub const GET_CLOCK_MINUTES: u64 = 0x47DC_2440_B1E9_DDCE;
/// `CLOCK::GET_CLOCK_SECONDS()` -> i32 (0..=59).
pub const GET_CLOCK_SECONDS: u64 = 0x9D4A_0F7F_49EF_E541;
/// `CLOCK::GET_CLOCK_DAY_OF_MONTH()` -> i32 (1-based).
pub const GET_CLOCK_DAY_OF_MONTH: u64 = 0x3ABB_7F5A_20D0_2869;
/// `CLOCK::GET_CLOCK_MONTH()` -> i32 (0-based; Core adds 1).
pub const GET_CLOCK_MONTH: u64 = 0x8615_4E53_D2BB_1703;
/// `CLOCK::GET_CLOCK_YEAR()` -> i32.
pub const GET_CLOCK_YEAR: u64 = 0x73B5_B745_1EC9_235D;
/// `CLOCK::GET_CLOCK_DAY_OF_WEEK()` -> i32 (0 = Sunday .. 6 = Saturday).
pub const GET_CLOCK_DAY_OF_WEEK: u64 = 0x804C_FF89_B22F_D2B3;

/// The value `LOCALIZATION::GET_CURRENT_LANGUAGE` returned, as a
/// BCP-47-style tag, or `None` for a value no table here knows.
///
/// On 1.0.2.1 the native returns the JOAAT hash of the game's language tag,
/// not the RAGE index: the log of a Chinese game shows
/// `0xB45136C5` (`joaat("zh-hans")`) and English shows `0x08659ED8`
/// (`joaat("en")`). A value in `0..=12` is read as the RAGE language index
/// instead (the order of the game's `-language` command line: 0 American
/// English, 1 French, 2 German, 3 Italian, 4 Spanish, 5 Brazilian
/// Portuguese, 6 Polish, 7 Russian, 8 Korean, 9 Traditional Chinese,
/// 10 Japanese, 11 Mexican Spanish, 12 Simplified Chinese), which is what
/// older builds answered.
pub fn language_from_native(raw: i32) -> Option<&'static str> {
    if (0..=12).contains(&raw) {
        return language_tag(raw);
    }
    language_hash_tag(raw as u32)
}

/// The RAGE language index (0..=12) as a tag.
pub fn language_tag(id: i32) -> Option<&'static str> {
    Some(match id {
        0 => "en",
        1 => "fr",
        2 => "de",
        3 => "it",
        4 => "es",
        5 => "pt-BR",
        6 => "pl",
        7 => "ru",
        8 => "ko",
        9 => "zh-TW",
        10 => "ja",
        11 => "es-MX",
        12 => "zh-CN",
        _ => return None,
    })
}

/// Language tag names the game's native may hash (seen: `zh-hans`, `en`;
/// the rest are the common spellings of the languages the tag table names).
const LANGUAGE_TAGS: &[(&str, &str)] = &[
    ("en", "en"),
    ("en-us", "en"),
    ("en-gb", "en"),
    ("american", "en"),
    ("english", "en"),
    ("fr", "fr"),
    ("fr-fr", "fr"),
    ("french", "fr"),
    ("francais", "fr"),
    ("de", "de"),
    ("de-de", "de"),
    ("german", "de"),
    ("deutsch", "de"),
    ("it", "it"),
    ("it-it", "it"),
    ("italian", "it"),
    ("italiano", "it"),
    ("es", "es"),
    ("es-es", "es"),
    ("spanish", "es"),
    ("espanol", "es"),
    ("es-mx", "es-MX"),
    ("es-419", "es-MX"),
    ("mexican", "es-MX"),
    ("pt", "pt-BR"),
    ("pt-br", "pt-BR"),
    ("portuguese", "pt-BR"),
    ("portugues", "pt-BR"),
    ("pl", "pl"),
    ("pl-pl", "pl"),
    ("polish", "pl"),
    ("ru", "ru"),
    ("ru-ru", "ru"),
    ("russian", "ru"),
    ("ko", "ko"),
    ("ko-kr", "ko"),
    ("korean", "ko"),
    ("ja", "ja"),
    ("ja-jp", "ja"),
    ("japanese", "ja"),
    ("zh", "zh-CN"),
    ("zh-cn", "zh-CN"),
    ("zh-hans", "zh-CN"),
    ("zh-hans-cn", "zh-CN"),
    ("chinese", "zh-CN"),
    ("chinesesimp", "zh-CN"),
    ("simplified chinese", "zh-CN"),
    ("zh-tw", "zh-TW"),
    ("zh-hant", "zh-TW"),
    ("zh-hant-tw", "zh-TW"),
    ("chinesetrad", "zh-TW"),
    ("traditional chinese", "zh-TW"),
];

/// JOAAT (the case-insensitive Jenkins one-at-a-time hash RAGE uses for
/// names) of a language tag.
pub fn joaat(name: &str) -> u32 {
    let mut h: u32 = 0;
    for b in name.bytes() {
        h = h.wrapping_add(u32::from(b.to_ascii_lowercase()));
        h = h.wrapping_add(h << 10);
        h ^= h >> 6;
    }
    h = h.wrapping_add(h << 3);
    h ^= h >> 11;
    h = h.wrapping_add(h << 15);
    h
}

/// The tag of a hashed language name, or `None` when no spelling here hashes
/// to `hash`.
pub fn language_hash_tag(hash: u32) -> Option<&'static str> {
    LANGUAGE_TAGS
        .iter()
        .find(|(name, _)| joaat(name) == hash)
        .map(|(_, tag)| *tag)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::bridge::vise::host::{VISE_ERR_UNAVAILABLE, ViseHostApiV1};
    use std::ffi::c_void;
    use std::sync::Mutex;
    use std::sync::atomic::{AtomicU32, Ordering};

    static SEEN: Mutex<Vec<(u64, Vec<u64>)>> = Mutex::new(Vec::new());
    static HAS_NATIVES: AtomicU32 = AtomicU32::new(1);
    static LAST_RETURNS: AtomicU32 = AtomicU32::new(0);
    static LANG_ID: AtomicU32 = AtomicU32::new(12);

    unsafe extern "C" fn fake_query(_ctx: *mut c_void, name: super::super::abi::ViseStrView, out: *mut i32) -> i32 {
        let n = unsafe { std::slice::from_raw_parts(name.data as *const u8, name.len) };
        unsafe { *out = i32::from(n == b"natives" && HAS_NATIVES.load(Ordering::SeqCst) != 0) };
        VISE_OK
    }

    unsafe extern "C" fn fake_invoke(
        _ctx: *mut c_void,
        hash: u64,
        ctx: *mut ViseNativeCtxV1,
    ) -> i32 {
        let c = unsafe { &mut *ctx };
        let args = c.args[..c.arg_count as usize].to_vec();
        SEEN.lock().unwrap().push((hash, args));
        if hash == GET_CURRENT_LANGUAGE {
            c.returns[0] = u64::from(LANG_ID.load(Ordering::SeqCst));
            c.return_count = 1;
            return VISE_OK;
        }
        if LAST_RETURNS.load(Ordering::SeqCst) != 0 {
            // An allocation: the id is 42.
            c.returns[0] = 42;
            c.return_count = 1;
            return VISE_OK;
        }
        VISE_ERR_UNAVAILABLE
    }

    fn host() -> ViseHostApiV1 {
        ViseHostApiV1 {
            size: std::mem::size_of::<ViseHostApiV1>() as u32,
            abi_major: 1,
            abi_minor: 4,
            query_capability: Some(fake_query),
            invoke_native: Some(fake_invoke),
            ..Default::default()
        }
    }

    #[test]
    fn slots_follow_the_abi_packing_and_handles_take_two() {
        let h = host();
        let vh = unsafe { ViseHost::from_raw(&h) }.expect("valid host");
        SEEN.lock().unwrap().clear();
        LAST_RETURNS.store(1, Ordering::SeqCst);
        let r = call(
            &vh,
            ALLOCATE_RENDER_TARGET,
            NativeCall::new()
                .i32(690)
                .i32(1206)
                .i32(28)
                .bool(false),
        )
        .expect("call succeeds");
        assert_eq!(r.i32(), 42);
        {
            let seen = SEEN.lock().unwrap();
            assert_eq!(seen[0].0, ALLOCATE_RENDER_TARGET);
            assert_eq!(seen[0].1, vec![690, 1206, 28, 0]);
        }

        // f32 keeps its exact bits, a handle takes lo then hi.
        let _ = call(
            &vh,
            UPDATE_RENDER_TARGET_ON_ENTITY,
            NativeCall::new()
                .handle(Handle { lo: 0x11, hi: 0x22 })
                .i32(0)
                .f32(0.5),
        );
        let seen = SEEN.lock().unwrap();
        assert_eq!(seen[1].1.len(), 4);
        assert_eq!(&seen[1].1[..2], &[0x11, 0x22]);
        assert_eq!(seen[1].1[3], 0x3F00_0000u64);
    }

    #[test]
    fn a_failed_call_is_none_and_a_host_without_natives_is_never_asked() {
        let h = host();
        let vh = unsafe { ViseHost::from_raw(&h) }.expect("valid host");
        LAST_RETURNS.store(0, Ordering::SeqCst);
        assert!(call(&vh, PLAYER_PED_ID, NativeCall::new()).is_none());

        // A host without the "natives" capability is never asked.
        HAS_NATIVES.store(0, Ordering::SeqCst);
        let plain = unsafe { ViseHost::from_raw(&h) }.expect("valid host");
        SEEN.lock().unwrap().clear();
        assert!(call(&plain, PLAYER_PED_ID, NativeCall::new()).is_none());
        assert!(SEEN.lock().unwrap().is_empty());
        HAS_NATIVES.store(1, Ordering::SeqCst);
    }

    #[test]
    fn the_game_language_native_maps_ids_and_tag_hashes() {
        let h = host();
        let vh = unsafe { ViseHost::from_raw(&h) }.expect("valid host");
        // The RAGE index table (older builds).
        assert_eq!(language_tag(0), Some("en"));
        assert_eq!(language_tag(5), Some("pt-BR"));
        assert_eq!(language_tag(9), Some("zh-TW"));
        assert_eq!(language_tag(12), Some("zh-CN"));
        assert_eq!(language_tag(13), None);
        // 1.0.2.1 hashes the language tag; the game's log showed these two.
        assert_eq!(joaat("zh-hans"), 0xB45136C5);
        assert_eq!(joaat("en"), 0x08659ED8);
        assert_eq!(language_from_native(0xB45136C5u32 as i32), Some("zh-CN"));
        assert_eq!(language_from_native(0x08659ED8u32 as i32), Some("en"));
        assert_eq!(language_from_native(12), Some("zh-CN"));
        assert_eq!(language_from_native(0x1234_5678u32 as i32), None);
        LANG_ID.store(0xB45136C5, Ordering::SeqCst);
        let r = call(&vh, GET_CURRENT_LANGUAGE, NativeCall::new()).expect("call succeeds");
        assert_eq!(r.i32() as u32, 0xB45136C5);
        assert_eq!(language_from_native(r.i32()), Some("zh-CN"));

        // A failed call keeps its status code.
        LAST_RETURNS.store(0, Ordering::SeqCst);
        assert_eq!(
            call_result(&vh, PLAYER_PED_ID, NativeCall::new()).unwrap_err(),
            VISE_ERR_UNAVAILABLE
        );
    }

    #[test]
    fn a_vec3_takes_two_slots_and_a_result_vec3_is_unpacked() {
        let h = host();
        let vh = unsafe { ViseHost::from_raw(&h) }.expect("valid host");
        SEEN.lock().unwrap().clear();
        // Only the language native answers here; the call itself is what the
        // slot packing is about.
        let _ = call(
            &vh,
            GET_CURRENT_LANGUAGE,
            NativeCall::new()
                .vec3(1.5, -2.25, 300.0)
                .i32(7)
                .ptr(std::ptr::null()),
        );
        let seen = SEEN.lock().unwrap();
        let args = &seen[0].1;
        assert_eq!(args.len(), 4, "{args:x?}");
        let (x, y, z) = NativeResult {
            returns: [args[0], args[1], 0, 0],
        }
        .vec3();
        assert_eq!((x, y, z), (1.5, -2.25, 300.0));
        assert_eq!(args[2], 7);
        assert_eq!(args[3], 0);
    }

    #[test]
    fn a_handle_after_a_state_value_starts_at_its_offset() {
        let r = NativeResult {
            returns: [2, 0x11, 0x22, 0],
        };
        assert_eq!(r.i32(), 2);
        assert_eq!(
            r.handle_at(1),
            Handle {
                lo: 0x11,
                hi: 0x22
            }
        );
        // Past the end: an empty handle, never a panic.
        assert!(r.handle_at(3).is_null());
    }
}
