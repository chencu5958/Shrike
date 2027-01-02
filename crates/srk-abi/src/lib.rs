//! The C ABI between Shrike Core and SRK module DLLs.
//!
//! This crate is the Rust spelling of `srk_abi.h` (next to this file): the
//! same structs, constants and function types, for modules written in Rust.
//! A C or C++ module includes the header and needs no crate at all. The two
//! are checked against each other: `tests/c_module.c` is a module written
//! against the header, built and driven from Rust (`tests/c_module.rs`), and
//! it refuses to start when any size or offset differs.
//!
//! A module is a PE DLL under `<package>/modules/<id>/`; its manifest
//! `srk.json` names it, its permissions and its SHA-256. Core loads it itself
//! (`Engine::load_srk_modules`), audits it, and drives it through this ABI:
//! the module exports [`QUERY_SYMBOL`] and [`CREATE_SYMBOL`], Core hands it a
//! [`SrkHostApiV1`] table filtered to the permissions the module declared,
//! and gets a [`SrkModuleV1`] back. No Rust type crosses: plain C, UTF-8,
//! pointers and lengths — the same ABI can be served by another process
//! later.
//!
//! Strings the module returns from `call` (and the host returns from
//! `resolve_asset` / `active_app`) are NUL-terminated UTF-8 and stay valid
//! until the next call of the same function on the same side.

use std::ffi::c_void;

pub const SRK_ABI_MAJOR: u32 = 1;
/// 1.1: the game table ([`SrkGameApiV1`]) is the game's native surface only
/// (`native` / `native_hash`), behind the `native` permission.
/// 1.2: the host table appends the game UI radio slots (`radio_station_add`
/// / `radio_station_remove` / `radio_tile_set`, behind the `ui` permission).
pub const SRK_ABI_MINOR: u32 = 2;

/// The exported symbols a module DLL must provide.
pub const QUERY_SYMBOL: &str = "srk_module_query";
pub const CREATE_SYMBOL: &str = "srk_module_create";
/// The optional second create symbol: a module that wants the game's natives
/// exports `srk_module_create2(host, game)`, and Core calls it instead of
/// [`CREATE_SYMBOL`] when it does. `game` may be null (no game access).
pub const CREATE2_SYMBOL: &str = "srk_module_create2";

/// Permission bits: what a module may ask Core for. A permission the module
/// did not declare is refused by Core (the host function returns 0 / the
/// service does nothing, and a log line says so).
pub const SRK_PERM_SCREEN: u32 = 1 << 0;
pub const SRK_PERM_INPUT: u32 = 1 << 1;
pub const SRK_PERM_TICK: u32 = 1 << 2;
pub const SRK_PERM_LOG: u32 = 1 << 3;
pub const SRK_PERM_SOUND: u32 = 1 << 4;
/// The game's native surface through [`SrkGameApiV1::native`] and
/// [`SrkGameApiV1::native_hash`]: any native the loaded build's map has.
pub const SRK_PERM_NATIVE: u32 = 1 << 5;
/// The game's own UI: adding / removing stations in the game's radio station
/// list and wheel through the host table's `radio_*` functions.
pub const SRK_PERM_UI: u32 = 1 << 6;
/// Every permission there is (what a manifest may grant).
pub const SRK_PERM_ALL: u32 =
    SRK_PERM_SCREEN | SRK_PERM_INPUT | SRK_PERM_TICK | SRK_PERM_LOG | SRK_PERM_SOUND | SRK_PERM_NATIVE
        | SRK_PERM_UI;

/// The most argument slots one native call takes.
pub const SRK_NATIVE_MAX_ARGS: u32 = 32;
/// How many return slots [`SrkGameApiV1::native`] writes.
pub const SRK_NATIVE_MAX_RETURNS: u32 = 4;

/// [`SrkGameApiV1::native`] results.
pub const SRK_NATIVE_OK: i32 = 0;
/// Bad call: hash 0, more than [`SRK_NATIVE_MAX_ARGS`] slots, or a null
/// `args` with a non-zero count.
pub const SRK_NATIVE_INVALID: i32 = 1;
/// The module did not declare the `native` permission (logged once).
pub const SRK_NATIVE_REFUSED: i32 = 2;
/// The host has no game access, no native bridge, or the call is not on the
/// game's script thread.
pub const SRK_NATIVE_UNAVAILABLE: i32 = 3;
/// The loaded build has no native with this hash.
pub const SRK_NATIVE_NOT_FOUND: i32 = 4;
/// The game's call failed.
pub const SRK_NATIVE_FAILED: i32 = 5;

/// `host.sound_control` ops.
pub const SRK_SOUND_PAUSE: u32 = 0;
pub const SRK_SOUND_RESUME: u32 = 1;
pub const SRK_SOUND_TOGGLE: u32 = 2;
pub const SRK_SOUND_STOP: u32 = 3;
pub const SRK_SOUND_CLOSE: u32 = 4;

/// The `radio_*` host function results.
pub const SRK_UI_OK: i32 = 0;
/// The module did not declare the `ui` permission (logged once).
pub const SRK_UI_REFUSED: i32 = 1;
/// The host has no game UI bridge (no game radio registration on this host).
pub const SRK_UI_UNAVAILABLE: i32 = 2;
/// The game UI side refused or failed the call.
pub const SRK_UI_FAILED: i32 = 3;

/// A UTF-8 string view (not NUL-terminated).
#[repr(C)]
#[derive(Clone, Copy)]
pub struct SrkStr {
    pub data: *const u8,
    pub len: usize,
}

impl SrkStr {
    pub const fn empty() -> Self {
        Self {
            data: std::ptr::null(),
            len: 0,
        }
    }

    pub const fn from_str(s: &str) -> Self {
        Self {
            data: s.as_ptr(),
            len: s.len(),
        }
    }

    /// The text of a view a module handed over. `None` for a null pointer.
    ///
    /// # Safety
    /// `self.data` must point at `self.len` readable bytes for the duration.
    pub unsafe fn text(&self) -> Option<&str> {
        if self.data.is_null() {
            return None;
        }
        let bytes = unsafe { std::slice::from_raw_parts(self.data, self.len) };
        std::str::from_utf8(bytes).ok()
    }
}

/// What a module declares before Core creates it (`srk_module_query`).
#[repr(C)]
pub struct SrkModuleInfo {
    /// `size_of::<SrkModuleInfo>()`.
    pub size: u32,
    pub abi_major: u32,
    pub abi_minor: u32,
    /// The module id: `shrike.srk.<id>`, the folder name.
    pub id: SrkStr,
    /// The phone app whose screen owns the module's ticks.
    pub app: SrkStr,
    /// [`SRK_PERM_*`] bits.
    pub permissions: u32,
    /// The functions exposed under `shrike.srk.<id>`.
    pub functions: *const SrkStr,
    pub function_count: u32,
    pub _pad: u32,
}

/// The services Core gives a module (`srk_module_create`). Every function
/// checks the permission it needs; a null function pointer means "not
/// available on this host".
#[repr(C)]
#[derive(Clone, Copy)]
pub struct SrkHostApiV1 {
    /// `size_of::<SrkHostApiV1>()`.
    pub size: u32,
    pub abi_major: u32,
    pub abi_minor: u32,
    /// Opaque: pass it back to every function below.
    pub ctx: *mut c_void,

    /// Write a line to the log (needs `log`).
    pub log: Option<extern "C" fn(ctx: *mut c_void, msg: *const u8, len: usize)>,
    /// Present the latest frame (RGBA, `w * h * 4`, straight alpha). True
    /// when accepted (needs `screen`).
    pub present: Option<
        extern "C" fn(ctx: *mut c_void, w: u32, h: u32, rgba: *const u8, len: usize) -> i32,
    >,
    /// Draw the presented frame at `(x, y, w, h)` like a video layer:
    /// uploaded only when the pixels changed (needs `screen`).
    pub draw: Option<
        extern "C" fn(ctx: *mut c_void, x: f32, y: f32, w: f32, h: f32, alpha: f32) -> i32,
    >,
    /// The keys held down right now (Win32 VK codes, ascending): writes at
    /// most `cap` of them into `out`, returns how many (needs `input`).
    pub held_keys: Option<extern "C" fn(ctx: *mut c_void, out: *mut u32, cap: u32) -> u32>,
    /// Resolve an asset file (the caller's `assets/`, the extensions folder,
    /// the package's `textures/media/`): NUL-terminated UTF-8 path, valid
    /// until the next call; null when not found.
    pub resolve_asset:
        Option<extern "C" fn(ctx: *mut c_void, file: *const u8, file_len: usize) -> *const u8>,
    /// The game clock, seconds.
    pub now: Option<extern "C" fn(ctx: *mut c_void) -> f64>,
    /// True while the game's pause menu is open.
    pub paused: Option<extern "C" fn(ctx: *mut c_void) -> i32>,
    /// The frame counter (`present` bumps it when the pixels changed).
    pub frame_gen: Option<extern "C" fn(ctx: *mut c_void) -> u64>,
    /// The frame counter the display's image was last uploaded from.
    pub frame_uploaded: Option<extern "C" fn(ctx: *mut c_void) -> u64>,
    /// The app whose screen is up: NUL-terminated UTF-8, valid until the
    /// next call; null for the phone home.
    pub active_app: Option<extern "C" fn(ctx: *mut c_void) -> *const u8>,

    /// Play the audio file `file` (resolved like any asset) under `id`:
    /// returns its duration in seconds, or a negative number when it cannot
    /// be opened (needs `sound`).
    pub sound_open: Option<
        extern "C" fn(
            ctx: *mut c_void,
            id: *const u8,
            id_len: usize,
            file: *const u8,
            file_len: usize,
        ) -> f64,
    >,
    /// [`SRK_SOUND_*`] on the open sound: true when it applied (needs
    /// `sound`).
    pub sound_control: Option<extern "C" fn(ctx: *mut c_void, op: u32) -> i32>,
    /// The open sound: `playing` (0/1), position and duration in seconds
    /// (needs `sound`).
    pub sound_state: Option<
        extern "C" fn(ctx: *mut c_void, playing: *mut i32, position: *mut f64, duration: *mut f64),
    >,

    /// Add a station to the game's own radio station list and wheel (needs
    /// `ui`): `label` is UTF-8 (a station with the same label answers its
    /// existing id), `icon_key` a host picture key for the wheel tile (0 for
    /// none), `out_id` receives the station id. Returns [`SRK_UI_OK`] or a
    /// `SRK_UI_*` code.
    pub radio_station_add: Option<
        extern "C" fn(
            ctx: *mut c_void,
            label: *const u8,
            label_len: usize,
            icon_key: u64,
            out_id: *mut u32,
        ) -> i32,
    >,
    /// Remove a station added with [`Self::radio_station_add`] (needs `ui`).
    /// Returns [`SRK_UI_OK`] or a `SRK_UI_*` code.
    pub radio_station_remove: Option<extern "C" fn(ctx: *mut c_void, id: u32) -> i32>,
    /// Set the wheel tile picture of an added station (needs `ui`); 0 clears
    /// it. Returns [`SRK_UI_OK`] or a `SRK_UI_*` code.
    pub radio_tile_set: Option<extern "C" fn(ctx: *mut c_void, id: u32, icon_key: u64) -> i32>,
}

/// The game's native surface: the only thing Core gives a module that
/// declares the `native` permission (`srk_module_create2`). Core knows
/// nothing about what a module does with the game — the module calls the
/// game's own natives itself, by hash. `ctx` is the same call context as the
/// host table's.
///
/// The table is size-tagged and only ever grows by appending.
#[repr(C)]
#[derive(Clone, Copy)]
pub struct SrkGameApiV1 {
    /// `size_of::<SrkGameApiV1>()`.
    pub size: u32,
    pub abi_major: u32,
    pub abi_minor: u32,
    /// Opaque: pass it back to every function below.
    pub ctx: *mut c_void,
    /// Call the game native `hash` on the game's script thread (needs
    /// `native`). `args` are `argc` 64-bit slots; `returns` is room for
    /// [`SRK_NATIVE_MAX_RETURNS`] slots (zeroed first, may be null).
    /// Slot encoding: `u64` / `i64` / `u32` / `i32` / `bool` / `f32` (the
    /// bits in the low 32) take one slot, a 16-byte entity handle (`lo`,
    /// then `hi`) and a `Vec3` (`bits(x) | bits(y) << 32`, then `bits(z)`)
    /// two, a pointer to memory the module owns for the duration of the
    /// call one. Returns [`SRK_NATIVE_OK`] or a `SRK_NATIVE_*` error.
    pub native: Option<
        extern "C" fn(
            ctx: *mut c_void,
            hash: u64,
            args: *const u64,
            argc: u32,
            returns: *mut u64,
        ) -> i32,
    >,
    /// The hash of the native called `name` in the loaded build's native map
    /// (`"PLAYER::GET_PLAYER_PED"`, exact spelling); 0 when the build has no
    /// such native (needs `native`).
    pub native_hash:
        Option<extern "C" fn(ctx: *mut c_void, name: *const u8, name_len: usize) -> u64>,
}

/// The argument slots of one [`SrkGameApiV1::native`] call, packed the way
/// the game's script stack holds them. A push past [`SRK_NATIVE_MAX_ARGS`]
/// is dropped.
#[derive(Clone, Copy, Debug)]
pub struct NativeArgs {
    slots: [u64; SRK_NATIVE_MAX_ARGS as usize],
    len: usize,
}

impl Default for NativeArgs {
    fn default() -> Self {
        Self::new()
    }
}

impl NativeArgs {
    pub const fn new() -> Self {
        Self {
            slots: [0; SRK_NATIVE_MAX_ARGS as usize],
            len: 0,
        }
    }

    fn push(mut self, slot: u64) -> Self {
        if self.len < self.slots.len() {
            self.slots[self.len] = slot;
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

    /// One slot: the IEEE-754 bits in the low 32.
    pub fn f32(self, v: f32) -> Self {
        self.push(u64::from(v.to_bits()))
    }

    /// Two slots: `bits(x) | bits(y) << 32`, then `bits(z)`.
    pub fn vec3(self, x: f32, y: f32, z: f32) -> Self {
        let xy = u64::from(x.to_bits()) | (u64::from(y.to_bits()) << 32);
        self.push(xy).push(u64::from(z.to_bits()))
    }

    /// One slot: a pointer to memory the module owns for the whole call.
    pub fn ptr(self, p: *const u8) -> Self {
        self.push(p as usize as u64)
    }

    /// Two slots: a 16-byte entity handle, `lo` then `hi`.
    pub fn handle(self, lo: u64, hi: u64) -> Self {
        self.push(lo).push(hi)
    }

    pub fn slots(&self) -> &[u64] {
        &self.slots[..self.len]
    }
}

/// What a native returned: the [`SRK_NATIVE_MAX_RETURNS`] slots
/// [`SrkGameApiV1::native`] filled.
#[derive(Clone, Copy, Debug, Default)]
pub struct NativeResult {
    slots: [u64; SRK_NATIVE_MAX_RETURNS as usize],
}

impl NativeResult {
    /// The result of a call that wrote `slots` (missing slots read as 0).
    pub fn from_slots(slots: &[u64]) -> Self {
        let mut out = Self::default();
        for (to, from) in out.slots.iter_mut().zip(slots) {
            *to = *from;
        }
        out
    }

    pub fn i32(&self) -> i32 {
        self.slots[0] as u32 as i32
    }

    pub fn u32(&self) -> u32 {
        self.slots[0] as u32
    }

    pub fn u64(&self) -> u64 {
        self.slots[0]
    }

    pub fn bool(&self) -> bool {
        self.slots[0] as u32 != 0
    }

    pub fn f32(&self) -> f32 {
        f32::from_bits(self.slots[0] as u32)
    }

    /// The two slots of a `Vec3` return.
    pub fn vec3(&self) -> (f32, f32, f32) {
        let xy = self.slots[0];
        (
            f32::from_bits(xy as u32),
            f32::from_bits((xy >> 32) as u32),
            f32::from_bits(self.slots[1] as u32),
        )
    }

    /// The two slots of a 16-byte entity handle return.
    pub fn handle(&self) -> (u64, u64) {
        self.handle_at(0)
    }

    /// The handle starting at slot `at` (`lo`, then `hi`): a native that
    /// returns a value before its handle (`VISE::_CREATE_RESULT`). `(0, 0)`
    /// when the handle would run past the last slot.
    pub fn handle_at(&self, at: usize) -> (u64, u64) {
        if at + 1 >= self.slots.len() {
            return (0, 0);
        }
        (self.slots[at], self.slots[at + 1])
    }
}

/// What Core gets from `srk_module_create`. Owned by the module (static or
/// heap, freed by `destroy`); the strings in it stay valid while the module
/// is loaded.
#[repr(C)]
pub struct SrkModuleV1 {
    /// `size_of::<SrkModuleV1>()`.
    pub size: u32,
    pub abi_major: u32,
    pub abi_minor: u32,
    /// Passed back to `call` / `tick` / `destroy`.
    pub instance: *mut c_void,
    /// One JavaScript call: `args` is a JSON array, the result a JSON value
    /// (NUL-terminated, valid until the next call) or "" for none.
    pub call: Option<
        extern "C" fn(
            instance: *mut c_void,
            func: *const u8,
            func_len: usize,
            args: *const u8,
            args_len: usize,
        ) -> *const u8,
    >,
    /// Per tick, while the module's app screen is up (needs `tick`).
    pub tick: Option<extern "C" fn(instance: *mut c_void, dt: f64)>,
    /// Free the instance (the module is about to be unloaded).
    pub destroy: Option<extern "C" fn(instance: *mut c_void)>,
}

/// `int srk_module_query(srk_module_info* out)`: fill `out` with the module's
/// manifest. 0 on success.
pub type SrkQueryFn = extern "C" fn(out: *mut SrkModuleInfo) -> i32;

/// `srk_module_v1* srk_module_create(const srk_host_api_v1* host)`: create the
/// instance and return its vtable, or null when it cannot start.
pub type SrkCreateFn = extern "C" fn(host: *const SrkHostApiV1) -> *mut SrkModuleV1;

/// `srk_module_v1* srk_module_create2(const srk_host_api_v1* host, const srk_game_api_v1* game)`:
/// the same, plus the game table (`game` may be null: no game access).
pub type SrkCreate2Fn =
    extern "C" fn(host: *const SrkHostApiV1, game: *const SrkGameApiV1) -> *mut SrkModuleV1;

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn native_args_pack_the_slot_encoding() {
        let p = [0u8; 4];
        let args = NativeArgs::new()
            .u32(0xDEAD_BEEF)
            .i32(-2)
            .bool(true)
            .f32(1.5)
            .vec3(1.0, -2.0, 3.5)
            .ptr(p.as_ptr())
            .handle(0x11, 0x22)
            .u64(u64::MAX);
        assert_eq!(
            args.slots(),
            &[
                0xDEAD_BEEF,
                (-2i32) as u32 as u64,
                1,
                u64::from(1.5f32.to_bits()),
                u64::from(1.0f32.to_bits()) | (u64::from((-2.0f32).to_bits()) << 32),
                u64::from(3.5f32.to_bits()),
                p.as_ptr() as usize as u64,
                0x11,
                0x22,
                u64::MAX,
            ]
        );
    }

    #[test]
    fn a_push_past_the_capacity_is_dropped() {
        let mut args = NativeArgs::new();
        for i in 0..(SRK_NATIVE_MAX_ARGS + 5) {
            args = args.u64(u64::from(i));
        }
        assert_eq!(args.slots().len(), SRK_NATIVE_MAX_ARGS as usize);
        assert_eq!(args.slots()[SRK_NATIVE_MAX_ARGS as usize - 1], u64::from(SRK_NATIVE_MAX_ARGS - 1));
    }

    #[test]
    fn native_result_decodes_each_slot_type() {
        let r = NativeResult::from_slots(&[u32::from(0.25f32.to_bits()).into(), 0, 9, 9]);
        assert_eq!(r.f32(), 0.25);
        let r = NativeResult::from_slots(&[(-5i32) as u32 as u64]);
        assert_eq!(r.i32(), -5);
        let r = NativeResult::from_slots(&[0xFFFF_FFFF]);
        assert!(r.bool());
        assert_eq!(r.u32(), 0xFFFF_FFFF);
        let xy = u64::from(1.0f32.to_bits()) | (u64::from(2.0f32.to_bits()) << 32);
        let r = NativeResult::from_slots(&[xy, u64::from(3.0f32.to_bits())]);
        assert_eq!(r.vec3(), (1.0, 2.0, 3.0));
        let r = NativeResult::from_slots(&[7, 8]);
        assert_eq!(r.handle(), (7, 8));
        let r = NativeResult::from_slots(&[2, 7, 8, 0]);
        assert_eq!(r.i32(), 2);
        assert_eq!(r.handle_at(1), (7, 8));
        assert_eq!(r.handle_at(3), (0, 0));
        // Missing slots read as 0.
        assert_eq!(NativeResult::from_slots(&[1]).handle(), (1, 0));
    }

    #[test]
    fn the_permission_bits_are_distinct_and_all_in_the_mask() {
        let bits = [
            SRK_PERM_SCREEN,
            SRK_PERM_INPUT,
            SRK_PERM_TICK,
            SRK_PERM_LOG,
            SRK_PERM_SOUND,
            SRK_PERM_NATIVE,
            SRK_PERM_UI,
        ];
        for (i, a) in bits.iter().enumerate() {
            assert!(SRK_PERM_ALL & a == *a);
            for b in &bits[i + 1..] {
                assert_eq!(a & b, 0);
            }
        }
    }
}
