//! Phone state shared between the tick side (`Engine`) and the extension
//! runtime's `shrike.phone.*`:
//!
//! - `tapped`: Core's own flag, set for a few seconds when the phone tile is
//!   tapped (`shrike.phone.tileTapped()`).
//! - `open` / `rect`: what the host reports every tick
//!   (`shrike.phone.isOpen()`, `screenRect()`, `screenPixels()`): the host's
//!   phone-is-open query and its calibrated, normalized 0..1 phone screen
//!   rectangle (used to anchor an overlay to the phone glass).
//! - `glass` / `drawing` / `live`: the phone display. An app draws its screen
//!   with the ordinary `shrike.ui.*` calls inside its `shrike.phone.app`
//!   callback; while that callback runs the ops land in `glass` (display
//!   pixels, [`GLASS_W`] x [`GLASS_H`]) instead of the overlay frame, and the
//!   host draws that list on the phone's own render target - on the 3D phone
//!   in the player's hand, 1:1 with the glass.
//! - `apps`: the app tiles (`shrike.phone.app`) and their launches.

use crate::ui::{self, SharedUi};
use std::sync::Mutex;
use std::sync::atomic::{AtomicBool, AtomicU32, Ordering};


mod keys;
pub use keys::*;
mod live;
pub use live::{LiveFrames, LiveOverlay, Watch};

/// The phone display's pixel size: the size the game's own phone apps use.
pub const GLASS_W: f32 = 690.0;
pub const GLASS_H: f32 = 1206.0;
/// Core's own app tile: the host registers it at start-up and reports its
/// taps through [`PhoneShared::tapped`]; an extension attaches its screen to
/// it with `shrike.phone.app("shrike_core", ...)`.
pub const CORE_APP: &str = "shrike_core";

/// A phone tile's icon: RGBA8 pixels an extension supplied
/// (`shrike.phone.app(id, label, draw, { icon: "icon.png" })`, decoded from
/// the extension's `assets/` folder). Without one the host draws its own
/// generated icon.
#[derive(Clone, Debug, PartialEq)]
pub struct TileIcon {
    pub width: u32,
    pub height: u32,
    pub rgba: Vec<u8>,
}

/// One app on the phone: its tile and its pending launches.
#[derive(Clone, Debug, PartialEq)]
pub struct PhoneApp {
    /// The extension-facing id (`shrike.phone.app(id, ...)`).
    pub id: String,
    /// The host-side tile name (`[A-Za-z0-9_]`).
    pub name: String,
    /// The text under the tile.
    pub label: String,
    /// The tile's icon (`None`: the host's generated one).
    pub icon: Option<TileIcon>,
    /// What the app screen does with the phone's keyboard.
    pub keys: AppKeys,
    /// True once the host accepted the tile.
    pub tile: bool,
    /// Launches the extension has not taken yet.
    pub taps: u32,
}

/// Normalized phone screen rectangle for 16:9 screens, the default the host
/// starts from before it reports its own (`0.775, 0.445, 0.175, 0.485`).
pub const DEFAULT_RECT: [f32; 4] = [0.775, 0.445, 0.175, 0.485];

pub struct PhoneShared {
    /// Core: the phone tile was tapped (show the app screen for a while).
    pub tapped: AtomicBool,
    /// Host: the game phone is open.
    pub open: AtomicBool,
    /// The dev page is previewing the phone display: keep the app screen
    /// alive (and drawing) while the game phone is closed. Without it the
    /// screen belongs to the game phone and is put away with it.
    pub preview: AtomicBool,
    /// Host: normalized phone screen rect, x y w h.
    pub rect: Mutex<[f32; 4]>,
    /// The phone display's draw list, filled by the apps' draw callbacks.
    pub glass: SharedUi,
    /// True while the app draw callbacks run (`shrike.ui.*` goes to `glass`).
    pub drawing: AtomicBool,
    /// True when the last tick drew a screen on the glass.
    pub live: AtomicBool,
    /// The frames the raster worker pushed to the game, for the dev page
    /// (`/phone.frames`): the worker publishes into it while a page watches.
    pub live_frames: std::sync::Arc<LiveFrames>,
    /// The apps and their tiles.
    pub apps: Mutex<Vec<PhoneApp>>,
    /// Navigation keys pressed since the last app tick (bits: [`KEY_UP`] ...).
    /// The host fills it while an app screen is up and the game's own phone
    /// navigation is switched off.
    pub keys: AtomicU32,
    /// Raw key presses (Win32 VK codes, 0..255) from the host key callback,
    /// one bit per key: the host does not decide what the app takes, Core maps
    /// them with the active app's [`AppKeys`] every tick.
    pub raw_keys: [AtomicU32; 8],
    /// Text typed on the game keyboard since the last `shrike.phone.text()`
    /// (printable ASCII; `\u{8}` for Backspace). The host decides how a key
    /// becomes a character; the app only reads what was typed while it is up.
    pub typed: Mutex<String>,
    /// True while the active app takes the phone's navigation keys (the host
    /// switches the game's own phone controls off).
    pub nav_override: AtomicBool,
    /// True while the active app has a text field focused
    /// (`shrike.phone.textFocus`): the host then lets Backspace edit the text
    /// instead of treating the phone's Back event as "close the app screen".
    pub text_focus: AtomicBool,
    /// The app whose screen is up: `None` while the phone home is showing.
    /// Set by a tile launch, cleared when the phone closes or the app's draw
    /// callback draws nothing.
    pub active: Mutex<Option<String>>,
    /// Videos opened by extensions (`shrike.phone.video`), by id.
    pub videos: Mutex<std::collections::HashMap<String, crate::video::Video>>,
    /// The one output device every audio track mixes into.
    pub mixer: std::sync::Arc<crate::audio::Mixer>,
    /// Audio tracks by owner (extension id, or `srk:<module id>`), created on
    /// first use: `shrike.phone.audio` gives each extension its own.
    pub tracks: Mutex<std::collections::HashMap<String, std::sync::Arc<crate::audio::Audio>>>,
    /// Raw keys held down right now (Win32 VK codes, one bit per key): the
    /// host reports them every tick; an SRK module with the `input`
    /// permission reads them through its `SrkContext`.
    pub held_keys: [AtomicU32; 8],
}

impl PhoneShared {
    pub fn new() -> Self {
        let glass = ui::shared();
        {
            let mut frame = glass.lock().unwrap_or_else(|e| e.into_inner());
            frame.width = GLASS_W;
            frame.height = GLASS_H;
        }
        Self {
            tapped: AtomicBool::new(false),
            open: AtomicBool::new(false),
            preview: AtomicBool::new(false),
            rect: Mutex::new(DEFAULT_RECT),
            glass,
            drawing: AtomicBool::new(false),
            live: AtomicBool::new(false),
            live_frames: std::sync::Arc::new(LiveFrames::new()),
            apps: Mutex::new(Vec::new()),
            keys: AtomicU32::new(0),
            raw_keys: std::array::from_fn(|_| AtomicU32::new(0)),
            typed: Mutex::new(String::new()),
            nav_override: AtomicBool::new(false),
            text_focus: AtomicBool::new(false),
            active: Mutex::new(None),
            videos: Mutex::new(std::collections::HashMap::new()),
            mixer: crate::audio::Mixer::new(),
            tracks: Mutex::new(std::collections::HashMap::new()),
            held_keys: std::array::from_fn(|_| AtomicU32::new(0)),
        }
    }

    /// True while an app's draw callback runs (ui ops go to the glass).
    pub fn is_drawing(&self) -> bool {
        self.drawing.load(Ordering::SeqCst)
    }

    /// True when the last tick drew a screen on the phone display.
    pub fn is_live(&self) -> bool {
        self.live.load(Ordering::SeqCst)
    }

    /// The phone display's draw list.
    pub fn glass_frame(&self) -> SharedUi {
        self.glass.clone()
    }

    /// Register an app (`shrike.phone.app`). The host-side tile name is
    /// `shrike_<id>`; Core's own app keeps the tile the host already has.
    /// Returns the host-side tile name.
    pub fn add_app(&self, id: &str, label: &str, keys: AppKeys) -> String {
        self.add_app_with_icon(id, label, keys, None)
    }

    /// [`PhoneShared::add_app`] with a tile icon; registering again replaces
    /// the key mode and, when one is given, the icon.
    pub fn add_app_with_icon(
        &self,
        id: &str,
        label: &str,
        keys: AppKeys,
        icon: Option<TileIcon>,
    ) -> String {
        let id = id.trim();
        let id = if id.is_empty() { "app" } else { id };
        let name = if id == CORE_APP {
            CORE_APP.to_string()
        } else {
            let mut name = String::from("shrike_");
            for c in id.chars() {
                if c.is_ascii_alphanumeric() || c == '_' {
                    name.push(c.to_ascii_lowercase());
                } else {
                    name.push('_');
                }
            }
            name
        };
        let mut apps = self.apps.lock().unwrap_or_else(|e| e.into_inner());
        if let Some(app) = apps.iter_mut().find(|a| a.id == id) {
            // Registering again replaces the app's key mode (and its icon).
            app.keys = keys;
            if icon.is_some() {
                app.icon = icon;
            }
        } else {
            apps.push(PhoneApp {
                id: id.to_string(),
                tile: name == CORE_APP,
                name: name.clone(),
                label: if label.trim().is_empty() { id } else { label }.to_string(),
                icon,
                keys,
                taps: 0,
            });
        }
        name
    }

    /// The tile icon of app `id`, when it registered one.
    pub fn tile_icon(&self, id: &str) -> Option<TileIcon> {
        let apps = self.apps.lock().unwrap_or_else(|e| e.into_inner());
        apps.iter().find(|a| a.id == id).and_then(|a| a.icon.clone())
    }

    /// What the app `id` does with the phone's keyboard, if it is registered.
    pub fn app_keys(&self, id: &str) -> Option<AppKeys> {
        let apps = self.apps.lock().unwrap_or_else(|e| e.into_inner());
        apps.iter().find(|a| a.id == id).map(|a| a.keys)
    }

    /// The launches of `id` not yet taken by its app, cleared.
    pub fn take_taps(&self, id: &str) -> u32 {
        let mut apps = self.apps.lock().unwrap_or_else(|e| e.into_inner());
        match apps.iter_mut().find(|a| a.id == id) {
            Some(app) => std::mem::take(&mut app.taps),
            None => 0,
        }
    }

    /// Add launches to `id` (the built-in tile's taps arrive this way).
    pub fn add_taps(&self, id: &str, n: u32) {
        let mut apps = self.apps.lock().unwrap_or_else(|e| e.into_inner());
        if let Some(app) = apps.iter_mut().find(|a| a.id == id) {
            app.taps += n;
        }
    }

    /// Put `id`'s screen up (a tile launch switches to it).
    pub fn set_active(&self, id: &str) {
        let mut active = self.active.lock().unwrap_or_else(|e| e.into_inner());
        if active.as_deref() != Some(id) {
            self.text_focus.store(false, Ordering::SeqCst);
        }
        *active = Some(id.to_string());
    }

    /// Add navigation keys pressed for the app screen.
    pub fn push_keys(&self, mask: u32) {
        self.keys.fetch_or(mask, Ordering::SeqCst);
    }

    /// The navigation keys since the last call (bits: [`KEY_UP`] ...), cleared.
    pub fn take_keys(&self) -> u32 {
        self.keys.swap(0, Ordering::SeqCst)
    }

    /// Record a raw key press (Win32 VK code) from the host key callback.
    /// Codes outside 0..255 are ignored.
    pub fn push_raw_key(&self, vk: u32) {
        if vk < 256 {
            self.raw_keys[(vk / 32) as usize].fetch_or(1 << (vk % 32), Ordering::SeqCst);
        }
    }

    /// The raw key presses since the last call (Win32 VK codes), cleared.
    pub fn take_raw_keys(&self) -> Vec<u32> {
        let mut out = Vec::new();
        for (i, word) in self.raw_keys.iter().enumerate() {
            let mut bits = word.swap(0, Ordering::SeqCst);
            while bits != 0 {
                out.push(i as u32 * 32 + bits.trailing_zeros());
                bits &= bits - 1;
            }
        }
        out
    }

    /// Record which raw keys are held down right now (Win32 VK codes). Called
    /// once per tick by the host adapter; codes outside 0..255 are ignored.
    pub fn set_held_keys(&self, vks: &[u32]) {
        let mut words = [0u32; 8];
        for vk in vks {
            if *vk < 256 {
                words[(vk / 32) as usize] |= 1 << (vk % 32);
            }
        }
        for (word, bits) in self.held_keys.iter().zip(words) {
            word.store(bits, Ordering::SeqCst);
        }
    }

    /// The raw keys held down right now (Win32 VK codes), ascending.
    pub fn held_keys(&self) -> Vec<u32> {
        let mut out = Vec::new();
        for (i, word) in self.held_keys.iter().enumerate() {
            let mut bits = word.load(Ordering::SeqCst);
            while bits != 0 {
                out.push(i as u32 * 32 + bits.trailing_zeros());
                bits &= bits - 1;
            }
        }
        out
    }

    /// Record characters typed on the host keyboard (`shrike.phone.text`).
    /// An app that never reads the text (the keyboard is its own controller)
    /// must not grow this buffer without bound: the last 256 characters are
    /// kept.
    pub fn push_typed(&self, text: &str) {
        if !text.is_empty() {
            let mut typed = self.typed.lock().unwrap_or_else(|e| e.into_inner());
            typed.push_str(text);
            let len = typed.chars().count();
            if len > 256 {
                let keep: String = typed.chars().skip(len - 256).collect();
                *typed = keep;
            }
        }
    }

    /// The characters typed since the last call, cleared.
    pub fn take_typed(&self) -> String {
        std::mem::take(&mut *self.typed.lock().unwrap_or_else(|e| e.into_inner()))
    }

    /// True while the active app takes the phone's navigation keys.
    pub fn nav_override(&self) -> bool {
        self.nav_override.load(Ordering::SeqCst)
    }

    /// Record whether the active app takes the phone's navigation keys.
    pub fn set_nav_override(&self, on: bool) {
        self.nav_override.store(on, Ordering::SeqCst);
    }

    /// Record whether the active app has a text field focused.
    pub fn set_text_focus(&self, on: bool) {
        self.text_focus.store(on, Ordering::SeqCst);
    }

    /// True while the active app has a text field focused.
    pub fn text_focused(&self) -> bool {
        self.text_focus.load(Ordering::SeqCst)
    }

    /// Back to the phone home: no app screen.
    pub fn clear_active(&self) {
        *self.active.lock().unwrap_or_else(|e| e.into_inner()) = None;
        self.nav_override.store(false, Ordering::SeqCst);
        self.text_focus.store(false, Ordering::SeqCst);
    }

    /// The app whose screen is up, if any.
    pub fn active(&self) -> Option<String> {
        self.active.lock().unwrap_or_else(|e| e.into_inner()).clone()
    }

    /// Clear `id`'s screen if it is the active app (the app drew nothing).
    pub fn done(&self, id: &str) {
        let mut active = self.active.lock().unwrap_or_else(|e| e.into_inner());
        if active.as_deref() == Some(id) {
            *active = None;
            self.nav_override.store(false, Ordering::SeqCst);
            self.text_focus.store(false, Ordering::SeqCst);
        }
    }

    /// (host tile name, label) of app `id`.
    pub fn tile_of(&self, id: &str) -> Option<(String, String)> {
        let apps = self.apps.lock().unwrap_or_else(|e| e.into_inner());
        apps.iter()
            .find(|a| a.id == id)
            .map(|a| (a.name.clone(), a.label.clone()))
    }

    /// True while the game phone is open (host-reported).
    pub fn is_open(&self) -> bool {
        self.open.load(Ordering::SeqCst)
    }

    /// True while the dev page previews the phone display (the app screen
    /// stays up even with the game phone closed).
    pub fn is_preview(&self) -> bool {
        self.preview.load(Ordering::SeqCst)
    }

    /// Turn the dev preview on / off. Turning it off while the game phone is
    /// closed puts the screen away, exactly like closing the game phone.
    /// Returns true when the screen was put away by this call (the caller
    /// stops the leaving screen's media).
    pub fn set_preview(&self, on: bool) -> bool {
        let was = self.preview.swap(on, Ordering::SeqCst);
        if was && !on && !self.is_open() && self.active().is_some() {
            self.clear_active();
            self.keys.store(0, Ordering::SeqCst);
            for word in self.raw_keys.iter() {
                word.store(0, Ordering::SeqCst);
            }
            return true;
        }
        false
    }

    /// The audio track of `owner` (created on first use; the track's thread
    /// only opens the output device when a file is actually played).
    pub fn audio_for(&self, owner: &str) -> std::sync::Arc<crate::audio::Audio> {
        let mut tracks = self.tracks.lock().unwrap_or_else(|e| e.into_inner());
        tracks
            .entry(owner.to_string())
            .or_insert_with(|| std::sync::Arc::new(crate::audio::Audio::new(self.mixer.clone())))
            .clone()
    }

    /// The audio track of `owner`, when it ever opened one.
    pub fn track(&self, owner: &str) -> Option<std::sync::Arc<crate::audio::Audio>> {
        self.tracks
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .get(owner)
            .cloned()
    }

    /// The tracks that have a file open: (owner, track).
    pub fn open_tracks(&self) -> Vec<(String, std::sync::Arc<crate::audio::Audio>)> {
        let tracks = self.tracks.lock().unwrap_or_else(|e| e.into_inner());
        tracks
            .iter()
            .filter(|(_, track)| !track.id().is_empty())
            .map(|(owner, track)| (owner.clone(), track.clone()))
            .collect()
    }

    /// Silence (`true`) or restore every track's output. Decoding, the clock
    /// and the spectrum keep running (the dev page can take over the sound).
    pub fn set_audio_muted(&self, muted: bool) {
        let tracks = self.tracks.lock().unwrap_or_else(|e| e.into_inner());
        for track in tracks.values() {
            track.set_muted(muted);
        }
    }

    /// The normalized phone screen rect, x y w h.
    pub fn rect(&self) -> [f32; 4] {
        *self.rect.lock().unwrap_or_else(|e| e.into_inner())
    }

    /// Store what the host reported. A degenerate rect (w or h <= 0) keeps
    /// the last good one.
    pub fn set(&self, state: crate::api::PhoneState) {
        self.open.store(state.open, Ordering::SeqCst);
        // The phone was put away: whatever screen was up is gone (unless the
        // dev page is previewing it: then the screen stays up for the page).
        if !state.open && !self.is_preview() {
            self.clear_active();
            self.keys.store(0, Ordering::SeqCst);
            self.nav_override.store(false, Ordering::SeqCst);
            for word in self.raw_keys.iter() {
                word.store(0, Ordering::SeqCst);
            }
        }
        if state.rect[2] > 0.0 && state.rect[3] > 0.0 {
            *self.rect.lock().unwrap_or_else(|e| e.into_inner()) = state.rect;
        }
    }
}

impl Default for PhoneShared {
    fn default() -> Self {
        Self::new()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::api::PhoneState;

    #[test]
    fn defaults_to_closed_with_the_16_9_rect() {
        let phone = PhoneShared::new();
        assert!(!phone.is_open());
        assert_eq!(phone.rect(), DEFAULT_RECT);
    }

    #[test]
    fn set_stores_open_and_rect_but_keeps_the_last_good_rect() {
        let phone = PhoneShared::new();
        phone.set(PhoneState {
            open: true,
            rect: [0.1, 0.2, 0.3, 0.4],
        });
        assert!(phone.is_open());
        assert_eq!(phone.rect(), [0.1, 0.2, 0.3, 0.4]);

        phone.set(PhoneState {
            open: false,
            rect: [0.0, 0.0, 0.0, 0.0],
        });
        assert!(!phone.is_open());
        assert_eq!(phone.rect(), [0.1, 0.2, 0.3, 0.4], "degenerate rect ignored");
    }

    #[test]
    fn the_default_key_map_is_arrows_and_enter_with_back_unbound() {
        let map = KeyMap::DEFAULT;
        assert_eq!(map.action(0x26), Some(KEY_UP));
        assert_eq!(map.action(0x28), Some(KEY_DOWN));
        assert_eq!(map.action(0x25), Some(KEY_LEFT));
        assert_eq!(map.action(0x27), Some(KEY_RIGHT));
        assert_eq!(map.action(0x0D), Some(KEY_ACCEPT));
        // Esc (pause) and the unbound sentinel produce nothing.
        assert_eq!(map.action(0x1B), None);
        assert_eq!(map.action(VK_UNBOUND), None);
        assert_eq!(map.action(0x57), None, "W is not bound by default");
    }

    #[test]
    fn a_custom_key_map_rebinds_and_unbinds() {
        // WASD + Space, back on Backspace.
        let map = KeyMap::new([0x57, 0x53, 0x41, 0x44, 0x20, 0x08]);
        assert_eq!(map.action(0x57), Some(KEY_UP));
        assert_eq!(map.action(0x53), Some(KEY_DOWN));
        assert_eq!(map.action(0x41), Some(KEY_LEFT));
        assert_eq!(map.action(0x44), Some(KEY_RIGHT));
        assert_eq!(map.action(0x20), Some(KEY_ACCEPT));
        assert_eq!(map.action(0x08), Some(KEY_BACK));
        // The old bindings are gone.
        assert_eq!(map.action(0x26), None);

        // Two actions on the same key: the first wins, the key is not dropped.
        let shared = KeyMap::new([0x20, VK_UNBOUND, VK_UNBOUND, VK_UNBOUND, 0x20, VK_UNBOUND]);
        assert_eq!(shared.action(0x20), Some(KEY_UP));
    }

    #[test]
    fn an_app_keeps_its_key_mode_and_reregistering_replaces_it() {
        let phone = PhoneShared::new();
        assert_eq!(phone.app_keys("missing"), None);
        phone.add_app("pad", "Pad", AppKeys::App(KeyMap::DEFAULT));
        assert_eq!(phone.app_keys("pad"), Some(AppKeys::App(KeyMap::DEFAULT)));
        assert_eq!(
            phone.app_keys("pad"),
            Some(AppKeys::default()),
            "the default is the app key map"
        );
        let wasd = AppKeys::App(KeyMap::new([0x57, 0x53, 0x41, 0x44, 0x20, 0]));
        phone.add_app("pad", "Pad", wasd);
        assert_eq!(phone.app_keys("pad"), Some(wasd));
        phone.add_app("pad", "Pad", AppKeys::Game);
        assert_eq!(phone.app_keys("pad"), Some(AppKeys::Game));
    }

    #[test]
    fn raw_keys_round_trip_once_and_ignore_out_of_range_codes() {
        let phone = PhoneShared::new();
        phone.push_raw_key(0x27);
        phone.push_raw_key(0x27);
        phone.push_raw_key(0x0D);
        phone.push_raw_key(0xFF);
        phone.push_raw_key(0x100);
        assert_eq!(phone.take_raw_keys(), vec![0x0D, 0x27, 0xFF]);
        assert!(phone.take_raw_keys().is_empty());
    }

    #[test]
    fn closing_the_phone_clears_the_nav_override_and_the_raw_keys() {
        let phone = PhoneShared::new();
        phone.set_active("one");
        phone.set_nav_override(true);
        phone.push_raw_key(0x26);
        phone.set(PhoneState {
            open: false,
            rect: [0.0, 0.0, 0.0, 0.0],
        });
        assert!(!phone.nav_override());
        assert!(phone.take_raw_keys().is_empty());
        assert_eq!(phone.active(), None);
    }

    #[test]
    fn done_clears_the_nav_override_only_for_the_active_app() {
        let phone = PhoneShared::new();
        phone.set_active("one");
        phone.set_nav_override(true);
        phone.done("other");
        assert!(phone.nav_override(), "another app finishing changes nothing");
        phone.done("one");
        assert!(!phone.nav_override());
        assert_eq!(phone.active(), None);
    }

    #[test]
    fn the_dev_preview_keeps_the_screen_alive_while_the_phone_is_closed() {
        let phone = PhoneShared::new();
        assert!(!phone.is_preview(), "off by default");
        phone.set_preview(true);
        phone.set_active("one");
        phone.push_keys(KEY_UP);
        phone.set(PhoneState {
            open: false,
            rect: [0.0, 0.0, 0.0, 0.0],
        });
        assert_eq!(phone.active().as_deref(), Some("one"), "the preview keeps the screen up");
        assert_eq!(phone.take_keys(), KEY_UP, "its keys are kept for the previewed app");

        // Turning the preview off while the phone is closed puts the screen away.
        assert!(phone.set_preview(false), "the screen was put away");
        assert_eq!(phone.active(), None);
        assert!(!phone.set_preview(false), "nothing left to put away");

        // With the phone open the preview flag changes nothing.
        phone.set_preview(true);
        phone.set_active("one");
        phone.set(PhoneState {
            open: true,
            rect: [0.0, 0.0, 0.0, 0.0],
        });
        assert!(!phone.set_preview(false), "the open phone keeps the screen");
        assert_eq!(phone.active().as_deref(), Some("one"));
    }
}
