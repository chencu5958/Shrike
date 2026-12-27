//! VISE host bridge: the C ABI adapter between Shrike Core and VISE
//! (`VISE-main/docs/abi.md`, `sdk/include/vise.h`).
//!
//! The C structs and constants come from [`super::abi`], which is generated
//! from the VISE headers by `tools/vise-sync` (and refreshed automatically by
//! `build.rs` when a local `VISE-main/` checkout is present). This file adds
//! the host-side helpers on top: [`ViseHost`], the plugin entry point, the
//! event bus and logging. Shrike Core only ever sees [`Host`].

pub use super::abi::*;

use shrike_core::{Capabilities, EntityId, Host, HostError, PlayerState, PoliceRole, Vec3};
use std::ffi::{c_char, c_void};
use std::sync::atomic::{AtomicPtr, Ordering};

/// ABI major version this bridge is written against.
pub const BRIDGE_ABI_MAJOR: u16 = VISE_ABI_MAJOR as u16;

/// ABI minor version this bridge is written against: 1.4 adds `register_hud`.
pub const BRIDGE_ABI_MINOR: u16 = 4;

/// Smallest `vise_host_api_v1` the bridge accepts: the table through ABI 1.4
/// (`unregister_key`). The generated struct is longer; a host that reports
/// ABI 1.4 only fills this prefix, and the bridge never touches a later slot.
pub const BRIDGE_HOST_SIZE: u32 =
    (std::mem::offset_of!(ViseHostApiV1, unregister_key) + std::mem::size_of::<usize>()) as u32;

impl ViseStrView {
    /// Borrow a Rust string as a `{data, len}` view (not null-terminated).
    pub fn new(s: &str) -> Self {
        Self {
            data: s.as_ptr() as *const c_char,
            len: s.len(),
        }
    }
}

/// `vise_draw_api_v1` through `measure_text_px` (ABI 1.8): a host draw table
/// is at least this large when `draw_text_px` is present.
pub fn draw_api_size() -> u32 {
    (std::mem::offset_of!(ViseDrawApiV1, measure_text_px) + std::mem::size_of::<usize>()) as u32
}

/// `vise_draw_api_v1` through `destroy_canvas` (ABI 1.10): a host draw table
/// is at least this large when gradients, clip rects and canvases are present.
pub fn draw_api_size_110() -> u32 {
    (std::mem::offset_of!(ViseDrawApiV1, destroy_canvas) + std::mem::size_of::<usize>()) as u32
}

/// Plugin metadata. The strings must stay valid for the life of the module:
/// string literals are the easy way.
#[derive(Clone, Copy)]
pub struct PluginMeta {
    pub name: &'static str,
    pub version: &'static str,
    pub author: &'static str,
}

/// The live VISE host, stored once at `vise_plugin_init` and reused by every
/// later call. `null` until the plugin is initialised.
static HOST: AtomicPtr<ViseHostApiV1> = AtomicPtr::new(std::ptr::null_mut());

/// The VISE host adapter. Implements [`Host`] for Shrike Core and exposes the
/// event bus and logging.
pub struct ViseHost {
    host: *const ViseHostApiV1,
    capabilities: Capabilities,
}

impl ViseHost {
    /// Validate the host table and wrap it. Returns a VISE status code.
    ///
    /// # Safety
    /// `host` must be a valid `vise_host_api_v1` pointer for the duration of
    /// the plugin's life.
    pub unsafe fn from_raw(host: *const ViseHostApiV1) -> Result<Self, i32> {
        if host.is_null() {
            return Err(VISE_ERR_INVALID_ARG);
        }
        let h = unsafe { &*host };
        if h.abi_major != BRIDGE_ABI_MAJOR {
            return Err(VISE_ERR_ABI_MISMATCH);
        }
        if h.size < BRIDGE_HOST_SIZE {
            return Err(VISE_ERR_ABI_MISMATCH);
        }
        if h.abi_minor < BRIDGE_ABI_MINOR {
            return Err(VISE_ERR_ABI_MISMATCH);
        }
        let capabilities = Capabilities {
            native_invoke: has_capability(h, "natives"),
            hooks: has_capability(h, "hooks"),
            spawn_intercept: false,
            ui: has_capability(h, "overlay") || has_capability(h, "overlay_draw"),
            input: has_capability(h, "keyboard"),
            audio: false,
            storage: false,
        };
        Ok(Self {
            host,
            capabilities,
        })
    }

    pub fn abi_minor(&self) -> u16 {
        unsafe { (*self.host).abi_minor }
    }

    /// Write one line to the VISE log.
    pub fn log(&self, level: ViseLogLevel, message: &str) {
        let h = unsafe { &*self.host };
        if let Some(log) = h.log {
            unsafe { log(h.ctx, level, ViseStrView::new(message)) };
        }
    }

    /// Broadcast a named event with a UTF-8 JSON payload (`vise.events` on the
    /// Luau side). Returns a VISE status code.
    pub fn emit(&self, name: &str, payload_json: &str) -> i32 {
        let h = unsafe { &*self.host };
        match h.emit_event {
            Some(emit) => unsafe {
                emit(
                    h.ctx,
                    ViseStrView::new(name),
                    ViseStrView::new(payload_json),
                    VISE_EVENT_EMIT_NONE,
                )
            },
            None => VISE_ERR_NOT_SUPPORTED,
        }
    }

    /// Subscribe to a named host event (or `"*"` for all of them).
    pub fn subscribe(&self, name: &str, callback: ViseEventFn, user: *mut c_void) -> i32 {
        let h = unsafe { &*self.host };
        match h.subscribe_event {
            Some(subscribe) => {
                let mut handle = ViseHandle::default();
                unsafe { subscribe(h.ctx, ViseStrView::new(name), callback, user, &mut handle) }
            }
            None => VISE_ERR_NOT_SUPPORTED,
        }
    }

    /// Register a per-frame 2D overlay draw callback ("overlay_draw" capability).
    /// Runs on the overlay render thread; it must not call natives.
    pub fn register_hud(&self, callback: ViseHudFn, user: *mut c_void) -> i32 {
        let h = unsafe { &*self.host };
        match h.register_hud {
            Some(register) => {
                let mut handle = ViseHandle::default();
                unsafe { register(h.ctx, callback, user, &mut handle) }
            }
            None => VISE_ERR_NOT_SUPPORTED,
        }
    }

    /// Ask the host whether a capability is live.
    pub fn capability(&self, name: &str) -> bool {
        has_capability(unsafe { &*self.host }, name)
    }
}

fn has_capability(h: &ViseHostApiV1, name: &str) -> bool {
    match h.query_capability {
        Some(query) => {
            let mut present: i32 = 0;
            let status = unsafe { query(h.ctx, ViseStrView::new(name), &mut present) };
            status == VISE_OK && present != 0
        }
        None => false,
    }
}

impl Host for ViseHost {
    fn capabilities(&self) -> Capabilities {
        self.capabilities
    }

    // The native-backed methods are filled in by the next step (the VISE
    // adapter has `invoke_native`; wiring the wanted level, spawning and line
    // of sight is host work, not Core work). Until then they fail cleanly.
    fn player(&self) -> PlayerState {
        PlayerState::default()
    }

    fn set_wanted(&mut self, _level: u32) -> Result<(), HostError> {
        Err(HostError::Unsupported("set_wanted"))
    }

    fn spawn_police(&mut self, _role: PoliceRole, _target: Vec3) -> Result<EntityId, HostError> {
        Err(HostError::Unsupported("spawn_police"))
    }

    fn despawn(&mut self, _id: EntityId) {}

    fn unit_position(&self, _id: EntityId) -> Option<Vec3> {
        None
    }

    fn officer_has_los(&self, _id: EntityId, _at: Vec3) -> bool {
        false
    }
}

/// Fill `vise_plugin_info_v1` and register the tick callback.
///
/// Returns a VISE status code. On success the host table is remembered in
/// [`HOST`] for the rest of the process.
///
/// # Safety
/// `host` and `info` must be valid pointers supplied by VISE.
pub unsafe fn init_plugin(
    host: *const ViseHostApiV1,
    info: *mut VisePluginInfoV1,
    meta: PluginMeta,
    tick: ViseTickFn,
    user: *mut c_void,
) -> i32 {
    if host.is_null() || info.is_null() {
        return VISE_ERR_INVALID_ARG;
    }
    let h = unsafe { &*host };
    if h.abi_major != BRIDGE_ABI_MAJOR {
        return VISE_ERR_ABI_MISMATCH;
    }
    if h.size < BRIDGE_HOST_SIZE || h.abi_minor < BRIDGE_ABI_MINOR {
        return VISE_ERR_ABI_MISMATCH;
    }

    let i = unsafe { &mut *info };
    i.size = std::mem::size_of::<VisePluginInfoV1>() as u32;
    i.abi_major = BRIDGE_ABI_MAJOR;
    i.abi_minor = BRIDGE_ABI_MINOR;
    i.name = ViseStrView::new(meta.name);
    i.version = ViseStrView::new(meta.version);
    i.author = ViseStrView::new(meta.author);

    HOST.store(host as *mut ViseHostApiV1, Ordering::Release);

    match h.register_tick {
        Some(register) => {
            let mut handle = ViseHandle::default();
            unsafe { register(h.ctx, tick, user, &mut handle) }
        }
        None => VISE_ERR_NOT_SUPPORTED,
    }
}

/// The host table stored at init, if any.
pub fn host_ptr() -> *mut ViseHostApiV1 {
    HOST.load(Ordering::Acquire)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::atomic::AtomicU32;

    static TICK_REGISTERED: AtomicU32 = AtomicU32::new(0);
    static LAST_EMIT: AtomicU32 = AtomicU32::new(0);

    unsafe extern "C" fn fake_tick(_user: *mut c_void, _dt: f64) {}

    unsafe extern "C" fn fake_register_tick(
        _ctx: *mut c_void,
        _f: ViseTickFn,
        _user: *mut c_void,
        out: *mut ViseHandle,
    ) -> i32 {
        TICK_REGISTERED.fetch_add(1, Ordering::SeqCst);
        unsafe {
            (*out).id = 7;
            (*out).generation = 1;
        }
        VISE_OK
    }

    unsafe extern "C" fn fake_emit(
        _ctx: *mut c_void,
        name: ViseStrView,
        payload: ViseStrView,
        _flags: u32,
    ) -> i32 {
        let n = unsafe { std::slice::from_raw_parts(name.data as *const u8, name.len) };
        let p = unsafe { std::slice::from_raw_parts(payload.data as *const u8, payload.len) };
        if n == b"shrike.hello" && p == br#"{"text":"Hello World"}"# {
            LAST_EMIT.store(1, Ordering::SeqCst);
        }
        VISE_OK
    }

    fn fake_host(minor: u16) -> ViseHostApiV1 {
        ViseHostApiV1 {
            size: std::mem::size_of::<ViseHostApiV1>() as u32,
            abi_major: BRIDGE_ABI_MAJOR,
            abi_minor: minor,
            register_tick: Some(fake_register_tick),
            emit_event: Some(fake_emit),
            ..Default::default()
        }
    }

    fn info() -> VisePluginInfoV1 {
        VisePluginInfoV1 {
            name: ViseStrView::new(""),
            version: ViseStrView::new(""),
            author: ViseStrView::new(""),
            ..Default::default()
        }
    }

    #[test]
    fn init_fills_info_and_registers_tick() {
        let host = fake_host(4);
        let mut i = info();
        let meta = PluginMeta {
            name: "test",
            version: "0.1.0",
            author: "t",
        };
        let status = unsafe { init_plugin(&host, &mut i, meta, fake_tick, std::ptr::null_mut()) };
        assert_eq!(status, VISE_OK);
        assert_eq!(i.abi_major, 1);
        assert_eq!(i.abi_minor, 4);
        let name = unsafe { std::slice::from_raw_parts(i.name.data as *const u8, i.name.len) };
        assert_eq!(name, b"test");
        assert!(TICK_REGISTERED.load(Ordering::SeqCst) >= 1);
    }

    #[test]
    fn rejects_older_host() {
        let host = fake_host(3);
        let mut i = info();
        let meta = PluginMeta {
            name: "test",
            version: "0.1.0",
            author: "t",
        };
        let status = unsafe { init_plugin(&host, &mut i, meta, fake_tick, std::ptr::null_mut()) };
        assert_eq!(status, VISE_ERR_ABI_MISMATCH);
    }

    #[test]
    fn rejects_a_short_table() {
        let mut host = fake_host(4);
        host.size = BRIDGE_HOST_SIZE - 8;
        let mut i = info();
        let meta = PluginMeta {
            name: "test",
            version: "0.1.0",
            author: "t",
        };
        let status = unsafe { init_plugin(&host, &mut i, meta, fake_tick, std::ptr::null_mut()) };
        assert_eq!(status, VISE_ERR_ABI_MISMATCH);
    }

    #[test]
    fn emit_round_trips_through_the_host_table() {
        let host = fake_host(4);
        let h = unsafe { ViseHost::from_raw(&host) }.expect("host validates");
        assert_eq!(h.abi_minor(), 4);
        assert_eq!(h.emit("shrike.hello", r#"{"text":"Hello World"}"#), VISE_OK);
        assert_eq!(LAST_EMIT.load(Ordering::SeqCst), 1);
    }
}
