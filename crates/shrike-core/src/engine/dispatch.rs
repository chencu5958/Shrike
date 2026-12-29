//! Incidents and the response director: 911 calls, auto dispatch, arrival,
//! reinforcement waves and the wanted/evade loop.

use super::*;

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
pub(super) fn desired_units(wanted_level: u32) -> usize {
    match wanted_level {
        0..=2 => 1,
        3 => 2,
        _ => 3,
    }
}

pub(super) fn reinforcement_role(wanted_level: u32, live: usize) -> PoliceRole {
    if live == 0 {
        PoliceRole::Patrol
    } else if wanted_level >= 4 {
        PoliceRole::Noose
    } else {
        PoliceRole::Swat
    }
}

impl<H: Host> Engine<H> {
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

    pub(super) fn player_live_units(&self) -> usize {
        self.incidents.iter().map(|i| i.live_units()).sum()
    }

    pub(super) fn auto_dispatch(&mut self) {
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
}
