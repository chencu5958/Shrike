//! Shrike Core: incidents, units, a minimal response director and the wanted/evade loop.
//!
//! All game interaction goes through the [`Host`] trait (`api`); this crate has
//! no loader-specific code.

pub mod api;
pub mod ext;
pub mod ui;

pub use api::*;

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
    phone_open: std::sync::Arc<std::sync::atomic::AtomicBool>,
    toast: Option<Toast>,
    phone_until: f64,
    ext_dir: Option<ExtDirState>,
    ext_check_at: f64,
    ext_failures: usize,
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
            phone_open: std::sync::Arc::new(std::sync::atomic::AtomicBool::new(false)),
            toast: None,
            phone_until: 0.0,
            ext_dir: None,
            ext_check_at: 0.0,
            ext_failures: 0,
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

    /// True while the phone app is considered open (set by a phone tap).
    pub fn phone_open(&self) -> bool {
        self.phone_open.load(std::sync::atomic::Ordering::SeqCst)
    }

    /// The phone tile was tapped: open the app screen for a few seconds.
    pub fn phone_tapped(&mut self) {
        self.phone_until = self.now + 6.0;
        self.phone_open
            .store(true, std::sync::atomic::Ordering::SeqCst);
    }

    /// Load a JavaScript extension bundle into the embedded QuickJS runtime.
    /// The runtime is created on first use.
    pub fn load_extension(&mut self, name: &str, source: &str) -> Result<(), ext::ExtError> {
        if self.ext.is_none() {
            self.ext = Some(ext::ExtRuntime::new(self.ui.clone(), self.phone_open.clone())?);
        }
        if let Some(runtime) = self.ext.as_ref() {
            runtime.load(name, source)?;
        }
        Ok(())
    }

    /// Load every `*.js` bundle in `dir` (sorted by file name) into a fresh
    /// QuickJS runtime. Returns the number of extensions that loaded; failures
    /// are logged, not fatal. The folder is remembered: `tick` polls the
    /// bundles' mtimes and reloads when one changes (hot reload).
    pub fn load_extensions_dir(&mut self, dir: &std::path::Path) -> usize {
        self.ext_failures = 0;
        match ext::ExtRuntime::new(self.ui.clone(), self.phone_open.clone()) {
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
        let mut files: Vec<std::path::PathBuf> = entries
            .filter_map(|e| e.ok())
            .map(|e| e.path())
            .filter(|p| p.extension().map(|x| x == "js").unwrap_or(false))
            .collect();
        files.sort();
        let mut stamps = Vec::new();
        let mut loaded = 0;
        let mut failed = 0;
        for path in files {
            let name = path
                .file_name()
                .map(|n| n.to_string_lossy().to_string())
                .unwrap_or_default();
            match std::fs::read_to_string(&path) {
                Ok(source) => match self.load_extension(&name, &source) {
                    Ok(()) => {
                        loaded += 1;
                        self.log(format!("extension {name} loaded"));
                    }
                    Err(err) => {
                        failed += 1;
                        self.log(format!("extension {name}: {err}"));
                    }
                },
                Err(err) => {
                    failed += 1;
                    self.log(format!("extension {name} not readable: {err}"));
                }
            }
            if let Ok(mtime) = std::fs::metadata(&path).and_then(|m| m.modified()) {
                stamps.push((path, mtime));
            }
        }
        self.ext_dir = Some(ExtDirState {
            dir: dir.to_path_buf(),
            stamps,
        });
        self.ext_check_at = self.now + 0.5;
        self.ext_failures = failed;
        loaded
    }

    /// Poll the extensions folder; when a bundle changed on disk, reload them all.
    fn poll_extension_changes(&mut self) {
        if self.now < self.ext_check_at {
            return;
        }
        self.ext_check_at = self.now + 0.5;
        let Some(state) = self.ext_dir.as_ref() else {
            return;
        };
        let mut changed = false;
        for (path, old) in &state.stamps {
            match std::fs::metadata(path).and_then(|m| m.modified()) {
                Ok(t) if t != *old => changed = true,
                _ => {}
            }
        }
        if changed {
            let dir = state.dir.clone();
            self.log("extensions changed on disk - reloading".to_string());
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
    pub fn tick(&mut self, dt: f64) {
        self.now += dt;

        if self.now >= self.phone_until {
            self.phone_open
                .store(false, std::sync::atomic::Ordering::SeqCst);
        }
        // Rebuild the draw frame: Core's own toast first, extensions append after.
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

        // Extend layer: run JavaScript tick callbacks, then fold what they
        // logged/emitted back into Core's event stream.
        let (logs, emitted, commands, toasts) = match self.ext.as_ref() {
            Some(runtime) => {
                runtime.tick(dt);
                (
                    runtime.take_logs(),
                    runtime.take_emitted(),
                    runtime.take_commands(),
                    runtime.take_toasts(),
                )
            }
            None => (Vec::new(), Vec::new(), Vec::new(), Vec::new()),
        };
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
        for (name, payload) in emitted {
            self.log(format!("ext event {name} {payload}"));
            self.ext_events.push((name, payload));
        }
        self.ext_commands.extend(commands);
        self.poll_extension_changes();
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
            }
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
        std::fs::write(dir.join("good.js"), r#"shrike.log("ok");"#).unwrap();
        std::fs::write(
            dir.join("bad.js"),
            r#"shrike.onTick(function () { throw new Error("boom"); });"#,
        )
        .unwrap();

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
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn broken_bundle_counts_as_a_failure_and_reload_toasts() {
        let dir = std::env::temp_dir().join("shrike_ext_reload_toast_test");
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        std::fs::write(dir.join("ok.js"), r#"shrike.log("ok");"#).unwrap();
        std::fs::write(dir.join("bad.js"), "this is not javascript {{{").unwrap();

        let mut engine = Engine::new(TestHost::new());
        set_viewport(&engine);
        assert_eq!(engine.load_extensions_dir(&dir), 1);
        assert_eq!(engine.ext_failures(), 1);

        // Fix the bundle; the mtime poll reloads everything and toasts the result.
        std::thread::sleep(std::time::Duration::from_millis(30));
        std::fs::write(dir.join("bad.js"), r#"shrike.log("fixed");"#).unwrap();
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
        assert_eq!(count, 2, "expected the hello and phone bundles");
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
    }

    #[test]
    fn extension_folder_hot_reloads_on_change() {
        let dir = std::env::temp_dir().join("shrike_ext_hot_reload_test");
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let bundle = dir.join("probe.js");
        std::fs::write(&bundle, r#"shrike.log("probe v1");"#).unwrap();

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
}
