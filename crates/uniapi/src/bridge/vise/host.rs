//! VISE host bridge: the C ABI adapter between Shrike Core and VISE
//! (`VISE-main/docs/abi.md`, `sdk/include/vise.h`).
//!
//! The C structs and constants come from [`super::abi`], which is generated
//! from the VISE headers by `tools/vise-sync` (and refreshed automatically by
//! `build.rs` when a local `VISE-main/` checkout is present). This file adds
//! the host-side helpers on top: [`ViseHost`], the plugin entry point, the
//! event bus and logging. Shrike Core only ever sees [`Host`].

pub use super::abi::*;

use super::gameui::GameUi;
use super::native;
use shrike_core::{Capabilities, GameLanguage, GameTime, Host, HostError, PhoneState};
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

    /// Register a game-window keyboard callback ("keyboard" capability).
    /// The callback may run on the game window thread, so it must only record
    /// state; do not call natives from it.
    pub fn register_key(&self, callback: ViseKeyFn, user: *mut c_void) -> i32 {
        let h = unsafe { &*self.host };
        match h.register_key {
            Some(register) => {
                let mut handle = ViseHandle::default();
                unsafe { register(h.ctx, callback, user, &mut handle) }
            }
            None => VISE_ERR_NOT_SUPPORTED,
        }
    }

    /// True when the game's pause menu (ESC) is open; None when the host
    /// does not answer (older VISE without `is_menu_open`).
    pub fn menu_open(&self) -> Option<bool> {
        let h = unsafe { &*self.host };
        let f = h.is_menu_open?;
        let mut open: i32 = 0;
        let status = unsafe { f(h.ctx, &mut open) };
        (status == VISE_OK).then_some(open != 0)
    }

    /// Ask the host whether a capability is live.
    pub fn capability(&self, name: &str) -> bool {
        has_capability(unsafe { &*self.host }, name)
    }

    /// The raw host table this adapter wraps (for the native call helpers).
    pub(crate) fn raw(&self) -> *const ViseHostApiV1 {
        self.host
    }
}

/// Phone tiles requested by extensions (`shrike.phone.app`), kept across the
/// per-call `ViseHost` values.
static TILES: std::sync::Mutex<Option<super::glass::Tiles>> = std::sync::Mutex::new(None);

/// Register the tile `name` (retried until the host accepts it). `icon` is
/// the RGBA8 icon the extension supplied; `None` draws the generated one.
/// True when the host has the tile.
pub fn phone_tile_add(
    host: &ViseHost,
    name: &str,
    label: &str,
    icon: Option<&shrike_core::phone::TileIcon>,
) -> bool {
    let mut guard = TILES.lock().unwrap_or_else(|e| e.into_inner());
    let tiles = guard.get_or_insert_with(super::glass::Tiles::new);
    tiles.add(name, label, icon.cloned());
    tiles.poll(host, name);
    tiles.is_registered(name)
}

/// (name, tile id) of every phone tile the host accepted (diagnostics).
pub fn tile_ids() -> Vec<(String, u32)> {
    let guard = TILES.lock().unwrap_or_else(|e| e.into_inner());
    match guard.as_ref() {
        Some(tiles) => tiles.ids(),
        None => Vec::new(),
    }
}

/// The uploaded picture key of an app tile, by display label or host name.
pub fn tile_picture_key(label_or_name: &str) -> Option<u64> {
    let guard = TILES.lock().unwrap_or_else(|e| e.into_inner());
    let tiles = guard.as_ref()?;
    tiles
        .picture_for_label(label_or_name)
        .or_else(|| tiles.picture_for_name(label_or_name))
}

/// Launches of the tile `name` since the previous call.
pub fn phone_tile_poll(host: &ViseHost, name: &str) -> u32 {
    let mut guard = TILES.lock().unwrap_or_else(|e| e.into_inner());
    match guard.as_mut() {
        Some(tiles) => tiles.poll(host, name),
        None => 0,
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

/// Cached copy of the Game UI table (the host's table never changes; the
/// slots are read fresh on every call).
pub(super) fn gameui() -> Option<std::sync::Arc<GameUi>> {
    use std::sync::{Arc, Mutex, OnceLock};
    static CACHE: OnceLock<Mutex<Option<Arc<GameUi>>>> = OnceLock::new();
    let cell = CACHE.get_or_init(|| Mutex::new(None));
    let mut slot = cell.lock().unwrap_or_else(|e| e.into_inner());
    if slot.is_none() {
        *slot = GameUi::acquire().map(Arc::new);
    }
    slot.clone()
}

/// The game phone's open flag and normalized screen rect, from
/// `vise_gameui_api_v1` (`phone_is_open` / `phone_screen_rect`). Falls back to
/// closed and the 16:9 default rect when the table or those slots are missing.
pub fn phone_state() -> PhoneState {
    let Some(ui) = gameui() else {
        return PhoneState::default();
    };
    PhoneState {
        open: ui.phone_is_open().unwrap_or(false),
        rect: ui
            .phone_screen_rect()
            .unwrap_or(shrike_core::phone::DEFAULT_RECT),
    }
}

impl Host for ViseHost {
    fn capabilities(&self) -> Capabilities {
        self.capabilities
    }

    // The game's whole native surface: raw slot calls through VISE's
    // `invoke_native` (script thread only) and name lookups in the loaded
    // build's native map (`resolve_native_name`).
    fn invoke_native(
        &mut self,
        hash: u64,
        args: &[u64],
        returns: &mut [u64],
    ) -> Result<(), HostError> {
        native::call_slots(self, hash, args, returns).map_err(|status| match status {
            VISE_ERR_NOT_FOUND => HostError::NotFound(format!("native 0x{hash:016X}")),
            VISE_ERR_NOT_SUPPORTED | VISE_ERR_UNAVAILABLE => HostError::Unsupported("native calls"),
            other => HostError::Failed(format!("native 0x{hash:016X} (vise status {other})")),
        })
    }

    fn native_hash(&self, name: &str) -> Option<u64> {
        native::resolve(self, name)
    }

    fn phone_state(&self) -> PhoneState {
        phone_state()
    }

    fn phone_tile_add(
        &mut self,
        name: &str,
        label: &str,
        icon: Option<&shrike_core::phone::TileIcon>,
    ) -> bool {
        phone_tile_add(self, name, label, icon)
    }

    fn phone_tile_poll(&mut self, name: &str) -> u32 {
        phone_tile_poll(self, name)
    }

    /// The game's radio station list / wheel: VISE's `radio_station_add` /
    /// `radio_station_remove` / `radio_tile_set` (absent on a host table that
    /// does not carry them: `None` / `false`).
    fn radio_station_add(&mut self, label: &str, icon_key: u64) -> Option<u32> {
        // No explicit picture key: reuse the app tile's own icon when a tile
        // shares this station's label (e.g. "Shrike Music"), so the wheel
        // shows the Music app's picture instead of a stock station's.
        let key = if icon_key == 0 {
            tile_picture_key(label).unwrap_or(0)
        } else {
            icon_key
        };
        let ui = gameui()?;
        ui.radio_station_add(label, key)
            .or_else(|| (key != 0).then(|| ui.radio_station_add(label, 0)).flatten())
    }

    fn radio_station_remove(&mut self, id: u32) -> bool {
        gameui().is_some_and(|ui| ui.radio_station_remove(id))
    }

    fn radio_tile_set(&mut self, id: u32, icon_key: u64) -> bool {
        gameui().is_some_and(|ui| ui.radio_tile_set(id, icon_key))
    }

    /// The game's language, the adapter's business: the native's answer is a
    /// RAGE index or the JOAAT hash of the tag (see
    /// [`super::native::language_from_native`]). When the native fails or
    /// answers a value no table knows, the Windows display language stands
    /// in; `None` when even that is unknown, so Core treats the game as
    /// English. Core only ever receives the tag. What the native said (and
    /// why a fallback was used) is logged once per distinct outcome.
    fn language(&self) -> Option<GameLanguage> {
        match super::native::call_result(
            self,
            super::native::GET_CURRENT_LANGUAGE,
            super::native::NativeCall::new(),
        ) {
            Ok(r) => {
                let raw = r.i32();
                if let Some(tag) = super::native::language_from_native(raw) {
                    language_log(
                        self,
                        VISE_LOG_INFO,
                        format!(
                            "language: GET_CURRENT_LANGUAGE -> {raw} (0x{:08x}) = {tag}",
                            raw as u32
                        ),
                    );
                    return Some(GameLanguage {
                        tag: tag.to_string(),
                    });
                }
                language_log(
                    self,
                    VISE_LOG_WARN,
                    format!(
                        "language: GET_CURRENT_LANGUAGE returned an unknown value {raw} (0x{:08x})",
                        raw as u32
                    ),
                );
            }
            Err(status) => {
                language_log(
                    self,
                    VISE_LOG_WARN,
                    format!("language: GET_CURRENT_LANGUAGE failed (status {status})"),
                );
            }
        }
        match system_language() {
            Some(tag) => {
                language_log(
                    self,
                    VISE_LOG_INFO,
                    format!(
                        "language: the game's language is unknown, using the Windows display language ({tag})"
                    ),
                );
                Some(GameLanguage {
                    tag: tag.to_string(),
                })
            }
            None => {
                language_log(
                    self,
                    VISE_LOG_INFO,
                    "language: no language detected, using English".to_string(),
                );
                None
            }
        }
    }

    /// `shrike.storage`: the player's data folder (`%APPDATA%/Shrike`).
    fn data_dir(&self) -> Option<std::path::PathBuf> {
        storage_dir()
    }

    /// The game's world clock (`shrike.game.clock()`): the seven `CLOCK::`
    /// natives, read together. `None` when any of them fails (the host has
    /// no native bridge, or the call was refused); Core keeps the last
    /// answer it got. `GET_CLOCK_MONTH` is 0-based in the game and 1-based
    /// here, like a calendar month.
    fn game_time(&self) -> Option<GameTime> {
        let read = |hash: u64| -> Option<i32> {
            super::native::call(self, hash, super::native::NativeCall::new()).map(|r| r.i32())
        };
        Some(GameTime {
            hour: read(super::native::GET_CLOCK_HOURS)? as u32,
            minute: read(super::native::GET_CLOCK_MINUTES)? as u32,
            second: read(super::native::GET_CLOCK_SECONDS)? as u32,
            day: read(super::native::GET_CLOCK_DAY_OF_MONTH)? as u32,
            month: read(super::native::GET_CLOCK_MONTH)? as u32 + 1,
            year: read(super::native::GET_CLOCK_YEAR)? as u32,
            weekday: read(super::native::GET_CLOCK_DAY_OF_WEEK)? as u32,
        })
    }

}

/// Per-user data folder for `shrike.storage`: `%APPDATA%/Shrike` (falling
/// back to `%LOCALAPPDATA%/Shrike`, then `%USERPROFILE%/AppData/Roaming/Shrike`).
/// Outside the package on purpose: package updates and the 32 MiB package
/// payload limit never touch the player's data.
fn storage_dir() -> Option<std::path::PathBuf> {
    for key in ["APPDATA", "LOCALAPPDATA"] {
        if let Some(dir) = std::env::var_os(key) {
            if !dir.is_empty() {
                return Some(std::path::PathBuf::from(dir).join("Shrike"));
            }
        }
    }
    std::env::var_os("USERPROFILE")
        .filter(|p| !p.is_empty())
        .map(|p| {
            std::path::PathBuf::from(p)
                .join("AppData")
                .join("Roaming")
                .join("Shrike")
        })
}

/// Log a language diagnostic line once per distinct message (the check runs
/// on every tick, and a fallback adds a second line).
fn language_log(host: &ViseHost, level: ViseLogLevel, message: String) {
    use std::sync::Mutex;
    static SEEN: Mutex<Vec<String>> = Mutex::new(Vec::new());
    let mut guard = SEEN.lock().unwrap_or_else(|e| e.into_inner());
    if guard.iter().any(|m| m == &message) {
        return;
    }
    if guard.len() >= 16 {
        guard.remove(0);
    }
    guard.push(message.clone());
    drop(guard);
    host.log(level, &message);
}

/// The Windows display language as a tag (`GetUserDefaultUILanguage`), the
/// stand-in when the game's own language cannot be read. `None` off Windows
/// or for a language the table does not name.
#[cfg(windows)]
fn system_language() -> Option<&'static str> {
    langid_tag(unsafe { windows::Win32::Globalization::GetUserDefaultUILanguage() })
}

#[cfg(not(windows))]
fn system_language() -> Option<&'static str> {
    None
}

/// A Windows LANGID (the `GetUserDefaultUILanguage` result) as a tag.
fn langid_tag(langid: u16) -> Option<&'static str> {
    let primary = langid & 0x03ff;
    let sub = langid >> 10;
    Some(match primary {
        0x04 => match sub {
            // Traditional Chinese, Hong Kong, Macau.
            0x01 | 0x03 | 0x05 => "zh-TW",
            // Simplified Chinese, Singapore.
            _ => "zh-CN",
        },
        0x09 => "en",
        0x0c => "fr",
        0x07 => "de",
        0x10 => "it",
        0x0a => {
            // SUBLANG_SPANISH_MEXICAN.
            if sub == 0x02 {
                "es-MX"
            } else {
                "es"
            }
        }
        0x16 => "pt-BR",
        0x15 => "pl",
        0x19 => "ru",
        0x12 => "ko",
        0x11 => "ja",
        _ => return None,
    })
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


/// Open `url` in the player's default browser (`ShellExecuteW`). Only http and
/// https URLs are handed over; anything else returns false without a shell
/// call. The shell call runs on its own thread: starting the browser blocks
/// for tens to hundreds of milliseconds (seen in game: 52–340 ms), which on
/// the script thread stalled the tick. True = handed to the worker.
#[cfg(windows)]
pub fn open_url(url: &str) -> bool {
    if !(url.starts_with("http://") || url.starts_with("https://")) {
        return false;
    }
    let url = url.to_string();
    std::thread::Builder::new()
        .name("shrike-open-url".into())
        .spawn(move || {
            let _ = shell_open(&url);
        })
        .is_ok()
}

#[cfg(windows)]
fn shell_open(url: &str) -> bool {
    #[link(name = "shell32")]
    unsafe extern "system" {
        fn ShellExecuteW(
            hwnd: *mut std::ffi::c_void,
            operation: *const u16,
            file: *const u16,
            parameters: *const u16,
            directory: *const u16,
            show: i32,
        ) -> *mut std::ffi::c_void;
    }
    let wide = |text: &str| -> Vec<u16> { text.encode_utf16().chain(std::iter::once(0)).collect() };
    let verb = wide("open");
    let target = wide(url);
    let result = unsafe {
        ShellExecuteW(
            std::ptr::null_mut(),
            verb.as_ptr(),
            target.as_ptr(),
            std::ptr::null(),
            std::ptr::null(),
            1,
        )
    };
    result as isize > 32
}

#[cfg(not(windows))]
pub fn open_url(_url: &str) -> bool {
    false
}

#[cfg(test)]
mod tests {
    #[test]
    fn storage_dir_is_a_shrike_folder_under_the_user_data_dir() {
        let dir = super::storage_dir().expect("APPDATA is set on Windows");
        assert_eq!(dir.file_name().and_then(|n| n.to_str()), Some("Shrike"));
    }

    use super::*;
    use std::sync::Mutex;
    use std::sync::atomic::AtomicU32;

    static TICK_REGISTERED: AtomicU32 = AtomicU32::new(0);
    static LAST_EMIT: AtomicU32 = AtomicU32::new(0);
    static LOGGED: Mutex<Vec<String>> = Mutex::new(Vec::new());

    unsafe extern "C" fn fake_tick(_user: *mut c_void, _dt: f64) {}

    unsafe extern "C" fn fake_log(_ctx: *mut c_void, _level: ViseLogLevel, message: ViseStrView) {
        let text = unsafe { std::slice::from_raw_parts(message.data as *const u8, message.len) };
        LOGGED
            .lock()
            .unwrap()
            .push(String::from_utf8_lossy(text).into_owned());
    }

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
            log: Some(fake_log),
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

    #[test]
    fn phone_state_falls_back_when_the_gameui_table_is_absent() {
        // No vise_core.dll in the test process: closed, with the 16:9 rect.
        assert_eq!(phone_state(), PhoneState::default());
        assert_eq!(phone_state().rect, [0.775, 0.445, 0.175, 0.485]);
    }

    #[test]
    fn language_falls_back_to_the_windows_display_language_without_the_native_bridge() {
        let host = fake_host(4);
        let h = unsafe { ViseHost::from_raw(&host) }.expect("host validates");
        LOGGED.lock().unwrap().clear();
        let got = h.language();
        match system_language() {
            Some(tag) => {
                let l = got.expect("the display language stands in");
                assert_eq!(l.tag, tag);
            }
            None => assert_eq!(got, None),
        }
        // The first call explains what happened, the next one does not repeat it.
        let lines = LOGGED.lock().unwrap().clone();
        assert!(
            lines
                .iter()
                .any(|l| l.contains("GET_CURRENT_LANGUAGE failed (status 3)")),
            "{lines:?}"
        );
        assert!(
            lines
                .iter()
                .any(|l| l.contains("using the Windows display language")
                    || l.contains("no language detected")),
            "{lines:?}"
        );
        let n = lines.len();
        let _ = h.language();
        let after = LOGGED.lock().unwrap().clone();
        assert_eq!(after.len(), n, "logged once: {after:?}");

        // The LANGID table: Simplified / Traditional Chinese, English, Spanish.
        assert_eq!(langid_tag(0x0804), Some("zh-CN"));
        assert_eq!(langid_tag(0x0404), Some("zh-TW"));
        assert_eq!(langid_tag(0x0409), Some("en"));
        assert_eq!(langid_tag(0x080a), Some("es-MX"));
        assert_eq!(langid_tag(0x0c0a), Some("es"));
        assert_eq!(langid_tag(0x0416), Some("pt-BR"));
        assert_eq!(langid_tag(0x0411), Some("ja"));
        assert_eq!(langid_tag(0xffff), None);
    }
    #[test]
    fn open_url_refuses_anything_but_http_and_https() {
        assert!(!super::open_url("javascript:alert(1)"));
        assert!(!super::open_url("file:///C:/Windows/win.ini"));
        assert!(!super::open_url("mailto:a@b.c"));
        assert!(!super::open_url(""));
    }

    use super::super::native;

    unsafe extern "C" fn fake_query_natives(
        _ctx: *mut c_void,
        name: ViseStrView,
        out: *mut i32,
    ) -> i32 {
        let n = unsafe { std::slice::from_raw_parts(name.data as *const u8, name.len) };
        unsafe { *out = i32::from(n == b"natives") };
        VISE_OK
    }

    unsafe extern "C" fn fake_invoke_clock(
        _ctx: *mut c_void,
        hash: u64,
        ctx: *mut ViseNativeCtxV1,
    ) -> i32 {
        let c = unsafe { &mut *ctx };
        // Answers in the order `game_time` reads them: 18:38:08, the 29th,
        // month 11 + 1 = 12, year 2026, Monday.
        let value: i32 = match hash {
            x if x == native::GET_CLOCK_HOURS => 18,
            x if x == native::GET_CLOCK_MINUTES => 38,
            x if x == native::GET_CLOCK_SECONDS => 8,
            x if x == native::GET_CLOCK_DAY_OF_MONTH => 29,
            x if x == native::GET_CLOCK_MONTH => 11,
            x if x == native::GET_CLOCK_YEAR => 2026,
            x if x == native::GET_CLOCK_DAY_OF_WEEK => 1,
            _ => return VISE_ERR_UNAVAILABLE,
        };
        c.returns[0] = value as u32 as u64;
        c.return_count = 1;
        VISE_OK
    }

    fn clock_host(natives: bool) -> ViseHostApiV1 {
        ViseHostApiV1 {
            size: std::mem::size_of::<ViseHostApiV1>() as u32,
            abi_major: BRIDGE_ABI_MAJOR,
            abi_minor: BRIDGE_ABI_MINOR,
            query_capability: Some(fake_query_natives),
            invoke_native: Some(fake_invoke_clock),
            ..Default::default()
        }
        .with_natives(natives)
    }

    trait WithNatives {
        fn with_natives(self, on: bool) -> Self;
    }
    impl WithNatives for ViseHostApiV1 {
        fn with_natives(mut self, on: bool) -> Self {
            if !on {
                self.invoke_native = None;
            }
            self
        }
    }

    #[test]
    fn the_game_clock_natives_answer_a_calendar_clock() {
        let h = clock_host(true);
        let vh = unsafe { ViseHost::from_raw(&h) }.expect("valid host");
        let t = Host::game_time(&vh).expect("the host answers");
        assert_eq!(
            t,
            GameTime {
                hour: 18,
                minute: 38,
                second: 8,
                day: 29,
                month: 12,
                year: 2026,
                weekday: 1,
            }
        );
        // A host without the native bridge answers `None` (Core keeps the
        // last answer it got).
        let h = clock_host(false);
        let vh = unsafe { ViseHost::from_raw(&h) }.expect("valid host");
        assert!(Host::game_time(&vh).is_none());
    }

    static NATIVE_CALLS: Mutex<Vec<(u64, Vec<u64>)>> = Mutex::new(Vec::new());

    /// Answers a native call with the sum of its argument slots and `0xAB`;
    /// `0xDEAD` is unknown, `0x0BAD` failed, `0x0FF` unavailable.
    unsafe extern "C" fn fake_invoke_echo(
        _ctx: *mut c_void,
        hash: u64,
        ctx: *mut ViseNativeCtxV1,
    ) -> i32 {
        let c = unsafe { &mut *ctx };
        let args = c.args[..c.arg_count as usize].to_vec();
        NATIVE_CALLS.lock().unwrap().push((hash, args.clone()));
        match hash {
            0xDEAD => VISE_ERR_NOT_FOUND,
            0x0BAD => VISE_ERR_INTERNAL,
            0x0FF => VISE_ERR_UNAVAILABLE,
            _ => {
                c.returns[0] = args.iter().sum::<u64>();
                c.returns[1] = 0xAB;
                c.return_count = 2;
                VISE_OK
            }
        }
    }

    unsafe extern "C" fn fake_resolve_name(
        _ctx: *mut c_void,
        name: ViseStrView,
        out: *mut u64,
    ) -> i32 {
        let n = unsafe { std::slice::from_raw_parts(name.data as *const u8, name.len) };
        if n == b"PLAYER::GET_PLAYER_PED" {
            unsafe { *out = 0x2DFE_46C8_D8A0_DAA1 };
            VISE_OK
        } else {
            VISE_ERR_NOT_FOUND
        }
    }

    fn native_host(natives: bool) -> ViseHostApiV1 {
        ViseHostApiV1 {
            size: std::mem::size_of::<ViseHostApiV1>() as u32,
            abi_major: BRIDGE_ABI_MAJOR,
            abi_minor: BRIDGE_ABI_MINOR,
            query_capability: Some(fake_query_natives),
            invoke_native: Some(fake_invoke_echo),
            resolve_native_name: Some(fake_resolve_name),
            ..Default::default()
        }
        .with_natives(natives)
    }

    #[test]
    fn native_calls_pass_the_slots_through_and_come_back() {
        NATIVE_CALLS.lock().unwrap().clear();
        let h = native_host(true);
        let mut vh = unsafe { ViseHost::from_raw(&h) }.expect("valid host");
        let mut returns = [9u64; 4];
        assert_eq!(
            Host::invoke_native(&mut vh, 0x1234, &[1, 2, 3], &mut returns),
            Ok(())
        );
        assert_eq!(returns, [6, 0xAB, 0, 0]);
        // Only the first 32 argument slots are sent.
        let many = [7u64; 40];
        assert_eq!(
            Host::invoke_native(&mut vh, 0x1234, &many, &mut returns),
            Ok(())
        );
        assert_eq!(returns[0], 7 * 32);
        assert_eq!(
            *NATIVE_CALLS.lock().unwrap(),
            vec![(0x1234, vec![1, 2, 3]), (0x1234, vec![7; 32])]
        );
        // The host's answers keep their meaning.
        assert!(matches!(
            Host::invoke_native(&mut vh, 0xDEAD, &[], &mut returns),
            Err(HostError::NotFound(_))
        ));
        assert!(matches!(
            Host::invoke_native(&mut vh, 0x0BAD, &[], &mut returns),
            Err(HostError::Failed(_))
        ));
        assert!(matches!(
            Host::invoke_native(&mut vh, 0x0FF, &[], &mut returns),
            Err(HostError::Unsupported(_))
        ));
        assert_eq!(
            Host::native_hash(&vh, "PLAYER::GET_PLAYER_PED"),
            Some(0x2DFE_46C8_D8A0_DAA1)
        );
        assert_eq!(Host::native_hash(&vh, "NOPE::NOPE"), None);
    }

    #[test]
    fn a_host_without_the_native_bridge_says_so_but_still_resolves_names() {
        let h = native_host(false);
        let mut vh = unsafe { ViseHost::from_raw(&h) }.expect("valid host");
        let mut returns = [9u64; 4];
        assert!(matches!(
            Host::invoke_native(&mut vh, 0x1234, &[], &mut returns),
            Err(HostError::Unsupported(_))
        ));
        // Name lookup is metadata: it does not need the "natives" capability.
        assert_eq!(
            Host::native_hash(&vh, "PLAYER::GET_PLAYER_PED"),
            Some(0x2DFE_46C8_D8A0_DAA1)
        );
    }
}
