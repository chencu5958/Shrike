//! The phone side of the runtime: the active app, keys, typed text, text
//! focus, app tiles and the glass frame the apps draw into.

use super::*;

impl<H: Host> Engine<H> {
    /// True while Core's own app screen is considered open (set by a phone tap).
    pub fn phone_open(&self) -> bool {
        self.phone.tapped.load(std::sync::atomic::Ordering::SeqCst)
    }

    /// What the host last reported for the game phone (open flag + rect).
    pub fn phone_state(&self) -> PhoneState {
        PhoneState {
            open: self.phone.is_open(),
            rect: self.phone.rect(),
        }
    }

    /// The phone tile was tapped: open the app screen for a few seconds.
    pub fn phone_tapped(&mut self) {
        self.phone_until = self.now + 6.0;
        self.phone
            .tapped
            .store(true, std::sync::atomic::Ordering::SeqCst);
        // Only a real screen switch stops media: tapping the phone open with
        // the home already up must not pause the home's own media.
        if self.phone.active().as_deref() != Some(phone::CORE_APP) {
            self.screen_left_stop_media();
        }
        self.phone.set_active(phone::CORE_APP);
        self.phone.add_taps(phone::CORE_APP, 1);
    }

    /// The app whose screen is up on the phone (`None`: the home is showing).
    pub fn phone_active(&self) -> Option<String> {
        self.phone.active()
    }

    /// The phone display shared with the dev server and the glass worker
    /// (`/phone.frames` reads the frames the worker pushed from it).
    pub fn phone_shared(&self) -> std::sync::Arc<phone::PhoneShared> {
        self.phone.clone()
    }

    /// The player tapped the app screen (`n` taps since the last tick). The
    /// taps go to the active app's draw callback.
    pub fn phone_tap(&mut self, n: u32) {
        if let Some(id) = self.phone.active() {
            self.phone.add_taps(&id, n);
        }
    }

    /// True while the dev page previews the phone display: the app screen
    /// stays up with the game phone closed, so the game's own phone controls
    /// stay live and the host keyboard is not routed to the app (the page
    /// sends its own input through `phone_dev_key` / `phone_typed`).
    pub fn phone_preview(&self) -> bool {
        self.phone.is_preview()
    }

    /// A navigation key the dev page sent (`up`, `down`, `left`, `right`,
    /// `accept`, `back`) for the active app screen. An app with the default
    /// key mode (`AppKeys::App`) takes it as a key press of the phone's
    /// navigation; the game's own controls are not switched off for it.
    pub fn phone_dev_key(&mut self, name: &str) {
        let bit = match name {
            "up" => phone::KEY_UP,
            "down" => phone::KEY_DOWN,
            "left" => phone::KEY_LEFT,
            "right" => phone::KEY_RIGHT,
            "accept" => phone::KEY_ACCEPT,
            "back" => phone::KEY_BACK,
            _ => return,
        };
        let Some(active) = self.phone.active() else {
            return;
        };
        match self.phone.app_keys(&active).unwrap_or_default() {
            phone::AppKeys::App(_) => self.phone.push_keys(bit),
            // A game-mode app is driven by its SRK module's held keys, not
            // by navigation presses.
            phone::AppKeys::Game => {}
        }
    }

    /// Close the app screen and return to the phone home (the phone stays
    /// open). The host calls this when the phone's Back is pressed.
    pub fn phone_close_app(&mut self) {
        self.screen_left_stop_media();
        self.phone.clear_active();
    }

    /// Launch the app `id` from outside the phone shell (the dev page's app
    /// buttons): its screen goes up with one tap, like a tile launch.
    pub fn phone_launch(&mut self, id: &str) {
        if id == phone::CORE_APP {
            self.phone_tapped();
            return;
        }
        if self.phone.active().as_deref() != Some(id) {
            self.screen_left_stop_media();
        }
        self.phone.set_active(id);
        self.phone.add_taps(id, 1);
    }

    /// The app screen went away (Back to the home grid, another app
    /// launched, the phone re-opened): media the leaving screen owned stops
    /// unless its manifest declares the background capability.
    /// `background: [audio]` / `[video]` is the product guarantee — media
    /// keeps playing outside its own screen only when declared
    /// (shrike-music's now playing); everything else pauses here, so an app
    /// that forgot to stop its own media cannot keep playing.
    pub fn screen_left_stop_media(&mut self) {
        // Every track whose owner did not declare `background: [audio]`
        // pauses (each owner has its own track).
        for (owner, track) in self.phone.open_tracks() {
            if !self.apps.caps(&owner).bg_audio && track.state().0 {
                track.pause();
            }
        }
        let mut videos = self.phone.videos.lock().unwrap_or_else(|e| e.into_inner());
        for (vid, v) in videos.iter_mut() {
            if !v.is_playing() {
                continue;
            }
            let keep = self
                .apps
                .video_owner(vid)
                .map(|ext| self.apps.caps(&ext).bg_video)
                .unwrap_or(false);
            if !keep {
                v.set_playing(false);
            }
        }
    }

    /// (host tile name, label) of the app `id`, for the host's phone shell.
    pub fn phone_tile(&self, id: &str) -> Option<(String, String)> {
        self.phone.tile_of(id)
    }

    /// The phone display's draw list (filled by the apps' draw callbacks).
    pub fn phone_glass(&self) -> ui::SharedUi {
        self.phone.glass_frame()
    }

    /// True when the last tick drew a screen on the phone display.
    pub fn phone_glass_live(&self) -> bool {
        self.phone.is_live()
    }

    /// Raw keys pressed since the last tick (Win32 VK codes) for the app
    /// screen. Core owns the key policy: it maps the keys with the active
    /// app's [`phone::AppKeys`] and records whether that app takes the phone's
    /// navigation keys (the host then switches the game's own phone controls
    /// off). An app on [`phone::AppKeys::Game`] (or no app screen) leaves the
    /// phone's own navigation alone and gets no keys.
    pub fn phone_raw_keys(&mut self, vks: &[u32]) {
        let mode = self
            .phone
            .active()
            .map(|id| self.phone.app_keys(&id).unwrap_or_default())
            .unwrap_or(phone::AppKeys::Game);
        match mode {
            phone::AppKeys::Game => {
                self.phone.set_nav_override(false);
                let _ = self.phone.take_keys();
            }
            phone::AppKeys::App(map) => {
                self.phone.set_nav_override(true);
                let mut mask = 0u32;
                for vk in vks {
                    if let Some(bit) = map.action(*vk) {
                        mask |= bit;
                    }
                }
                if mask != 0 {
                    self.phone.push_keys(mask);
                }
            }
        }
    }

    /// The host's keyboard is not routed to the app screen (the dev page
    /// drives the app while previewing): the game's own phone controls stay
    /// live.
    pub fn phone_preview_keys_off(&mut self) {
        self.phone.set_nav_override(false);
    }

    /// Which raw keys are held down right now (Win32 VK codes), as the host
    /// reports them every tick. Only an app screen that takes the phone's
    /// keys has them (an SRK module with the `input` permission reads them);
    /// otherwise nothing is held.
    pub fn phone_held_keys(&mut self, held: &[u32]) {
        if self.phone.nav_override() {
            self.phone.set_held_keys(held);
        } else {
            self.phone.set_held_keys(&[]);
        }
    }

    /// Characters typed on the host keyboard for the phone apps
    /// (`shrike.phone.text()`).
    pub fn phone_typed(&mut self, text: &str) {
        self.phone.push_typed(text);
    }

    /// True while the active app takes the phone's navigation keys (the host
    /// switches the game's own phone controls off every tick).
    pub fn phone_nav_override(&self) -> bool {
        self.phone.nav_override()
    }

    /// The active app has a text field focused (`shrike.phone.textFocus`):
    /// the host keeps Backspace for the field instead of closing the screen.
    pub fn phone_text_focus(&mut self, on: bool) {
        self.phone.set_text_focus(on);
    }

    /// True while the active app has a text field focused.
    pub fn phone_text_focused(&self) -> bool {
        self.phone.text_focused()
    }

    /// The keyboard keys (Win32 VK codes) the active app screen takes from
    /// the game: its navigation key map, the typing keys while a text field
    /// is focused, and — when the active app's SRK module may read held keys
    /// (`input` permission) — every key (`true`). The host switches off only
    /// the game controls those keys would trigger and leaves the rest alone.
    pub fn phone_keys_taken(&self) -> (bool, Vec<u32>) {
        let Some(active) = self.phone.active() else {
            return (false, Vec::new());
        };
        let mut keys = Vec::new();
        if let Some(crate::phone::AppKeys::App(map)) = self.phone.app_keys(&active) {
            keys.extend(map.vk.iter().copied().filter(|vk| *vk != crate::phone::VK_UNBOUND));
        }
        if self.phone.text_focused() {
            keys.extend_from_slice(&crate::phone::TYPED_KEYS);
        }
        keys.sort_unstable();
        keys.dedup();
        let all = self
            .srk
            .with(|reg| reg.app_reads_input(&active))
            .unwrap_or(false);
        (all, keys)
    }

    /// Advance Core by `dt` seconds. The host advances the game world separately.
    /// Phone apps: register the tiles the host does not have yet and take the
    /// launches of the registered ones into the app's tap counter.
    pub(super) fn poll_phone_apps(&mut self) {
        let pending: Vec<(String, String, String, bool, Option<crate::phone::TileIcon>)> = {
            let apps = self.phone.apps.lock().unwrap_or_else(|e| e.into_inner());
            apps.iter()
                .filter(|a| a.name != phone::CORE_APP)
                .map(|a| {
                    (
                        a.id.clone(),
                        a.name.clone(),
                        a.label.clone(),
                        !a.tile,
                        a.icon.clone(),
                    )
                })
                .collect()
        };
        for (id, name, label, needs_tile, icon) in pending {
            if needs_tile {
                if !self.host.phone_tile_add(&name, &label, icon.as_ref()) {
                    continue;
                }
                {
                    let mut apps = self.phone.apps.lock().unwrap_or_else(|e| e.into_inner());
                    if let Some(app) = apps.iter_mut().find(|a| a.id == id) {
                        app.tile = true;
                    }
                }
                self.log(format!("phone app tile added: {label}"));
            }
            let taps = self.host.phone_tile_poll(&name);
            if taps > 0 {
                // A launch puts this app's screen up (switching from any
                // other). Only a real switch stops the leaving screen's
                // media: relaunching the app that is already up must not
                // pause its own playback.
                if self.phone.active().as_deref() != Some(id.as_str()) {
                    self.screen_left_stop_media();
                }
                self.phone.set_active(&id);
                self.phone.add_taps(&id, taps);
            }
        }
    }
}
