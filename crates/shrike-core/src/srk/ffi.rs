//! The host table a DLL module sees (`srk_abi::SrkHostApiV1`): one function
//! per service on [`SrkContext`].
//!
//! The module's `ctx` pointer is a [`HostState`] holding the context of the
//! call in progress: Core sets it before every `call` / `tick` and clears it
//! after, so a module can only ever reach the context of the call it is in
//! the middle of. Every function checks the permission it needs; a refusal
//! is logged once per call.

use std::ffi::c_void;
use std::sync::atomic::{AtomicPtr, Ordering};

use srk_abi::{
    SRK_ABI_MAJOR, SRK_ABI_MINOR, SRK_SOUND_CLOSE, SRK_SOUND_PAUSE, SRK_SOUND_RESUME,
    SRK_SOUND_STOP, SRK_SOUND_TOGGLE, SRK_NATIVE_INVALID, SRK_NATIVE_MAX_ARGS,
    SRK_NATIVE_MAX_RETURNS, SRK_NATIVE_UNAVAILABLE, SrkGameApiV1, SrkHostApiV1,
};

use super::{SoundOp, SrkContext};

/// The largest frame `present` accepts (8192 x 2048 RGBA).
const MAX_FRAME_BYTES: usize = 8192 * 2048 * 4;

/// Where the host functions find the context of the call in progress.
pub struct HostState {
    current: AtomicPtr<SrkContext<'static>>,
}

impl HostState {
    pub fn new() -> Self {
        Self {
            current: AtomicPtr::new(std::ptr::null_mut()),
        }
    }

    /// Make `ctx` current until [`Self::clear`].
    pub fn set(&self, ctx: &mut SrkContext<'_>) {
        let p = ctx as *mut SrkContext<'_> as *mut SrkContext<'static>;
        self.current.store(p, Ordering::Relaxed);
    }

    pub fn clear(&self) {
        self.current.store(std::ptr::null_mut(), Ordering::Relaxed);
    }
}

/// The host table for a module whose state is `state`. Every function is
/// present; the permission check happens inside.
pub fn host_api(state: &HostState) -> SrkHostApiV1 {
    SrkHostApiV1 {
        size: std::mem::size_of::<SrkHostApiV1>() as u32,
        abi_major: SRK_ABI_MAJOR,
        abi_minor: SRK_ABI_MINOR,
        ctx: state as *const HostState as *mut c_void,
        log: Some(host_log),
        present: Some(host_present),
        draw: Some(host_draw),
        held_keys: Some(host_held_keys),
        resolve_asset: Some(host_resolve_asset),
        now: Some(host_now),
        paused: Some(host_paused),
        frame_gen: Some(host_frame_gen),
        frame_uploaded: Some(host_frame_uploaded),
        active_app: Some(host_active_app),
        sound_open: Some(host_sound_open),
        sound_control: Some(host_sound_control),
        sound_state: Some(host_sound_state),
    }
}

/// Run `f` with the context of the call in progress, when there is one.
fn with<R>(host: *mut c_void, f: impl FnOnce(&mut SrkContext<'static>) -> R) -> Option<R> {
    if host.is_null() {
        return None;
    }
    let state = unsafe { &*(host as *const HostState) };
    let p = state.current.load(Ordering::Relaxed);
    if p.is_null() {
        return None;
    }
    Some(f(unsafe { &mut *p }))
}

/// A UTF-8 view the module handed over: `None` for a null pointer or
/// invalid UTF-8.
unsafe fn view<'a>(data: *const u8, len: usize) -> Option<&'a str> {
    if data.is_null() {
        return None;
    }
    std::str::from_utf8(unsafe { std::slice::from_raw_parts(data, len) }).ok()
}

extern "C" fn host_log(host: *mut c_void, msg: *const u8, len: usize) {
    let Some(msg) = (unsafe { view(msg, len) }) else {
        return;
    };
    with(host, |ctx| ctx.log(msg));
}

extern "C" fn host_present(host: *mut c_void, w: u32, h: u32, rgba: *const u8, len: usize) -> i32 {
    let Some(expected) = (w as usize)
        .checked_mul(h as usize)
        .and_then(|n| n.checked_mul(4))
    else {
        return 0;
    };
    if rgba.is_null() || expected != len || expected > MAX_FRAME_BYTES {
        return 0;
    }
    let px = unsafe { std::slice::from_raw_parts(rgba, len) };
    with(host, |ctx| ctx.present(w, h, px)).unwrap_or(false) as i32
}

extern "C" fn host_draw(host: *mut c_void, x: f32, y: f32, w: f32, h: f32, alpha: f32) -> i32 {
    with(host, |ctx| ctx.draw(x, y, w, h, alpha)).unwrap_or(false) as i32
}

extern "C" fn host_held_keys(host: *mut c_void, out: *mut u32, cap: u32) -> u32 {
    if out.is_null() {
        return 0;
    }
    with(host, |ctx| {
        let keys = ctx.held_keys();
        let n = keys.len().min(cap as usize);
        for (i, k) in keys.iter().take(n).enumerate() {
            unsafe { *out.add(i) = *k };
        }
        n as u32
    })
    .unwrap_or(0)
}

extern "C" fn host_resolve_asset(host: *mut c_void, file: *const u8, file_len: usize) -> *const u8 {
    let Some(file) = (unsafe { view(file, file_len) }) else {
        return std::ptr::null();
    };
    with(host, |ctx| match ctx.resolve_asset(file) {
        Some(path) => ctx.reply_ptr(&path.to_string_lossy()),
        None => std::ptr::null(),
    })
    .unwrap_or(std::ptr::null())
}

extern "C" fn host_now(host: *mut c_void) -> f64 {
    with(host, |ctx| ctx.now()).unwrap_or(0.0)
}

extern "C" fn host_paused(host: *mut c_void) -> i32 {
    with(host, |ctx| ctx.paused()).unwrap_or(false) as i32
}

extern "C" fn host_frame_gen(host: *mut c_void) -> u64 {
    with(host, |ctx| ctx.frame_gen()).unwrap_or(0)
}

extern "C" fn host_frame_uploaded(host: *mut c_void) -> u64 {
    with(host, |ctx| ctx.frame_uploaded()).unwrap_or(0)
}

extern "C" fn host_active_app(host: *mut c_void) -> *const u8 {
    with(host, |ctx| match ctx.active_app() {
        Some(app) => ctx.reply_ptr(&app),
        None => std::ptr::null(),
    })
    .unwrap_or(std::ptr::null())
}

extern "C" fn host_sound_open(
    host: *mut c_void,
    id: *const u8,
    id_len: usize,
    file: *const u8,
    file_len: usize,
) -> f64 {
    let (Some(id), Some(file)) = (unsafe { view(id, id_len) }, unsafe { view(file, file_len) })
    else {
        return -1.0;
    };
    with(host, |ctx| ctx.sound_open(id, file).unwrap_or(-1.0)).unwrap_or(-1.0)
}

extern "C" fn host_sound_control(host: *mut c_void, op: u32) -> i32 {
    let op = match op {
        SRK_SOUND_PAUSE => SoundOp::Pause,
        SRK_SOUND_RESUME => SoundOp::Resume,
        SRK_SOUND_TOGGLE => SoundOp::Toggle,
        SRK_SOUND_STOP => SoundOp::Stop,
        SRK_SOUND_CLOSE => SoundOp::Close,
        _ => return 0,
    };
    with(host, |ctx| ctx.sound_control(op)).unwrap_or(false) as i32
}

extern "C" fn host_sound_state(
    host: *mut c_void,
    playing: *mut i32,
    position: *mut f64,
    duration: *mut f64,
) {
    let Some(Some((p, pos, dur))) = with(host, |ctx| ctx.sound_state()) else {
        return;
    };
    unsafe {
        if !playing.is_null() {
            *playing = p as i32;
        }
        if !position.is_null() {
            *position = pos;
        }
        if !duration.is_null() {
            *duration = dur;
        }
    }
}

/// The game table for a module whose state is `state`: the same `ctx` as the
/// host table, so every function reads the context of the call in progress.
/// The table is the game's native surface only (`native` / `native_hash`),
/// each call gated by the module's `native` permission.
pub fn game_api(state: &HostState) -> SrkGameApiV1 {
    SrkGameApiV1 {
        size: std::mem::size_of::<SrkGameApiV1>() as u32,
        abi_major: SRK_ABI_MAJOR,
        abi_minor: SRK_ABI_MINOR,
        ctx: state as *const HostState as *mut c_void,
        native: Some(game_native),
        native_hash: Some(game_native_hash),
    }
}

extern "C" fn game_native(
    host: *mut c_void,
    hash: u64,
    args: *const u64,
    argc: u32,
    returns: *mut u64,
) -> i32 {
    if argc > SRK_NATIVE_MAX_ARGS || (argc > 0 && args.is_null()) {
        return SRK_NATIVE_INVALID;
    }
    let args: &[u64] = if argc == 0 {
        &[]
    } else {
        unsafe { std::slice::from_raw_parts(args, argc as usize) }
    };
    let mut out = [0u64; SRK_NATIVE_MAX_RETURNS as usize];
    let status = with(host, |ctx| ctx.game_native(hash, args, &mut out))
        .unwrap_or(SRK_NATIVE_UNAVAILABLE);
    if !returns.is_null() {
        for (i, slot) in out.iter().enumerate() {
            unsafe { returns.add(i).write(*slot) };
        }
    }
    status
}

extern "C" fn game_native_hash(host: *mut c_void, name: *const u8, name_len: usize) -> u64 {
    let Some(name) = (unsafe { view(name, name_len) }) else {
        return 0;
    };
    with(host, |ctx| ctx.game_native_hash(name).unwrap_or(0)).unwrap_or(0)
}
