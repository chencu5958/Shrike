//! The Shrike 911 dispatch core: response scenes, units, the 911 call state
//! machine and the switch set.
//!
//! Written from scratch for Shrike-NextGen (clean-room): no code, data or
//! table comes from the old Shrike 2.x Luau mod, which is GPL-3.0 licensed.
//! The model here is the one the phone app has always shown — two response
//! scenes, their units, a call that goes dial -> service -> sent — moved out
//! of the TypeScript extension into a native SRK module so the app is only
//! the screen.
//!
//! Every switch in [`SETTINGS`] drives the model: the wanted level
//! (`wanted`), the waypoint assault (`assault`), the crash exemption
//! (`exempt`), bystander calls (`bystander`), kneeling medics (`kneel`),
//! firefighters with hoses (`hose`) or the truck's water cannon (`cannon`),
//! K9 units (`k9`), the tow truck (`tow`, `tow_fixed`), automatic EMS and
//! fire (`auto_ems`, `auto_fire`), the coast guard (`coast_guard`), the tank
//! (`tank`) and John Wick mode (`john_wick`).
//!
//! The core is a deterministic state machine with no clock of its own: the
//! owner calls [`Dispatch::advance`] with the elapsed seconds, and every
//! action returns whether it changed anything.

use std::collections::BTreeMap;

use shrike_common::json::Json;

/// The unit roles the display draws (initial of the badge, colour).
pub const ROLES: [&str; 9] = ["patrol", "swat", "air", "ems", "fire", "k9", "tow", "boat", "tank"];

/// The services a 911 call can be routed to: key and the role of the unit it
/// sends. The unit itself is sent through [`Dispatch::send`] like every
/// other dispatch, so a game host spawns the real vehicle for it.
pub const SERVICES: [(&str, &str); 3] = [("police", "patrol"), ("fire", "fire"), ("ems", "ems")];

/// The switches: key and default. The app shows the labels; the core owns
/// the values and answers with them. The defaults are the old Shrike 2.x
/// ones (`distraction_assault`, `coast_guard`, `firetruck_cannon`,
/// `tow_fixed_fallback` are on by default there).
mod model;
mod settings;
pub use model::*;
pub use settings::SETTINGS;

/// How long suspects on an armed scene flee once units are dispatched.
pub const FLEE_SECONDS: f64 = 20.0;
/// Longest `advance` step accepted (seconds): a stalled tick cannot fast
/// forward the whole scene.
const MAX_STEP: f64 = 10.0;
/// Seconds a scene stays quiet (no shooters, nobody fleeing, no fire, nobody
/// waiting for a medic, nothing blocking the road, units on site) before it
/// resolves: the units go idle and the scene is back to standby.
pub const RESOLVE_SECONDS: f64 = 10.0;
/// Seconds a firefighter needs to knock down one step of a fire.
pub const FIRE_SECONDS: f64 = 6.0;
/// Seconds a kneeling medic needs to treat one injured person.
pub const TREAT_SECONDS: f64 = 8.0;
/// Seconds a tow unit needs to hook a blocking vehicle.
pub const HOOK_SECONDS: f64 = 5.0;
/// Highest fire intensity on a scene.
pub const MAX_FIRE: u8 = 3;
/// Highest wanted level.
pub const MAX_WANTED: u8 = 5;
mod director;
pub use director::{MAX_GROUND, PRESSURE_TIERS};

/// A unit counts as on scene once it is this close to its target (metres).
pub const ARRIVE_M: f32 = 22.0;

/// What a unit is sent to do, as the `flags` a spawn carries (the module's
/// own bits: the game side reads them when the unit reaches the scene).
pub const FLAG_ASSAULT: u32 = 1 << 0;
pub const FLAG_KNEEL: u32 = 1 << 1;
pub const FLAG_HOSE: u32 = 1 << 2;
pub const FLAG_CANNON: u32 = 1 << 3;
pub const FLAG_TOW_FIXED: u32 = 1 << 4;
pub const FLAG_COAST_GUARD: u32 = 1 << 5;

/// The game operations the dispatch core can use when the host has them (the
/// SRK game table, or a fake in tests). Without one the core is a pure model:
/// units arrive on their ETA timers.
pub trait GameHost {
    /// Where a scene is: `0` = the player, `1` = the map waypoint.
    fn target(&mut self, scene: u32) -> Option<[f32; 3]>;
    /// The player's position and wanted level.
    fn player(&mut self) -> Option<([f32; 3], u8)>;
    /// Set the player's wanted level (0..=5). True when it applied.
    fn set_wanted(&mut self, stars: u8) -> bool;
    /// Spawn a unit: `kind` = index into [`ROLES`], `scene` = 0 / 1,
    /// `flags` = the `FLAG_*` bits. The entity id, or `None`.
    fn spawn(&mut self, kind: u32, scene: u32, flags: u32) -> Option<u64>;
    /// Remove a unit created by [`Self::spawn`].
    fn despawn(&mut self, entity: u64);
    /// A unit's current position.
    fn unit_position(&mut self, entity: u64) -> Option<[f32; 3]>;
    /// A unit's state: `0` on the way, `1` on scene, `2` gone.
    fn unit_state(&mut self, entity: u64) -> Option<u8>;
    /// True once after an officer went down (the scene then needs a medic).
    fn officer_down(&mut self) -> bool {
        false
    }
    /// How much fight is going on at a scene (the director's pressure): the
    /// number of hot targets around it. 0 when the game side has no answer.
    fn pressure(&mut self, _scene: u32) -> u32 {
        0
    }
    /// A line for Core's log (what the game side has to say).
    fn log(&mut self, _msg: &str) {}
    /// Let the game side run for `dt` seconds: resolve the spawn requests in
    /// flight and watch the units on the road. A host with no game of its
    /// own (the tests' fake) does nothing.
    fn tick(&mut self, _dt: f64) {}
}

fn distance(a: [f32; 3], b: [f32; 3]) -> f32 {
    let dx = a[0] - b[0];
    let dy = a[1] - b[1];
    let dz = a[2] - b[2];
    (dx * dx + dy * dy + dz * dz).sqrt()
}

pub struct Dispatch {
    scenes: Vec<Scene>,
    call: Call,
    settings: BTreeMap<String, bool>,
    next_id: u32,
    patrol_n: u32,
    swat_n: u32,
    air_n: u32,
    fire_n: u32,
    ems_n: u32,
    k9_n: u32,
    tow_n: u32,
    boat_n: u32,
    tank_n: u32,
    /// The player's wanted level (0..=[`MAX_WANTED`]).
    wanted: u8,
    /// Seconds not yet stepped (the simulation runs in whole seconds).
    acc: f64,
    /// Seconds simulated so far.
    clock: f64,
    /// The host's game operations (`None`: pure model, ETA timers).
    host: Option<Box<dyn GameHost>>,
}

fn unit(id: u32, role: &'static str, name: &str, status: Status, eta: f64, total: f64, dist: f64) -> Unit {
    Unit {
        id,
        role,
        name: name.to_string(),
        status,
        eta,
        total,
        dist,
        entity: None,
    }
}

fn scene(id: &'static str, waypoint: bool, tier: u8, shooters: u32, units: Vec<Unit>) -> Scene {
    Scene {
        id,
        waypoint,
        tier,
        shooters,
        evading: 0.0,
        quiet: 0.0,
        water: false,
        fire: 0,
        injured: 0,
        blocked: 0,
        assault: false,
        treat_t: 0.0,
        fire_t: 0.0,
        hook_t: 0.0,
        heat: 0.0,
        director: 0,
        units,
    }
}

impl Default for Dispatch {
    fn default() -> Self {
        Self::new()
    }
}

impl Dispatch {
    /// A fresh core: two empty scenes, nothing sent, nothing burning, nobody
    /// hurt, nobody wanted. Units appear only when a call or a report sends
    /// them.
    pub fn new() -> Self {
        let settings = SETTINGS.iter().map(|(k, v)| (k.to_string(), *v)).collect();
        Self {
            scenes: vec![
                scene("self", false, 0, 0, Vec::new()),
                scene("wp", true, 0, 0, Vec::new()),
            ],
            call: Call {
                state: CallState::Idle,
                service: None,
                unit: None,
            },
            settings,
            next_id: 1,
            patrol_n: 1,
            swat_n: 1,
            air_n: 1,
            fire_n: 1,
            ems_n: 1,
            k9_n: 1,
            tow_n: 1,
            boat_n: 1,
            tank_n: 1,
            wanted: 0,
            acc: 0.0,
            clock: 0.0,
            host: None,
        }
    }

    /// The demo scene the model tests were written against: a standoff at
    /// `self` with four units and a patrol on its way to `wp`.
    #[cfg(test)]
    fn demo() -> Self {
        let mut d = Self::new();
        d.scenes[0] = scene(
            "self",
            false,
            3,
            1,
            vec![
                unit(1, "patrol", "Patrol 12", Status::Enroute, 14.0, 24.0, 240.0),
                unit(2, "swat", "SWAT 2", Status::OnScene, 0.0, 0.0, 0.0),
                unit(3, "air", "Air 1", Status::Searching, 0.0, 0.0, 0.0),
                unit(4, "ems", "EMS 3", Status::OnScene, 0.0, 0.0, 0.0),
            ],
        );
        d.scenes[1] = scene(
            "wp",
            true,
            1,
            0,
            vec![unit(5, "patrol", "Patrol 7", Status::Enroute, 22.0, 26.0, 240.0)],
        );
        d.next_id = 10;
        d.patrol_n = 13;
        d.swat_n = 3;
        d.air_n = 2;
        d.fire_n = 3;
        d.ems_n = 6;
        d
    }

    pub fn scenes(&self) -> &[Scene] {
        &self.scenes
    }

    pub fn call(&self) -> &Call {
        &self.call
    }

    pub fn settings(&self) -> &BTreeMap<String, bool> {
        &self.settings
    }

    /// Seconds simulated so far.
    pub fn clock(&self) -> f64 {
        self.clock
    }

    /// The player's wanted level.
    pub fn wanted(&self) -> u8 {
        self.wanted
    }

    /// Give the core a host to spawn units on and read the world from.
    /// `None` puts it back to the pure model.
    pub fn set_host(&mut self, host: Option<Box<dyn GameHost>>) {
        self.host = host;
    }

    /// Whether the core has a host (game access).
    pub fn has_host(&self) -> bool {
        self.host.is_some()
    }

    /// The behaviour bits a spawn carries.
    fn flags(&self) -> u32 {
        let mut flags = 0;
        if self.setting("assault") {
            flags |= FLAG_ASSAULT;
        }
        if self.setting("kneel") {
            flags |= FLAG_KNEEL;
        }
        if self.setting("hose") {
            flags |= FLAG_HOSE;
        }
        if self.setting("cannon") {
            flags |= FLAG_CANNON;
        }
        if self.setting("tow_fixed") {
            flags |= FLAG_TOW_FIXED;
        }
        if self.setting("coast_guard") {
            flags |= FLAG_COAST_GUARD;
        }
        flags
    }

    /// Write the wanted level to the host (when there is one).
    fn sync_wanted(&mut self) {
        let stars = self.wanted;
        if let Some(host) = self.host.as_deref_mut() {
            host.set_wanted(stars);
        }
    }

    /// The scene with this id.
    pub fn scene(&self, id: &str) -> Option<&Scene> {
        self.scenes.iter().find(|s| s.id == id)
    }

    /// Whether a switch is on (a missing key reads as off).
    fn setting(&self, key: &str) -> bool {
        self.settings.get(key).copied().unwrap_or(false)
    }

    /// The index of the scene a target names: `"self"` or `"wp"`.
    fn target_index(&self, target: &str) -> Option<usize> {
        match target {
            "self" => self.scenes.iter().position(|s| !s.waypoint),
            "wp" => self.scenes.iter().position(|s| s.waypoint),
            _ => None,
        }
    }

    /// Whether the scene at `index` already has a unit of `role`.
    fn has_role(&self, index: usize, role: &str) -> bool {
        self.scenes[index].units.iter().any(|u| u.role == role)
    }

    /// The response tier a scene is at, from what is happening on it: 0
    /// standby (no units), 1 routine response, 2 reinforcing (suspects
    /// fleeing), 3 armed standoff (one gunman), 4 heavy escalation (two or
    /// more gunmen). The caller's scene is at least as high as the wanted
    /// level calls for (up to 4).
    fn tier_of(scene: &Scene, wanted: u8) -> u8 {
        let base = if scene.shooters >= 2 {
            4
        } else if scene.shooters == 1 {
            3
        } else if scene.evading > 0.0 {
            2
        } else if !scene.units.is_empty() {
            1
        } else {
            0
        };
        if scene.waypoint {
            base
        } else {
            base.max(wanted.min(4))
        }
    }

    fn refresh_tiers(&mut self) -> bool {
        let mut changed = false;
        for scene in &mut self.scenes {
            let tier = Self::tier_of(scene, self.wanted);
            if scene.tier != tier {
                scene.tier = tier;
                changed = true;
            }
        }
        changed
    }

    /// Send a unit of `role` to the scene at `index`: its name comes from the
    /// role's own counter, its ETA from the role's response time. A patrol
    /// sent to a water scene becomes a coast guard boat when that switch is
    /// on. Returns the new unit's id and name.
    fn send(&mut self, index: usize, role: &'static str) -> (u32, String) {
        let role = if role == "patrol" && self.scenes[index].water && self.setting("coast_guard") {
            "boat"
        } else {
            role
        };
        let (name, eta, total) = match role {
            "patrol" => {
                let n = format!("Patrol {}", self.patrol_n);
                self.patrol_n += 1;
                (n, 16.0, 22.0)
            }
            "swat" => {
                let n = format!("SWAT {}", self.swat_n);
                self.swat_n += 1;
                (n, 12.0, 18.0)
            }
            "air" => {
                let n = format!("Air {}", self.air_n);
                self.air_n += 1;
                (n, 8.0, 12.0)
            }
            "fire" => {
                let n = format!("Fire {}", self.fire_n);
                self.fire_n += 1;
                (n, 18.0, 24.0)
            }
            "ems" => {
                let n = format!("EMS {}", self.ems_n);
                self.ems_n += 1;
                (n, 15.0, 21.0)
            }
            "k9" => {
                let n = format!("K9 {}", self.k9_n);
                self.k9_n += 1;
                (n, 14.0, 20.0)
            }
            "tow" => {
                let n = format!("Tow {}", self.tow_n);
                self.tow_n += 1;
                (n, 20.0, 26.0)
            }
            "boat" => {
                let n = format!("Coast Guard {}", self.boat_n);
                self.boat_n += 1;
                (n, 26.0, 32.0)
            }
            _ => {
                let n = format!("Tank {}", self.tank_n);
                self.tank_n += 1;
                (n, 24.0, 30.0)
            }
        };
        let id = self.next_id;
        self.next_id += 1;
        let sid = if self.scenes[index].waypoint { 1 } else { 0 };
        let flags = self.flags();
        let mut entity = None;
        if let Some(kind) = ROLES.iter().position(|r| *r == role) {
            if let Some(host) = self.host.as_deref_mut() {
                // The host spawns the real unit. When the game does not take
                // it, no unit is kept: a timer would only pretend it arrived.
                entity = host.spawn(kind as u32, sid, flags);
                if entity.is_none() {
                    host.log(&format!(
                        "911: no {} unit: the game did not take the spawn",
                        role
                    ));
                    return (id, name);
                }
            }
        }
        let mut sent = unit(id, role, &name, Status::Enroute, eta, total, 240.0);
        sent.entity = entity;
        self.scenes[index].units.push(sent);
        (id, name)
    }

    /// Send what the scene calls for: the coast guard for a water scene, a
    /// tow truck for a blocking vehicle, fire and EMS while the scene burns
    /// or has injured (their automatic switches), a SWAT unit (plus a K9 when
    /// the K9 switch is on) at an armed standoff, an air unit once two gunmen
    /// are on scene — unless John Wick mode is on, which sends foot units and
    /// SWAT waves only — and the tank at the highest wanted level when the
    /// tank switch allows it.
    fn escalate(&mut self, index: usize) -> bool {
        let mut changed = false;
        if self.scenes[index].water && self.setting("coast_guard") && !self.has_role(index, "boat") {
            self.send(index, "boat");
            changed = true;
        }
        if self.scenes[index].blocked > 0 && self.setting("tow") && !self.has_role(index, "tow") {
            self.send(index, "tow");
            changed = true;
        }
        if self.scenes[index].fire > 0 && self.setting("auto_fire") && !self.has_role(index, "fire") {
            self.send(index, "fire");
            changed = true;
        }
        if self.scenes[index].injured > 0 && self.setting("auto_ems") && !self.has_role(index, "ems") {
            self.send(index, "ems");
            changed = true;
        }
        let tier = self.scenes[index].tier;
        if tier >= 3 && !self.has_role(index, "swat") {
            self.send(index, "swat");
            changed = true;
            if self.setting("k9") {
                self.send(index, "k9");
            }
        }
        if tier >= 4 && !self.setting("john_wick") && !self.has_role(index, "air") {
            self.send(index, "air");
            changed = true;
        }
        if !self.scenes[index].waypoint
            && self.wanted >= MAX_WANTED
            && !self.setting("john_wick")
            && self.setting("tank")
            && !self.has_role(index, "tank")
        {
            self.send(index, "tank");
            changed = true;
        }
        changed
    }

    /// The wanted switch at work: the player's scene gets a patrol unit on
    /// the way while there is no police unit left on it, and the suspects
    /// start fleeing once units respond.
    fn respond_wanted(&mut self) -> bool {
        if !self.setting("wanted") || self.wanted == 0 {
            return false;
        }
        let Some(index) = self.target_index("self") else {
            return false;
        };
        let mut changed = false;
        let police = self.scenes[index]
            .units
            .iter()
            .any(|u| matches!(u.role, "patrol" | "swat" | "air" | "k9" | "tank"));
        if !police {
            self.send(index, "patrol");
            changed = true;
        }
        if self.scenes[index].shooters > 0 && self.scenes[index].evading <= 0.0 {
            self.scenes[index].evading = FLEE_SECONDS;
            changed = true;
        }
        changed
    }

    /// Report an incident at `target` (`self` / `wp`): the core updates the
    /// scene and dispatches what the settings and the tier call for.
    pub fn report(&mut self, kind: Incident, target: &str) -> bool {
        let Some(index) = self.target_index(target) else {
            return false;
        };
        let mut changed = false;
        match kind {
            Incident::Shots => {
                self.scenes[index].shooters += 1;
                changed = true;
            }
            Incident::Fire => {
                let fire = &mut self.scenes[index].fire;
                if *fire < MAX_FIRE {
                    *fire += 1;
                    changed = true;
                }
            }
            Incident::Injury => {
                self.scenes[index].injured += 1;
                changed = true;
            }
            Incident::Bystander => {
                if self.setting("bystander") {
                    self.send(index, "patrol");
                    changed = true;
                }
            }
            Incident::Assault => {
                if self.setting("wanted") && self.wanted < MAX_WANTED {
                    self.wanted += 1;
                    changed = true;
                    self.sync_wanted();
                }
            }
            Incident::Crash => {
                if !self.setting("exempt") && self.setting("bystander") {
                    self.send(index, "patrol");
                    changed = true;
                }
            }
            Incident::Water => {
                if !self.scenes[index].water {
                    self.scenes[index].water = true;
                    changed = true;
                }
            }
            Incident::Blocked => {
                self.scenes[index].blocked += 1;
                changed = true;
            }
            Incident::Cleared => {
                if self.scenes[index].shooters > 0 || self.scenes[index].evading > 0.0 {
                    self.scenes[index].shooters = 0;
                    self.scenes[index].evading = 0.0;
                    changed = true;
                }
            }
        }
        changed |= self.refresh_tiers();
        changed |= self.escalate(index);
        changed |= self.respond_wanted();
        changed
    }

    /// Start a 911 call: dialled, waiting for the service to be chosen.
    pub fn dial(&mut self) -> bool {
        if self.call.state != CallState::Idle {
            return false;
        }
        self.call = Call {
            state: CallState::Menu,
            service: None,
            unit: None,
        };
        true
    }

    /// Route the call to `service` (`police`, `fire`, `ems`): its unit is
    /// sent to the caller's scene and the call is marked sent. A police call
    /// from a water scene gets the coast guard boat when that switch is on.
    pub fn choose(&mut self, service: &str) -> bool {
        if self.call.state != CallState::Menu {
            return false;
        }
        let Some(&(key, role)) = SERVICES.iter().find(|s| s.0 == service) else {
            return false;
        };
        // The service's unit goes through `send` like a dispatched one: with
        // a game host it is a real vehicle, without one it is a timer unit.
        // `send` also turns a patrol sent to a water scene into the coast
        // guard boat when that switch is on.
        let id = self.send(0, role).0;
        if !self.scenes.is_empty() {
            self.refresh_tiers();
            self.escalate(0);
            self.respond_wanted();
        }
        self.call = Call {
            state: CallState::Sent,
            service: Some(key),
            unit: Some(id),
        };
        true
    }

    /// End the call (any state).
    pub fn hangup(&mut self) -> bool {
        if self.call.state == CallState::Idle {
            return false;
        }
        self.call = Call {
            state: CallState::Idle,
            service: None,
            unit: None,
        };
        true
    }

    /// Send another patrol unit to `target`: `"self"` (the caller's scene) or
    /// `"wp"` (the waypoint scene). Returns the new unit's name, or `None`
    /// when there is no such scene.
    pub fn dispatch(&mut self, target: &str) -> Option<String> {
        let index = self.target_index(target)?;
        let name = self.send(index, "patrol").1;
        // Suspects on an armed scene flee once units are on the way.
        if self.scenes[index].shooters > 0 && self.scenes[index].evading <= 0.0 {
            self.scenes[index].evading = FLEE_SECONDS;
        }
        self.refresh_tiers();
        self.escalate(index);
        self.respond_wanted();
        Some(name)
    }

    /// Set the switch `key` to `on`. False (nothing changed) for a key that
    /// is not one of [`SETTINGS`]. A switch takes effect immediately: the
    /// response is re-evaluated on the spot.
    pub fn set(&mut self, key: &str, on: bool) -> bool {
        match self.settings.get_mut(key) {
            Some(slot) => {
                let changed = *slot != on;
                *slot = on;
                if changed {
                    self.reevaluate();
                }
                changed
            }
            None => false,
        }
    }

    /// Put every switch back to its default. True when something changed.
    pub fn reset(&mut self) -> bool {
        let mut changed = false;
        for (key, default) in SETTINGS {
            if let Some(slot) = self.settings.get_mut(key) {
                if *slot != default {
                    *slot = default;
                    changed = true;
                }
            }
        }
        if changed {
            self.reevaluate();
        }
        changed
    }

    /// Run the response policy over every scene after a switch changed.
    fn reevaluate(&mut self) -> bool {
        let mut changed = self.refresh_tiers();
        for index in 0..self.scenes.len() {
            changed |= self.escalate(index);
        }
        changed |= self.respond_wanted();
        changed
    }

    /// Let `dt` seconds pass: ETAs count down, a unit whose ETA reaches zero
    /// is on scene, and fleeing suspects stop after their time. True when
    /// anything changed.
    pub fn advance(&mut self, dt: f64) -> bool {
        if !dt.is_finite() || dt <= 0.0 {
            return false;
        }
        // The game side first: the units' spawn requests and the road are
        // watched on the same heartbeat as the model.
        if let Some(host) = self.host.as_deref_mut() {
            host.tick(dt);
        }
        self.acc += dt.min(MAX_STEP);
        let mut changed = false;
        while self.acc + 1.0e-9 >= 1.0 {
            self.acc -= 1.0;
            if self.acc < 0.0 {
                self.acc = 0.0;
            }
            self.clock += 1.0;
            changed |= self.step();
        }
        changed
    }

    /// One second of the host's view: the wanted level it reports and where
    /// the units it spawned really are. Returns true when the model changed.
    fn host_step(&mut self) -> bool {
        let assault = self.setting("assault");
        let Some(host) = self.host.as_deref_mut() else {
            return false;
        };
        let mut changed = false;
        if let Some((_, stars)) = host.player() {
            let stars = stars.min(MAX_WANTED);
            if stars != self.wanted {
                self.wanted = stars;
                changed = true;
            }
        }
        for scene in &mut self.scenes {
            let sid = if scene.waypoint { 1 } else { 0 };
            let target = host.target(sid);
            let mut gone: Vec<u32> = Vec::new();
            let mut arrived: Vec<u32> = Vec::new();
            for unit in &mut scene.units {
                let Some(entity) = unit.entity else {
                    continue;
                };
                if let Some(state) = host.unit_state(entity) {
                    if state == 2 {
                        gone.push(unit.id);
                        continue;
                    }
                    if state == 1 && unit.status == Status::Enroute {
                        arrived.push(unit.id);
                        continue;
                    }
                }
                if unit.status == Status::Enroute {
                    if let (Some(pos), Some(t)) = (host.unit_position(entity), target) {
                        let d = distance(pos, t);
                        // The distance on the screen is the real one while the
                        // host knows where the unit is (model units keep 240).
                        if (unit.dist - f64::from(d)).abs() >= 0.5 {
                            unit.dist = f64::from(d);
                            changed = true;
                        }
                        if d <= ARRIVE_M {
                            arrived.push(unit.id);
                        }
                    }
                }
            }
            if !gone.is_empty() {
                scene.units.retain(|u| !gone.contains(&u.id));
                changed = true;
            }
            let mut arrived_here = false;
            for unit in &mut scene.units {
                if arrived.contains(&unit.id) && unit.status == Status::Enroute {
                    unit.eta = 0.0;
                    unit.dist = 0.0;
                    unit.status = Status::OnScene;
                    arrived_here = true;
                }
            }
            if arrived_here {
                changed = true;
                if scene.waypoint && assault {
                    scene.assault = true;
                    if scene.shooters > 0 {
                        scene.shooters -= 1;
                    }
                }
            }
        }
        changed
    }

    /// One whole second of the simulation.
    fn step(&mut self) -> bool {
        let assault = self.setting("assault");
        let kneel = self.setting("kneel");
        let hose = self.setting("hose");
        let cannon = self.setting("cannon");
        let tow_fixed = self.setting("tow_fixed");
        let k9 = self.setting("k9");
        let john_wick = self.setting("john_wick");
        let mut changed = self.host_step();
        let mut resolved_self = false;
        let mut despawn: Vec<u64> = Vec::new();
        let mut extra: Vec<(usize, &'static str)> = Vec::new();
        // An officer went down: the scene with the officers gets an injury.
        let down = self.host.as_mut().map(|h| h.officer_down()).unwrap_or(false);
        if down {
            for scene in &mut self.scenes {
                if scene
                    .units
                    .iter()
                    .any(|u| matches!(u.role, "patrol" | "swat" | "k9"))
                {
                    scene.injured += 1;
                    changed = true;
                    break;
                }
            }
        }
        let pressures: Vec<u32> = (0..self.scenes.len())
            .map(|i| self.host.as_mut().map(|h| h.pressure(i as u32)).unwrap_or(0))
            .collect();
        for (i, scene) in self.scenes.iter_mut().enumerate() {
            // The director: heat builds while there is a fight at the scene,
            // and the pressure raises the call in steps.
            let p = pressures.get(i).copied().unwrap_or(0);
            if p > 0 {
                scene.heat += p as f64 / 20.0;
            } else {
                scene.heat = (scene.heat - 0.5).max(0.0);
            }
            let level = director::level_of(p);
            if level > scene.director {
                scene.director = level;
                changed = true;
                if level >= 4 && !john_wick {
                    extra.push((i, "air"));
                }
                if scene.units.len() < MAX_GROUND {
                    if level >= 1 {
                        extra.push((i, "patrol"));
                    }
                    if level >= 2 {
                        extra.push((i, "patrol"));
                    }
                    if level >= 3 {
                        extra.push((i, "swat"));
                        if k9 {
                            extra.push((i, "k9"));
                        }
                    }
                }
            }
            // Arrivals (model timers: only for units the host did not spawn).
            for unit in &mut scene.units {
                if unit.status != Status::Enroute || unit.entity.is_some() {
                    continue;
                }
                unit.eta -= 1.0;
                changed = true;
                if unit.eta <= 0.0 {
                    unit.eta = 0.0;
                    unit.status = Status::OnScene;
                    changed = true;
                    // Waypoint assault: the arriving unit advances with
                    // weapons drawn and takes down one gunman.
                    if scene.waypoint && assault {
                        scene.assault = true;
                        if scene.shooters > 0 {
                            scene.shooters -= 1;
                            changed = true;
                        }
                    }
                }
            }
            if scene.evading > 0.0 {
                scene.evading -= 1.0;
                changed = true;
            }
            // Medics: kneeling beside the injured (kneel on) or standing
            // (kneel off, nobody is treated).
            if scene.injured > 0 {
                let mut working = false;
                for unit in &mut scene.units {
                    if unit.role != "ems" {
                        continue;
                    }
                    if unit.status == Status::OnScene && kneel {
                        unit.status = Status::Treating;
                        changed = true;
                    }
                    if unit.status == Status::Treating {
                        working = true;
                    }
                }
                if working {
                    scene.treat_t += 1.0;
                    changed = true;
                    if scene.treat_t >= TREAT_SECONDS {
                        scene.treat_t = 0.0;
                        scene.injured -= 1;
                        changed = true;
                        if scene.injured == 0 {
                            for unit in &mut scene.units {
                                if unit.status == Status::Treating {
                                    unit.status = Status::OnScene;
                                }
                            }
                        }
                    }
                } else {
                    scene.treat_t = 0.0;
                }
            } else {
                scene.treat_t = 0.0;
                for unit in &mut scene.units {
                    if unit.status == Status::Treating {
                        unit.status = Status::OnScene;
                        changed = true;
                    }
                }
            }
            // Firefighters: on foot with hoses and/or the truck's water
            // cannon. Each step needs FIRE_SECONDS; hoses and the cannon
            // each knock down one step per round.
            if scene.fire > 0 {
                let mut crew = 0u32;
                for unit in &mut scene.units {
                    if unit.role != "fire" {
                        continue;
                    }
                    if unit.status == Status::OnScene && (hose || cannon) {
                        unit.status = Status::Fighting;
                        changed = true;
                    }
                    if unit.status == Status::Fighting {
                        crew += 1;
                    }
                }
                if crew > 0 {
                    let rate = u32::from(hose) + u32::from(cannon);
                    if rate > 0 {
                        scene.fire_t += 1.0;
                        changed = true;
                        if scene.fire_t >= FIRE_SECONDS {
                            scene.fire_t = 0.0;
                            scene.fire = scene.fire.saturating_sub(rate as u8);
                            changed = true;
                            if scene.fire == 0 {
                                for unit in &mut scene.units {
                                    if unit.status == Status::Fighting {
                                        unit.status = Status::OnScene;
                                    }
                                }
                            }
                        }
                    }
                } else {
                    scene.fire_t = 0.0;
                }
            } else {
                scene.fire_t = 0.0;
                for unit in &mut scene.units {
                    if unit.status == Status::Fighting {
                        unit.status = Status::OnScene;
                        changed = true;
                    }
                }
            }
            // Tow truck: hooks a blocking vehicle in HOOK_SECONDS once the
            // scene is safe; on a hot scene the hook fails and the truck
            // retries — unless force tow is on, which drags it away anyway.
            if scene.blocked > 0 {
                let mut tow = 0u32;
                for unit in &mut scene.units {
                    if unit.role != "tow" {
                        continue;
                    }
                    if unit.status == Status::OnScene {
                        unit.status = Status::Towing;
                        changed = true;
                    }
                    if unit.status == Status::Towing {
                        tow += 1;
                    }
                }
                if tow > 0 {
                    let hot = scene.shooters > 0 || scene.evading > 0.0;
                    if hot {
                        if tow_fixed {
                            scene.blocked -= 1;
                            changed = true;
                        } else {
                            scene.hook_t = 0.0;
                        }
                    } else {
                        scene.hook_t += 1.0;
                        changed = true;
                        if scene.hook_t >= HOOK_SECONDS {
                            scene.hook_t = 0.0;
                            scene.blocked -= 1;
                            changed = true;
                        }
                    }
                } else {
                    scene.hook_t = 0.0;
                }
            } else {
                scene.hook_t = 0.0;
                for unit in &mut scene.units {
                    if unit.status == Status::Towing {
                        unit.status = Status::OnScene;
                        changed = true;
                    }
                }
            }
            // Quiet scene with units on site: the response ends after
            // RESOLVE_SECONDS and the units go idle.
            let quiet_now = scene.shooters == 0
                && scene.evading <= 0.0
                && scene.fire == 0
                && scene.injured == 0
                && scene.blocked == 0
                && scene.units.iter().any(|u| u.status == Status::OnScene);
            if quiet_now {
                scene.quiet += 1.0;
                changed = true;
                if scene.quiet >= RESOLVE_SECONDS {
                    scene.quiet = 0.0;
                    for unit in &scene.units {
                        if let Some(entity) = unit.entity {
                            despawn.push(entity);
                        }
                    }
                    scene.units.clear();
                    scene.assault = false;
                    scene.water = false;
                    if !scene.waypoint {
                        resolved_self = true;
                    }
                    changed = true;
                }
            } else if scene.quiet > 0.0 {
                scene.quiet = 0.0;
                changed = true;
            }
        }
        // The director's extra units, once the scene loop is done with `self`.
        for (i, role) in extra {
            let (id, _) = self.send(i, role);
            if id != 0 {
                changed = true;
            }
        }
        if !despawn.is_empty() {
            if let Some(host) = self.host.as_deref_mut() {
                for entity in despawn {
                    host.despawn(entity);
                }
            }
        }
        if resolved_self && self.wanted > 0 {
            self.wanted = 0;
            changed = true;
            self.sync_wanted();
        }
        changed |= self.refresh_tiers();
        for index in 0..self.scenes.len() {
            changed |= self.escalate(index);
        }
        changed |= self.respond_wanted();
        // A sent call is about the unit it sent: when that unit is gone (the
        // scene resolved, or the game lost it), the call ends with it.
        if self.call.state == CallState::Sent
            && !self.call.unit.map_or(false, |id| {
                self.scenes
                    .iter()
                    .any(|scene| scene.units.iter().any(|u| u.id == id))
            })
        {
            self.call = Call {
                state: CallState::Idle,
                service: None,
                unit: None,
            };
            changed = true;
        }
        changed
    }

    /// The whole state as JSON: `{ clock, wanted, call, scenes, settings }`.
    pub fn to_json(&self) -> Json {
        let call = {
            let mut map = BTreeMap::new();
            map.insert("state".to_string(), Json::Str(self.call.state.name().to_string()));
            map.insert(
                "service".to_string(),
                self.call.service.map(|s| Json::Str(s.to_string())).unwrap_or(Json::Null),
            );
            map.insert(
                "unit".to_string(),
                self.call
                    .unit
                    .map(|id| Json::Str(format!("u{id}")))
                    .unwrap_or(Json::Null),
            );
            Json::Object(map)
        };
        let scenes = self
            .scenes
            .iter()
            .map(|scene| {
                let units = scene
                    .units
                    .iter()
                    .map(|u| {
                        let mut map = BTreeMap::new();
                        map.insert("id".to_string(), Json::Str(format!("u{}", u.id)));
                        map.insert("role".to_string(), Json::Str(u.role.to_string()));
                        map.insert("name".to_string(), Json::Str(u.name.clone()));
                        map.insert("status".to_string(), Json::Str(u.status.name().to_string()));
                        map.insert("eta".to_string(), Json::Number(u.eta));
                        map.insert("total".to_string(), Json::Number(u.total));
                        map.insert("dist".to_string(), Json::Number(u.dist));
                        Json::Object(map)
                    })
                    .collect();
                let mut map = BTreeMap::new();
                map.insert("id".to_string(), Json::Str(scene.id.to_string()));
                map.insert("waypoint".to_string(), Json::Bool(scene.waypoint));
                map.insert("tier".to_string(), Json::Number(scene.tier as f64));
                map.insert("shooters".to_string(), Json::Number(scene.shooters as f64));
                map.insert("evading".to_string(), Json::Number(scene.evading));
                map.insert("quiet".to_string(), Json::Number(scene.quiet));
                map.insert("water".to_string(), Json::Bool(scene.water));
                map.insert("fire".to_string(), Json::Number(scene.fire as f64));
                map.insert("injured".to_string(), Json::Number(scene.injured as f64));
                map.insert("blocked".to_string(), Json::Number(scene.blocked as f64));
                map.insert("assault".to_string(), Json::Bool(scene.assault));
                map.insert("units".to_string(), Json::Array(units));
                Json::Object(map)
            })
            .collect();
        let settings = self
            .settings
            .iter()
            .map(|(k, v)| (k.clone(), Json::Bool(*v)))
            .collect();
        let mut map = BTreeMap::new();
        map.insert("clock".to_string(), Json::Number(self.clock));
        map.insert("wanted".to_string(), Json::Number(self.wanted as f64));
        map.insert("call".to_string(), call);
        map.insert("scenes".to_string(), Json::Array(scenes));
        map.insert("settings".to_string(), Json::Object(settings));
        Json::Object(map)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The demo scene the model tests were written against.
    fn demo() -> Dispatch {
        Dispatch::demo()
    }

    fn unit_named<'a>(d: &'a Dispatch, scene: &str, name: &str) -> Option<&'a Unit> {
        d.scene(scene)?.units.iter().find(|u| u.name == name)
    }

    fn unit_role<'a>(d: &'a Dispatch, scene: &str, role: &str) -> Option<&'a Unit> {
        d.scene(scene)?.units.iter().find(|u| u.role == role)
    }

    fn run(d: &mut Dispatch, seconds: u32) {
        for _ in 0..seconds {
            d.advance(1.0);
        }
    }

    #[test]
    fn the_initial_state_has_two_scenes_and_an_idle_call() {
        let d = demo();
        assert_eq!(d.scenes().len(), 2);
        assert_eq!(d.call().state, CallState::Idle);
        assert_eq!(d.scene("self").unwrap().units.len(), 4);
        assert_eq!(d.scene("wp").unwrap().units.len(), 1);
        assert!(d.scene("wp").unwrap().waypoint);
        assert_eq!(d.settings().len(), SETTINGS.len());
        assert_eq!(d.settings().get("wanted"), Some(&true));
        assert_eq!(d.settings().get("assault"), Some(&true));
        assert_eq!(d.wanted(), 0);
    }

    #[test]
    fn a_new_core_starts_with_nothing_on_scene() {
        // Nothing is sent, nobody is burning or hurt, nobody is wanted: the
        // app must not show units that do not exist in the game.
        let d = Dispatch::new();
        assert_eq!(d.scenes().len(), 2);
        assert_eq!(d.call().state, CallState::Idle);
        for scene in d.scenes() {
            assert!(scene.units.is_empty(), "{} has units", scene.id);
            assert_eq!(scene.shooters, 0);
            assert_eq!(scene.fire, 0);
            assert_eq!(scene.injured, 0);
            assert_eq!(scene.blocked, 0);
            assert_eq!(scene.tier, 0);
        }
        assert_eq!(d.wanted(), 0);
    }

    #[test]
    fn a_call_goes_dial_menu_sent_hangup() {
        let mut d = demo();
        assert!(!d.choose("police"), "nothing is chosen before dialling");
        assert!(d.dial());
        assert!(!d.dial(), "already dialled");
        assert_eq!(d.call().state, CallState::Menu);
        assert!(!d.choose("tow"), "not a service");
        assert_eq!(d.call().state, CallState::Menu);
        assert!(d.choose("fire"));
        assert_eq!(d.call().state, CallState::Sent);
        assert_eq!(d.call().service, Some("fire"));
        let id = d.call().unit.unwrap();
        let sent = d.scene("self").unwrap().units.iter().find(|u| u.id == id).expect("the unit is on the caller's scene");
        assert_eq!(sent.name, "Fire 3");
        assert_eq!(sent.role, "fire");
        assert_eq!(sent.status, Status::Enroute);
        assert_eq!(sent.eta, 18.0);
        assert_eq!(sent.total, 24.0);
        assert!(d.hangup());
        assert_eq!(d.call().state, CallState::Idle);
        assert_eq!(d.call().service, None);
        assert_eq!(d.call().unit, None);
        assert!(!d.hangup(), "already idle");
    }

    #[test]
    fn a_sent_call_ends_when_the_response_resolves() {
        let mut d = demo();
        assert!(d.dial());
        assert!(d.choose("police"));
        assert_eq!(d.call().state, CallState::Sent);
        assert!(d.report(Incident::Cleared, "self"));
        run(&mut d, 60);
        assert!(d.scene("self").unwrap().units.is_empty());
        assert_eq!(d.call().state, CallState::Idle);
        assert_eq!(d.call().service, None);
        assert_eq!(d.call().unit, None);
    }

    #[test]
    fn a_call_ends_when_the_game_lost_its_unit() {
        let (mut d, fake) = hosted();
        assert!(d.report(Incident::Cleared, "self"));
        assert!(d.dial());
        assert!(d.choose("police"));
        assert_eq!(d.call().state, CallState::Sent);
        let entity = *fake.borrow().positions.keys().next().unwrap();
        fake.borrow_mut().states.insert(entity, 2);
        d.advance(1.0);
        assert!(d.scene("self").unwrap().units.iter().all(|u| u.entity != Some(entity)));
        assert_eq!(d.call().state, CallState::Idle);
    }

    #[test]
    fn dispatch_sends_a_patrol_and_starts_the_flee() {
        let mut d = demo();
        let name = d.dispatch("self").unwrap();
        assert_eq!(name, "Patrol 13");
        let u = unit_named(&d, "self", "Patrol 13").unwrap();
        assert_eq!(u.status, Status::Enroute);
        assert_eq!(u.eta, 16.0);
        assert_eq!(u.total, 22.0);
        // The armed scene's suspects start fleeing for 20 s.
        assert_eq!(d.scene("self").unwrap().evading, FLEE_SECONDS);
        // The waypoint scene has no shooters: no flee, but its own unit.
        let name = d.dispatch("wp").unwrap();
        assert_eq!(name, "Patrol 14");
        assert!(unit_named(&d, "wp", "Patrol 14").is_some());
        assert_eq!(d.scene("wp").unwrap().evading, 0.0);
        assert!(d.dispatch("nowhere").is_none());
    }

    #[test]
    fn advance_counts_eta_down_and_puts_units_on_scene() {
        let mut d = demo();
        assert!(!d.advance(0.0));
        assert!(!d.advance(-1.0));
        assert!(!d.advance(f64::NAN));
        // 14 s: Patrol 12 (self) and 22 s: Patrol 7 (wp).
        assert!(d.advance(10.0));
        assert!(d.advance(3.0));
        assert_eq!(unit_named(&d, "self", "Patrol 12").unwrap().status, Status::Enroute);
        assert_eq!(unit_named(&d, "self", "Patrol 12").unwrap().eta, 1.0);
        assert!(d.advance(1.0));
        let p = unit_named(&d, "self", "Patrol 12").unwrap();
        assert_eq!(p.status, Status::OnScene);
        assert_eq!(p.eta, 0.0);
        // The fleeing suspects stop after 20 s in total.
        let mut d = demo();
        d.dispatch("self");
        assert!(d.advance(10.0));
        assert!(d.advance(9.0));
        assert_eq!(d.scene("self").unwrap().evading, 1.0);
        assert!(d.advance(1.0));
        assert_eq!(d.scene("self").unwrap().evading, 0.0);
        // A long gap is capped: ten seconds a call at most.
        let mut d = demo();
        d.advance(3600.0);
        assert_eq!(d.clock(), MAX_STEP);
    }

    #[test]
    fn fractional_time_accumulates_until_a_whole_second() {
        let mut d = demo();
        assert!(!d.advance(0.4));
        assert!(!d.advance(0.4));
        assert_eq!(d.clock(), 0.0);
        assert!(d.advance(0.2));
        assert_eq!(d.clock(), 1.0);
        assert_eq!(unit_named(&d, "self", "Patrol 12").unwrap().eta, 13.0);
    }

    #[test]
    fn switches_toggle_reset_and_ignore_unknown_keys() {
        let mut d = demo();
        assert!(d.set("k9", false));
        assert!(!d.set("k9", false), "no change");
        assert!(!d.set("nope", true), "unknown key");
        assert!(!d.settings().contains_key("nope"));
        assert_eq!(d.settings().get("k9"), Some(&false));
        assert!(d.reset());
        assert_eq!(d.settings().get("k9"), Some(&true));
        assert!(!d.reset(), "already at the defaults");
    }

    #[test]
    fn a_911_call_spawns_its_unit_through_the_host() {
        let (mut d, fake) = hosted();
        let before = fake.borrow().spawns.len();
        assert!(d.dial());
        assert!(d.choose("police"));
        let id = d.call().unit.unwrap();
        let u = d
            .scene("self")
            .unwrap()
            .units
            .iter()
            .find(|u| u.id == id)
            .expect("the sent unit is on the caller's scene");
        assert_eq!(u.role, "patrol");
        assert_eq!(u.name, "Patrol 13");
        assert!(u.entity.is_some(), "the game host spawned the vehicle for the call");
        assert_eq!(fake.borrow().spawns.len(), before + 1);
        let (kind, scene, _) = fake.borrow().spawns[before];
        assert_eq!((kind, scene), (0, 0), "a patrol, on the caller's scene");

        // A service whose unit the game refuses leaves no timer unit behind.
        let mut d = demo();
        let fake = std::rc::Rc::new(std::cell::RefCell::new(Fake::default()));
        fake.borrow_mut().fail_spawn = true;
        d.set_host(Some(Box::new(FakeHost(fake.clone()))));
        let ems_before = d.scene("self").unwrap().units.iter().filter(|u| u.role == "ems").count();
        assert!(d.dial());
        assert!(d.choose("ems"));
        let ems_after = d.scene("self").unwrap().units.iter().filter(|u| u.role == "ems").count();
        assert_eq!(ems_after, ems_before, "no ems unit is added when the spawn is refused");
    }

    #[test]
    fn the_json_snapshot_carries_the_whole_state() {
        let mut d = demo();
        d.dial();
        d.choose("police");
        let v = d.to_json();
        assert_eq!(v.get("call").and_then(|c| c.get("state")).and_then(Json::as_str), Some("sent"));
        assert_eq!(v.get("call").and_then(|c| c.get("service")).and_then(Json::as_str), Some("police"));
        assert_eq!(v.get("wanted").and_then(Json::as_f64), Some(0.0));
        let unit = v.get("call").and_then(|c| c.get("unit")).and_then(Json::as_str).unwrap().to_string();
        let scenes = v.get("scenes").and_then(|s| match s {
            Json::Array(items) => Some(items),
            _ => None,
        }).unwrap();
        assert_eq!(scenes.len(), 2);
        let units = scenes[0].get("units").and_then(|u| match u {
            Json::Array(items) => Some(items),
            _ => None,
        }).unwrap();
        let sent = units.iter().find(|u| u.get("id").and_then(Json::as_str) == Some(unit.as_str())).expect("unit id in scenes");
        assert_eq!(sent.get("name").and_then(Json::as_str), Some("Patrol 13"));
        assert_eq!(sent.get("eta").and_then(Json::as_f64), Some(16.0));
        assert_eq!(v.get("settings").and_then(|s| s.get("wanted")).and_then(|b| match b {
            Json::Bool(b) => Some(*b),
            _ => None,
        }), Some(true));
        // Round-trips through the text form.
        let text = shrike_common::json::stringify(&v);
        assert!(shrike_common::json::parse(&text).is_ok(), "{text}");
    }

    #[test]
    fn incidents_dispatch_by_the_switches_and_escalate_by_tier() {
        let mut d = demo();
        // wp starts quiet with one patrol en route: tier 1.
        assert_eq!(d.scene("wp").unwrap().tier, 1);
        assert!(d.report(Incident::Bystander, "wp"));
        assert!(d.scene("wp").unwrap().units.iter().any(|u| u.name == "Patrol 13"));
        assert!(d.report(Incident::Fire, "wp"));
        assert!(d.scene("wp").unwrap().units.iter().any(|u| u.role == "fire"));
        assert!(d.report(Incident::Injury, "wp"));
        assert!(d.scene("wp").unwrap().units.iter().any(|u| u.role == "ems"));
        // Switches off: nothing new is sent (the scene still changes).
        d.set("auto_fire", false);
        d.set("auto_ems", false);
        d.set("bystander", false);
        let before = d.scene("wp").unwrap().units.len();
        assert!(!d.report(Incident::Bystander, "wp"));
        d.report(Incident::Fire, "wp");
        d.report(Incident::Injury, "wp");
        assert_eq!(d.scene("wp").unwrap().units.len(), before);
        // A gunman: tier 3, a SWAT unit and a K9 (k9 is on).
        assert!(d.report(Incident::Shots, "wp"));
        assert_eq!(d.scene("wp").unwrap().tier, 3);
        assert!(d.scene("wp").unwrap().units.iter().any(|u| u.role == "swat"));
        assert!(d.scene("wp").unwrap().units.iter().any(|u| u.name.starts_with("K9")));
        // A second gunman: tier 4, an air unit as well.
        assert!(d.report(Incident::Shots, "wp"));
        assert_eq!(d.scene("wp").unwrap().tier, 4);
        assert!(d.scene("wp").unwrap().units.iter().any(|u| u.role == "air"));
        // John Wick mode: foot units and SWAT waves only, no air, no K9.
        let mut jw = demo();
        jw.set("john_wick", true);
        jw.set("k9", false);
        jw.report(Incident::Shots, "wp");
        jw.report(Incident::Shots, "wp");
        let wp = jw.scene("wp").unwrap();
        assert_eq!(wp.tier, 4);
        assert!(wp.units.iter().any(|u| u.role == "swat"));
        assert!(!wp.units.iter().any(|u| u.role == "air"));
        assert!(!wp.units.iter().any(|u| u.name.starts_with("K9")));
        // An unknown target changes nothing.
        assert!(!d.report(Incident::Shots, "nowhere"));
    }

    #[test]
    fn a_quiet_scene_resolves_after_ten_seconds() {
        let mut d = demo();
        // wp: one patrol en route (22 s), no gunmen, nobody fleeing.
        for _ in 0..22 {
            d.advance(1.0);
        }
        assert_eq!(d.scene("wp").unwrap().units[0].status, Status::OnScene);
        assert_eq!(d.scene("wp").unwrap().tier, 1);
        // The arrival second already counts as the first quiet second.
        for _ in 0..8 {
            d.advance(1.0);
        }
        assert_eq!(d.scene("wp").unwrap().units.len(), 1);
        d.advance(1.0); // quiet for 10 s: the scene is back to standby
        assert!(d.scene("wp").unwrap().units.is_empty());
        assert_eq!(d.scene("wp").unwrap().tier, 0);
        // self still has its gunman: it never resolves.
        assert!(d.scene("self").unwrap().units.len() >= 4);
    }

    #[test]
    fn the_wanted_level_raises_the_response_and_the_tank_comes_last() {
        let mut d = demo();
        assert!(d.set("tank", true));
        // Assault: the player attacked an officer -> one wanted star.
        assert!(d.report(Incident::Assault, "self"));
        assert_eq!(d.wanted(), 1);
        assert!(d.report(Incident::Assault, "self"));
        assert_eq!(d.wanted(), 2);
        // Wanted 3: the caller's scene is at tier 3 at least, with SWAT/K9.
        assert!(d.report(Incident::Assault, "self"));
        assert_eq!(d.wanted(), 3);
        assert_eq!(d.scene("self").unwrap().tier, 3);
        // Wanted 4: the air unit (the scene already has one).
        assert!(d.report(Incident::Assault, "self"));
        assert_eq!(d.wanted(), 4);
        assert!(d.scene("self").unwrap().units.iter().any(|u| u.role == "air"));
        // Wanted 5: the tank, because the tank switch is on.
        assert!(d.report(Incident::Assault, "self"));
        assert_eq!(d.wanted(), 5);
        assert!(d.scene("self").unwrap().units.iter().any(|u| u.role == "tank"));
        // No more than five stars, and then nothing changes any more.
        assert!(!d.report(Incident::Assault, "self"));
        assert_eq!(d.wanted(), 5);
        // The wanted switch off: attacking an officer raises nothing.
        let mut d = demo();
        d.set("wanted", false);
        assert!(!d.report(Incident::Assault, "self"));
        assert_eq!(d.wanted(), 0);
    }

    #[test]
    fn john_wick_mode_sends_no_air_and_no_tank() {
        let mut jw = demo();
        jw.set("john_wick", true);
        jw.set("tank", true);
        jw.set("k9", false);
        for _ in 0..5 {
            jw.report(Incident::Assault, "self");
        }
        assert_eq!(jw.wanted(), 5);
        let self_scene = jw.scene("self").unwrap();
        assert_eq!(self_scene.tier, 4);
        assert!(self_scene.units.iter().any(|u| u.role == "swat"));
        // Only the air unit the scene started with: no new one is sent.
        assert_eq!(self_scene.units.iter().filter(|u| u.role == "air").count(), 1);
        assert!(!self_scene.units.iter().any(|u| u.role == "tank"));
        assert!(!self_scene.units.iter().any(|u| u.role == "k9"));
    }

    #[test]
    fn the_wanted_level_clears_when_the_scene_resolves() {
        let mut d = demo();
        assert!(d.report(Incident::Assault, "self"));
        assert_eq!(d.wanted(), 1);
        assert!(d.report(Incident::Cleared, "self"));
        run(&mut d, 40);
        assert_eq!(d.wanted(), 0);
        assert_eq!(d.scene("self").unwrap().tier, 0);
        assert!(d.scene("self").unwrap().units.is_empty());
    }

    #[test]
    fn firefighters_put_the_fire_out_with_hoses_or_the_cannon() {
        // Hoses on, cannon off: one step per FIRE_SECONDS.
        let mut d = demo();
        d.set("cannon", false);
        for _ in 0..3 {
            d.report(Incident::Fire, "wp");
        }
        assert_eq!(d.scene("wp").unwrap().fire, 3);
        assert!(unit_role(&d, "wp", "fire").is_some(), "auto_fire sends the fire unit");
        run(&mut d, 17);
        assert_eq!(d.scene("wp").unwrap().fire, 3);
        d.advance(1.0); // 18 s: on scene, first second of fighting
        assert_eq!(unit_role(&d, "wp", "fire").unwrap().status, Status::Fighting);
        run(&mut d, 4);
        assert_eq!(d.scene("wp").unwrap().fire, 3);
        d.advance(1.0); // FIRE_SECONDS of fighting: one step down
        assert_eq!(d.scene("wp").unwrap().fire, 2);
        // Hoses and the water cannon together: two steps per round.
        let mut c = demo();
        c.set("cannon", true);
        for _ in 0..3 {
            c.report(Incident::Fire, "wp");
        }
        run(&mut c, 23);
        assert_eq!(c.scene("wp").unwrap().fire, 1);
        // Neither: the crew stands on scene and the fire stays.
        let mut n = demo();
        n.set("hose", false);
        n.set("cannon", false);
        n.report(Incident::Fire, "wp");
        run(&mut n, 30);
        assert_eq!(n.scene("wp").unwrap().fire, 1);
        assert_eq!(unit_role(&n, "wp", "fire").unwrap().status, Status::OnScene);
    }

    #[test]
    fn medics_kneel_and_treat_the_injured() {
        let mut d = demo();
        d.report(Incident::Injury, "wp");
        assert_eq!(d.scene("wp").unwrap().injured, 1);
        run(&mut d, 15); // EMS arrives 15 s later
        assert_eq!(unit_role(&d, "wp", "ems").unwrap().status, Status::Treating);
        run(&mut d, 6);
        assert_eq!(d.scene("wp").unwrap().injured, 1);
        d.advance(1.0); // TREAT_SECONDS of kneeling: the injured is treated
        assert_eq!(d.scene("wp").unwrap().injured, 0);
        assert_eq!(unit_role(&d, "wp", "ems").unwrap().status, Status::OnScene);
        // Kneel off: the medic stands and nobody is treated.
        let mut n = demo();
        n.set("kneel", false);
        n.report(Incident::Injury, "wp");
        run(&mut n, 30);
        assert_eq!(n.scene("wp").unwrap().injured, 1);
        assert_eq!(unit_role(&n, "wp", "ems").unwrap().status, Status::OnScene);
    }

    #[test]
    fn a_blocking_vehicle_is_towed_off_once_the_scene_is_safe() {
        let mut d = demo();
        assert!(d.report(Incident::Blocked, "wp"));
        assert_eq!(d.scene("wp").unwrap().blocked, 1);
        assert!(unit_role(&d, "wp", "tow").is_some(), "the tow switch sends the truck");
        run(&mut d, 20); // the truck arrives after 20 s
        assert_eq!(unit_role(&d, "wp", "tow").unwrap().status, Status::Towing);
        run(&mut d, 3);
        assert_eq!(d.scene("wp").unwrap().blocked, 1);
        d.advance(1.0); // HOOK_SECONDS: the vehicle is hooked away
        assert_eq!(d.scene("wp").unwrap().blocked, 0);
        // A hot scene: the hook fails and the truck retries.
        let mut h = demo();
        h.set("tow_fixed", false);
        h.set("assault", false);
        h.report(Incident::Shots, "wp");
        h.report(Incident::Blocked, "wp");
        run(&mut h, 40);
        assert_eq!(h.scene("wp").unwrap().blocked, 1);
        // Force tow: the vehicle is dragged away anyway.
        let mut f = demo();
        f.set("tow_fixed", true);
        f.set("assault", false);
        f.report(Incident::Shots, "wp");
        f.report(Incident::Blocked, "wp");
        run(&mut f, 20);
        assert_eq!(f.scene("wp").unwrap().blocked, 0);
        // The tow switch off: no truck, the vehicle stays.
        let mut o = demo();
        o.set("tow", false);
        o.report(Incident::Blocked, "wp");
        run(&mut o, 30);
        assert_eq!(o.scene("wp").unwrap().blocked, 1);
        assert!(unit_role(&o, "wp", "tow").is_none());
    }

    #[test]
    fn water_scenes_get_a_coast_guard_boat() {
        // coast_guard off: a water scene gets a patrol.
        let mut d = demo();
        d.set("coast_guard", false);
        assert!(d.report(Incident::Water, "wp"));
        assert!(d.scene("wp").unwrap().water);
        assert!(d.dispatch("wp").is_some());
        assert!(d.scene("wp").unwrap().units.iter().any(|u| u.name == "Patrol 13"));
        assert!(!d.scene("wp").unwrap().units.iter().any(|u| u.role == "boat"));
        // On: the boat answers instead.
        let mut d = demo();
        d.set("coast_guard", true);
        assert!(d.report(Incident::Water, "wp"));
        assert!(unit_role(&d, "wp", "boat").is_some());
        // A police call from a water scene sends the boat too.
        let mut d = demo();
        d.set("coast_guard", true);
        d.report(Incident::Water, "self");
        d.dial();
        assert!(d.choose("police"));
        let id = d.call().unit.unwrap();
        let u = d.scene("self").unwrap().units.iter().find(|u| u.id == id).unwrap();
        assert_eq!(u.role, "boat");
        // A land scene still gets the patrol.
        let mut d = demo();
        d.set("coast_guard", true);
        d.dial();
        d.choose("police");
        let id = d.call().unit.unwrap();
        let u = d.scene("self").unwrap().units.iter().find(|u| u.id == id).unwrap();
        assert_eq!(u.role, "patrol");
    }

    #[test]
    fn the_waypoint_assault_advances_with_weapons_drawn() {
        // assault off: units arrive and hold.
        let mut d = demo();
        d.set("assault", false);
        d.report(Incident::Shots, "wp");
        run(&mut d, 30);
        assert_eq!(d.scene("wp").unwrap().shooters, 1);
        assert!(!d.scene("wp").unwrap().assault);
        // On: the first unit to arrive takes down the gunman.
        let mut a = demo();
        a.set("assault", true);
        a.report(Incident::Shots, "wp");
        run(&mut a, 12); // the SWAT unit arrives after 12 s
        assert!(a.scene("wp").unwrap().assault);
        assert_eq!(a.scene("wp").unwrap().shooters, 0);
        // The caller's scene is not a waypoint: assault does not apply there.
        let mut s = demo();
        s.set("assault", true);
        run(&mut s, 30);
        assert_eq!(s.scene("self").unwrap().shooters, 1);
        assert!(!s.scene("self").unwrap().assault);
    }

    #[test]
    fn a_crash_is_reported_unless_the_player_is_exempt() {
        let mut d = demo();
        assert!(!d.report(Incident::Crash, "self"), "exempt is on by default");
        d.set("exempt", false);
        assert!(d.report(Incident::Crash, "self"));
        assert!(d.scene("self").unwrap().units.iter().any(|u| u.name == "Patrol 13"));
        // With bystander calls off, a crash is not reported either.
        let mut n = demo();
        n.set("exempt", false);
        n.set("bystander", false);
        assert!(!n.report(Incident::Crash, "self"));
    }

    #[test]
    fn clearing_the_suspects_lets_the_scene_resolve() {
        let mut d = demo();
        assert!(d.report(Incident::Cleared, "self"));
        assert_eq!(d.scene("self").unwrap().shooters, 0);
        run(&mut d, 40);
        assert!(d.scene("self").unwrap().units.is_empty());
        assert_eq!(d.scene("self").unwrap().tier, 0);
        // Nothing to clear: no change.
        assert!(!d.report(Incident::Cleared, "self"));
    }

    /// A fake host: records what the core asks and reports what it is told.
    #[derive(Default)]
    struct Fake {
        pressure: u32,
        spawns: Vec<(u32, u32, u32)>,
        despawns: Vec<u64>,
        wanted: Vec<u8>,
        positions: std::collections::HashMap<u64, [f32; 3]>,
        states: std::collections::HashMap<u64, u8>,
        player_pos: [f32; 3],
        player_stars: u8,
        next: u64,
        fail_spawn: bool,
        logs: Vec<String>,
    }

    struct FakeHost(std::rc::Rc<std::cell::RefCell<Fake>>);

    impl GameHost for FakeHost {
        fn target(&mut self, scene: u32) -> Option<[f32; 3]> {
            let f = self.0.borrow();
            Some(if scene == 1 { [1000.0, 0.0, 0.0] } else { f.player_pos })
        }

        fn player(&mut self) -> Option<([f32; 3], u8)> {
            let f = self.0.borrow();
            Some((f.player_pos, f.player_stars))
        }

        fn set_wanted(&mut self, stars: u8) -> bool {
            self.0.borrow_mut().wanted.push(stars);
            true
        }

        fn spawn(&mut self, kind: u32, scene: u32, flags: u32) -> Option<u64> {
            let mut f = self.0.borrow_mut();
            if f.fail_spawn {
                return None;
            }
            f.spawns.push((kind, scene, flags));
            f.next += 1;
            let id = 1000 + f.next;
            // Spawned far from every target: it has to drive in.
            f.positions.insert(id, [500.0, 0.0, 0.0]);
            Some(id)
        }

        fn despawn(&mut self, entity: u64) {
            self.0.borrow_mut().despawns.push(entity);
        }

        fn unit_position(&mut self, entity: u64) -> Option<[f32; 3]> {
            self.0.borrow().positions.get(&entity).copied()
        }

        fn unit_state(&mut self, entity: u64) -> Option<u8> {
            self.0.borrow().states.get(&entity).copied()
        }

        fn pressure(&mut self, scene: u32) -> u32 {
            // The fake reports the fight at the player's scene only.
            if scene == 0 {
                self.0.borrow().pressure
            } else {
                0
            }
        }

        fn log(&mut self, msg: &str) {
            self.0.borrow_mut().logs.push(msg.to_string());
        }
    }

    #[test]
    fn the_director_raises_the_call_with_the_pressure() {
        let (mut d, fake) = hosted();
        let before = fake.borrow().spawns.len();
        // A quiet scene: nothing extra is sent.
        run(&mut d, 3);
        assert_eq!(fake.borrow().spawns.len(), before);
        // A fight (pressure 12): one more patrol; 20: a second one.
        fake.borrow_mut().pressure = 12;
        run(&mut d, 2);
        let n1 = fake.borrow().spawns.len();
        assert!(n1 > before, "{:?}", fake.borrow().spawns);
        fake.borrow_mut().pressure = 20;
        run(&mut d, 2);
        let n2 = fake.borrow().spawns.len();
        assert!(n2 > n1, "{:?}", fake.borrow().spawns);
        // A siege (48): SWAT and the dog.
        fake.borrow_mut().pressure = 48;
        run(&mut d, 2);
        let kinds: Vec<u32> = fake.borrow().spawns.iter().map(|s| s.0).collect();
        assert!(kinds.contains(&1) && kinds.contains(&5), "{kinds:?}");
        // A war (80): the helicopter.
        fake.borrow_mut().pressure = 80;
        run(&mut d, 2);
        let kinds: Vec<u32> = fake.borrow().spawns.iter().map(|s| s.0).collect();
        assert!(kinds.contains(&2), "{kinds:?}");
    }

    fn hosted() -> (Dispatch, std::rc::Rc<std::cell::RefCell<Fake>>) {
        let fake = std::rc::Rc::new(std::cell::RefCell::new(Fake::default()));
        let mut d = demo();
        d.set_host(Some(Box::new(FakeHost(fake.clone()))));
        (d, fake)
    }

    #[test]
    fn a_host_spawns_units_and_its_positions_decide_arrival() {
        let (mut d, fake) = hosted();
        // The waypoint scene: a patrol on the way (Patrol 7, a model unit).
        let name = d.dispatch("wp").unwrap();
        assert_eq!(name, "Patrol 13");
        let (kind, scene, flags) = fake.borrow().spawns[0];
        assert_eq!((kind, scene), (0, 1), "patrol, waypoint scene");
        assert!(flags & FLAG_HOSE != 0, "hose is on by default");
        assert!(flags & FLAG_CANNON != 0, "cannon is on by default");
        let entity = *fake.borrow().positions.keys().next().unwrap();

        // The host has it 500 m out: still on the way, and its ETA timer is
        // not used (the host position is).
        d.advance(1.0);
        let u = unit_named(&d, "wp", "Patrol 13").unwrap();
        assert_eq!(u.status, Status::Enroute);
        assert_eq!(u.eta, 16.0);
        assert!((u.dist - 500.0).abs() < 1.0, "the distance on screen is the real one: {}", u.dist);

        // The host reports it at the waypoint: on scene.
        fake.borrow_mut().positions.insert(entity, [1000.0, 0.0, 0.0]);
        d.advance(1.0);
        assert_eq!(unit_named(&d, "wp", "Patrol 13").unwrap().status, Status::OnScene);

        // Ten quiet seconds: the scene resolves and the host unit is despawned.
        for _ in 0..10 {
            d.advance(1.0);
        }
        assert!(d.scene("wp").unwrap().units.is_empty());
        assert_eq!(fake.borrow().despawns, vec![entity]);
    }

    #[test]
    fn a_unit_the_host_lost_is_removed() {
        let (mut d, fake) = hosted();
        d.dispatch("wp").unwrap();
        let entity = *fake.borrow().positions.keys().next().unwrap();
        fake.borrow_mut().states.insert(entity, 2);
        d.advance(1.0);
        assert!(unit_named(&d, "wp", "Patrol 13").is_none());
        // The model unit (no host entity) stays.
        assert!(unit_named(&d, "wp", "Patrol 7").is_some());
    }

    #[test]
    fn a_failed_spawn_leaves_no_unit_behind() {
        let (mut d, fake) = hosted();
        fake.borrow_mut().fail_spawn = true;
        d.dispatch("wp").unwrap();
        assert!(fake.borrow().spawns.is_empty());
        for _ in 0..20 {
            d.advance(1.0);
        }
        // Nothing was spawned, so no timer pretends a unit arrived.
        assert!(unit_named(&d, "wp", "Patrol 13").is_none());
        assert!(
            fake.borrow().logs.iter().any(|l| l.contains("no patrol unit")),
            "{:?}",
            fake.borrow().logs
        );
    }

    #[test]
    fn spawn_flags_follow_the_switches() {
        let (mut d, fake) = hosted();
        d.set("assault", true);
        d.set("cannon", true);
        d.set("tow_fixed", true);
        d.set("coast_guard", true);
        d.dispatch("wp").unwrap();
        let flags = fake.borrow().spawns[0].2;
        assert!(flags & FLAG_ASSAULT != 0);
        assert!(flags & FLAG_KNEEL != 0);
        assert!(flags & FLAG_HOSE != 0);
        assert!(flags & FLAG_CANNON != 0);
        assert!(flags & FLAG_TOW_FIXED != 0);
        assert!(flags & FLAG_COAST_GUARD != 0);
    }

    #[test]
    fn the_wanted_level_is_written_to_the_host_and_read_back() {
        let (mut d, fake) = hosted();
        assert!(d.report(Incident::Assault, "self"));
        assert_eq!(d.wanted(), 1);
        assert_eq!(fake.borrow().wanted, vec![1]);
        // The host's word is the truth: it reports three stars.
        fake.borrow_mut().player_stars = 3;
        d.advance(1.0);
        assert_eq!(d.wanted(), 3);
        assert_eq!(d.scene("self").unwrap().tier, 3);
    }
}
