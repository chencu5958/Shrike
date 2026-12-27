//! The Shrike plugin: builds one `Engine`, loads the package's TypeScript
//! extensions, shows the init toast, registers the overlay HUD and forwards
//! tick / events between the host and Core.
//!
//! The entry point itself (`vise_plugin_init` and [`META`]) is in
//! [`super::build`]; this module is what that entry point hands to
//! [`super::entry::init`].

use super::gameui::generated_icon;
use super::hud;
use super::paths;
use super::phone::PhoneTile;
use super::{ViseHost, VisePlugin, VISE_LOG_INFO, VISE_OK};
use shrike_core::Engine;
use shrike_core::ui::ToastKind;

/// Host events the plugin answers.
pub const EVENTS: &[&str] = &["shrike.ping"];

/// Image id of the Shrike icon shown in the toast badge.
pub const TOAST_ICON: u64 = 1;

/// The phone home tile: id, label and the picture name its icon is uploaded as.
const TILE_NAME: &str = "shrike_core";
const TILE_LABEL: &str = "Shrike Core (TS)";
const TILE_ICON: &str = "shrike_core_icon";

pub struct ShrikePlugin {
    engine: Engine<ViseHost>,
    phone: PhoneTile,
}

// VISE serialises tick / event / init calls (all on the script tick thread),
// so the engine and its QuickJS runtime are only ever touched from one thread;
// the raw host pointer inside `ViseHost` is valid for the life of the module.
unsafe impl Send for ShrikePlugin {}

impl VisePlugin for ShrikePlugin {
    fn tick(&mut self, dt: f64, host: &ViseHost) {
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

    ShrikePlugin {
        engine,
        phone: PhoneTile::new(TILE_NAME, TILE_LABEL, TILE_ICON),
    }
}
