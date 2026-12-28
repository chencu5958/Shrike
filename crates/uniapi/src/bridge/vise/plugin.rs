//! The Shrike plugin: builds one `Engine`, loads the package's TypeScript
//! extensions, shows the init toast, registers the overlay HUD and forwards
//! tick / events between the host and Core.
//!
//! The entry point itself (`vise_plugin_init` and [`META`]) is in
//! [`super::build`]; this module is what that entry point hands to
//! [`super::entry::init`].

use super::gameui::generated_icon;
use super::glass::{PhoneDebug, PhoneDisplay};
use super::hud;
use super::paths;
use super::phone::PhoneTile;
use super::{ViseHost, VisePlugin, VISE_KEY_MOD_REPEAT, VISE_LOG_INFO, VISE_OK};
use shrike_core::Engine;
use shrike_core::ui::ToastKind;
use std::ffi::c_void;
use std::sync::atomic::{AtomicBool, AtomicU32, Ordering};

/// Host events the plugin answers.
pub const EVENTS: &[&str] = &["shrike.ping"];

/// Image id of the Shrike icon shown in the toast badge.
pub const TOAST_ICON: u64 = 1;

/// The phone home tile: id, label and the picture name its icon is uploaded as.
const TILE_NAME: &str = "shrike_core";
const TILE_LABEL: &str = "Shrike Core (TS)";
const TILE_ICON: &str = "shrike_core_icon";

/// F3 shows / hides the DebugUI panel; F4 cycles its pages (Win32 VK codes).
pub const DEBUG_KEY_TOGGLE: u32 = 0x72;
pub const DEBUG_KEY_NEXT: u32 = 0x73;

/// Set by the keyboard callback (which may run on the game window thread) and
/// consumed by `tick` on the script thread.
static DEBUG_TOGGLE: AtomicBool = AtomicBool::new(false);
static DEBUG_PAGE: AtomicBool = AtomicBool::new(false);
/// Keys currently held (bit 0 = F3, bit 1 = F4), to drop auto-repeat.
static KEYS_DOWN: AtomicU32 = AtomicU32::new(0);

/// Record one key transition from the game window thread. Auto-repeat events
/// are ignored, so holding F3 does not flicker the panel.
pub fn key_event(vk: u32, down: bool, modifiers: u32) {
    let bit = match vk {
        DEBUG_KEY_TOGGLE => 1u32,
        DEBUG_KEY_NEXT => 2u32,
        _ => return,
    };
    if down {
        let old = KEYS_DOWN.fetch_or(bit, Ordering::SeqCst);
        if old & bit != 0 || modifiers & VISE_KEY_MOD_REPEAT != 0 {
            return;
        }
        if bit == 1 {
            DEBUG_TOGGLE.store(true, Ordering::SeqCst);
        } else {
            DEBUG_PAGE.store(true, Ordering::SeqCst);
        }
    } else {
        KEYS_DOWN.fetch_and(!bit, Ordering::SeqCst);
    }
}

unsafe extern "C" fn on_key(_user: *mut c_void, vk: u32, down: i32, modifiers: u32) {
    key_event(vk, down != 0, modifiers);
}

pub struct ShrikePlugin {
    engine: Engine<ViseHost>,
    phone: PhoneTile,
    /// The app screens drawn on the phone display (the phone in the hand).
    display: PhoneDisplay,
    /// Logs the phone home's focus state when it changes (diagnostics).
    debug: PhoneDebug,
    /// True while the phone's Back (exit) is taken from the game: an app
    /// screen is up and Back closes it instead of putting the phone away.
    exit_watch: bool,
    /// The tile id the phone home's overlay is claimed under (0: none).
    overlay_token: u32,
    /// Logged once when the phone shell's APIs are missing or refused.
    shell_told: bool,
}

// VISE serialises tick / event / init calls (all on the script tick thread),
// so the engine and its QuickJS runtime are only ever touched from one thread;
// the raw host pointer inside `ViseHost` is valid for the life of the module.
unsafe impl Send for ShrikePlugin {}

impl VisePlugin for ShrikePlugin {
    fn tick(&mut self, dt: f64, host: &ViseHost) {
        if DEBUG_TOGGLE.swap(false, Ordering::SeqCst) {
            self.engine.toggle_debug();
            host.log(
                VISE_LOG_INFO,
                if self.engine.debug_open() {
                    "debug ui: on (F3 hide, F4 page)"
                } else {
                    "debug ui: off"
                },
            );
        }
        if DEBUG_PAGE.swap(false, Ordering::SeqCst) {
            self.engine.debug_next_page();
        }
        self.engine.tick(dt);

        // A tap on the phone tile opens the app screen and asks Core for the
        // hello payload.
        let taps = self.phone.poll(dt, host);
        if taps > 0 {
            self.engine.phone_tapped();
            host.emit(
                "shrike.hello",
                r#"{"text":"Hello World","from":"shrike-core"}"#,
            );
        }

        // Phone display: when an app drew a screen this tick, draw the same
        // list on the phone's own render target (1:1 with the glass).
        let glass = self.engine.phone_glass();
        let live = self.engine.phone_glass_live();
        let now = self.engine.now();
        self.display.tick(host, now, live, &glass);
        self.phone_shell(host);
        self.debug.tick(host, now);

        let events = self.engine.take_events();
        let ext_events = self.engine.take_ext_events();
        for line in events {
            host.log(VISE_LOG_INFO, &line);
        }
        for (name, payload) in ext_events {
            let status = host.emit(&name, &payload);
            if status != VISE_OK {
                host.log(VISE_LOG_INFO, &format!("emit {name} failed: {status}"));
            }
        }
    }

    fn event(&mut self, name: &str, _payload_json: &str, host: &ViseHost) {
        if name == "shrike.ping" {
            // The phone app pings Core over the event bus; Core answers with
            // the hello payload and opens the app screen (TS extension draws it).
            host.emit(
                "shrike.hello",
                r#"{"text":"Hello World","from":"shrike-core"}"#,
            );
            self.engine.phone_tapped();
        }
    }
}

/// Build the plugin: one `Engine`, the extensions, the init toast and the HUD.
pub fn create(host: ViseHost) -> ShrikePlugin {
    let mut engine = Engine::new(host);

    // Package layout: <pkg>/plugins/<asi> -> <pkg>/extensions/*.js.
    // Flat layout: <plugins>/<asi> -> <plugins>/extensions/*.js.
    if let Some(dir) = paths::extensions_dir() {
        let count = engine.load_extensions_dir(&dir);
        engine.host().log(
            VISE_LOG_INFO,
            &format!("loaded {count} extension(s) from {}", dir.display()),
        );
    } else {
        engine
            .host()
            .log(VISE_LOG_INFO, "module path unavailable: no extensions loaded");
    }

    // The toast badge shows Shrike's own 64x64 icon.
    engine.upload_image(TOAST_ICON, 64, 64, generated_icon());
    let failed = engine.ext_failures();
    if failed > 0 {
        engine.toast_kind_icon(
            ToastKind::Warning,
            &format!("Shrike Core: Init OK - {failed} extension(s) failed to load"),
            8.0,
            Some(TOAST_ICON),
        );
    } else {
        engine.toast_kind_icon(ToastKind::Success, "Shrike Core: Init OK", 8.0, Some(TOAST_ICON));
    }
    let hud = hud::register(engine.host(), engine.ui_frame());
    if hud != VISE_OK {
        engine.host().log(
            VISE_LOG_INFO,
            &format!("register_hud failed: {hud} (Core UI drawing is off)"),
        );
    }
    let key = engine.host().register_key(on_key, std::ptr::null_mut());
    if key != VISE_OK {
        engine.host().log(
            VISE_LOG_INFO,
            &format!("register_key failed: {key} (F3 DebugUI off)"),
        );
    }

    // Local dev server: browser preview of the extensions, live mirror of the
    // game frame, /eval console. Off when SHRIKE_DEV_PORT=0.
    let port = shrike_core::dev::port_from_env();
    if port != 0 {
        // The default port may still be in TIME_WAIT after a game restart, so
        // walk forward a few ports; an explicit SHRIKE_DEV_PORT is taken as is.
        let explicit = std::env::var(shrike_core::dev::PORT_ENV).is_ok();
        let attempts = if explicit { 1 } else { 10 };
        let mut started = Err(String::new());
        for offset in 0..attempts {
            match engine.start_dev(port.saturating_add(offset)) {
                Ok(bound) => {
                    started = Ok(bound);
                    break;
                }
                Err(err) => started = Err(err),
            }
        }
        match started {
            Ok(bound) => engine.host().log(
                VISE_LOG_INFO,
                &format!("dev server: http://127.0.0.1:{bound}/ (SHRIKE_DEV_PORT=0 disables)"),
            ),
            Err(err) => engine
                .host()
                .log(VISE_LOG_INFO, &format!("dev server not started: {err}")),
        }
    }

    ShrikePlugin {
        engine,
        phone: PhoneTile::new(TILE_NAME, TILE_LABEL, TILE_ICON),
        display: PhoneDisplay::new(),
        debug: PhoneDebug::default(),
        exit_watch: false,
        overlay_token: 0,
        shell_told: false,
    }
}

/// The phone's Back (exit) event: its parameter on the phone channel is the
/// TEMP_EXIT_SCREEN hash (VISE's `phone_event_exit`).
const PHONE_BACK_HASH: u32 = 0xDE4D_21CB;

impl ShrikePlugin {
    /// The phone shell around our app screens: while one is up, claim overlay
    /// ownership of the phone home (the home under our picture stops reacting)
    /// and take the phone's Back, so it closes the app screen and returns to
    /// the home grid instead of putting the phone away. Releasing the overlay
    /// when the app closes hands the home grid back, the phone still open.
    fn phone_shell(&mut self, host: &ViseHost) {
        let Some(ui) = super::host::gameui() else {
            return;
        };
        let active = self.engine.phone_active();
        let tile = active.as_deref().and_then(|id| {
            let (name, label) = self.engine.phone_tile(id)?;
            let token = super::host::tile_ids()
                .into_iter()
                .find(|(n, _)| *n == name)?
                .1;
            Some((token, label))
        });
        match tile {
            Some((token, label)) => {
                let claim = ui.phone_overlay_set(token, true, &label);
                if claim != Some(VISE_OK) && !self.shell_told {
                    self.shell_told = true;
                    host.log(
                        VISE_LOG_INFO,
                        &format!("phone display: overlay claim refused (status {claim:?})"),
                    );
                }
                if !self.exit_watch {
                    let watch = ui.phone_select_watch(PHONE_BACK_HASH, true);
                    if watch == Some(VISE_OK) {
                        self.exit_watch = true;
                    } else if !self.shell_told {
                        self.shell_told = true;
                        host.log(
                            VISE_LOG_INFO,
                            &format!("phone display: back watch unavailable (status {watch:?})"),
                        );
                    }
                }
                if self.exit_watch
                    && ui.phone_select_poll(PHONE_BACK_HASH).unwrap_or(0) > 0
                {
                    self.engine.phone_close_app();
                    host.log(
                        VISE_LOG_INFO,
                        "phone display: back closes the app screen (home grid next)",
                    );
                }
                self.overlay_token = token;
            }
            None => {
                if self.exit_watch {
                    ui.phone_select_watch(PHONE_BACK_HASH, false);
                    self.exit_watch = false;
                }
                if self.overlay_token != 0 {
                    ui.phone_overlay_set(self.overlay_token, false, "");
                    self.overlay_token = 0;
                }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn f3_toggles_once_per_press_and_f4_requests_the_next_page() {
        KEYS_DOWN.store(0, Ordering::SeqCst);
        DEBUG_TOGGLE.store(false, Ordering::SeqCst);
        DEBUG_PAGE.store(false, Ordering::SeqCst);

        key_event(DEBUG_KEY_TOGGLE, true, 0);
        assert!(DEBUG_TOGGLE.swap(false, Ordering::SeqCst));
        // Held down: the repeat flag and the down bit both keep it quiet.
        key_event(DEBUG_KEY_TOGGLE, true, VISE_KEY_MOD_REPEAT);
        key_event(DEBUG_KEY_TOGGLE, true, 0);
        assert!(!DEBUG_TOGGLE.swap(false, Ordering::SeqCst));
        key_event(DEBUG_KEY_TOGGLE, false, 0);
        key_event(DEBUG_KEY_TOGGLE, true, 0);
        assert!(DEBUG_TOGGLE.swap(false, Ordering::SeqCst));

        // Unrelated keys do nothing.
        key_event(0x41, true, 0);
        assert!(!DEBUG_TOGGLE.load(Ordering::SeqCst));
        assert!(!DEBUG_PAGE.load(Ordering::SeqCst));

        key_event(DEBUG_KEY_NEXT, true, 0);
        assert!(DEBUG_PAGE.swap(false, Ordering::SeqCst));
        assert!(!DEBUG_TOGGLE.load(Ordering::SeqCst));
        key_event(DEBUG_KEY_NEXT, false, 0);
        key_event(DEBUG_KEY_NEXT, true, 0);
        assert!(DEBUG_PAGE.swap(false, Ordering::SeqCst));
    }
}
