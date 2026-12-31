//! The Shrike 911 SRK module: the 911 dispatch core as a native capability
//! of Core, not a part of Core — a DLL Core loads from the package's
//! `modules/shrike-911/` folder (`srk_shrike_911.dll` + `srk.json`), never
//! compiled in.
//!
//! - [`core`] is the dispatch core itself: response scenes, units, the 911
//!   call state machine, the switch set and the clock. Written from scratch
//!   for Shrike-NextGen (clean-room): nothing in this crate is taken from
//!   the old Shrike 2.x Luau mod, which is GPL-3.0 licensed.
//! - [`module`] is the SRK module: those functions behind
//!   `shrike.srk["shrike-911"].state/dial/choose/hangup/dispatch/set/reset/advance`.
//!
//! The phone app `shrike-911` (TypeScript) is the screen: it draws the
//! scenes, units and call pages, and calls this module for every state
//! change. Without the module (browser preview, a package that does not
//! ship it) the app falls back to its own mock of the same model.
//!
//! This file is the C ABI surface (`srk_abi`): `srk_module_query` says what
//! the module is, `srk_module_create` builds the instance Core calls.

pub mod core;
mod link;
mod module;
mod natives;
mod world;

pub use core::{CallState, Dispatch, Status, Unit};
pub use module::{APP, DispatchModule, FUNCTIONS, ID, PERMISSIONS};

use std::ffi::c_void;
use std::panic::{AssertUnwindSafe, catch_unwind};
use std::sync::atomic::{AtomicBool, Ordering};

use srk_abi::*;

/// The function names as `SrkStr` views of `'static` literals.
struct Names([SrkStr; FUNCTIONS.len()]);

// SAFETY: the views only point at static string literals; nothing is written.
unsafe impl Sync for Names {}

static FUNCTION_NAMES: Names = Names([
    SrkStr::from_str(FUNCTIONS[0]),
    SrkStr::from_str(FUNCTIONS[1]),
    SrkStr::from_str(FUNCTIONS[2]),
    SrkStr::from_str(FUNCTIONS[3]),
    SrkStr::from_str(FUNCTIONS[4]),
    SrkStr::from_str(FUNCTIONS[5]),
    SrkStr::from_str(FUNCTIONS[6]),
    SrkStr::from_str(FUNCTIONS[7]),
    SrkStr::from_str(FUNCTIONS[8]),
]);

/// Set when a call panicked once: Core's log gets one line, not one per tick.
static PANICKED: AtomicBool = AtomicBool::new(false);

fn note_panic(what: &str, payload: Option<&(dyn std::any::Any + Send)>) {
    if PANICKED.swap(true, Ordering::Relaxed) {
        return;
    }
    let msg = payload
        .and_then(|p| {
            p.downcast_ref::<&str>()
                .copied()
                .or_else(|| p.downcast_ref::<String>().map(String::as_str))
        })
        .unwrap_or("unknown");
    eprintln!("srk-shrike-911: {what} panicked: {msg}");
}

fn str_at<'a>(data: *const u8, len: usize) -> Option<&'a str> {
    if data.is_null() {
        return None;
    }
    std::str::from_utf8(unsafe { std::slice::from_raw_parts(data, len) }).ok()
}

/// `int srk_module_query(srk_module_info* out)`: what the module is. The
/// manifest `srk.json` must say exactly the same.
#[unsafe(no_mangle)]
pub extern "C" fn srk_module_query(out: *mut SrkModuleInfo) -> i32 {
    if out.is_null() {
        return -1;
    }
    let info = SrkModuleInfo {
        size: std::mem::size_of::<SrkModuleInfo>() as u32,
        abi_major: SRK_ABI_MAJOR,
        abi_minor: SRK_ABI_MINOR,
        id: SrkStr::from_str(ID),
        app: SrkStr::from_str(APP),
        permissions: PERMISSIONS,
        functions: FUNCTION_NAMES.0.as_ptr(),
        function_count: FUNCTION_NAMES.0.len() as u32,
        _pad: 0,
    };
    unsafe { out.write(info) };
    0
}

/// `srk_module_v1* srk_module_create(const srk_host_api_v1* host)`: one
/// instance, or null when the host is not something this module understands.
#[unsafe(no_mangle)]
pub extern "C" fn srk_module_create(host: *const SrkHostApiV1) -> *mut SrkModuleV1 {
    create(host, std::ptr::null())
}

/// `srk_module_v1* srk_module_create2(const srk_host_api_v1* host, const srk_game_api_v1* game)`:
/// the same, plus the host's game table (`game` may be null: no game access).
#[unsafe(no_mangle)]
pub extern "C" fn srk_module_create2(
    host: *const SrkHostApiV1,
    game: *const SrkGameApiV1,
) -> *mut SrkModuleV1 {
    create(host, game)
}

fn create(host: *const SrkHostApiV1, game: *const SrkGameApiV1) -> *mut SrkModuleV1 {
    if host.is_null() {
        return std::ptr::null_mut();
    }
    let host = unsafe { *host };
    if host.size < std::mem::size_of::<SrkHostApiV1>() as u32 || host.abi_major != SRK_ABI_MAJOR {
        return std::ptr::null_mut();
    }
    let instance = Box::into_raw(Box::new(DispatchModule::new(host, game)));
    let api = SrkModuleV1 {
        size: std::mem::size_of::<SrkModuleV1>() as u32,
        abi_major: SRK_ABI_MAJOR,
        abi_minor: SRK_ABI_MINOR,
        instance: instance as *mut c_void,
        call: Some(dispatch_call),
        tick: None,
        destroy: Some(dispatch_destroy),
    };
    Box::into_raw(Box::new(api))
}

extern "C" fn dispatch_call(
    instance: *mut c_void,
    func: *const u8,
    func_len: usize,
    args: *const u8,
    args_len: usize,
) -> *const u8 {
    let Some(func) = str_at(func, func_len) else {
        return std::ptr::null();
    };
    let args = str_at(args, args_len).unwrap_or("[]");
    catch_unwind(AssertUnwindSafe(|| {
        if instance.is_null() {
            return std::ptr::null();
        }
        let module = unsafe { &mut *(instance as *mut DispatchModule) };
        module.call(func, args)
    }))
    .unwrap_or_else(|payload| {
        note_panic(func, Some(&*payload));
        std::ptr::null()
    })
}

extern "C" fn dispatch_destroy(instance: *mut c_void) {
    if instance.is_null() {
        return;
    }
    drop(unsafe { Box::from_raw(instance as *mut DispatchModule) });
}
