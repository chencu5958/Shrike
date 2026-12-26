//! Shrike Core MVP: incidents, units, a minimal response director and the wanted/evade loop.
//!
//! All game interaction goes through `uniapi::Host`; this crate has no loader-specific code.

use uniapi::{EntityId, Host, PlayerState, PoliceRole, Vec3};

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

/// Core runtime. The host calls `tick` from its script/frame callback.
pub struct Engine<H: Host> {
    host: H,
    now: f64,
    incidents: Vec<Incident>,
    next_incident_id: u64,
    events: Vec<String>,
}

impl<H: Host> Engine<H> {
    pub fn new(host: H) -> Self {
        Self {
            host,
            now: 0.0,
            incidents: Vec::new(),
            next_incident_id: 1,
            events: Vec::new(),
        }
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
    use uniapi::mock::MockHost;

    #[test]
    fn call_police_dispatches_and_arrives() {
        let host = MockHost::new();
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
        let mut host = MockHost::new();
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
        let mut host = MockHost::new();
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
