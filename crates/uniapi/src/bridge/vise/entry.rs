//! Plugin entry: the `vise_plugin_init` handshake and the tick / event dispatch.
//!
//! The host-facing callbacks (`on_tick`, `on_event`) live here, so a loader
//! plugin crate only needs a one-line `vise_plugin_init` export that calls
//! [`init`] with its glue (plugin type, metadata, subscribed events).

use super::host::{
    self, PluginMeta, ViseHost, ViseHostApiV1, VisePluginInfoV1, ViseStrView, VISE_LOG_INFO,
    VISE_OK,
};
use std::ffi::c_void;
use std::sync::Mutex;

/// What the host calls back into.
pub trait VisePlugin: Send {
    /// Called on every script tick with the frame time in seconds.
    fn tick(&mut self, dt: f64, host: &ViseHost);
    /// Called for every subscribed host event (`name` + JSON payload).
    fn event(&mut self, name: &str, payload_json: &str, host: &ViseHost);
}

/// The running plugin. VISE calls the tick / event callbacks on the script
/// tick thread and `vise_plugin_init` on the loader thread, so the state is
/// shared across threads rather than thread-local.
static PLUGIN: Mutex<Option<Box<dyn VisePlugin>>> = Mutex::new(None);

fn dispatch(f: impl FnOnce(&mut dyn VisePlugin, &ViseHost)) {
    let mut guard = match PLUGIN.lock() {
        Ok(guard) => guard,
        Err(_) => return,
    };
    let Some(plugin) = guard.as_mut() else { return };
    let host = match unsafe { ViseHost::from_raw(host::host_ptr()) } {
        Ok(host) => host,
        Err(_) => return,
    };
    f(plugin.as_mut(), &host);
}

unsafe extern "C" fn on_tick(_user: *mut c_void, dt: f64) {
    dispatch(|plugin, host| plugin.tick(dt, host));
}

unsafe extern "C" fn on_event(_user: *mut c_void, name: ViseStrView, payload: ViseStrView) {
    // The host owns both views for the duration of the call.
    let name = unsafe { view(name) };
    let payload = unsafe { view(payload) };
    dispatch(|plugin, host| plugin.event(name, payload, host));
}

/// Borrow a host string view as UTF-8 (`""` when empty or not UTF-8).
unsafe fn view(v: ViseStrView) -> &'static str {
    if v.data.is_null() || v.len == 0 {
        return "";
    }
    std::str::from_utf8(unsafe { std::slice::from_raw_parts(v.data as *const u8, v.len) })
        .unwrap_or("")
}

/// Fill `vise_plugin_info_v1`, register the tick callback, subscribe to
/// `events` and install the plugin returned by `create`.
///
/// # Safety
/// `host` and `info` must be the pointers VISE passed to `vise_plugin_init`;
/// `create` is called once.
pub unsafe fn init<P: VisePlugin + 'static>(
    host: *const ViseHostApiV1,
    info: *mut VisePluginInfoV1,
    meta: PluginMeta,
    events: &[&str],
    create: impl FnOnce(ViseHost) -> P,
) -> i32 {
    let status = unsafe { host::init_plugin(host, info, meta, on_tick, std::ptr::null_mut()) };
    if status != VISE_OK {
        return status;
    }
    let host = match unsafe { ViseHost::from_raw(host) } {
        Ok(host) => host,
        Err(code) => return code,
    };
    host.log(
        VISE_LOG_INFO,
        &format!(
            "{} {} loaded (VISE ABI 1.{} bridge)",
            meta.name,
            meta.version,
            host.abi_minor()
        ),
    );
    for name in events {
        let status = host.subscribe(name, on_event, std::ptr::null_mut());
        if status != VISE_OK {
            host.log(VISE_LOG_INFO, &format!("subscribe {name} failed: {status}"));
        }
    }
    let plugin = create(host);
    if let Ok(mut guard) = PLUGIN.lock() {
        *guard = Some(Box::new(plugin));
    }
    VISE_OK
}
