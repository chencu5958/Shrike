//! Entity handles, world positions and the helpers that read them out of
//! native results.

use srk_abi::NativeResult;

/// A 16-byte RAGE entity handle: two consecutive slots.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Handle {
    pub lo: u64,
    pub hi: u64,
}

impl Handle {
    pub fn is_null(&self) -> bool {
        self.lo == 0 && self.hi == 0
    }
}

/// A position in game world space (metres).
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Vec3 {
    pub x: f32,
    pub y: f32,
    pub z: f32,
}

impl Vec3 {
    pub fn distance(self, other: Self) -> f32 {
        let dx = self.x - other.x;
        let dy = self.y - other.y;
        let dz = self.z - other.z;
        (dx * dx + dy * dy + dz * dz).sqrt()
    }
}

/// A [`NativeResult`] handle: the two slots starting at `at`.
pub(super) fn handle_at(r: &NativeResult, at: usize) -> Handle {
    let (lo, hi) = r.handle_at(at);
    Handle { lo, hi }
}

/// The handle helpers on the native results.
pub(super) trait ResultHandle {
    fn h(&self) -> Handle;
    fn h_at(&self, at: usize) -> Handle;
}

impl ResultHandle for NativeResult {
    fn h(&self) -> Handle {
        handle_at(self, 0)
    }
    fn h_at(&self, at: usize) -> Handle {
        handle_at(self, at)
    }
}

