//! The bridge to the game's natives (`srk_game_api_v1`, the `native`
//! permission): the dispatch core's [`GameHost`] over the module's own game
//! adapter ([`crate::world`]). The core only sees the trait; this file and
//! `world.rs` are the only places that touch the game.

use srk_abi::*;

use crate::core::GameHost;
use crate::world::{self, Table, Vec3};

/// The host's game table as a [`GameHost`].
pub struct Bridge {
    table: Table,
}

impl Bridge {
    /// The bridge for a game table, or `None` when there is none or it is
    /// not an ABI this module understands (the core then runs as a model).
    ///
    /// The table is size-tagged and only ever grows by appending, so only
    /// the prefix the host filled is read.
    pub fn new(api: *const SrkGameApiV1, host: &SrkHostApiV1) -> Option<Self> {
        if api.is_null() {
            return None;
        }
        let size = unsafe { (*api).size } as usize;
        // SAFETY: plain data (integers, raw pointers, `Option<fn>`).
        let mut table: SrkGameApiV1 = unsafe { std::mem::zeroed() };
        let base = std::mem::offset_of!(SrkGameApiV1, native) + std::mem::size_of_val(&table.native);
        if size < base {
            return None;
        }
        // SAFETY: the host filled `size` bytes and `base <= size`; never more
        // than the table this module knows.
        unsafe {
            std::ptr::copy_nonoverlapping(
                api as *const u8,
                &mut table as *mut SrkGameApiV1 as *mut u8,
                size.min(std::mem::size_of::<SrkGameApiV1>()),
            );
        }
        if table.abi_major != SRK_ABI_MAJOR {
            return None;
        }
        Some(Self {
            table: Table::new(table, *host),
        })
    }
}

fn pos(p: Vec3) -> [f32; 3] {
    [p.x, p.y, p.z]
}

impl GameHost for Bridge {
    fn target(&mut self, scene: u32) -> Option<[f32; 3]> {
        world::target(&self.table, scene).map(pos)
    }

    fn player(&mut self) -> Option<([f32; 3], u8)> {
        world::player(&self.table)
    }

    fn set_wanted(&mut self, stars: u8) -> bool {
        world::set_wanted(&self.table, stars)
    }

    fn spawn(&mut self, kind: u32, scene: u32, flags: u32) -> Option<u64> {
        let Some(target) = world::target(&self.table, scene) else {
            self.table.log(
                world::LOG_WARN,
                "911: no spawn target: the map waypoint is not set (or the player is not there)",
            );
            return None;
        };
        world::spawn_at(&self.table, kind, target, flags, scene == 1)
    }

    fn officer_down(&mut self) -> bool {
        world::take_officer_down()
    }

    fn pressure(&mut self, _scene: u32) -> u32 {
        world::pressure()
    }

    fn despawn(&mut self, entity: u64) {
        world::despawn(&self.table, entity);
    }

    fn unit_position(&mut self, entity: u64) -> Option<[f32; 3]> {
        world::position(&self.table, entity).map(pos)
    }

    fn unit_state(&mut self, entity: u64) -> Option<u8> {
        world::state(entity)
    }

    /// One script tick: resolve the tracked spawn requests in flight and
    /// watch the units on the road.
    fn tick(&mut self, dt: f64) {
        world::tick(&self.table, dt as f32);
    }

    fn log(&mut self, msg: &str) {
        self.table.log(world::LOG_WARN, msg);
    }
}
