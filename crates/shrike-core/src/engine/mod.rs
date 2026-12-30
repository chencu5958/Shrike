//! The Core runtime: [`Engine`] and its tick pipeline.
//!
//! The struct and `tick` live here; the rest of the methods are spread over
//! sibling modules as `impl<H: Host> Engine<H>` blocks:
//!
//! - [`dispatch`] - incidents, 911 calls and the wanted/evade loop.
//! - `pause` - the game's pause menu (ESC) and the `background` capability.
//! - `bus_sync` - Core's own `shrike.menu` / `shrike.phone.focus` topics.
//! - `phone` - phone apps, keys, text focus and the glass frame.
//! - `extensions` - loading / hot reload / eval of the extension bundles.
//! - `debug_dev` - telemetry, DebugUI toggles and the local dev server.

use crate::api::*;
use crate::apps;
use crate::debug;
use crate::dev;
use crate::ext;
use crate::loader::extpkg;
use crate::phone;
use crate::storage;
use crate::ui;

use dispatch::{ARRIVE_M, EVADE_M, EVADE_S, WAVE_GAP_S, desired_units, reinforcement_role};
use extensions::{ExtDirState, ExtWatch};

/// Time a call into the host (the game): `host_time!(acc, expr)` runs `expr`,
/// adds its wall time in microseconds to the `u32` `acc` and returns the value.
macro_rules! host_time {
    ($acc:ident, $e:expr) => {{
        let __start = std::time::Instant::now();
        let __value = $e;
        $acc = $acc.saturating_add(__start.elapsed().as_micros().min(u32::MAX as u128) as u32);
        __value
    }};
}

mod bus_sync;
mod debug_dev;
pub mod dispatch;
mod extensions;
mod pause;
mod phone_apps;
mod srk;
#[cfg(test)]
mod tests;

pub use dispatch::{Incident, Unit, UnitState};

/// How long the host has to report a new language in a row before Core takes
/// it: the game answers `en` for a moment on some transitions (seen when its
/// settings opened), and a one-off answer must not flip the UI.
pub const LANGUAGE_SETTLE_S: f64 = 3.0;

/// One toast on screen: text, severity, when it appeared and when it ends.
#[derive(Clone)]
struct Toast {
    text: String,
    kind: ui::ToastKind,
    /// Optional badge image (an id registered with `Engine::upload_image`).
    icon: Option<u64>,
    start: f64,
    until: f64,
}

/// Core runtime. The host calls `tick` from its script/frame callback.
pub struct Engine<H: Host> {
    host: H,
    now: f64,
    incidents: Vec<Incident>,
    next_incident_id: u64,
    events: Vec<String>,
    ext: Option<ext::ExtRuntime>,
    ext_events: Vec<(String, String)>,
    ui: ui::SharedUi,
    phone: std::sync::Arc<phone::PhoneShared>,
    toast: Option<Toast>,
    /// Text / kind / icon of the card currently uploaded as `TOAST_IMAGE_ID`:
    /// the toast image is re-rasterized only when this changes.
    toast_image_key: Option<(String, ui::ToastKind, Option<u64>)>,
    phone_until: f64,
    ext_dir: Option<ExtDirState>,
    /// The background thread that rescans the extensions folder.
    ext_watch: Option<ExtWatch>,
    ext_check_at: f64,
    ext_failures: usize,
    telemetry: debug::Telemetry,
    debug_view: debug::DebugView,
    dev: Option<dev::DevServer>,
    /// Extension packages as the dev server serves them (id, version, bundle).
    ext_packages: Vec<dev::DevExt>,
    /// Capability grants, the pause flag and the app data bus (`apps/`).
    apps: std::sync::Arc<apps::Apps>,
    /// The game's pause menu is open: everything without a `background`
    /// capability is stopped (the phone glass keeps its last frame).
    paused: bool,
    /// Draw list of the phone glass when the menu opened, put back on every
    /// paused tick (the frame buffer is rebuilt from scratch each tick).
    paused_glass: Vec<ui::DrawCmd>,
    /// Audio owners (extension / module) and videos paused for the menu,
    /// resumed when it closes.
    paused_audio: Vec<String>,
    paused_videos: Vec<String>,
    /// True while the dev page takes over the audio (the tracks are muted).
    audio_muted: bool,
    /// Last published `shrike.menu` + `shrike.phone.focus` + `shrike.language`
    /// signature.
    state_sig: String,
    /// The game's language as the host last reported it (English when the
    /// host cannot tell): what `shrike.game.language()` returns and what
    /// `shrike.language` on the bus carries.
    language: GameLanguage,
    /// Extension data (`shrike.storage`): `<data dir>/extensions/<id>/...`.
    storage: std::sync::Arc<storage::Storage>,
    /// True once [`Engine::set_data_dir`] was called (the host's data dir);
    /// otherwise the extensions folder decides (`<package>/data`).
    data_dir_set: bool,
    /// `shrike.host.openUrl`: the host adapter's browser opener, when it has
    /// one ([`Engine::set_open_url`]).
    open_url: Option<std::sync::Arc<dyn Fn(&str) -> bool + Send + Sync>>,
    /// True once the host has answered with a language at all: the first
    /// answer is taken at once, later changes wait for [`LANGUAGE_SETTLE_S`].
    language_seen: bool,
    /// A different language the host is reporting, and since when.
    pending_language: Option<(GameLanguage, f64)>,
    /// The game's world clock as the host last reported it (`None` until it
    /// answers once): `shrike.game.clock()`.
    game_time: Option<GameTime>,
    /// SRK modules registered with Core (`srk`): the host adapter registers
    /// the native capabilities it ships; extensions see them as
    /// `shrike.srk.<id>.<fn>`.
    srk: crate::srk::SrkShared,
}

impl<H: Host> Engine<H> {
    pub fn new(host: H) -> Self {
        Self {
            host,
            now: 0.0,
            incidents: Vec::new(),
            next_incident_id: 1,
            events: Vec::new(),
            ext: None,
            ext_events: Vec::new(),
            ui: ui::shared(),
            phone: std::sync::Arc::new(phone::PhoneShared::new()),
            toast: None,
            toast_image_key: None,
            phone_until: 0.0,
            ext_dir: None,
            ext_watch: None,
            ext_check_at: 0.0,
            ext_failures: 0,
            telemetry: debug::Telemetry::default(),
            debug_view: debug::DebugView::default(),
            dev: None,
            ext_packages: Vec::new(),
            apps: std::sync::Arc::new(apps::Apps::new()),
            paused: false,
            paused_glass: Vec::new(),
            paused_audio: Vec::new(),
            paused_videos: Vec::new(),
            audio_muted: false,
            state_sig: String::new(),
            language: GameLanguage::english(),
            language_seen: false,
            pending_language: None,
            game_time: None,
            storage: std::sync::Arc::new(storage::Storage::new(std::path::PathBuf::from("data"))),
            data_dir_set: false,
            open_url: None,
            srk: crate::srk::SrkRegistry::new_shared(),
        }
    }

    /// Let extensions open a URL in the player's default browser
    /// (`shrike.host.openUrl`); the host adapter supplies the opener.
    pub fn set_open_url(&mut self, opener: impl Fn(&str) -> bool + Send + Sync + 'static) {
        self.open_url = Some(std::sync::Arc::new(opener));
    }

    /// Folder for `shrike.storage`: the host's per-user data folder
    /// (`Host::data_dir`). Without it Core uses `<package>/data` next to the
    /// extensions.
    pub fn set_data_dir(&mut self, dir: &std::path::Path) {
        self.storage = std::sync::Arc::new(storage::Storage::new(dir.to_path_buf()));
        self.data_dir_set = true;
    }

    /// The folder `shrike.storage` writes to.
    pub fn data_dir(&self) -> &std::path::Path {
        self.storage.root()
    }

    /// The draw frame the host overlay callback replays every frame.
    pub fn ui_frame(&self) -> ui::SharedUi {
        self.ui.clone()
    }

    /// Show a bottom-right success toast for `seconds` (rebuilt every tick).
    pub fn toast(&mut self, text: &str, seconds: f64) {
        self.toast_kind(ui::ToastKind::Success, text, seconds);
    }

    /// Show a bottom-right toast with an explicit kind (accent colour and
    /// badge glyph). A newer toast replaces the one on screen.
    pub fn toast_kind(&mut self, kind: ui::ToastKind, text: &str, seconds: f64) {
        self.toast_kind_icon(kind, text, seconds, None);
    }

    /// Like [`Engine::toast_kind`], but the badge shows the image `icon`
    /// (registered with [`Engine::upload_image`]) instead of the glyph.
    pub fn toast_kind_icon(
        &mut self,
        kind: ui::ToastKind,
        text: &str,
        seconds: f64,
        icon: Option<u64>,
    ) {
        self.toast = Some(Toast {
            text: text.to_string(),
            kind,
            icon,
            start: self.now,
            until: self.now + seconds,
        });
    }

    /// Register (or replace) an RGBA8 image under `id`; a toast can show it in
    /// its badge.
    pub fn upload_image(&mut self, id: u64, width: u32, height: u32, rgba: Vec<u8>) {
        let mut frame = self.ui.lock().unwrap_or_else(|e| e.into_inner());
        frame.upload_image(id, width, height, rgba);
    }

    /// Extensions that failed to load on the last [`Engine::load_extensions_dir`].
    pub fn ext_failures(&self) -> usize {
        self.ext_failures
    }

    pub fn host(&self) -> &H {
        &self.host
    }

    pub fn host_mut(&mut self) -> &mut H {
        &mut self.host
    }

    pub fn now(&self) -> f64 {
        self.now
    }

    /// The game's language as the host last reported it (English when the
    /// host cannot tell).
    pub fn language(&self) -> &GameLanguage {
        &self.language
    }

    /// The game's world clock as the host last reported it (`None` until the
    /// host answered once): what `shrike.game.clock()` reads.
    pub fn game_time(&self) -> Option<GameTime> {
        self.game_time
    }

    pub fn events(&self) -> &[String] {
        &self.events
    }

    pub fn incidents(&self) -> &[Incident] {
        &self.incidents
    }

    fn log(&mut self, message: String) {
        self.telemetry
            .log(self.now, log_level(&message), message.clone());
        self.events.push(format!("[t={:.1}] {message}", self.now));
    }

    pub fn tick(&mut self, dt: f64) {
        let tick_start = std::time::Instant::now();
        let elapsed_us =
            |t: &std::time::Instant| t.elapsed().as_micros().min(u32::MAX as u128) as u32;
        // Time spent inside host (game) calls, wherever they are made.
        let mut host_us = 0u32;
        self.now += dt;

        // Dev page probe controls: F3 / F4 equivalents requested by the
        // browser (`POST /api/debug`), applied before anything is drawn.
        if let Some(server) = &self.dev {
            for cmd in server.take_debug_cmds() {
                match cmd.as_str() {
                    "toggle" => self.debug_view.open = !self.debug_view.open,
                    "open" => self.debug_view.open = true,
                    "close" => self.debug_view.open = false,
                    "next" => self.debug_view.page = (self.debug_view.page + 1) % debug::PAGES.len(),
                    other => {
                        if let Some(page) =
                            other.strip_prefix("page:").and_then(|v| v.parse::<usize>().ok())
                        {
                            self.debug_view.page = page % debug::PAGES.len();
                        }
                    }
                }
            }
        }

        if self.now >= self.phone_until {
            self.phone
                .tapped
                .store(false, std::sync::atomic::Ordering::SeqCst);
        }
        // Dev page phone preview (`POST /api/preview`): the app screen stays
        // up and drawing while the game phone is closed. Turning it off while
        // the phone is closed puts the screen away, as closing the phone does.
        let preview = self
            .dev
            .as_ref()
            .is_some_and(|server| server.preview());
        if preview != self.phone.is_preview() && self.phone.set_preview(preview) {
            self.screen_left_stop_media();
        }
        // Host-reported phone state: open flag + normalized screen rect.
        let phone_state = host_time!(host_us, self.host.phone_state());
        self.phone.set(phone_state);
        // The game's language, read from the host once per tick (cheap: a
        // no-argument query on the host). Extensions see it through
        // `shrike.game.language()`; a change is logged once. The first answer
        // is taken at once; a later change only after the host reported it
        // for `LANGUAGE_SETTLE_S` in a row, and never while the pause menu
        // is open (the game answers with its default there).
        let reported = host_time!(host_us, self.host.language());
        if let Some(language) = reported {
            if language == self.language {
                self.pending_language = None;
            } else if !self.language_seen
                || (!self.paused
                    && self.pending_language.as_ref().is_some_and(|(p, since)| {
                        *p == language && self.now - *since >= LANGUAGE_SETTLE_S
                    }))
            {
                self.pending_language = None;
                self.language_seen = true;
                if language.tag != self.language.tag {
                    self.log(format!("game language: {}", language.tag));
                }
                self.language = language;
                if let Some(runtime) = self.ext.as_ref() {
                    runtime.set_language(&self.language);
                }
            } else if !self.paused {
                if self.pending_language.as_ref().is_none_or(|(p, _)| *p != language) {
                    self.pending_language = Some((language, self.now));
                }
            }
        }
        // Rebuild the draw frame: Core's own toast first, extensions append
        // after. Both frames are built in their private back buffers and
        // published in one step (`commit`), so the host and the dev server
        // never read a half-drawn or emptied frame.
        {
            let mut frame = self.phone.glass.lock().unwrap_or_else(|e| e.into_inner());
            frame.begin();
        }
        {
            let mut frame = self.ui.lock().unwrap_or_else(|e| e.into_inner());
            frame.begin();
            let toast = self.toast.clone();
            if let Some(t) = toast {
                if self.now < t.until {
                    let age = (self.now - t.start) as f32;
                    let total = (t.until - t.start) as f32;
                    // The overlay host's font has no CJK glyphs: the card is
                    // rasterized here with Core's own font stack (embedded
                    // face + CJK fallback) into one transparent image and
                    // drawn tinted by the fade alpha.
                    let (card_w, card_h) = ui::toast_card_size(&t.text);
                    if let Some((x, y, alpha)) =
                        ui::toast_pose(frame.width, frame.height, age, total, card_h)
                    {
                        let key = (t.text.clone(), t.kind, t.icon);
                        if self.toast_image_key.as_ref() != Some(&key) {
                            let card = ui::toast_image(&t.text, t.kind, t.icon, &frame.images);
                            frame.upload_image(
                                ui::TOAST_IMAGE_ID,
                                card.width,
                                card.height,
                                card.rgba,
                            );
                            self.toast_image_key = Some(key);
                        }
                        frame.image(
                            ui::TOAST_IMAGE_ID,
                            x,
                            y,
                            card_w,
                            card_h,
                            ui::Color::rgba(1.0, 1.0, 1.0, alpha),
                        );
                    }
                } else {
                    self.toast = None;
                }
            }
        }

        let ui_us = elapsed_us(&tick_start);

        let player = host_time!(host_us, self.host.player());
        let game_time = host_time!(host_us, self.host.game_time());
        if let Some(t) = game_time {
            self.game_time = Some(t);
            if let Some(runtime) = self.ext.as_ref() {
                runtime.set_game_time(Some(t));
            }
        }
        if player.wanted_level > 0 && self.player_live_units() == 0 {
            host_time!(host_us, self.auto_dispatch());
        }

        let mut new_events: Vec<String> = Vec::new();
        let mut to_despawn: Vec<EntityId> = Vec::new();
        let mut finished: Vec<u64> = Vec::new();
        let mut clear_wanted = false;

        for incident in &mut self.incidents {
            // 1) Arrival checks.
            for unit in &mut incident.units {
                if unit.state == UnitState::Driving {
                    if let Some(pos) = host_time!(host_us, self.host.unit_position(unit.entity)) {
                        if pos.distance(player.pos) <= ARRIVE_M {
                            unit.state = UnitState::OnScene;
                            new_events.push(format!(
                                "[t={:.1}] {:?} unit on scene",
                                self.now, unit.role
                            ));
                        }
                    }
                }
            }

            // 2) Minimal director: scale ground units with wanted level, paced by WAVE_GAP_S.
            let desired = desired_units(player.wanted_level);
            let live = incident.live_units();
            if live < desired && self.now - incident.last_wave_at >= WAVE_GAP_S {
                let role = reinforcement_role(player.wanted_level, live);
                match host_time!(host_us, self.host.spawn_police(role, player.pos)) {
                    Ok(entity) => {
                        incident.units.push(Unit {
                            entity,
                            role,
                            state: UnitState::Driving,
                        });
                        incident.last_wave_at = self.now;
                        new_events.push(format!(
                            "[t={:.1}] heavy wave dispatched ({role:?}, wanted {})",
                            self.now, player.wanted_level
                        ));
                    }
                    Err(err) => new_events.push(format!(
                        "[t={:.1}] reinforcement dispatch failed: {err}",
                        self.now
                    )),
                }
            }

            // 3) Break-contact evade loop.
            if player.wanted_level > 0 && !incident.units.is_empty() {
                let mut any_close = false;
                let mut any_los = false;
                for unit in &incident.units {
                    if let Some(pos) = host_time!(host_us, self.host.unit_position(unit.entity)) {
                        if pos.distance(player.pos) <= EVADE_M {
                            any_close = true;
                        }
                        if host_time!(host_us, self.host.officer_has_los(unit.entity, player.pos)) {
                            any_los = true;
                        }
                    }
                }

                if !any_close && !any_los {
                    if incident.evading_since.is_none() {
                        incident.evading_since = Some(self.now);
                        new_events.push(format!(
                            "[t={:.1}] out of the cordon - {:.0} s to lose them",
                            self.now, EVADE_S
                        ));
                    } else if self.now - incident.evading_since.unwrap_or(self.now) >= EVADE_S {
                        clear_wanted = true;
                        for unit in &incident.units {
                            to_despawn.push(unit.entity);
                        }
                        new_events.push(format!(
                            "[t={:.1}] the suspect got away - wanted cleared, {} unit(s) withdrawn",
                            self.now,
                            incident.units.len()
                        ));
                        finished.push(incident.id);
                    }
                } else if incident.evading_since.take().is_some() {
                    new_events.push(format!(
                        "[t={:.1}] contact re-established - evade cancelled",
                        self.now
                    ));
                }
            } else {
                incident.evading_since = None;
            }
        }

        for entity in to_despawn {
            host_time!(host_us, self.host.despawn(entity));
        }
        if clear_wanted {
            if let Err(err) = host_time!(host_us, self.host.set_wanted(0)) {
                new_events.push(format!("wanted clear failed: {err}"));
            }
        }
        self.incidents.retain(|i| !finished.contains(&i.id));
        self.events.extend(new_events);

        let logic_us = elapsed_us(&tick_start).saturating_sub(ui_us);

        // Phone apps: register missing tiles and collect their launches before
        // the extensions tick, so a tap is answered in the same tick.
        let apps_start_us = elapsed_us(&tick_start);
        self.poll_phone_apps();

        // Input the dev page sent for the app screen (`/api/phone/*`): taps,
        // navigation keys and typed characters reach the app in this tick.
        let phone_input = self
            .dev
            .as_ref()
            .map(|server| server.take_phone_input())
            .unwrap_or_default();
        for input in phone_input {
            match input {
                dev::PhoneInput::Tap(n) => self.phone_tap(n),
                dev::PhoneInput::Key(key) => self.phone_dev_key(&key),
                dev::PhoneInput::Text(text) => self.phone_typed(&text),
            }
        }
        let apps_us = elapsed_us(&tick_start).saturating_sub(apps_start_us);

        // SRK modules (native capabilities, not Core): tick the one whose app
        // screen is up before the apps draw, so the frame it presents this
        // tick is the one the app draws.
        let srk_start_us = apps_start_us.saturating_add(apps_us);
        self.srk_tick(dt);
        let srk_us = elapsed_us(&tick_start).saturating_sub(srk_start_us);

        // Extend layer: run JavaScript tick callbacks, then fold what they
        // logged/emitted back into Core's event stream.
        let ext_start_us = srk_start_us.saturating_add(srk_us);
        let mut ext_spans = Vec::new();
        // Spans of the phone draw callbacks (the apps' screens): `ext:phone:<id>`
        // and the spans the UI kit opens inside it.
        let mut phone_spans = Vec::new();
        let mut interrupted = false;
        let phone_start_us = elapsed_us(&tick_start);
        let (logs, emitted, toasts, metrics, notes) = match self.ext.as_ref() {
            Some(runtime) => {
                let outcome = runtime.tick(dt);
                ext_spans = outcome.spans;
                interrupted = outcome.interrupted;
                // The apps' screens: their draw callbacks fill the phone
                // display's frame while `drawing` is set.
                self.phone
                    .drawing
                    .store(true, std::sync::atomic::Ordering::SeqCst);
                runtime.phone_tick();
                phone_spans = runtime.take_phone_spans();
                self.phone
                    .drawing
                    .store(false, std::sync::atomic::Ordering::SeqCst);
                // Paused: an app that did not keep drawing (no background
                // capability) leaves the frame empty; put the frame from the
                // moment the menu opened back so the glass does not go black.
                if self.paused && !self.paused_glass.is_empty() {
                    let mut frame = self
                        .phone
                        .glass
                        .lock()
                        .unwrap_or_else(|e| e.into_inner());
                    let cmds = frame.cmds_mut();
                    if cmds.is_empty() {
                        *cmds = self.paused_glass.clone();
                    }
                }
                (
                    runtime.take_logs(),
                    runtime.take_emitted(),
                    runtime.take_toasts(),
                    runtime.take_metrics(),
                    runtime.take_notes(),
                )
            }
            None => (
                Vec::new(),
                Vec::new(),
                Vec::new(),
                Vec::new(),
                Vec::new(),
            ),
        };
        // Which extensions the runtime degraded (their tick / draw is
        // skipped): shown by the DebugUI VM page and the dev page.
        let degraded = self
            .ext
            .as_ref()
            .map(|runtime| runtime.degraded_extensions())
            .unwrap_or_default();
        self.telemetry.set_degraded(&degraded);
        // Phone display: publish the frame the app drew this tick.
        {
            let mut frame = self.phone.glass.lock().unwrap_or_else(|e| e.into_inner());
            frame.commit();
        }
        let ext_end_us = elapsed_us(&tick_start);
        let ext_us = ext_end_us.saturating_sub(ext_start_us);
        let phone_us = ext_end_us.saturating_sub(phone_start_us);
        // `shrike.host.openUrl`: the browser is launched here, after the
        // callbacks returned. Starting the browser blocks for tens of
        // milliseconds; inside a phone app's draw callback that ran the tick
        // past its 50 ms budget and the frame was thrown away
        // ("phone screen: draw interrupted after 50 ms").
        let open_start_us = ext_end_us;
        let open_urls = self
            .ext
            .as_ref()
            .map(|runtime| runtime.take_open_urls())
            .unwrap_or_default();
        for url in open_urls {
            let ok = self.open_url.as_ref().map(|f| f(&url)).unwrap_or(false);
            self.log(format!(
                "host.openUrl: {url} ({})",
                if ok { "opened" } else { "failed" }
            ));
        }
        let open_us = elapsed_us(&tick_start).saturating_sub(open_start_us);
        let open_end_us = open_start_us.saturating_add(open_us);
        let glass_live = {
            let glass = self.phone.glass.lock().unwrap_or_else(|e| e.into_inner());
            !glass.cmds.is_empty()
        };
        self.phone
            .live
            .store(glass_live, std::sync::atomic::Ordering::SeqCst);
        let mut tick_error = false;
        for line in logs {
            if line.starts_with("tick error") {
                tick_error = true;
            }
            self.log(format!("ext: {line}"));
        }
        if tick_error
            && self
                .toast
                .as_ref()
                .is_none_or(|t| t.kind != ui::ToastKind::Error)
        {
            self.toast_kind(ui::ToastKind::Error, "Extension tick error (see log)", 4.0);
        }
        for (text, kind) in toasts {
            let kind = match kind.to_ascii_lowercase().as_str() {
                "success" | "ok" => ui::ToastKind::Success,
                "warning" | "warn" => ui::ToastKind::Warning,
                "error" => ui::ToastKind::Error,
                _ => ui::ToastKind::Info,
            };
            self.toast_kind(kind, &text, 5.0);
        }
        let n_events = emitted.len() as u64;
        for (name, payload) in emitted {
            self.log(format!("ext event {name} {payload}"));
            self.ext_events.push((name, payload));
        }
        let fold_end_us = elapsed_us(&tick_start);
        let fold_us = fold_end_us.saturating_sub(open_end_us);

        // Core's own state topics, then the extensions folder check (the
        // folder is scanned by a background thread; this only reads what it
        // found).
        let sync_start_us = fold_end_us;
        self.sync_state_topics();
        self.poll_extension_changes();
        let total_us = elapsed_us(&tick_start);
        let sync_us = total_us.saturating_sub(sync_start_us);

        // Telemetry: one sample per tick plus the spans of the flame view.
        let mut spans = Vec::with_capacity(6 + ext_spans.len());
        spans.push(debug::Span {
            name: "tick".into(),
            start_us: 0,
            dur_us: total_us,
            depth: 0,
        });
        spans.push(debug::Span {
            name: "ui".into(),
            start_us: 0,
            dur_us: ui_us,
            depth: 1,
        });
        spans.push(debug::Span {
            name: "logic".into(),
            start_us: ui_us,
            dur_us: logic_us,
            depth: 1,
        });
        spans.push(debug::Span {
            name: "ext.tick".into(),
            start_us: ext_start_us,
            dur_us: ext_us,
            depth: 1,
        });
        for span in ext_spans {
            spans.push(debug::Span {
                depth: span.depth + 2,
                ..span
            });
        }
        spans.push(debug::Span {
            name: "phone".into(),
            start_us: phone_start_us,
            dur_us: phone_us,
            depth: 1,
        });
        for span in phone_spans {
            spans.push(debug::Span {
                name: span.name,
                start_us: phone_start_us.saturating_add(span.start_us),
                dur_us: span.dur_us,
                depth: span.depth + 2,
            });
        }
        spans.push(debug::Span {
            name: "fold".into(),
            start_us: ext_end_us,
            dur_us: fold_us,
            depth: 1,
        });
        spans.push(debug::Span {
            name: "apps".into(),
            start_us: apps_start_us,
            dur_us: apps_us,
            depth: 1,
        });
        spans.push(debug::Span {
            name: "srk".into(),
            start_us: srk_start_us,
            dur_us: srk_us,
            depth: 1,
        });
        spans.push(debug::Span {
            name: "open".into(),
            start_us: open_start_us,
            dur_us: open_us,
            depth: 1,
        });
        spans.push(debug::Span {
            name: "sync".into(),
            start_us: sync_start_us,
            dur_us: sync_us,
            depth: 1,
        });
        // Not a phase: the part of the phases above spent in host (game)
        // calls, so it overlaps them in the flame view.
        if host_us > 0 {
            spans.push(debug::Span {
                name: "host".into(),
                start_us: 0,
                dur_us: host_us.min(total_us),
                depth: 1,
            });
        }
        self.telemetry.ext_events += n_events;
        for metric in metrics {
            self.telemetry.upsert_metric(metric);
        }
        for note in notes {
            self.telemetry.push_note(note);
        }
        if let Some(runtime) = self.ext.as_ref() {
            self.telemetry.listeners = runtime.tick_listeners();
        }
        self.telemetry.record(debug::TickSample {
            seq: 0,
            dt,
            total_us,
            ui_us,
            logic_us,
            apps_us,
            srk_us,
            ext_us,
            open_us,
            fold_us,
            sync_us,
            host_us,
            frame_us: 0,
            interrupted,
            spans,
        });

        // DebugUI: drawn last so it sits on top of the toast and extensions.
        if self.debug_view.open {
            let draw_start = std::time::Instant::now();
            {
                let mut frame = self.ui.lock().unwrap_or_else(|e| e.into_inner());
                debug::draw(&mut frame, &self.telemetry, &self.debug_view);
            }
            let draw_us = elapsed_us(&draw_start);
            self.telemetry.push_frame_span("debug", 0, draw_us, 1);
        }

        // Publish the overlay frame (toast, extensions, DebugUI).
        {
            let mut frame = self.ui.lock().unwrap_or_else(|e| e.into_inner());
            frame.commit();
        }

        // Dev server: publish the snapshot, answer queued /eval requests and
        // app launches, and follow its audio switch.
        if let Some(server) = &self.dev {
            server.sync(&self.telemetry, &self.ext_packages, &self.debug_view);
        }
        let (taps, takeover) = match &self.dev {
            Some(server) => (server.take_taps(), server.audio_takeover()),
            None => (Vec::new(), false),
        };
        for id in taps {
            self.phone_launch(&id);
        }
        if takeover != self.audio_muted {
            self.audio_muted = takeover;
            self.phone.set_audio_muted(takeover);
        }
        let pending = self
            .dev
            .as_ref()
            .map(|server| server.take_evals())
            .unwrap_or_default();
        for (code, reply) in pending {
            let answer = self.eval(&code);
            let _ = reply.send(answer);
        }
    }
}

fn log_level(message: &str) -> debug::LogLevel {
    if message.contains("error") || message.contains("failed") || message.contains("not readable") {
        debug::LogLevel::Error
    } else if message.contains("interrupted") {
        debug::LogLevel::Warn
    } else {
        debug::LogLevel::Info
    }
}
