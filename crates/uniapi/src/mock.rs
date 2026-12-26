//! Deterministic mock host used by the MVP tests and demo binary.

use crate::{Capabilities, EntityId, Host, HostError, PlayerState, PoliceRole, Vec3};

const SPAWN_DISTANCE: f32 = 80.0;
const DRIVE_SPEED: f32 = 30.0;

#[derive(Clone, Debug)]
struct MockUnit {
    id: EntityId,
    role: PoliceRole,
    pos: Vec3,
    target: Vec3,
}

/// A small simulation of the game side: player position, wanted level and police cars
/// driving from a spawn point to the target at a fixed speed.
#[derive(Debug)]
pub struct MockHost {
    player_pos: Vec3,
    wanted_level: u32,
    los_to_officers: bool,
    units: Vec<MockUnit>,
    next_id: u64,
    spawn_count: u32,
    despawn_count: u32,
}

impl Default for MockHost {
    fn default() -> Self {
        Self::new()
    }
}

impl MockHost {
    pub fn new() -> Self {
        Self {
            player_pos: Vec3::new(0.0, 0.0, 0.0),
            wanted_level: 0,
            los_to_officers: true,
            units: Vec::new(),
            next_id: 1,
            spawn_count: 0,
            despawn_count: 0,
        }
    }

    pub fn move_player(&mut self, pos: Vec3) {
        self.player_pos = pos;
    }

    pub fn set_los(&mut self, los: bool) {
        self.los_to_officers = los;
    }

    pub fn force_wanted(&mut self, level: u32) {
        self.wanted_level = level;
    }

    pub fn spawn_count(&self) -> u32 {
        self.spawn_count
    }

    pub fn despawn_count(&self) -> u32 {
        self.despawn_count
    }

    pub fn live_unit_count(&self) -> usize {
        self.units.len()
    }

    pub fn unit_roles(&self) -> Vec<PoliceRole> {
        self.units.iter().map(|u| u.role).collect()
    }

    pub fn unit_distance_to_player(&self, id: EntityId) -> Option<f32> {
        self.units
            .iter()
            .find(|u| u.id == id)
            .map(|u| u.pos.distance(self.player_pos))
    }

    /// Advance the simulated game world: police cars drive toward their target.
    pub fn advance(&mut self, dt: f32) {
        for unit in &mut self.units {
            let remaining = unit.pos.distance(unit.target);
            if remaining <= f32::EPSILON {
                continue;
            }
            let step = (DRIVE_SPEED * dt).min(remaining);
            let t = step / remaining;
            unit.pos = Vec3::new(
                unit.pos.x + (unit.target.x - unit.pos.x) * t,
                unit.pos.y + (unit.target.y - unit.pos.y) * t,
                unit.pos.z + (unit.target.z - unit.pos.z) * t,
            );
        }
    }
}

impl Host for MockHost {
    fn capabilities(&self) -> Capabilities {
        Capabilities {
            native_invoke: true,
            hooks: false,
            spawn_intercept: false,
            ui: false,
            input: false,
            audio: false,
            storage: true,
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
        self.spawn_count += 1;
        let pos = Vec3::new(target.x + SPAWN_DISTANCE, target.y, target.z);
        self.units.push(MockUnit {
            id,
            role,
            pos,
            target,
        });
        Ok(id)
    }

    fn despawn(&mut self, id: EntityId) {
        if let Some(index) = self.units.iter().position(|u| u.id == id) {
            self.units.remove(index);
            self.despawn_count += 1;
        }
    }

    fn unit_position(&self, id: EntityId) -> Option<Vec3> {
        self.units.iter().find(|u| u.id == id).map(|u| u.pos)
    }

    fn officer_has_los(&self, id: EntityId, at: Vec3) -> bool {
        if !self.los_to_officers {
            return false;
        }
        self.units
            .iter()
            .find(|u| u.id == id)
            .map(|u| u.pos.distance(at) <= 140.0)
            .unwrap_or(false)
    }
}
