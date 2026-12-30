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
pub const SRK_ABI_MINOR: u32 = 0;

/// The exported symbols a module DLL must provide.
pub const QUERY_SYMBOL: &str = "srk_module_query";
pub const CREATE_SYMBOL: &str = "srk_module_create";

/// Permission bits: what a module may ask Core for. A permission the module
/// did not declare is refused by Core (the host function returns 0 / the
/// service does nothing, and a log line says so).
pub const SRK_PERM_SCREEN: u32 = 1 << 0;
pub const SRK_PERM_INPUT: u32 = 1 << 1;
pub const SRK_PERM_TICK: u32 = 1 << 2;
pub const SRK_PERM_LOG: u32 = 1 << 3;
pub const SRK_PERM_SOUND: u32 = 1 << 4;
/// Every permission there is (what a manifest may grant).
pub const SRK_PERM_ALL: u32 = SRK_PERM_SCREEN | SRK_PERM_INPUT | SRK_PERM_TICK | SRK_PERM_LOG | SRK_PERM_SOUND;

/// `host.sound_control` ops.
pub const SRK_SOUND_PAUSE: u32 = 0;
pub const SRK_SOUND_RESUME: u32 = 1;
pub const SRK_SOUND_TOGGLE: u32 = 2;
pub const SRK_SOUND_STOP: u32 = 3;
pub const SRK_SOUND_CLOSE: u32 = 4;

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
