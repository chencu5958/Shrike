//! The external bridge surface of the Shrike app bus: a handful of thin C
//! exports in `shrike_core.asi` so that VISE plugins and Luau scripts can read
//! Shrike's state (`shrike_bus_get` / `shrike_bus_poll`) and write their own
//! `vise.*` topics (`shrike_bus_publish` / `shrike_bus_emit`) without ever
//! touching the bus itself.
//!
//! Rules (the same bus, the same limits as inside Shrike):
//! - Read: only the whitelisted topics (`shrike.*`, `music.*` and whatever an
//!   extension exposes with `"bus": {"expose": [...]}` in its manifest).
//! - Write: only `vise.*` topics; anything else is refused. Values are JSON
//!   strings up to 16 KiB; publish replaces the slot, emit is a one-shot event.
//! - Everything crosses as UTF-8 JSON text in caller buffers; no pointers or
//!   handles are handed out, so an unloaded plugin cannot be called back.
//! - Lifecycle: every `install` (plugin create) bumps a generation that is
//!   carried in the high 32 bits of the cursor. After a reload the old cursor
//!   gets `SHRIKE_BUS_STALE` together with a fresh cursor; with the plugin
//!   unloaded every call returns `SHRIKE_BUS_OFFLINE`.
//!
//! Typical caller loop:
//! ```text
//! cur = shrike_bus_cursor();               // start from now
//! loop {
//!   st = shrike_bus_poll(cur, buf, sizeof buf, &len, &cur);
//!   if (st == SHRIKE_BUS_STALE) continue;  // Core reloaded: cur is fresh now
//!   if (st == SHRIKE_BUS_BUFFER) { grow(buf, len); retry; }
//!   if (st == SHRIKE_BUS_OK && len) { parse(buf, len); }
//! }
//! ```

use shrike_core::apps::{Apps, BUS_VALUE_MAX};
use std::ffi::{c_char, CStr};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex};

/// Version of this bridge surface (`shrike_bus_abi()`).
pub const SHRIKE_BUS_ABI: u32 = 1;
pub const SHRIKE_BUS_OK: i32 = 0;
/// Shrike is not loaded (plugin unloaded, or not created yet).
pub const SHRIKE_BUS_OFFLINE: i32 = -1;
/// The topic is not allowed (write outside `vise.*`, read outside the
/// whitelist).
pub const SHRIKE_BUS_DENIED: i32 = -2;
/// The JSON value is larger than 16 KiB.
pub const SHRIKE_BUS_TOO_LARGE: i32 = -3;
/// The caller's buffer is too small (`out_len` has the size needed; nothing
/// was consumed).
pub const SHRIKE_BUS_BUFFER: i32 = -4;
/// The cursor belongs to an earlier Core instance (`new_cursor` is fresh).
pub const SHRIKE_BUS_STALE: i32 = -5;
/// NULL / non-UTF-8 argument, or a value that is not valid JSON.
pub const SHRIKE_BUS_INVALID: i32 = -6;

/// (generation, live bus) of the running plugin.
static BRIDGE: Mutex<Option<(u64, Arc<Apps>)>> = Mutex::new(None);
static GENERATION: AtomicU64 = AtomicU64::new(0);

/// Called when the plugin is created: the bus the external side may use.
pub fn install(apps: Arc<Apps>) {
    let generation = GENERATION.fetch_add(1, Ordering::SeqCst) + 1;
    *BRIDGE.lock().unwrap_or_else(|e| e.into_inner()) = Some((generation, apps));
}

/// Called when the plugin is dropped: cursors of this generation go stale.
pub fn uninstall(apps: &Arc<Apps>) {
    let mut guard = BRIDGE.lock().unwrap_or_else(|e| e.into_inner());
    if let Some((_, current)) = guard.as_ref() {
        if Arc::ptr_eq(current, apps) {
            *guard = None;
        }
    }
}

fn with_apps<T>(f: impl FnOnce(&Apps) -> T) -> Option<T> {
    let guard = BRIDGE.lock().unwrap_or_else(|e| e.into_inner());
    guard.as_ref().map(|(_, apps)| f(apps))
}

/// Borrow a NUL-terminated UTF-8 argument (`None`: NULL or not UTF-8).
unsafe fn text<'a>(p: *const c_char) -> Option<&'a str> {
    if p.is_null() {
        return None;
    }
    unsafe { CStr::from_ptr(p) }.to_str().ok()
}

/// Write `value` into the caller's buffer: `OK`, or `BUFFER` (with `out_len`
/// set to what is needed) when it does not fit.
unsafe fn give(value: &str, out: *mut u8, cap: usize, out_len: *mut usize) -> i32 {
    if !out_len.is_null() {
        unsafe { *out_len = value.len() };
    }
    if out.is_null() || cap < value.len() {
        return SHRIKE_BUS_BUFFER;
    }
    unsafe { std::ptr::copy_nonoverlapping(value.as_ptr(), out, value.len()) };
    SHRIKE_BUS_OK
}

/// Bridge ABI version (see [`SHRIKE_BUS_ABI`]).
#[unsafe(no_mangle)]
pub extern "C" fn shrike_bus_abi() -> u32 {
    SHRIKE_BUS_ABI
}

/// The cursor (events from now on) of the running bus; 0 when offline.
#[unsafe(no_mangle)]
pub extern "C" fn shrike_bus_cursor() -> u64 {
    match BRIDGE.lock().unwrap_or_else(|e| e.into_inner()).as_ref() {
        Some((generation, apps)) => (*generation << 32) | (apps.cursor() & 0xffff_ffff),
        None => 0,
    }
}

/// Read a whitelisted topic. On `OK` writes `{"from":..,"at":..,"value":..}`
/// (the latest `publish`); `out_len` 0 with `OK` means nobody has published
/// it (absent, not an error). `BUFFER` returns the needed size, nothing read.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn shrike_bus_get(
    topic: *const c_char,
    out: *mut u8,
    cap: usize,
    out_len: *mut usize,
) -> i32 {
    let Some(key) = (unsafe { text(topic) }) else {
        return SHRIKE_BUS_INVALID;
    };
    let guard = BRIDGE.lock().unwrap_or_else(|e| e.into_inner());
    let Some((_, apps)) = guard.as_ref() else {
        return SHRIKE_BUS_OFFLINE;
    };
    if !apps.external_may_read(key) {
        return SHRIKE_BUS_DENIED;
    }
    match apps.get_external(key) {
        Some(value) => unsafe { give(&value, out, cap, out_len) },
        None => {
            if !out_len.is_null() {
                unsafe { *out_len = 0 };
            }
            SHRIKE_BUS_OK
        }
    }
}

/// Publish a `vise.*` topic (latest value). `json` is UTF-8 JSON text.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn shrike_bus_publish(topic: *const c_char, json: *const c_char) -> i32 {
    let (Some(key), Some(value)) = (unsafe { text(topic) }, unsafe { text(json) }) else {
        return SHRIKE_BUS_INVALID;
    };
    if value.len() > BUS_VALUE_MAX {
        return SHRIKE_BUS_TOO_LARGE;
    }
    if shrike_core::json::parse(value).is_err() {
        return SHRIKE_BUS_INVALID;
    }
    match with_apps(|apps| apps.publish_external(key, value)) {
        None => SHRIKE_BUS_OFFLINE,
        Some(Ok(())) => SHRIKE_BUS_OK,
        Some(Err(_)) => SHRIKE_BUS_DENIED,
    }
}

/// Emit a `vise.*` event (one-shot) to the extensions subscribed to it.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn shrike_bus_emit(topic: *const c_char, json: *const c_char) -> i32 {
    let (Some(key), Some(value)) = (unsafe { text(topic) }, unsafe { text(json) }) else {
        return SHRIKE_BUS_INVALID;
    };
    if value.len() > BUS_VALUE_MAX {
        return SHRIKE_BUS_TOO_LARGE;
    }
    if shrike_core::json::parse(value).is_err() {
        return SHRIKE_BUS_INVALID;
    }
    match with_apps(|apps| apps.emit_external(key, value)) {
        None => SHRIKE_BUS_OFFLINE,
        Some(Ok(())) => SHRIKE_BUS_OK,
        Some(Err(_)) => SHRIKE_BUS_DENIED,
    }
}

/// Events readable from outside with `seq > cursor` as a JSON array of
/// `{seq, key, from, value}`. `new_cursor` is always set: the next cursor on
/// `OK`, the current one on `BUFFER` (retry with a bigger buffer), a fresh
/// one on `STALE` (this subscriber fell behind a Core reload).
#[unsafe(no_mangle)]
pub unsafe extern "C" fn shrike_bus_poll(
    cursor: u64,
    out: *mut u8,
    cap: usize,
    out_len: *mut usize,
    new_cursor: *mut u64,
) -> i32 {
    let guard = BRIDGE.lock().unwrap_or_else(|e| e.into_inner());
    let Some((generation, apps)) = guard.as_ref() else {
        if !new_cursor.is_null() {
            unsafe { *new_cursor = 0 };
        }
        return SHRIKE_BUS_OFFLINE;
    };
    let now = apps.cursor();
    let fresh = (*generation << 32) | (now & 0xffff_ffff);
    let set_cursor = |v: u64| {
        if !new_cursor.is_null() {
            unsafe { *new_cursor = v };
        }
    };
    if cursor == 0 {
        // A new subscriber: nothing before now.
        set_cursor(fresh);
        return unsafe { give("[]", out, cap, out_len) };
    }
    if (cursor >> 32) != *generation {
        // Cursor from an earlier Core instance: hand out a fresh one.
        set_cursor(fresh);
        return SHRIKE_BUS_STALE;
    }
    let (seq, value) = apps.poll_external(cursor & 0xffff_ffff);
    if !out_len.is_null() {
        unsafe { *out_len = value.len() };
    }
    if out.is_null() || cap < value.len() {
        // Nothing consumed: the caller retries with the same cursor.
        set_cursor(cursor);
        return SHRIKE_BUS_BUFFER;
    }
    unsafe { std::ptr::copy_nonoverlapping(value.as_ptr(), out, value.len()) };
    set_cursor((*generation << 32) | (seq & 0xffff_ffff));
    SHRIKE_BUS_OK
}

#[cfg(test)]
mod tests {
    use super::*;
    use shrike_core::apps::ExtCaps;
    use std::ffi::CString;

    /// The two tests share the process-wide bridge: run them one at a time.
    static TEST_LOCK: Mutex<()> = Mutex::new(());

    fn c(s: &str) -> CString {
        CString::new(s).unwrap()
    }

    fn get(topic: &str, buf: &mut [u8]) -> (i32, usize, String) {
        let t = c(topic);
        let mut len = 0usize;
        let st = unsafe { shrike_bus_get(t.as_ptr(), buf.as_mut_ptr(), buf.len(), &mut len) };
        let text = if st == SHRIKE_BUS_OK && len > 0 {
            String::from_utf8_lossy(&buf[..len]).to_string()
        } else {
            String::new()
        };
        (st, len, text)
    }

    #[test]
    fn the_external_side_reads_whitelisted_topics_and_writes_vise_only() {
        let _guard = TEST_LOCK.lock().unwrap_or_else(|e| e.into_inner());
        let apps = Arc::new(Apps::new());
        apps.set_caps(
            "phone-music",
            ExtCaps {
                publish: vec!["music.nowPlaying".into()],
                ..ExtCaps::default()
            },
        );
        apps.set_caps(
            "phone-911",
            ExtCaps {
                publish: vec!["p911.state".into()],
                expose: vec!["p911.state".into()],
                ..ExtCaps::default()
            },
        );
        install(apps.clone());
        assert_eq!(shrike_bus_abi(), SHRIKE_BUS_ABI);

        let mut buf = [0u8; 512];
        // Nothing published yet: OK, len 0, not an error.
        let (st, len, _) = get("music.nowPlaying", &mut buf);
        assert_eq!((st, len), (SHRIKE_BUS_OK, 0));
        // Not whitelisted and not exposed: denied.
        let (st, _, _) = get("other.secret", &mut buf);
        assert_eq!(st, SHRIKE_BUS_DENIED);
        let (st, _, _) = get("p911.state", &mut buf);
        assert_eq!(st, SHRIKE_BUS_OK, "exposed by its manifest");
        let (st, _, _) = get("shrike.menu", &mut buf);
        assert_eq!(st, SHRIKE_BUS_OK, "shrike.* is whitelisted");

        apps.publish("phone-music", "music.nowPlaying", "{\"title\":\"Sunny\"}")
            .unwrap();
        let _ = apps.publish_internal("shrike-core", "shrike.menu", "{\"open\":true}");
        let (st, _, text) = get("music.nowPlaying", &mut buf);
        assert_eq!(st, SHRIKE_BUS_OK);
        assert!(text.contains("\"from\":\"phone-music\""), "{text}");
        assert!(text.contains("\"value\":{\"title\":\"Sunny\"}"), "{text}");
        let (_, _, text) = get("shrike.menu", &mut buf);
        assert!(text.contains("\"open\":true"), "{text}");

        // A small buffer reports what is needed and holds no value.
        let mut tiny = [0u8; 4];
        let (st, len, _) = get("music.nowPlaying", &mut tiny);
        assert_eq!(st, SHRIKE_BUS_BUFFER);
        assert!(len > 4);
        let (st, _, _) = get("music.nowPlaying", &mut buf);
        assert_eq!(st, SHRIKE_BUS_OK);

        // External writes: only the vise.* prefix, valid JSON, size bound.
        let (t, v) = (c("vise.weather"), c("{\"rain\":0.2}"));
        assert_eq!(unsafe { shrike_bus_publish(t.as_ptr(), v.as_ptr()) }, SHRIKE_BUS_OK);
        let (t, v) = (c("music.nowPlaying"), c("{\"hijack\":1}"));
        assert_eq!(unsafe { shrike_bus_publish(t.as_ptr(), v.as_ptr()) }, SHRIKE_BUS_DENIED);
        let (t, v) = (c("shrike.menu"), c("{\"open\":false}"));
        assert_eq!(unsafe { shrike_bus_publish(t.as_ptr(), v.as_ptr()) }, SHRIKE_BUS_DENIED);
        let (t, v) = (c("vise.bad"), c("{not json"));
        assert_eq!(unsafe { shrike_bus_publish(t.as_ptr(), v.as_ptr()) }, SHRIKE_BUS_INVALID);
        let big = format!("\"{}\"", "x".repeat(BUS_VALUE_MAX));
        let (t, v) = (c("vise.big"), c(&big));
        assert_eq!(unsafe { shrike_bus_publish(t.as_ptr(), v.as_ptr()) }, SHRIKE_BUS_TOO_LARGE);
        // The slot still holds what the music app published.
        let (_, _, text) = get("music.nowPlaying", &mut buf);
        assert!(text.contains("Sunny") && !text.contains("hijack"), "{text}");

        // What the external side wrote is on the bus for the extensions.
        let seen = apps
            .get("phone-911", "vise.weather")
            .or_else(|| {
                apps.set_caps(
                    "reader",
                    ExtCaps {
                        subscribe: vec!["vise.*".into()],
                        ..ExtCaps::default()
                    },
                );
                apps.get("reader", "vise.weather")
            })
            .expect("vise.* readable by a subscribed extension");
        assert!(seen.contains("rain"), "{seen}");
        uninstall(&apps);
    }

    #[test]
    fn poll_delivers_events_with_a_cursor_and_goes_stale_after_a_reload() {
        let _guard = TEST_LOCK.lock().unwrap_or_else(|e| e.into_inner());
        let apps = Arc::new(Apps::new());
        install(apps.clone());
        let cur0 = shrike_bus_cursor();
        assert_ne!(cur0, 0);

        // Emitted before the subscriber starts: not replayed for `cursor 0`.
        apps.emit_internal("phone-music", "music.play", "{\"q\":\"old\"}").unwrap();

        apps.set_caps(
            "radio",
            ExtCaps {
                subscribe: vec!["vise.*".into()],
                ..ExtCaps::default()
            },
        );
        apps.subscribe("radio", "vise.*").unwrap();
        let (t, v) = (c("vise.call"), c("{\"from\":\":555-0100\"}"));
        assert_eq!(unsafe { shrike_bus_emit(t.as_ptr(), v.as_ptr()) }, SHRIKE_BUS_OK);
        apps.emit_internal("shrike-core", "shrike.menu", "{\"open\":true}").unwrap();
        apps.emit_internal("phone-911", "p911.secret", "1").unwrap();

        let mut buf = [0u8; 2048];
        let mut len = 0usize;
        let mut cur = cur0;
        // Small buffer first: BUFFER, cursor unchanged, nothing lost.
        let mut small = [0u8; 8];
        let st = unsafe { shrike_bus_poll(cur, small.as_mut_ptr(), small.len(), &mut len, &mut cur) };
        assert_eq!(st, SHRIKE_BUS_BUFFER);
        assert_eq!(cur, cur0);

        let st = unsafe { shrike_bus_poll(cur, buf.as_mut_ptr(), buf.len(), &mut len, &mut cur) };
        assert_eq!(st, SHRIKE_BUS_OK);
        let text = String::from_utf8_lossy(&buf[..len]).to_string();
        assert!(text.contains("music.play") && text.contains("old"), "{text}");
        assert!(text.contains("vise.call"), "{text}");
        assert!(text.contains("shrike.menu"), "{text}");
        assert!(!text.contains("p911.secret"), "not readable from outside: {text}");
        assert!(cur > cur0);

        // Nothing new: empty array, cursor moves on.
        let st = unsafe { shrike_bus_poll(cur, buf.as_mut_ptr(), buf.len(), &mut len, &mut cur) };
        assert_eq!(st, SHRIKE_BUS_OK);
        assert_eq!(&buf[..len], b"[]");
        // The extension subscribed to vise.* got the event on its queue.
        assert!(apps.take("radio").contains("vise.call"));

        // A fresh subscriber with cursor 0 starts from now.
        let mut cur_new = 0u64;
        let st = unsafe { shrike_bus_poll(0, buf.as_mut_ptr(), buf.len(), &mut len, &mut cur_new) };
        assert_eq!(st, SHRIKE_BUS_OK);
        assert_eq!(&buf[..len], b"[]");
        assert!(cur_new >= cur);

        // Plugin reloaded (new Apps, new generation): the old cursor is stale.
        let cur_old = cur;
        uninstall(&apps);
        let mut l2 = 0usize;
        let mut c2 = 0u64;
        let st = unsafe { shrike_bus_poll(cur_old, buf.as_mut_ptr(), buf.len(), &mut l2, &mut c2) };
        assert_eq!(st, SHRIKE_BUS_OFFLINE);
        assert_eq!(c2, 0);
        let (t, v) = (c("vise.call"), c("1"));
        assert_eq!(unsafe { shrike_bus_publish(t.as_ptr(), v.as_ptr()) }, SHRIKE_BUS_OFFLINE);

        let apps2 = Arc::new(Apps::new());
        install(apps2.clone());
        let st = unsafe { shrike_bus_poll(cur_old, buf.as_mut_ptr(), buf.len(), &mut l2, &mut c2) };
        assert_eq!(st, SHRIKE_BUS_STALE);
        assert_ne!(c2 >> 32, cur_old >> 32, "a fresh generation is handed out");
        let st = unsafe { shrike_bus_poll(c2, buf.as_mut_ptr(), buf.len(), &mut l2, &mut c2) };
        assert_eq!(st, SHRIKE_BUS_OK);
        uninstall(&apps2);
    }
}
