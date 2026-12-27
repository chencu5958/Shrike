//! Native Game UI bridge (`vise_gameui_api_v1`), obtained from `vise_core.dll`.
//!
//! Core uses it for the things only the game's own UI can do: registering the
//! phone tile (`phone_app_add`), generating its icon (`picture_rgba`) and
//! polling taps (`phone_app_poll`). Everything else (drawing) goes through the
//! overlay HUD callback in `bridge::vise::hud`.
//!
//! The table layout comes from [`super::abi::ViseGameuiApiV1`], which
//! is generated from `core/include/vise/game_ui.hpp` by `tools/vise-sync`.
//! `vise_core_get_gameui_api` copies the host's table into a zeroed struct, so
//! slots the host did not fill (an older host, a smaller table) read as `None`
//! and are never called.

use super::abi::ViseGameuiApiV1;
use std::ffi::{c_char, c_void, CString};

/// Smallest table this module can use: through `picture_rgba` (the last slot
/// it calls).
pub const GAMEUI_MIN_SIZE: usize =
    std::mem::offset_of!(ViseGameuiApiV1, picture_rgba) + std::mem::size_of::<usize>();

/// A copy of the host's Game UI table.
pub struct GameUi {
    table: Box<ViseGameuiApiV1>,
    ctx: *mut c_void,
}

// The table is a read-only copy owned by this struct; the host keeps its own
// state behind `ctx`.
unsafe impl Send for GameUi {}

impl GameUi {
    /// Ask `vise_core.dll` for its Game UI table. Returns `None` when the core
    /// is not loaded, the table is not published yet, or it is too small for
    /// the slots used here.
    #[cfg(windows)]
    pub fn acquire() -> Option<Self> {
        #[link(name = "kernel32")]
        unsafe extern "system" {
            fn GetModuleHandleW(name: *const u16) -> *mut c_void;
            fn GetProcAddress(module: *mut c_void, name: *const c_char) -> *mut c_void;
        }
        type GetGameUiFn = unsafe extern "C" fn(*mut c_void, u32) -> i32;

        let dll: Vec<u16> = "vise_core.dll\0".encode_utf16().collect();
        let module = unsafe { GetModuleHandleW(dll.as_ptr()) };
        if module.is_null() {
            return None;
        }
        let proc = unsafe { GetProcAddress(module, c"vise_core_get_gameui_api".as_ptr()) };
        if proc.is_null() {
            return None;
        }
        let get: GetGameUiFn = unsafe { std::mem::transmute(proc) };

        let mut api = Box::new(ViseGameuiApiV1::default());
        let ok = unsafe {
            get(
                api.as_mut() as *mut ViseGameuiApiV1 as *mut c_void,
                std::mem::size_of::<ViseGameuiApiV1>() as u32,
            )
        };
        if ok == 0 || api.available == 0 || (api.size as usize) < GAMEUI_MIN_SIZE {
            return None;
        }
        let ctx = api.ctx;
        Some(Self { table: api, ctx })
    }

    #[cfg(not(windows))]
    pub fn acquire() -> Option<Self> {
        None
    }

    /// Upload an RGBA8 icon and return its picture key.
    pub fn picture_rgba(&self, name: &str, width: u32, height: u32, pixels: &[u8]) -> Option<u64> {
        let f = self.table.picture_rgba?;
        let cname = CString::new(name).ok()?;
        let mut key: u64 = 0;
        let status = unsafe {
            f(
                self.ctx,
                cname.as_ptr(),
                width,
                height,
                pixels.as_ptr(),
                pixels.len(),
                &mut key,
            )
        };
        if status == 0 && key != 0 {
            Some(key)
        } else {
            None
        }
    }

    /// Register a phone home tile; returns its app id.
    pub fn phone_app_add(&self, name: &str, label: &str, icon_key: u64) -> Option<u32> {
        let f = self.table.phone_app_add?;
        let cname = CString::new(name).ok()?;
        let clabel = CString::new(label).ok()?;
        let mut id: u32 = 0;
        let _status = unsafe { f(self.ctx, cname.as_ptr(), clabel.as_ptr(), icon_key, &mut id) };
        // When the phone home is closed the call returns VISE_ERR_UNAVAILABLE
        // with the queued id in `id`; the tile lands on the next grid fill.
        if id != 0 { Some(id) } else { None }
    }

    /// Poll a tile: `Some(n)` when it was opened `n` times since the last poll.
    pub fn phone_app_poll(&self, id: u32) -> Option<u32> {
        let f = self.table.phone_app_poll?;
        let mut opened: u32 = 0;
        let status = unsafe { f(self.ctx, id, &mut opened) };
        if status == 0 {
            Some(opened)
        } else {
            None
        }
    }
}

/// A 64x64 tile icon: dark square, amber frame, light centre block.
pub fn generated_icon() -> Vec<u8> {
    const SIZE: u32 = 64;
    let mut px = vec![0u8; (SIZE * SIZE * 4) as usize];
    for y in 0..SIZE {
        for x in 0..SIZE {
            let o = ((y * SIZE + x) * 4) as usize;
            let edge = x < 3 || y < 3 || x >= SIZE - 3 || y >= SIZE - 3;
            let centre = (20..44).contains(&x) && (20..44).contains(&y);
            let (r, g, b) = if edge {
                (242u8, 140u8, 38u8)
            } else if centre {
                (217u8, 230u8, 255u8)
            } else {
                (26u8, 33u8, 51u8)
            };
            px[o] = r;
            px[o + 1] = g;
            px[o + 2] = b;
            px[o + 3] = 255;
        }
    }
    px
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn icon_is_64x64_rgba() {
        let icon = generated_icon();
        assert_eq!(icon.len(), 64 * 64 * 4);
        // Corner pixel is the amber frame, centre is the light block.
        assert_eq!(&icon[0..4], &[242, 140, 38, 255]);
        let centre = ((32 * 64 + 32) * 4) as usize;
        assert_eq!(&icon[centre..centre + 4], &[217, 230, 255, 255]);
    }

    #[test]
    fn field_offsets_match_the_abi_order() {
        // 24-byte header (size, version, available, reserved, ctx) followed
        // by 8-byte function slots.
        assert_eq!(std::mem::offset_of!(ViseGameuiApiV1, phone_app_add), 144);
        assert_eq!(std::mem::offset_of!(ViseGameuiApiV1, phone_app_poll), 384);
        assert_eq!(std::mem::offset_of!(ViseGameuiApiV1, picture_rgba), 592);
        assert_eq!(GAMEUI_MIN_SIZE, 592 + 8);
    }
}
