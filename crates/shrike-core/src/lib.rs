//! Shrike Core: incidents, units, a minimal response director and the wanted/evade loop.
//!
//! All game interaction goes through the [`Host`] trait (`api`); this crate has
//! no loader-specific code.

pub mod api;
pub mod debug;
pub mod dev;
pub mod ext;
pub mod loader;
pub mod phone;
pub mod ui;
pub mod utils;

pub use api::*;
pub use loader::extpkg;
pub use shrike_layout::layout;
pub use utils::{font, json, raster};

/// Public ABI version exposed to Rust/C++ extensions and host adapters.
pub const ABI_VERSION: u32 = 1;

/// A unit counts as on scene once it is this close to its target.
pub const ARRIVE_M: f32 = 22.0;
/// Breaking contact: every live officer is further than this from the player.
pub const EVADE_M: f32 = 140.0;
/// Seconds out of contact before the wanted level is cleared and the units withdraw.
pub const EVADE_S: f64 = 20.0;
/// Minimum time between reinforcement waves.
pub const WAVE_GAP_S: f64 = 3.0;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum UnitState {
    Driving,
    OnScene,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Unit {
    pub entity: EntityId,
    pub role: PoliceRole,
    pub state: UnitState,
}

#[derive(Clone, Debug)]
pub struct Incident {
    pub id: u64,
    pub units: Vec<Unit>,
    pub evading_since: Option<f64>,
    pub last_wave_at: f64,
}

impl Incident {
    pub fn live_units(&self) -> usize {
        self.units.len()
    }

    pub fn on_scene_units(&self) -> usize {
        self.units
            .iter()
            .filter(|u| u.state == UnitState::OnScene)
            .count()
    }
}

/// Desired ground units for a player wanted level (MVP policy: 1 patrol, then SWAT/NOOSE).
fn desired_units(wanted_level: u32) -> usize {
    match wanted_level {
        0..=2 => 1,
        3 => 2,
        _ => 3,
    }
}

fn reinforcement_role(wanted_level: u32, live: usize) -> PoliceRole {
    if live == 0 {
        PoliceRole::Patrol
    } else if wanted_level >= 4 {
        PoliceRole::Noose
    } else {
        PoliceRole::Swat
    }
}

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
    ext_commands: Vec<String>,
    ui: ui::SharedUi,
    phone: std::sync::Arc<phone::PhoneShared>,
    toast: Option<Toast>,
    phone_until: f64,
    ext_dir: Option<ExtDirState>,
    ext_check_at: f64,
    ext_failures: usize,
    telemetry: debug::Telemetry,
    debug_view: debug::DebugView,
    dev: Option<dev::DevServer>,
    /// Extension packages as the dev server serves them (id, version, bundle).
    ext_packages: Vec<dev::DevExt>,
}

/// The extensions folder last loaded, with the mtime of every bundle in it.
struct ExtDirState {
    dir: std::path::PathBuf,
    stamps: Vec<(std::path::PathBuf, std::time::SystemTime)>,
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
            ext_commands: Vec::new(),
            ui: ui::shared(),
            phone: std::sync::Arc::new(phone::PhoneShared::new()),
            toast: None,
            phone_until: 0.0,
            ext_dir: None,
            ext_check_at: 0.0,
            ext_failures: 0,
            telemetry: debug::Telemetry::default(),
            debug_view: debug::DebugView::default(),
            dev: None,
            ext_packages: Vec::new(),
        }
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
        self.phone.set_active(phone::CORE_APP);
        self.phone.add_taps(phone::CORE_APP, 1);
    }

    /// The app whose screen is up on the phone (`None`: the home is showing).
    pub fn phone_active(&self) -> Option<String> {
        self.phone.active()
    }

    /// Close the app screen and return to the phone home (the phone stays
    /// open). The host calls this when the phone's Back is pressed.
    pub fn phone_close_app(&mut self) {
        self.phone.clear_active();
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

    /// Load a JavaScript extension bundle into the embedded QuickJS runtime.
    /// The runtime is created on first use.
    pub fn load_extension(&mut self, name: &str, source: &str) -> Result<(), ext::ExtError> {
        if self.ext.is_none() {
            self.ext = Some(ext::ExtRuntime::new(self.ui.clone(), self.phone.clone())?);
        }
        if let Some(runtime) = self.ext.as_ref() {
            let result = runtime.load(name, source);
            let error = result.as_ref().err().map(|e| e.to_string());
            self.telemetry.set_extension(name, "", source.len(), error);
            return result;
        }
        Ok(())
    }

    /// Telemetry for the DebugUI: tick samples, log ring, extensions, metrics.
    pub fn telemetry(&self) -> &debug::Telemetry {
        &self.telemetry
    }

    /// F3: show / hide the DebugUI panel.
    pub fn toggle_debug(&mut self) {
        self.debug_view.open = !self.debug_view.open;
    }

    /// True while the DebugUI panel is shown.
    pub fn debug_open(&self) -> bool {
        self.debug_view.open
    }

    /// F4: switch to the next DebugUI page (wraps around); does not open it.
    pub fn debug_next_page(&mut self) {
        self.debug_view.page = (self.debug_view.page + 1) % debug::PAGES.len();
    }

    /// The DebugUI page currently selected.
    pub fn debug_page(&self) -> usize {
        self.debug_view.page
    }

    /// Start the local dev server on `127.0.0.1:port` (`0` = any free port).
    /// Returns the bound port.
    pub fn start_dev(&mut self, port: u16) -> Result<u16, String> {
        let server = dev::DevServer::start(self.ui.clone(), port)?;
        let bound = server.port;
        self.dev = Some(server);
        Ok(bound)
    }

    /// URL of the dev server, when one is running.
    pub fn dev_url(&self) -> Option<String> {
        self.dev.as_ref().map(|server| server.url())
    }

    /// Evaluate JavaScript in the extension runtime (the dev server's console).
    pub fn eval(&mut self, code: &str) -> String {
        match self.ext.as_ref() {
            Some(runtime) => runtime.eval(code),
            None => "no extension runtime".to_string(),
        }
    }

    /// Load every `*.js` bundle in `dir` (sorted by file name) into a fresh
    /// QuickJS runtime. Returns the number of extensions that loaded; failures
    /// are logged, not fatal. The folder is remembered: `tick` polls the
    /// bundles' mtimes and reloads when one changes (hot reload).
    /// Load every extension package under `dir` into a fresh QuickJS runtime.
    ///
    /// Layout: `dir/<id>/shrike.ext.json` (schema `shrike.ext.v1`) plus the
    /// built bundle it names. Loose files directly in `dir` are ignored.
    /// Returns the number of extensions that loaded; failures are logged, not
    /// fatal. The folder is remembered: `tick` rescans it and reloads when a
    /// file changed (hot reload).
    pub fn load_extensions_dir(&mut self, dir: &std::path::Path) -> usize {
        self.ext_failures = 0;
        self.telemetry.clear_extensions();
        match ext::ExtRuntime::new(self.ui.clone(), self.phone.clone()) {
            Ok(runtime) => self.ext = Some(runtime),
            Err(err) => {
                self.log(format!("extensions runtime: {err}"));
                self.ext_failures = 1;
                return 0;
            }
        }
        let entries = match std::fs::read_dir(dir) {
            Ok(entries) => entries,
            Err(err) => {
                self.log(format!("extensions dir {} not readable: {err}", dir.display()));
                self.ext_failures = 1;
                return 0;
            }
        };
        let mut packages: Vec<std::path::PathBuf> = Vec::new();
        let mut loose = 0usize;
        for path in entries.filter_map(|e| e.ok()).map(|e| e.path()) {
            if path.is_dir() {
                packages.push(path);
            } else if path
                .extension()
                .is_some_and(|x| x == "js" || x == "ts" || x == "tsx")
            {
                loose += 1;
            }
        }
        packages.sort();
        self.ext_packages.clear();
        let mut loaded = 0;
        let mut failed = 0;
        for folder in packages {
            let folder_name = folder
                .file_name()
                .map(|n| n.to_string_lossy().to_string())
                .unwrap_or_default();
            let manifest_path = folder.join(extpkg::MANIFEST);
            let Ok(manifest_text) = std::fs::read_to_string(&manifest_path) else {
                self.log(format!(
                    "extensions: {folder_name}/ skipped (no {})",
                    extpkg::MANIFEST
                ));
                continue;
            };
            let mut pkg = dev::DevExt {
                id: folder_name.clone(),
                version: String::new(),
                path: std::path::absolute(&manifest_path).unwrap_or(manifest_path),
                error: None,
            };
            match extpkg::parse_manifest(&folder_name, &manifest_text) {
                Ok(manifest) => {
                    pkg.id = manifest.id.clone();
                    pkg.version = manifest.version.clone();
                    let entry = folder.join(&manifest.entry);
                    pkg.path = std::path::absolute(&entry).unwrap_or(entry.clone());
                    match std::fs::read_to_string(&entry) {
                        Ok(source) => {
                            let bytes = source.len();
                            match self.load_extension(&manifest.id, &source) {
                                Ok(()) => {
                                    loaded += 1;
                                    self.telemetry.set_extension(
                                        &manifest.id,
                                        &manifest.version,
                                        bytes,
                                        None,
                                    );
                                    self.log(format!(
                                        "extension {} v{} loaded",
                                        manifest.id, manifest.version
                                    ));
                                }
                                Err(err) => {
                                    failed += 1;
                                    self.log(format!("extension {}: {err}", manifest.id));
                                    pkg.error = Some(err.to_string());
                                    self.telemetry.set_extension(
                                        &manifest.id,
                                        &manifest.version,
                                        bytes,
                                        pkg.error.clone(),
                                    );
                                }
                            }
                        }
                        Err(err) => {
                            failed += 1;
                            let message = format!("entry {} not readable: {err}", manifest.entry);
                            self.log(format!("extension {}: {message}", manifest.id));
                            pkg.error = Some(message);
                            self.telemetry.set_extension(
                                &manifest.id,
                                &manifest.version,
                                0,
                                pkg.error.clone(),
                            );
                        }
                    }
                }
                Err(err) => {
                    failed += 1;
                    self.log(format!("extension {folder_name}: {err}"));
                    pkg.error = Some(err.clone());
                    self.telemetry.set_extension(&folder_name, "", 0, Some(err));
                }
            }
            self.ext_packages.push(pkg);
        }
        if loose > 0 {
            self.log(format!(
                "extensions: {loose} loose file(s) in {} ignored - each extension needs its own folder with {}",
                dir.display(),
                extpkg::MANIFEST
            ));
        }
        self.ext_dir = Some(ExtDirState {
            dir: dir.to_path_buf(),
            stamps: scan_stamps(dir),
        });
        self.ext_check_at = self.now + 0.5;
        self.ext_failures = failed;
        loaded
    }

    /// Poll the extensions folder; when any file under it changed (or a package
    /// was added / removed), reload everything.
    fn poll_extension_changes(&mut self) {
        if self.now < self.ext_check_at {
            return;
        }
        self.ext_check_at = self.now + 0.5;
        let Some(state) = self.ext_dir.as_ref() else {
            return;
        };
        if scan_stamps(&state.dir) == state.stamps {
            return;
        }
        let dir = state.dir.clone();
        self.log("extensions changed on disk - reloading".to_string());
        self.telemetry.reloads += 1;
        if let Some(server) = &self.dev {
            server.bump_reload();
        }
        let count = self.load_extensions_dir(&dir);
        self.log(format!("extensions reloaded: {count} bundle(s)"));
        let failed = self.ext_failures;
        if failed > 0 {
            self.toast_kind(
                ui::ToastKind::Warning,
                &format!("Extensions reloaded: {failed} failed"),
                5.0,
            );
        } else {
            self.toast_kind(
                ui::ToastKind::Info,
                &format!("Extensions reloaded ({count})"),
                5.0,
            );
        }
    }

    /// Events emitted by extensions (`shrike.emit`), as (name, JSON payload).
    pub fn ext_events(&self) -> &[(String, String)] {
        &self.ext_events
    }

    /// Take the event log accumulated so far (used by host adapters that
    /// forward Core's lines to their own log).
    pub fn take_events(&mut self) -> Vec<String> {
        std::mem::take(&mut self.events)
    }

    /// Take the extension-emitted events accumulated so far.
    pub fn take_ext_events(&mut self) -> Vec<(String, String)> {
        std::mem::take(&mut self.ext_events)
    }

    /// Commands sent by extensions (`shrike.command`), as JSON.
    pub fn ext_commands(&self) -> &[String] {
        &self.ext_commands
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

    fn ensure_player_incident(&mut self) -> u64 {
        if let Some(existing) = self.incidents.first() {
            return existing.id;
        }
        let id = self.next_incident_id;
        self.next_incident_id += 1;
        self.incidents.push(Incident {
            id,
            units: Vec::new(),
            evading_since: None,
            last_wave_at: -999.0,
        });
        id
    }

    /// 911 call: open a player-following incident and send the first patrol car.
    pub fn call_police(&mut self) {
        let id = self.ensure_player_incident();
        let target = self.host.player().pos;
        match self.host.spawn_police(PoliceRole::Patrol, target) {
            Ok(entity) => {
                if let Some(incident) = self.incidents.iter_mut().find(|i| i.id == id) {
                    incident.units.push(Unit {
                        entity,
                        role: PoliceRole::Patrol,
                        state: UnitState::Driving,
                    });
                    incident.last_wave_at = self.now;
                }
                self.log("911: police dispatched (patrol)".to_string());
            }
            Err(err) => self.log(format!("911: police dispatch failed: {err}")),
        }
    }

    fn player_live_units(&self) -> usize {
        self.incidents.iter().map(|i| i.live_units()).sum()
    }

    fn auto_dispatch(&mut self) {
        let target = self.host.player().pos;
        let id = self.ensure_player_incident();
        match self.host.spawn_police(PoliceRole::Patrol, target) {
            Ok(entity) => {
                if let Some(incident) = self.incidents.iter_mut().find(|i| i.id == id) {
                    incident.units.push(Unit {
                        entity,
                        role: PoliceRole::Patrol,
                        state: UnitState::Driving,
                    });
                    incident.last_wave_at = self.now;
                }
                self.log("wanted without a 911 call - police dispatched on the player".to_string());
            }
            Err(err) => self.log(format!("auto dispatch failed: {err}")),
        }
    }

    /// Advance Core by `dt` seconds. The host advances the game world separately.
    /// Phone apps: register the tiles the host does not have yet and take the
    /// launches of the registered ones into the app's tap counter.
    fn poll_phone_apps(&mut self) {
        let pending: Vec<(String, String, String, bool)> = {
            let apps = self.phone.apps.lock().unwrap_or_else(|e| e.into_inner());
            apps.iter()
                .filter(|a| a.name != phone::CORE_APP)
                .map(|a| (a.id.clone(), a.name.clone(), a.label.clone(), !a.tile))
                .collect()
        };
        for (id, name, label, needs_tile) in pending {
            if needs_tile {
                if !self.host.phone_tile_add(&name, &label) {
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
                // A launch puts this app's screen up (switching from any other).
                self.phone.set_active(&id);
                self.phone.add_taps(&id, taps);
            }
        }
    }

    pub fn tick(&mut self, dt: f64) {
        let tick_start = std::time::Instant::now();
        let elapsed_us =
            |t: &std::time::Instant| t.elapsed().as_micros().min(u32::MAX as u128) as u32;
        self.now += dt;

        if self.now >= self.phone_until {
            self.phone
                .tapped
                .store(false, std::sync::atomic::Ordering::SeqCst);
        }
        // Host-reported phone state: open flag + normalized screen rect.
        let phone_state = self.host.phone_state();
        self.phone.set(phone_state);
        // Rebuild the draw frame: Core's own toast first, extensions append after.
        {
            let mut frame = self.phone.glass.lock().unwrap_or_else(|e| e.into_inner());
            frame.clear();
        }
        {
            let mut frame = self.ui.lock().unwrap_or_else(|e| e.into_inner());
            frame.clear();
            let toast = self.toast.clone();
            if let Some(t) = toast {
                if self.now < t.until {
                    let age = (self.now - t.start) as f32;
                    let total = (t.until - t.start) as f32;
                    ui::bottom_right_toast(&mut frame, &t.text, t.kind, t.icon, age, total);
                } else {
                    self.toast = None;
                }
            }
        }

        let ui_us = elapsed_us(&tick_start);

        let player = self.host.player();
        if player.wanted_level > 0 && self.player_live_units() == 0 {
            self.auto_dispatch();
        }

        let mut new_events: Vec<String> = Vec::new();
        let mut to_despawn: Vec<EntityId> = Vec::new();
        let mut finished: Vec<u64> = Vec::new();
        let mut clear_wanted = false;

        for incident in &mut self.incidents {
            // 1) Arrival checks.
            for unit in &mut incident.units {
                if unit.state == UnitState::Driving {
                    if let Some(pos) = self.host.unit_position(unit.entity) {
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
                match self.host.spawn_police(role, player.pos) {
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
                    if let Some(pos) = self.host.unit_position(unit.entity) {
                        if pos.distance(player.pos) <= EVADE_M {
                            any_close = true;
                        }
                        if self.host.officer_has_los(unit.entity, player.pos) {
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
            self.host.despawn(entity);
        }
        if clear_wanted {
            if let Err(err) = self.host.set_wanted(0) {
                new_events.push(format!("wanted clear failed: {err}"));
            }
        }
        self.incidents.retain(|i| !finished.contains(&i.id));
        self.events.extend(new_events);

        let logic_us = elapsed_us(&tick_start).saturating_sub(ui_us);

        // Phone apps: register missing tiles and collect their launches before
        // the extensions tick, so a tap is answered in the same tick.
        self.poll_phone_apps();

        // Extend layer: run JavaScript tick callbacks, then fold what they
        // logged/emitted back into Core's event stream.
        let ext_start_us = ui_us + logic_us;
        let mut ext_spans = Vec::new();
        let mut interrupted = false;
        let phone_start_us = elapsed_us(&tick_start);
        let (logs, emitted, commands, toasts, metrics, notes) = match self.ext.as_ref() {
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
                self.phone
                    .drawing
                    .store(false, std::sync::atomic::Ordering::SeqCst);
                (
                    runtime.take_logs(),
                    runtime.take_emitted(),
                    runtime.take_commands(),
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
                Vec::new(),
            ),
        };
        let ext_end_us = elapsed_us(&tick_start);
        let ext_us = ext_end_us.saturating_sub(ext_start_us);
        let phone_us = ext_end_us.saturating_sub(phone_start_us);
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
        let n_commands = commands.len() as u64;
        for (name, payload) in emitted {
            self.log(format!("ext event {name} {payload}"));
            self.ext_events.push((name, payload));
        }
        self.ext_commands.extend(commands);
        let fold_us = elapsed_us(&tick_start).saturating_sub(ext_end_us);

        self.poll_extension_changes();
        let total_us = elapsed_us(&tick_start);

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
        spans.push(debug::Span {
            name: "fold".into(),
            start_us: ext_end_us,
            dur_us: fold_us,
            depth: 1,
        });
        self.telemetry.ext_events += n_events;
        self.telemetry.commands += n_commands;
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
            ext_us,
            fold_us,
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
            if let Some(sample) = self.telemetry.samples.back_mut() {
                sample.spans.push(debug::Span {
                    name: "debug".into(),
                    start_us: total_us,
                    dur_us: draw_us,
                    depth: 1,
                });
            }
        }

        // Dev server: publish the snapshot, answer queued /eval requests.
        if let Some(server) = &self.dev {
            server.sync(&self.telemetry, &self.ext_packages);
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

/// mtimes of every file under `dir`, four levels deep
/// (`extensions/<id>/src/x.tsx`). Used to detect hot-reload changes.
fn scan_stamps(dir: &std::path::Path) -> Vec<(std::path::PathBuf, std::time::SystemTime)> {
    fn walk(
        dir: &std::path::Path,
        depth: u8,
        out: &mut Vec<(std::path::PathBuf, std::time::SystemTime)>,
    ) {
        let Ok(entries) = std::fs::read_dir(dir) else {
            return;
        };
        for path in entries.filter_map(|e| e.ok()).map(|e| e.path()) {
            if path.is_dir() {
                if depth < 3 {
                    walk(&path, depth + 1, out);
                }
            } else if let Ok(mtime) = std::fs::metadata(&path).and_then(|m| m.modified()) {
                out.push((path, mtime));
            }
        }
    }
    let mut out = Vec::new();
    walk(dir, 0, &mut out);
    out.sort();
    out
}

/// Severity of a Core log line, for the DebugUI log ring.
fn log_level(message: &str) -> debug::LogLevel {
    if message.contains("error") || message.contains("failed") || message.contains("not readable") {
        debug::LogLevel::Error
    } else if message.contains("interrupted") {
        debug::LogLevel::Warn
    } else {
        debug::LogLevel::Info
    }
}

/// Convenience accessor for the player snapshot.
pub fn player_of<H: Host>(engine: &Engine<H>) -> PlayerState {
    engine.host().player()
}

/// Distance helper used by host adapters.
pub fn distance(a: Vec3, b: Vec3) -> f32 {
    a.distance(b)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Minimal host stub for the tests: one wanted level and police units that
    /// drive from a spawn point to their target at a fixed speed.
    struct TestHost {
        player_pos: Vec3,
        wanted_level: u32,
        los: bool,
        units: Vec<(EntityId, PoliceRole, Vec3, Vec3)>,
        next_id: u64,
        spawned: u32,
        phone: PhoneState,
        /// Phone tiles the host accepted: name, label.
        tiles: Vec<(String, String)>,
        /// Launches waiting to be polled, by tile name.
        taps: Vec<(String, u32)>,
    }

    impl TestHost {
        fn new() -> Self {
            Self {
                player_pos: Vec3::default(),
                wanted_level: 0,
                los: true,
                units: Vec::new(),
                next_id: 1,
                spawned: 0,
                phone: PhoneState::default(),
                tiles: Vec::new(),
                taps: Vec::new(),
            }
        }

        /// The phone home opened the tile `name` once.
        fn tap_tile(&mut self, name: &str) {
            match self.taps.iter_mut().find(|(n, _)| n == name) {
                Some((_, n)) => *n += 1,
                None => self.taps.push((name.to_string(), 1)),
            }
        }

        fn tile_labels(&self) -> Vec<String> {
            self.tiles.iter().map(|(_, l)| l.clone()).collect()
        }

        fn set_phone(&mut self, open: bool, rect: [f32; 4]) {
            self.phone = PhoneState { open, rect };
        }

        fn move_player(&mut self, pos: Vec3) {
            self.player_pos = pos;
        }

        fn set_los(&mut self, los: bool) {
            self.los = los;
        }

        fn force_wanted(&mut self, level: u32) {
            self.wanted_level = level;
        }

        fn spawn_count(&self) -> u32 {
            self.spawned
        }

        fn live_unit_count(&self) -> usize {
            self.units.len()
        }

        fn unit_roles(&self) -> Vec<PoliceRole> {
            self.units.iter().map(|u| u.1).collect()
        }

        fn advance(&mut self, dt: f32) {
            for (_, _, pos, target) in &mut self.units {
                let remaining = pos.distance(*target);
                if remaining <= f32::EPSILON {
                    continue;
                }
                let step = (30.0 * dt).min(remaining);
                let t = step / remaining;
                pos.x += (target.x - pos.x) * t;
                pos.y += (target.y - pos.y) * t;
                pos.z += (target.z - pos.z) * t;
            }
        }
    }

    impl Host for TestHost {
        fn capabilities(&self) -> Capabilities {
            Capabilities {
                native_invoke: true,
                storage: true,
                ..Default::default()
            }
        }

        fn player(&self) -> PlayerState {
            PlayerState {
                pos: self.player_pos,
                wanted_level: self.wanted_level,
            }
        }

        fn set_wanted(&mut self, level: u32) -> Result<(), HostError> {
            self.wanted_level = level;
            Ok(())
        }

        fn spawn_police(&mut self, role: PoliceRole, target: Vec3) -> Result<EntityId, HostError> {
            let id = EntityId(self.next_id);
            self.next_id += 1;
            self.spawned += 1;
            self.units
                .push((id, role, Vec3::new(target.x + 80.0, target.y, target.z), target));
            Ok(id)
        }

        fn despawn(&mut self, id: EntityId) {
            self.units.retain(|u| u.0 != id);
        }

        fn unit_position(&self, id: EntityId) -> Option<Vec3> {
            self.units.iter().find(|u| u.0 == id).map(|u| u.2)
        }

        fn officer_has_los(&self, id: EntityId, at: Vec3) -> bool {
            if !self.los {
                return false;
            }
            self.units
                .iter()
                .find(|u| u.0 == id)
                .map(|u| u.2.distance(at) <= 140.0)
                .unwrap_or(false)
        }

        fn phone_state(&self) -> PhoneState {
            self.phone
        }

        fn phone_tile_add(&mut self, name: &str, label: &str) -> bool {
            if !self.tiles.iter().any(|(n, _)| n == name) {
                self.tiles.push((name.to_string(), label.to_string()));
            }
            true
        }

        fn phone_tile_poll(&mut self, name: &str) -> u32 {
            match self.taps.iter_mut().find(|(n, _)| n == name) {
                Some((_, n)) => std::mem::take(n),
                None => 0,
            }
        }
    }

    /// Give the draw frame a viewport so the toast has somewhere to anchor.
    fn set_viewport(engine: &Engine<TestHost>) {
        let frame = engine.ui_frame();
        let mut f = frame.lock().unwrap();
        f.width = 1920.0;
        f.height = 1080.0;
    }

    /// Text strings in the current draw frame.
    fn frame_texts(engine: &Engine<TestHost>) -> Vec<String> {
        let frame = engine.ui_frame();
        let f = frame.lock().unwrap();
        f.cmds
            .iter()
            .filter_map(|c| match c {
                ui::DrawCmd::Text { text, .. } => Some(text.clone()),
                _ => None,
            })
            .collect()
    }

    #[test]
    fn broken_extension_sets_ext_failures_and_tick_errors_toast() {
        let dir = std::env::temp_dir().join("shrike_ext_broken_test");
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        write_package(&dir, "good", r#"shrike.log("ok");"#);
        write_package(
            &dir,
            "bad",
            r#"shrike.onTick(function () { throw new Error("boom"); });"#,
        );

        let mut engine = Engine::new(TestHost::new());
        set_viewport(&engine);
        assert_eq!(engine.load_extensions_dir(&dir), 2);
        assert_eq!(engine.ext_failures(), 0);

        engine.tick(0.1);
        engine.tick(0.1);
        let texts = frame_texts(&engine);
        assert!(
            texts.iter().any(|t| t == "Extension tick error (see log)"),
            "{texts:?}"
        );
        assert!(
            engine
                .events()
                .iter()
                .any(|e| e.contains("ext: tick error") && e.contains("boom")),
            "{:?}",
            engine.events()
        );
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn broken_bundle_counts_as_a_failure_and_reload_toasts() {
        let dir = std::env::temp_dir().join("shrike_ext_reload_toast_test");
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        write_package(&dir, "ok", r#"shrike.log("ok");"#);
        let bundle = write_package(&dir, "bad", "this is not javascript {{{");

        let mut engine = Engine::new(TestHost::new());
        set_viewport(&engine);
        assert_eq!(engine.load_extensions_dir(&dir), 1);
        assert_eq!(engine.ext_failures(), 1);

        // Fix the bundle; the mtime poll reloads everything and toasts the result.
        std::thread::sleep(std::time::Duration::from_millis(30));
        std::fs::write(&bundle, r#"shrike.log("fixed");"#).unwrap();
        for _ in 0..4 {
            engine.tick(0.5);
        }
        assert_eq!(engine.ext_failures(), 0);
        let texts = frame_texts(&engine);
        assert!(
            texts.iter().any(|t| t.contains("Extensions reloaded (2)")),
            "{texts:?}"
        );
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn extension_can_raise_a_toast() {
        let mut engine = Engine::new(TestHost::new());
        set_viewport(&engine);
        engine
            .load_extension("t", r#"shrike.toast("saved", "warning");"#)
            .unwrap();
        engine.tick(0.1);
        engine.tick(0.1);
        let texts = frame_texts(&engine);
        assert!(texts.iter().any(|t| t == "saved"), "{texts:?}");
    }

    #[test]
    fn loads_the_shipped_ts_extension_from_disk() {
        let mut engine = Engine::new(TestHost::new());
        let dir = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("../../packages/shrike/extensions");
        let count = engine.load_extensions_dir(&dir);
        assert_eq!(
            count, 4,
            "expected the hello, phone, phone-test and probe packages"
        );
        engine.tick(0.5);
        let events = engine.ext_events().to_vec();
        assert!(
            events
                .iter()
                .any(|(name, payload)| name == "shrike.hello" && payload.contains("Hello World")),
            "events: {events:?}"
        );
        assert!(engine
            .events()
            .iter()
            .any(|line| line.contains("hello extension loaded (TypeScript)")));
        let t = engine.telemetry();
        let names: Vec<&str> = t.exts.iter().map(|e| e.name.as_str()).collect();
        assert_eq!(names, vec!["hello", "phone", "phone-test", "probe"]);
        assert!(t.exts.iter().all(|e| e.error.is_none() && e.version == "0.1.0"));
        assert!(engine
            .events()
            .iter()
            .any(|line| line.contains("extension phone v0.1.0 loaded")));
        assert_eq!(
            t.listeners, 2,
            "hello and probe tick; the phone apps draw on the phone display"
        );
        let frames = t
            .metrics
            .iter()
            .find(|m| m.section == "probe" && m.name == "frames")
            .expect("probe publishes frames");
        assert_eq!(frames.value, 1.0);
        assert!(t.samples[0]
            .spans
            .iter()
            .any(|s| s.name == "probe.work" && s.depth == 3));

        // The shipped phone apps: phone-test put its tile on the home grid,
        // and Core's own tile opens the phone app's screen on the display.
        engine.tick(0.1);
        assert_eq!(engine.host().tile_labels(), vec!["Phone Test (TS)"]);
        engine
            .host_mut()
            .set_phone(true, [0.775, 0.445, 0.175, 0.485]);
        engine.phone_tapped();
        engine.tick(0.1);
        assert!(engine.phone_glass_live());
        let glass = engine.phone_glass();
        let g = glass.lock().unwrap();
        assert!(
            g.cmds
                .iter()
                .any(|c| matches!(c, ui::DrawCmd::Text { text, .. } if text == "Shrike Core (TS)")),
            "the phone app draws its screen on the phone display"
        );
    }

    #[test]
    fn extension_folder_hot_reloads_on_change() {
        let dir = std::env::temp_dir().join("shrike_ext_hot_reload_test");
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let bundle = write_package(&dir, "probe", r#"shrike.log("probe v1");"#);

        let mut engine = Engine::new(TestHost::new());
        assert_eq!(engine.load_extensions_dir(&dir), 1);
        engine.tick(0.1);
        assert!(engine.events().iter().any(|e| e.contains("probe v1")));

        // Rewrite the bundle; the mtime must move even on a coarse clock.
        std::thread::sleep(std::time::Duration::from_millis(30));
        std::fs::write(&bundle, r#"shrike.log("probe v2");"#).unwrap();

        for _ in 0..8 {
            engine.tick(0.5);
        }
        let events = engine.events().join("
");
        assert!(events.contains("extensions changed on disk"), "events:
{events}");
        assert!(events.contains("probe v2"), "events:
{events}");
        assert!(events.contains("extension probe v0.1.0 loaded"), "events:
{events}");
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn init_toast_is_drawn_bottom_right_and_expires() {
        let mut engine = Engine::new(TestHost::new());
        {
            let frame = engine.ui_frame();
            let mut f = frame.lock().unwrap();
            f.width = 1920.0;
            f.height = 1080.0;
        }
        engine.toast("Shrike Core: Init OK", 5.0);
        engine.tick(0.5);
        {
            let frame = engine.ui_frame();
            let f = frame.lock().unwrap();
            assert!(f
                .cmds
                .iter()
                .any(|c| matches!(c, ui::DrawCmd::Text { text, .. } if text == "Shrike Core: Init OK")));
            assert!(f.cmds.iter().any(|c| matches!(c, ui::DrawCmd::Rect { x, .. } if *x > 1500.0)));
        }
        for _ in 0..12 {
            engine.tick(0.5);
        }
        let frame = engine.ui_frame();
        let f = frame.lock().unwrap();
        assert!(f.cmds.is_empty(), "toast should have expired");
    }

    #[test]
    fn extension_can_draw_through_shrike_ui() {
        let mut engine = Engine::new(TestHost::new());
        {
            let frame = engine.ui_frame();
            let mut f = frame.lock().unwrap();
            f.width = 1920.0;
            f.height = 1080.0;
        }
        engine
            .load_extension(
                "draw",
                r#"shrike.onTick(function () { shrike.ui.rect(10, 20, 30, 40, 1, 0, 0, 1, 4); shrike.ui.text(5, 6, "hi", 18, 1, 1, 1, 1, 0, 1); });"#,
            )
            .unwrap();
        engine.tick(0.5);
        let frame = engine.ui_frame();
        let f = frame.lock().unwrap();
        assert!(f.cmds.iter().any(|c| matches!(c, ui::DrawCmd::Rect { x, y, w, h, rounding, .. }
            if *x == 10.0 && *y == 20.0 && *w == 30.0 && *h == 40.0 && *rounding == 4.0)));
        assert!(f.cmds.iter().any(|c| matches!(c, ui::DrawCmd::Text { text, .. } if text == "hi")));
    }

    #[test]
    fn phone_app_draws_its_screen_on_the_phone_display() {
        let mut engine = Engine::new(TestHost::new());
        engine
            .host_mut()
            .set_phone(true, [0.775, 0.445, 0.175, 0.485]);
        engine
            .load_extension(
                "phone-test",
                r#"
                var open = false;
                shrike.phone.app("test", "Test App (TS)", function (w, height, taps) {
                  if (taps > 0) open = !open;
                  if (!open) return;
                  shrike.ui.rect(0, 0, w, height, 0.1, 0.2, 0.3, 1, 12);
                  shrike.ui.text(10, 20, "on the glass " + taps, 20, 1, 1, 1, 1, 0, 0);
                });
                "#,
            )
            .unwrap();

        // First tick: the tile is registered on the phone home grid; no screen.
        engine.tick(0.1);
        assert_eq!(engine.host().tile_labels(), vec!["Test App (TS)"]);
        assert!(!engine.phone_glass_live());

        // Tap the tile: the app draws its screen on the phone display.
        engine.host_mut().tap_tile("shrike_test");
        engine.tick(0.1);
        assert!(engine.phone_glass_live());
        {
            let glass = engine.phone_glass();
            let g = glass.lock().unwrap();
            assert!(g.cmds.iter().any(|c| matches!(c, ui::DrawCmd::Rect { x, y, w, h, rounding, .. }
                if *x == 0.0 && *y == 0.0 && *w == 690.0 && *h == 1206.0 && *rounding == 12.0)));
            assert!(g
                .cmds
                .iter()
                .any(|c| matches!(c, ui::DrawCmd::Text { text, .. } if text == "on the glass 1")));
        }
        // None of the screen goes to the overlay frame.
        {
            let frame = engine.ui_frame();
            let f = frame.lock().unwrap();
            assert!(!f.cmds.iter().any(|c| matches!(c, ui::DrawCmd::Rect { w, .. } if *w == 690.0)));
            assert!(!f
                .cmds
                .iter()
                .any(|c| matches!(c, ui::DrawCmd::Text { text, .. } if text.starts_with("on the glass"))));
        }
        // Next tick without a tap: the screen stays.
        engine.tick(0.1);
        assert!(engine.phone_glass_live());

        // Tap again: the app closes its screen.
        engine.host_mut().tap_tile("shrike_test");
        engine.tick(0.1);
        assert!(!engine.phone_glass_live());

        // Core's own tile ("shrike_core") feeds its app through phone_tapped().
        engine
            .load_extension(
                "core-app",
                r#"shrike.phone.app("shrike_core", "Shrike Core (TS)", function (w, height, taps) {
                  if (taps > 0) shrike.ui.text(1, 2, "core tile", 12, 1, 1, 1, 1, 0, 0);
                });"#,
            )
            .unwrap();
        engine.phone_tapped();
        engine.tick(0.1);
        let glass = engine.phone_glass();
        let g = glass.lock().unwrap();
        assert!(g
            .cmds
            .iter()
            .any(|c| matches!(c, ui::DrawCmd::Text { text, .. } if text == "core tile")));
    }

    #[test]
    fn a_launch_switches_the_phone_screen_and_closing_the_phone_returns_to_the_home() {
        let mut engine = Engine::new(TestHost::new());
        engine
            .host_mut()
            .set_phone(true, [0.775, 0.445, 0.175, 0.485]);
        engine
            .load_extension(
                "apps",
                r#"
                shrike.phone.app("one", "One (TS)", function (w, height, taps, opened) {
                  if (opened) shrike.ui.text(1, 2, "one opened", 12, 1, 1, 1, 1, 0, 0);
                  shrike.ui.text(1, 30, "one taps " + taps, 12, 1, 1, 1, 1, 0, 0);
                });
                shrike.phone.app("two", "Two (TS)", function (w, height, taps, opened) {
                  if (opened) shrike.ui.text(1, 2, "two opened", 12, 1, 1, 1, 1, 0, 0);
                  shrike.ui.text(1, 30, "two taps " + taps, 12, 1, 1, 1, 1, 0, 0);
                });
                shrike.phone.app("closer", "Closer (TS)", function (w, height, taps, opened) {
                  if (!opened && taps > 0) { shrike.phone.close(); return; }
                  shrike.ui.text(1, 2, "closer screen", 12, 1, 1, 1, 1, 0, 0);
                });
                "#,
            )
            .unwrap();
        engine.tick(0.1);
        assert!(!engine.phone_glass_live(), "no screen before a launch");

        fn texts<H: crate::api::Host>(engine: &Engine<H>) -> Vec<String> {
            let glass = engine.phone_glass();
            let g = glass.lock().unwrap();
            g.cmds
                .iter()
                .filter_map(|c| match c {
                    ui::DrawCmd::Text { text, .. } => Some(text.clone()),
                    _ => None,
                })
                .collect()
        }

        // Tap One: only One draws, and it is told this is a fresh opening.
        engine.host_mut().tap_tile("shrike_one");
        engine.tick(0.1);
        let t = texts(&engine);
        assert!(t.iter().any(|s| s == "one opened"), "{t:?}");
        assert!(!t.iter().any(|s| s.starts_with("two")), "{t:?}");
        assert_eq!(engine.phone_active().as_deref(), Some("one"));

        // Next tick: not opened again, no taps.
        engine.tick(0.1);
        let t = texts(&engine);
        assert!(t.iter().any(|s| s == "one taps 0"), "{t:?}");
        assert!(!t.iter().any(|s| s == "one opened"));

        // Tap One again: the tap reaches the app.
        engine.host_mut().tap_tile("shrike_one");
        engine.tick(0.1);
        assert!(texts(&engine).iter().any(|s| s == "one taps 1"));

        // Launch Two: the screen switches, One is not drawn any more.
        engine.host_mut().tap_tile("shrike_two");
        engine.tick(0.1);
        let t = texts(&engine);
        assert!(t.iter().any(|s| s == "two opened"), "{t:?}");
        assert!(!t.iter().any(|s| s.starts_with("one")), "{t:?}");
        assert_eq!(engine.phone_active().as_deref(), Some("two"));

        // Closing the phone drops the screen; reopening shows the home grid.
        engine
            .host_mut()
            .set_phone(false, [0.775, 0.445, 0.175, 0.485]);
        engine.tick(0.1);
        assert!(!engine.phone_glass_live());
        assert_eq!(engine.phone_active(), None);
        engine
            .host_mut()
            .set_phone(true, [0.775, 0.445, 0.175, 0.485]);
        engine.tick(0.1);
        assert!(!engine.phone_glass_live(), "the home shows, not the old app");

        // An app that closes itself returns to the home grid.
        engine.host_mut().tap_tile("shrike_closer");
        engine.tick(0.1);
        assert!(texts(&engine).iter().any(|s| s == "closer screen"));
        engine.host_mut().tap_tile("shrike_closer");
        engine.tick(0.1);
        assert!(!engine.phone_glass_live());
        assert_eq!(engine.phone_active(), None);
    }

    #[test]
    fn call_police_dispatches_and_arrives() {
        let host = TestHost::new();
        let mut engine = Engine::new(host);
        engine.call_police();
        assert_eq!(engine.host().spawn_count(), 1);

        for _ in 0..20 {
            engine.host_mut().advance(0.5);
            engine.tick(0.5);
        }

        let incident = &engine.incidents()[0];
        assert_eq!(incident.on_scene_units(), 1);
        assert!(engine.events().iter().any(|e| e.contains("on scene")));
    }

    #[test]
    fn wanted_without_911_auto_dispatches_and_escalates() {
        let mut host = TestHost::new();
        host.force_wanted(4);
        let mut engine = Engine::new(host);
        engine.tick(0.5);

        assert_eq!(engine.host().spawn_count(), 1);
        assert!(engine
            .events()
            .iter()
            .any(|e| e.contains("wanted without a 911 call")));

        for _ in 0..40 {
            engine.host_mut().advance(0.5);
            engine.tick(0.5);
        }

        assert!(engine.host().spawn_count() >= 3);
        assert!(engine
            .host()
            .unit_roles()
            .contains(&PoliceRole::Noose));
    }

    #[test]
    fn breaking_contact_clears_wanted_and_withdraws_units() {
        let mut host = TestHost::new();
        host.force_wanted(3);
        let mut engine = Engine::new(host);
        engine.call_police();
        for _ in 0..30 {
            engine.host_mut().advance(0.5);
            engine.tick(0.5);
        }
        assert!(engine.host().live_unit_count() > 0);

        engine.host_mut().move_player(Vec3::new(500.0, 0.0, 0.0));
        engine.host_mut().set_los(false);
        for _ in 0..41 {
            engine.host_mut().advance(0.5);
            engine.tick(0.5);
        }

        assert_eq!(engine.host().player().wanted_level, 0);
        assert_eq!(engine.host().live_unit_count(), 0);
        assert!(engine
            .events()
            .iter()
            .any(|e| e.contains("the suspect got away")));
    }

    #[test]
    fn debug_panel_toggles_and_shows_live_telemetry() {
        let mut engine = Engine::new(TestHost::new());
        set_viewport(&engine);
        engine
            .load_extension(
                "probe",
                r#"
                shrike.log("probe up");
                shrike.onTick(shrike.profile("work", function () {
                  shrike.debug.metric("probe", "frames", 7, "f");
                  shrike.debug.note("probe", "alive");
                }));
                "#,
            )
            .unwrap();
        engine.tick(0.1);
        assert!(!engine.debug_open());
        assert!(
            frame_texts(&engine).iter().all(|t| t != "Shrike Debug"),
            "panel must stay closed until F3"
        );

        {
            let t = engine.telemetry();
            assert_eq!(t.samples.len(), 1);
            assert_eq!(t.exts.len(), 1);
            assert_eq!(t.exts[0].name, "probe");
            assert!(t.exts[0].bytes > 0);
            assert!(t.exts[0].error.is_none());
            assert_eq!(t.listeners, 1);
            let spans: Vec<&str> = t.samples[0].spans.iter().map(|s| s.name.as_str()).collect();
            for want in ["tick", "ui", "logic", "ext.tick", "ext:probe", "work", "fold"] {
                assert!(spans.contains(&want), "missing span {want}: {spans:?}");
            }
            let ext_span = t
                .samples[0]
                .spans
                .iter()
                .find(|s| s.name == "ext:probe")
                .unwrap();
            assert_eq!(ext_span.depth, 2);
            let work = t
                .samples[0]
                .spans
                .iter()
                .find(|s| s.name == "work")
                .unwrap();
            assert_eq!(work.depth, 3);
            assert!(ext_span.dur_us >= work.dur_us);
            assert_eq!(t.metrics.len(), 1);
            assert_eq!(t.metrics[0].value, 7.0);
            assert_eq!(t.notes.len(), 1);
            assert!(t.logs.iter().any(|l| l.text == "ext: probe up"), "{:?}", t.logs);
        }

        // F3 opens on the VM page: extension list and tick listeners.
        engine.toggle_debug();
        engine.tick(0.1);
        let texts = frame_texts(&engine);
        assert!(texts.iter().any(|t| t == "Shrike Debug"), "{texts:?}");
        assert!(texts.iter().any(|t| t == "probe"), "{texts:?}");
        assert!(
            texts.iter().any(|t| t.contains("1 extension(s) · 1 tick listener(s)")),
            "{texts:?}"
        );

        // F4 cycles: Perf -> Flame -> Custom (metrics and notes from the extension).
        engine.debug_next_page();
        assert_eq!(engine.debug_page(), 1);
        engine.debug_next_page();
        assert_eq!(engine.debug_page(), 2);
        engine.debug_next_page();
        assert_eq!(engine.debug_page(), 3);
        engine.tick(0.1);
        let texts = frame_texts(&engine);
        assert!(texts.iter().any(|t| t == "frames"), "{texts:?}");
        assert!(texts.iter().any(|t| t == "7 f"), "{texts:?}");
        assert!(texts.iter().any(|t| t.contains("probe: alive")), "{texts:?}");
        assert!(
            engine
                .telemetry()
                .samples
                .back()
                .unwrap()
                .spans
                .iter()
                .any(|s| s.name == "debug"),
            "drawing the panel is itself a span"
        );

        // F4 wraps around.
        engine.debug_next_page();
        assert_eq!(engine.debug_page(), 0);

        // F3 hides it again: the next frame is clean.
        engine.toggle_debug();
        assert!(!engine.debug_open());
        engine.tick(0.1);
        assert!(frame_texts(&engine).iter().all(|t| t != "Shrike Debug"));
    }

    #[test]
    fn telemetry_lists_failed_extensions_and_counts_reloads() {
        let dir = std::env::temp_dir().join("shrike_debug_ext_state_test");
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        write_package(&dir, "ok", r#"shrike.onTick(function () {});"#);
        let bad_bundle = write_package(&dir, "bad", "this is not javascript {{{");

        let mut engine = Engine::new(TestHost::new());
        set_viewport(&engine);
        assert_eq!(engine.load_extensions_dir(&dir), 1);
        {
            let t = engine.telemetry();
            let bad = t.exts.iter().find(|e| e.name == "bad").unwrap();
            assert!(bad.error.as_deref().unwrap_or("").contains("failed to load"), "{:?}", bad.error);
            let ok = t.exts.iter().find(|e| e.name == "ok").unwrap();
            assert!(ok.error.is_none());
        }
        engine.tick(0.5);
        assert_eq!(engine.telemetry().reloads, 0);

        std::thread::sleep(std::time::Duration::from_millis(30));
        std::fs::write(&bad_bundle, r#"shrike.onTick(function () {});"#).unwrap();
        for _ in 0..4 {
            engine.tick(0.5);
        }
        let t = engine.telemetry();
        assert_eq!(t.reloads, 1);
        assert_eq!(t.exts.len(), 2);
        assert!(t.exts.iter().all(|e| e.error.is_none()), "{:?}", t.exts);
        assert_eq!(t.listeners, 2);
        assert!(
            t.logs.iter().any(|l| l.level == debug::LogLevel::Error && l.text.contains("failed")),
            "{:?}",
            t.logs
        );
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// Write an extension package `dir/<id>/` (manifest + bundle).
    fn write_package(dir: &std::path::Path, id: &str, source: &str) -> std::path::PathBuf {
        let folder = dir.join(id);
        std::fs::create_dir_all(&folder).unwrap();
        std::fs::write(
            folder.join("shrike.ext.json"),
            format!(
                r#"{{"schema":"shrike.ext.v1","id":"{id}","name":"{id}","version":"0.1.0","entry":"{id}.js","api":1}}"#
            ),
        )
        .unwrap();
        let bundle = folder.join(format!("{id}.js"));
        std::fs::write(&bundle, source).unwrap();
        bundle
    }

    #[test]
    fn loose_files_are_ignored_and_bad_manifests_count_as_failures() {
        let dir = std::env::temp_dir().join("shrike_ext_layout_test");
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        std::fs::write(dir.join("loose.js"), r#"shrike.log("loose");"#).unwrap();
        std::fs::write(dir.join("loose.ts"), "export {};").unwrap();
        std::fs::create_dir_all(dir.join("no-manifest")).unwrap();
        write_package(&dir, "good", r#"shrike.onTick(function () {});"#);
        let wrong = dir.join("wrong");
        std::fs::create_dir_all(&wrong).unwrap();
        std::fs::write(
            wrong.join("shrike.ext.json"),
            r#"{"schema":"shrike.ext.v2","id":"wrong","version":"0.1.0","entry":"wrong.js"}"#,
        )
        .unwrap();
        let mismatch = dir.join("mismatch");
        std::fs::create_dir_all(&mismatch).unwrap();
        std::fs::write(
            mismatch.join("shrike.ext.json"),
            r#"{"schema":"shrike.ext.v1","id":"other","version":"0.1.0","entry":"other.js"}"#,
        )
        .unwrap();

        let mut engine = Engine::new(TestHost::new());
        set_viewport(&engine);
        assert_eq!(engine.load_extensions_dir(&dir), 1);
        assert_eq!(engine.ext_failures(), 2);
        let events = engine.events().join("\n");
        assert!(events.contains("extension wrong: unsupported schema"), "{events}");
        assert!(
            events.contains(
                "extension mismatch: id \"other\" must match the folder name \"mismatch\""
            ),
            "{events}"
        );
        assert!(events.contains("2 loose file(s)"), "{events}");
        assert!(events.contains("no-manifest/ skipped"), "{events}");
        assert!(events.contains("extension good v0.1.0 loaded"), "{events}");
        assert!(!events.contains("ext: loose"), "a loose bundle must not run: {events}");

        let t = engine.telemetry();
        assert_eq!(t.exts.len(), 3);
        let wrong = t.exts.iter().find(|e| e.name == "wrong").unwrap();
        assert!(
            wrong.error.as_deref().unwrap_or("").contains("unsupported schema"),
            "{:?}",
            wrong.error
        );
        let _ = std::fs::remove_dir_all(&dir);
    }

    fn http_request(port: u16, request: &str) -> String {
        use std::io::{Read, Write};
        let mut stream = std::net::TcpStream::connect(("127.0.0.1", port)).unwrap();
        stream
            .set_read_timeout(Some(std::time::Duration::from_secs(2)))
            .unwrap();
        stream.write_all(request.as_bytes()).unwrap();
        let mut out = String::new();
        let _ = stream.read_to_string(&mut out);
        out
    }

    #[test]
    fn dev_server_serves_extensions_and_evaluates_code() {
        let dir = std::env::temp_dir().join("shrike_dev_server_test");
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        write_package(&dir, "ok", r#"shrike.onTick(function () {});"#);

        let mut engine = Engine::new(TestHost::new());
        set_viewport(&engine);
        assert_eq!(engine.load_extensions_dir(&dir), 1);
        let port = engine.start_dev(0).unwrap();
        assert_eq!(
            engine.dev_url().as_deref(),
            Some(format!("http://127.0.0.1:{port}/").as_str())
        );
        engine.tick(0.1);

        let state = http_request(port, "GET /api/state HTTP/1.1\r\nHost: x\r\n\r\n");
        assert!(
            state.contains(r#""id":"ok","version":"0.1.0","error":null"#),
            "{state}"
        );
        assert!(state.contains(r#""viewport":[1920,1080]"#), "{state}");

        let bundle = http_request(port, "GET /ext/ok HTTP/1.1\r\nHost: x\r\n\r\n");
        assert!(bundle.contains("shrike.onTick"), "{bundle}");

        // /eval runs in the QuickJS runtime; the tick thread answers it.
        let handle = std::thread::spawn(move || {
            http_request(
                port,
                "POST /eval HTTP/1.1\r\nHost: x\r\nContent-Length: 9\r\n\r\n1 + 1 + 2",
            )
        });
        let mut answer = None;
        for _ in 0..200 {
            engine.tick(0.05);
            if handle.is_finished() {
                answer = Some(handle.join().unwrap());
                break;
            }
            std::thread::sleep(std::time::Duration::from_millis(10));
        }
        let answer = answer.expect("eval answer");
        assert!(answer.ends_with("4"), "{answer}");

        // eval can reach shrike: a toast shows up in the next frame.
        let out = engine.eval("shrike.toast('from dev', 'warning'); 42");
        assert!(out.contains("42"), "{out}");
        // The toast is folded in by the next tick and drawn on the one after.
        engine.tick(0.1);
        engine.tick(0.1);
        assert!(frame_texts(&engine).iter().any(|t| t == "from dev"));
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn extensions_see_the_host_phone_state_and_rect() {
        let mut host = TestHost::new();
        host.set_phone(true, [0.5, 0.25, 0.2, 0.5]);
        let mut engine = Engine::new(host);
        set_viewport(&engine);
        engine
            .load_extension(
                "pt",
                r#"
                shrike.onTick(function () {
                  if (!shrike.phone.isOpen()) return;
                  var r = shrike.phone.screenPixels();
                  var n = shrike.phone.screenRect();
                  shrike.log("open " + n.join(",") + " px " + r.join(","));
                  shrike.ui.rect(r[0], r[1], r[2], r[3], 1, 0, 0, 1, 0);
                });
                "#,
            )
            .unwrap();
        engine.tick(0.1);
        // 1920 x 1080 * [0.5, 0.25, 0.2, 0.5] = [960, 270, 384, 540]
        assert!(
            engine
                .events()
                .iter()
                .any(|e| e.contains("ext: open 0.5,0.25,0.2") && e.contains("px 960,270,384,540")),
            "{:?}",
            engine.events()
        );
        {
            let frame = engine.ui_frame();
            let f = frame.lock().unwrap();
            assert!(
                f.cmds.iter().any(|c| matches!(c, ui::DrawCmd::Rect { x, y, w, h, .. }
                    if *x == 960.0 && *y == 270.0 && *w == 384.0 && *h == 540.0)),
                "{:?}",
                f.cmds
            );
        }
        assert_eq!(engine.phone_state(), PhoneState { open: true, rect: [0.5, 0.25, 0.2, 0.5] });

        // Phone closed: the extension draws nothing and the state says so.
        engine.host_mut().set_phone(false, [0.5, 0.25, 0.2, 0.5]);
        engine.tick(0.1);
        let frame = engine.ui_frame();
        let f = frame.lock().unwrap();
        assert!(f.cmds.is_empty(), "closed phone draws nothing: {:?}", f.cmds);
        assert!(!engine.phone_state().open);
        assert_eq!(engine.phone_state().rect, [0.5, 0.25, 0.2, 0.5]);
    }
}
