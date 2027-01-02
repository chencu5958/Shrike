//! The host table a DLL module sees (`srk_abi::SrkHostApiV1`): one function
//! per service on [`SrkContext`].
//!
//! The module's `ctx` pointer is a [`HostState`] holding the context of the
//! call in progress: Core sets it before every `call` / `tick` and clears it
//! after, so a module can only ever reach the context of the call it is in
//! the middle of. Every function checks the permission it needs; a refusal
//! is logged once per call.

use std::cell::Cell;
use std::ffi::c_void;
use std::panic::{AssertUnwindSafe, catch_unwind};
use std::sync::atomic::{AtomicBool, Ordering};

use srk_abi::{
    SRK_ABI_MAJOR, SRK_ABI_MINOR, SRK_SOUND_CLOSE, SRK_SOUND_PAUSE, SRK_SOUND_RESUME,
    SRK_SOUND_STOP, SRK_SOUND_TOGGLE, SRK_UI_FAILED, SRK_UI_OK, SRK_UI_UNAVAILABLE,
    SRK_NATIVE_INVALID,
    SRK_NATIVE_MAX_ARGS, SRK_NATIVE_MAX_RETURNS, SRK_NATIVE_UNAVAILABLE, SrkGameApiV1,
    SrkHostApiV1,
};

use super::{SoundOp, SrkContext};

/// The largest frame `present` accepts (8192 x 2048 RGBA).
const MAX_FRAME_BYTES: usize = 8192 * 2048 * 4;

/// Where the host functions find the context of the call in progress: a
/// thread-local slot holding `(the state that set it, the context)`. Only
/// the thread that entered the call sees it, and only until it leaves: a
/// module that calls a host function from a thread of its own (or after its
/// call returned) gets the default answer instead of another thread's
/// context, and a stale or made-up `ctx` pointer is never dereferenced.
pub struct HostState {
    _private: (),
}

/// The context this thread had current before [`HostState::set`].
pub struct Prev {
    host: *const HostState,
    ctx: *mut SrkContext<'static>,
}

thread_local! {
    static CALL: Cell<(*const HostState, *mut SrkContext<'static>)> =
        const { Cell::new((std::ptr::null(), std::ptr::null_mut())) };
}

/// Set when a host call panicked inside Core once: the log gets one line.
static HOST_PANICKED: AtomicBool = AtomicBool::new(false);

impl HostState {
    pub fn new() -> Self {
        Self { _private: () }
    }

    /// Make `ctx` current on this thread until [`Self::clear`].
    pub fn set(&self, ctx: &mut SrkContext<'_>) -> Prev {
        let p = ctx as *mut SrkContext<'_> as *mut SrkContext<'static>;
        let host = self as *const HostState;
        let prev = CALL.with(|c| c.replace((host, p)));
        Prev {
            host: prev.0,
            ctx: prev.1,
        }
    }

    /// Take `ctx` back out of the slot, restoring what was there before.
    pub fn clear(&self, prev: Prev) {
        CALL.with(|c| c.set((prev.host, prev.ctx)));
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
        radio_station_add: Some(host_radio_station_add),
        radio_station_remove: Some(host_radio_station_remove),
        radio_tile_set: Some(host_radio_tile_set),
    }
}

/// Run `f` with the context of the call in progress on this thread, when
/// there is one. A panic inside Core's own host code is caught here: it must
/// not unwind across the ABI boundary into the module (that aborts the
/// game), so the caller gets its default answer instead.
fn with<R>(host: *mut c_void, f: impl FnOnce(&mut SrkContext<'static>) -> R) -> Option<R> {
    if host.is_null() {
        return None;
    }
    let host = host as *const HostState;
    let ctx = CALL.with(|c| {
        let (h, p) = c.get();
        if h == host {
            p
        } else {
            std::ptr::null_mut()
        }
    });
    if ctx.is_null() {
        return None;
    }
    match catch_unwind(AssertUnwindSafe(|| f(unsafe { &mut *ctx }))) {
        Ok(v) => Some(v),
        Err(_) => {
            if !HOST_PANICKED.swap(true, Ordering::Relaxed) {
                eprintln!("srk: a host call panicked inside Core; the module got the default answer");
            }
            None
        }
    }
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

extern "C" fn host_radio_station_add(
    host: *mut c_void,
    label: *const u8,
    label_len: usize,
    icon_key: u64,
    out_id: *mut u32,
) -> i32 {
    if out_id.is_null() {
        return SRK_UI_FAILED;
    }
    let Some(label) = (unsafe { view(label, label_len) }) else {
        return SRK_UI_FAILED;
    };
    with(host, |ctx| match ctx.radio_station_add(label, icon_key) {
        Ok(id) => {
            unsafe { *out_id = id };
            SRK_UI_OK
        }
        Err(code) => code,
    })
    .unwrap_or(SRK_UI_UNAVAILABLE)
}

extern "C" fn host_radio_station_remove(host: *mut c_void, id: u32) -> i32 {
    with(host, |ctx| ctx.radio_station_remove(id)).unwrap_or(SRK_UI_UNAVAILABLE)
}

extern "C" fn host_radio_tile_set(host: *mut c_void, id: u32, icon_key: u64) -> i32 {
    with(host, |ctx| ctx.radio_tile_set(id, icon_key)).unwrap_or(SRK_UI_UNAVAILABLE)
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

#[cfg(test)]
mod tests {
    use super::*;
    use crate::phone::PhoneShared;
    use crate::srk::{SrkContext, SrkFrame, SrkPermission};
    use std::sync::Arc;

    fn ctx<'a>(
        phone: &'a Arc<PhoneShared>,
        ui: &'a crate::ui::SharedUi,
        frame: &'a mut SrkFrame,
        logs: &'a mut Vec<String>,
        allowed: &'a [SrkPermission],
    ) -> SrkContext<'a> {
        SrkContext::for_test(phone, ui, frame, "m", allowed, logs)
    }

    #[test]
    fn the_call_context_is_only_visible_on_the_thread_that_set_it() {
        let phone = Arc::new(PhoneShared::new());
        let ui = crate::ui::shared();
        let mut frame = SrkFrame::default();
        let mut logs = Vec::new();
        let allowed: [SrkPermission; 0] = [];
        let mut c = ctx(&phone, &ui, &mut frame, &mut logs, &allowed);
        let state = HostState::new();
        let prev = state.set(&mut c);
        let host = &state as *const HostState as *mut c_void;
        assert_eq!(with(host, |c| c.id().to_string()), Some("m".to_string()));

        // A thread of the module's own gets the default answer, not this
        // thread's context.
        let addr = host as usize;
        let seen = std::thread::scope(|s| {
            s.spawn(move || with(addr as *mut c_void, |c| c.id().to_string()))
                .join()
                .unwrap()
        });
        assert_eq!(seen, None);

        // After the call the context is gone: a late host call gets nothing.
        state.clear(prev);
        assert_eq!(with(host, |c| c.id().to_string()), None);
        // A pointer that was never set is never dereferenced.
        let other = HostState::new();
        assert_eq!(
            with(&other as *const HostState as *mut c_void, |c| c.id().to_string()),
            None
        );
        drop(c);
    }

    #[test]
    fn a_panic_inside_a_host_callback_answers_with_the_default() {
        let phone = Arc::new(PhoneShared::new());
        let ui = crate::ui::shared();
        let mut frame = SrkFrame::default();
        let mut logs = Vec::new();
        let allowed: [SrkPermission; 0] = [];
        let mut c = ctx(&phone, &ui, &mut frame, &mut logs, &allowed);
        let state = HostState::new();
        let prev = state.set(&mut c);
        let host = &state as *const HostState as *mut c_void;

        let out: Option<u32> = with(host, |_| -> u32 { panic!("boom in Core") });
        assert_eq!(out, None);
        // The context is still current and usable after the panic.
        assert_eq!(with(host, |c| c.id().to_string()), Some("m".to_string()));

        state.clear(prev);
        drop(c);
    }
}
